//! MIDI monitor: lists the MIDI messages arriving on the MIDI inputs (all of them, or one), for
//! the page's MIDI in view. Its own sequencer client, "LTC-MTC monitor", with one port
//! connected to the inputs; it only listens.
//!
//! Timecode and clock (MTC quarter frames and Full Frames, MIDI clock, active sensing) come
//! many times a second; unless asked for they are counted, not listed, so they do not push
//! everything else out of the list.

use crate::App;
use alsa::poll::Descriptors;
use alsa::seq::{Addr, MidiEvent, PortCap, PortSubscribe, PortType, Seq};
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::ffi::CString;
use std::sync::Arc;
use std::time::{Duration, Instant};

const KEEP: usize = 500;

#[derive(Clone, Debug, Serialize)]
pub struct Entry {
    pub seq: u64,
    pub wall: String,
    pub port: String,
    pub kind: String,
    pub text: String,
    pub hex: String,
}

#[derive(Debug, Serialize)]
pub struct Monitor {
    /// "*" = all MIDI inputs, "" = off, else a port name.
    pub source: String,
    pub hide_timecode: bool,
    /// The ports listened to.
    pub ports: Vec<String>,
    pub error: Option<String>,
    /// Messages counted but not listed (timecode and clock).
    pub hidden: u64,
    pub seq: u64,
    #[serde(skip)]
    pub entries: VecDeque<Entry>,
}

impl Default for Monitor {
    fn default() -> Monitor {
        Monitor { source: "*".into(), hide_timecode: true, ports: Vec::new(), error: None, hidden: 0, seq: 0, entries: VecDeque::new() }
    }
}

impl Monitor {
    pub fn after(&self, seq: u64) -> Vec<Entry> {
        self.entries.iter().filter(|e| e.seq > seq).cloned().collect()
    }
}

const NOTES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

fn note(n: u8) -> String {
    format!("{}{} ({n})", NOTES[usize::from(n % 12)], i32::from(n / 12) - 1)
}

/// Whether a message is timecode or clock (hidden unless asked for).
pub fn is_timecode(b: &[u8]) -> bool {
    matches!(b.first(), Some(0xF1 | 0xF8 | 0xFE)) || (b.len() >= 5 && b[..2] == [0xF0, 0x7F] && b[3] == 0x01 && b[4] == 0x01)
}

/// The kind of message and a readable line, from its bytes.
pub fn describe(b: &[u8]) -> (String, String) {
    let Some(&st) = b.first() else { return ("?".into(), String::new()) };
    let d = |i: usize| b.get(i).copied().unwrap_or(0);
    let ch = (st & 0x0F) + 1;
    let (kind, text) = match st & 0xF0 {
        0x80 => ("Note Off", format!("ch {ch}  {}  vel {}", note(d(1)), d(2))),
        0x90 if d(2) == 0 => ("Note Off", format!("ch {ch}  {}  (Note On vel 0)", note(d(1)))),
        0x90 => ("Note On", format!("ch {ch}  {}  vel {}", note(d(1)), d(2))),
        0xA0 => ("Poly Pressure", format!("ch {ch}  {}  {}", note(d(1)), d(2))),
        0xB0 => ("Control Change", format!("ch {ch}  CC#{} = {}", d(1), d(2))),
        // The page shows the number as the settings count programs (0-127 or 1-128).
        0xC0 => ("Program Change", format!("ch {ch}  program {}", d(1))),
        0xD0 => ("Channel Pressure", format!("ch {ch}  {}", d(1))),
        0xE0 => ("Pitch Bend", format!("ch {ch}  {:+}", ((i32::from(d(2)) << 7) | i32::from(d(1))) - 8192)),
        _ => match st {
            0xF0 if b.len() >= 10 && b[1] == 0x7F && b[3] == 0x01 && b[4] == 0x01 => {
                let fps = ["24", "25", "29.97df", "30"][usize::from((b[5] >> 5) & 3)];
                ("MTC Full Frame", format!("{:02}:{:02}:{:02}:{:02}  {fps} fps", b[5] & 0x1F, b[6], b[7], b[8]))
            }
            0xF0 => ("SysEx", format!("{} bytes", b.len())),
            0xF1 => ("MTC Quarter Frame", format!("piece {}  value {}", d(1) >> 4, d(1) & 0x0F)),
            0xF2 => ("Song Position", format!("{} beats", (u16::from(d(2)) << 7) | u16::from(d(1)))),
            0xF3 => ("Song Select", format!("song {}", d(1))),
            0xF6 => ("Tune Request", String::new()),
            0xF8 => ("Clock", String::new()),
            0xFA => ("Start", String::new()),
            0xFB => ("Continue", String::new()),
            0xFC => ("Stop", String::new()),
            0xFE => ("Active Sensing", String::new()),
            0xFF => ("Reset", String::new()),
            _ => ("?", String::new()),
        },
    };
    (kind.into(), text)
}

fn hex(b: &[u8]) -> String {
    let mut s: Vec<String> = b.iter().take(24).map(|x| format!("{x:02X}")).collect();
    if b.len() > 24 {
        s.push("…".into());
    }
    s.join(" ")
}

struct Listener {
    seq: Seq,
    me: Addr,
    /// Subscribed ports: address -> name.
    from: HashMap<(i32, i32), String>,
}

fn open() -> alsa::Result<Listener> {
    let seq = Seq::open(None, Some(alsa::Direction::Capture), true)?;
    seq.set_client_name(&CString::new("LTC-MTC monitor").unwrap())?;
    let port = seq.create_simple_port(
        &CString::new("monitor").unwrap(),
        PortCap::WRITE | PortCap::SUBS_WRITE,
        PortType::MIDI_GENERIC | PortType::APPLICATION,
    )?;
    let me = Addr { client: seq.client_id()?, port };
    Ok(Listener { seq, me, from: HashMap::new() })
}

/// Connects the wanted ports and disconnects the others; returns the errors.
fn connect(l: &mut Listener, source: &str) -> Vec<String> {
    let inputs = crate::midi::list_inputs(&l.seq);
    let want: Vec<&crate::midi::MidiPort> = match source {
        "" => Vec::new(),
        "*" => inputs.iter().collect(),
        s => crate::midi::find(&inputs, s).into_iter().collect(),
    };
    let mut errors = Vec::new();
    if !source.is_empty() && source != "*" && want.is_empty() {
        errors.push(format!("MIDI input '{source}' not found"));
    }
    let keys: Vec<(i32, i32)> = want.iter().map(|p| (p.address().client, p.address().port)).collect();
    let gone: Vec<(i32, i32)> = l.from.keys().filter(|k| !keys.contains(k)).copied().collect();
    for k in gone {
        let _ = l.seq.unsubscribe_port(Addr { client: k.0, port: k.1 }, l.me);
        l.from.remove(&k);
    }
    for p in want {
        let a = p.address();
        if l.from.contains_key(&(a.client, a.port)) {
            continue;
        }
        let Ok(sub) = PortSubscribe::empty() else { continue };
        sub.set_sender(a);
        sub.set_dest(l.me);
        match l.seq.subscribe_port(&sub) {
            Ok(()) => {}
            Err(e) if e.errno() == libc::EBUSY => {}
            Err(e) => {
                errors.push(format!("{}: {e}", p.name));
                continue;
            }
        }
        l.from.insert((a.client, a.port), p.name.clone());
    }
    errors
}

pub fn run(app: Arc<App>) {
    let mut l = match open() {
        Ok(l) => l,
        Err(e) => {
            app.monitor.lock().unwrap().error = Some(format!("ALSA sequencer: {e}"));
            return;
        }
    };
    let Ok(dec) = MidiEvent::new(1024) else { return };
    dec.enable_running_status(false);
    let mut buf = vec![0u8; 1024];
    let mut last_check: Option<Instant> = None;
    let mut source_prev = None;
    loop {
        let source = app.monitor.lock().unwrap().source.clone();
        if source_prev.as_ref() != Some(&source) || last_check.is_none_or(|t| t.elapsed() >= Duration::from_secs(2)) {
            last_check = Some(Instant::now());
            source_prev = Some(source.clone());
            let errors = connect(&mut l, &source);
            let mut m = app.monitor.lock().unwrap();
            let mut ports: Vec<String> = l.from.values().cloned().collect();
            ports.sort();
            m.ports = ports;
            m.error = if errors.is_empty() { None } else { Some(errors.join("; ")) };
        }
        let mut fds = match (&l.seq, Some(alsa::Direction::Capture)).get() {
            Ok(f) => f,
            Err(_) => {
                std::thread::sleep(Duration::from_millis(200));
                continue;
            }
        };
        if alsa::poll::poll(&mut fds, 200).unwrap_or(0) == 0 {
            continue;
        }
        let mut input = l.seq.input();
        while let Ok(mut ev) = input.event_input() {
            let src = ev.get_source();
            let port = l.from.get(&(src.client, src.port)).cloned().unwrap_or_else(|| format!("{}:{}", src.client, src.port));
            dec.reset_decode();
            let n = match dec.decode(&mut buf, &mut ev) {
                Ok(n) if n > 0 => n,
                _ => continue,
            };
            let bytes = &buf[..n];
            let mut m = app.monitor.lock().unwrap();
            if m.hide_timecode && is_timecode(bytes) {
                m.hidden += 1;
                continue;
            }
            let (kind, text) = describe(bytes);
            m.seq += 1;
            let seq = m.seq;
            m.entries.push_back(Entry { seq, wall: crate::local_time(), port, kind, text, hex: hex(bytes) });
            while m.entries.len() > KEEP {
                m.entries.pop_front();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages() {
        assert_eq!(describe(&[0x90, 60, 100]), ("Note On".into(), "ch 1  C4 (60)  vel 100".into()));
        assert_eq!(describe(&[0x91, 61, 0]).0, "Note Off");
        assert_eq!(describe(&[0xB1, 7, 127]), ("Control Change".into(), "ch 2  CC#7 = 127".into()));
        assert_eq!(describe(&[0xC0, 4]).1, "ch 1  program 4");
        assert_eq!(describe(&[0xE0, 0, 0x40]).1, "ch 1  +0");
        assert_eq!(describe(&[0xF0, 0x7F, 0x7F, 1, 1, 0x21, 2, 3, 4, 0xF7]).1, "01:02:03:04  25 fps");
        assert!(is_timecode(&[0xF1, 0x23]) && is_timecode(&[0xF8]) && is_timecode(&[0xF0, 0x7F, 0x7F, 1, 1, 0, 0, 0, 0, 0xF7]));
        assert!(!is_timecode(&[0x90, 60, 1]) && !is_timecode(&[0xF0, 0x7E, 0x7F, 6, 1, 0xF7]));
        assert_eq!(hex(&[0x90, 0x3C, 0x64]), "90 3C 64");
    }
}
