//! Keyboards (USB keypads, keyboards, programmable key pads) as button triggers: every key
//! press is reported by name ("KP1", "F5", "A", ...), and a button with that key is pressed.
//! The last key pressed is shown in the page, for "Learn".
//!
//! Keyboards are read through the kernel's input devices (/dev/input/event*, group `input`).
//! With `keyboard_grab` their keys go only to ltc-mtc, not to the desktop or a kiosk browser.

use crate::{App, EngineMsg, Trigger};
use std::collections::HashSet;
use std::fs::File;
use std::io::Read;
use std::os::fd::AsRawFd;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const EV_KEY: u16 = 1;
// EVIOCGRAB = _IOW('E', 0x90, int)
const EVIOCGRAB: u32 = (1 << 30) | (4 << 16) | (0x45 << 8) | 0x90;

pub struct Keyboard {
    pub path: String,
    pub name: String,
}

/// Whether the device's key capability bitmap (sysfs: hex words, most significant first)
/// has key `code`.
fn has_key(caps: &str, code: usize) -> bool {
    let bits = std::mem::size_of::<libc::c_ulong>() * 8;
    let words: Vec<u64> = caps.split_whitespace().rev().filter_map(|w| u64::from_str_radix(w, 16).ok()).collect();
    words.get(code / bits).is_some_and(|w| (w >> (code % bits)) & 1 == 1)
}

/// Input devices with letter, digit or keypad keys (not mice, power buttons, ...).
pub fn find() -> Vec<Keyboard> {
    let mut v = Vec::new();
    let Ok(dir) = std::fs::read_dir("/sys/class/input") else { return v };
    let mut names: Vec<String> = dir.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("event")).collect();
    names.sort_by_key(|n| n[5..].parse::<u32>().unwrap_or(0));
    for n in names {
        let base = format!("/sys/class/input/{n}/device");
        let caps = std::fs::read_to_string(format!("{base}/capabilities/key")).unwrap_or_default();
        // KEY_1, KEY_A, KEY_KP1, KEY_F13
        if ![2, 30, 79, 183].iter().any(|&k| has_key(&caps, k)) {
            continue;
        }
        let name = std::fs::read_to_string(format!("{base}/name")).unwrap_or_default().trim().to_string();
        v.push(Keyboard { path: format!("/dev/input/{n}"), name });
    }
    v
}

/// Key names as in linux/input-event-codes.h without "KEY_".
pub fn key_name(code: u16) -> String {
    const NAMES: &[(u16, &str)] = &[
        (1, "ESC"), (12, "MINUS"), (13, "EQUAL"), (14, "BACKSPACE"), (15, "TAB"), (26, "LEFTBRACE"), (27, "RIGHTBRACE"),
        (28, "ENTER"), (29, "LEFTCTRL"), (39, "SEMICOLON"), (40, "APOSTROPHE"), (41, "GRAVE"), (42, "LEFTSHIFT"),
        (43, "BACKSLASH"), (51, "COMMA"), (52, "DOT"), (53, "SLASH"), (54, "RIGHTSHIFT"), (55, "KPASTERISK"), (56, "LEFTALT"),
        (57, "SPACE"), (58, "CAPSLOCK"), (69, "NUMLOCK"), (70, "SCROLLLOCK"), (71, "KP7"), (72, "KP8"), (73, "KP9"),
        (74, "KPMINUS"), (75, "KP4"), (76, "KP5"), (77, "KP6"), (78, "KPPLUS"), (79, "KP1"), (80, "KP2"), (81, "KP3"),
        (82, "KP0"), (83, "KPDOT"), (86, "102ND"), (87, "F11"), (88, "F12"), (96, "KPENTER"), (97, "RIGHTCTRL"),
        (98, "KPSLASH"), (99, "SYSRQ"), (100, "RIGHTALT"), (102, "HOME"), (103, "UP"), (104, "PAGEUP"), (105, "LEFT"),
        (106, "RIGHT"), (107, "END"), (108, "DOWN"), (109, "PAGEDOWN"), (110, "INSERT"), (111, "DELETE"), (113, "MUTE"),
        (114, "VOLUMEDOWN"), (115, "VOLUMEUP"), (117, "KPEQUAL"), (119, "PAUSE"), (121, "KPCOMMA"), (125, "LEFTMETA"),
        (126, "RIGHTMETA"), (127, "COMPOSE"), (163, "NEXTSONG"), (164, "PLAYPAUSE"), (165, "PREVIOUSSONG"), (166, "STOPCD"),
    ];
    const ROW1: &str = "QWERTYUIOP";
    const ROW2: &str = "ASDFGHJKL";
    const ROW3: &str = "ZXCVBNM";
    match code {
        2..=10 => (code - 1).to_string(),
        11 => "0".into(),
        16..=25 => ROW1[(code - 16) as usize..][..1].into(),
        30..=38 => ROW2[(code - 30) as usize..][..1].into(),
        44..=50 => ROW3[(code - 44) as usize..][..1].into(),
        59..=68 => format!("F{}", code - 58),
        183..=194 => format!("F{}", code - 170),
        _ => NAMES.iter().find(|(c, _)| *c == code).map(|(_, n)| n.to_string()).unwrap_or_else(|| format!("KEY_{code}")),
    }
}

fn grab(f: &File, on: bool) {
    unsafe {
        libc::ioctl(f.as_raw_fd(), EVIOCGRAB as _, libc::c_int::from(on));
    }
}

/// Reads one keyboard until it goes away.
fn read_keyboard(app: Arc<App>, kb: Keyboard, open: Arc<Mutex<HashSet<String>>>) {
    let done = |err: Option<String>| {
        open.lock().unwrap().remove(&kb.path);
        if let Some(e) = err {
            app.status.lock().unwrap().keys_error = Some(e);
        }
    };
    let mut f = match File::open(&kb.path) {
        Ok(f) => f,
        Err(e) => return done(Some(format!("{} ({}): {e} (group input)", kb.name, kb.path))),
    };
    eprintln!("keys: {} ({})", kb.name, kb.path);
    let tx = app.engine_tx.lock().unwrap().clone();
    let size = std::mem::size_of::<libc::input_event>();
    let mut buf = vec![0u8; size * 64];
    let mut grabbed = false;
    loop {
        let want = app.config.lock().unwrap().keyboard_grab;
        if want != grabbed {
            grab(&f, want);
            grabbed = want;
        }
        let mut pfd = libc::pollfd { fd: f.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        let r = unsafe { libc::poll(&mut pfd, 1, 500) };
        if r == 0 {
            continue;
        }
        if r < 0 || pfd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
            break;
        }
        let n = match f.read(&mut buf) {
            Ok(n) if n > 0 => n,
            _ => break,
        };
        for ev in buf[..n].chunks_exact(size) {
            let e: libc::input_event = unsafe { std::ptr::read_unaligned(ev.as_ptr().cast()) };
            // value 1 = press (0 release, 2 auto-repeat)
            if e.type_ != EV_KEY || e.value != 1 || e.code >= 0x100 {
                continue;
            }
            let name = key_name(e.code);
            {
                let mut s = app.status.lock().unwrap();
                s.last_key = Some(name.clone());
                s.last_key_seq += 1;
            }
            let _ = tx.send(EngineMsg::Press(Trigger::Key(name)));
        }
    }
    eprintln!("keys: {} gone", kb.name);
    done(None);
}

pub fn run(app: Arc<App>) {
    let open: Arc<Mutex<HashSet<String>>> = Arc::new(Mutex::new(HashSet::new()));
    loop {
        let found = find();
        {
            let mut s = app.status.lock().unwrap();
            s.keyboards = found.iter().map(|k| k.name.clone()).collect();
            if found.is_empty() {
                s.keys_error = None;
            }
        }
        for kb in found {
            if open.lock().unwrap().insert(kb.path.clone()) {
                let (a, o) = (app.clone(), open.clone());
                let _ = std::thread::Builder::new().name("keyboard".into()).spawn(move || read_keyboard(a, kb, o));
            }
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(key_name(2), "1");
        assert_eq!(key_name(11), "0");
        assert_eq!(key_name(16), "Q");
        assert_eq!(key_name(38), "L");
        assert_eq!(key_name(50), "M");
        assert_eq!(key_name(79), "KP1");
        assert_eq!(key_name(59), "F1");
        assert_eq!(key_name(88), "F12");
        assert_eq!(key_name(183), "F13");
        assert_eq!(key_name(250), "KEY_250");
        let bits = std::mem::size_of::<libc::c_ulong>() * 8;
        // A keyboard's first word has bits 1..63 or so; a mouse has only BTN_ (272+) bits.
        let kbd = if bits == 64 { "fffffffffffffffe" } else { "ffffffff fffffffe" };
        assert!(has_key(kbd, 30));
        assert!(!has_key("1f0000 0 0 0 0", 30));
    }
}
