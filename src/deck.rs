//! Stream Deck on the Pi's USB, driven directly (no Elgato or Companion software): its keys
//! press the buttons in the same grid places, and each key shows its button's label and
//! colour, with live values ($(tc), ...) and feedback (a colour while the cues are active, ...).
//!
//! The deck is a USB HID device, read and written through /dev/hidrawN (access by the udev
//! rule in deploy/). Key images are JPEG (the current models) or BMP (Mini), sent in
//! 1024-byte output reports; key states come in input reports; brightness and reset are
//! feature reports.

use crate::config::Button;
use crate::font::{parse_color, Image};
use crate::{App, EngineMsg, Status, Trigger};
use serde::Serialize;
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const VENDOR: u16 = 0x0FD9;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// Original V2, MK.2, XL, Neo, +: JPEG images, 8-byte image header.
    Gen2,
    /// Mini, Mini MK.2: BMP images, 16-byte image header.
    Mini,
}

#[derive(Debug)]
pub struct Model {
    pub pid: u16,
    pub name: &'static str,
    pub cols: u32,
    pub rows: u32,
    /// Key image size in pixels (square).
    pub px: usize,
    pub kind: Kind,
    /// The image is sent upside down (rotated 180 degrees).
    pub rotate180: bool,
    /// Tried with ltc-mtc; the others follow the published protocol but are untested.
    pub tested: bool,
}

pub const MODELS: [Model; 9] = [
    Model { pid: 0x006D, name: "Stream Deck Original V2", cols: 5, rows: 3, px: 72, kind: Kind::Gen2, rotate180: true, tested: true },
    Model { pid: 0x0080, name: "Stream Deck MK.2", cols: 5, rows: 3, px: 72, kind: Kind::Gen2, rotate180: true, tested: false },
    Model { pid: 0x00A5, name: "Stream Deck MK.2", cols: 5, rows: 3, px: 72, kind: Kind::Gen2, rotate180: true, tested: false },
    Model { pid: 0x006C, name: "Stream Deck XL", cols: 8, rows: 4, px: 96, kind: Kind::Gen2, rotate180: true, tested: false },
    Model { pid: 0x008F, name: "Stream Deck XL", cols: 8, rows: 4, px: 96, kind: Kind::Gen2, rotate180: true, tested: false },
    Model { pid: 0x009A, name: "Stream Deck Neo", cols: 4, rows: 2, px: 96, kind: Kind::Gen2, rotate180: true, tested: false },
    Model { pid: 0x0084, name: "Stream Deck +", cols: 4, rows: 2, px: 120, kind: Kind::Gen2, rotate180: false, tested: false },
    Model { pid: 0x0063, name: "Stream Deck Mini", cols: 3, rows: 2, px: 80, kind: Kind::Mini, rotate180: false, tested: false },
    Model { pid: 0x0090, name: "Stream Deck Mini MK.2", cols: 3, rows: 2, px: 80, kind: Kind::Mini, rotate180: false, tested: false },
];

#[derive(Clone, Debug, Serialize, Default)]
pub struct DeckInfo {
    pub model: String,
    pub cols: u32,
    pub rows: u32,
    pub path: String,
    pub serial: String,
    pub tested: bool,
}

pub struct Found {
    pub path: String,
    pub serial: String,
    pub model: &'static Model,
}

/// Stream Decks among the hidraw devices.
pub fn find() -> Vec<Found> {
    let mut v = Vec::new();
    let Ok(dir) = std::fs::read_dir("/sys/class/hidraw") else { return v };
    let mut names: Vec<String> = dir.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    for n in names {
        let Ok(ue) = std::fs::read_to_string(format!("/sys/class/hidraw/{n}/device/uevent")) else { continue };
        let get = |k: &str| ue.lines().find_map(|l| l.strip_prefix(k)).unwrap_or("").to_string();
        // HID_ID=0003:00000FD9:0000006D
        let id: Vec<u32> = get("HID_ID=").split(':').filter_map(|p| u32::from_str_radix(p, 16).ok()).collect();
        if id.len() != 3 || id[1] != u32::from(VENDOR) {
            continue;
        }
        if let Some(model) = MODELS.iter().find(|m| u32::from(m.pid) == id[2]) {
            v.push(Found { path: format!("/dev/{n}"), serial: get("HID_UNIQ="), model });
        }
    }
    v
}

/// What the labels' variables and the feedback look at.
pub struct Ctx {
    pub tc: String,
    pub show: String,
    pub armed: bool,
    pub running: bool,
    pub next: String,
    pub next_time: String,
    pub next_in: String,
    pub fps: String,
    pub source: String,
}

impl Ctx {
    pub fn new(s: &Status, armed: bool, show: Option<String>) -> Ctx {
        let n = s.next_event.as_ref();
        Ctx {
            tc: s.tc.clone(),
            show: show.unwrap_or_else(|| "–".into()),
            armed,
            running: s.running,
            next: n.map(|n| if n.name.is_empty() { n.time.clone() } else { n.name.clone() }).unwrap_or_else(|| "–".into()),
            next_time: n.map(|n| n.time.clone()).unwrap_or_else(|| "–".into()),
            next_in: n.map(|n| fmt_seconds(n.seconds)).unwrap_or_else(|| "–".into()),
            fps: s.fps.clone(),
            source: s.tc_source.to_uppercase(),
        }
    }
}

fn fmt_seconds(s: f64) -> String {
    if s < 60.0 {
        format!("{s:.1}s")
    } else if s < 3600.0 {
        format!("{}:{:02}", (s / 60.0) as u32, (s % 60.0) as u32)
    } else {
        format!("{}:{:02}:{:02}", (s / 3600.0) as u32, (s % 3600.0 / 60.0) as u32, (s % 60.0) as u32)
    }
}

/// The label with its variables filled in.
pub fn label_text(label: &str, c: &Ctx) -> String {
    if !label.contains("$(") {
        return label.to_string();
    }
    label
        .replace("$(tc)", &c.tc)
        .replace("$(show)", &c.show)
        .replace("$(cues)", if c.armed { "ACTIVE" } else { "STOPPED" })
        .replace("$(next_time)", &c.next_time)
        .replace("$(next_in)", &c.next_in)
        .replace("$(next)", &c.next)
        .replace("$(fps)", &c.fps)
        .replace("$(source)", &c.source)
}

pub fn feedback_on(b: &Button, c: &Ctx) -> bool {
    match b.feedback.as_str() {
        "cues_active" => c.armed,
        "cues_stopped" => !c.armed,
        "running" => c.running,
        "stopped" => !c.running,
        _ => false,
    }
}

/// The key's picture in RGB, upright.
pub fn render(b: Option<&Button>, c: &Ctx, held: bool, px: usize) -> Image {
    let Some(b) = b else {
        let mut img = Image::new(px, px, [0, 0, 0]);
        if held {
            img.frame(3, [90, 90, 90]);
        }
        return img;
    };
    let bg = parse_color(if feedback_on(b, c) { &b.feedback_color } else { &b.color });
    let mut img = Image::new(px, px, bg);
    img.text(&label_text(&b.label, c), parse_color(&b.text_color), px / 18);
    if held {
        img.frame(px / 18, [255, 255, 255]);
    }
    img
}

/// The image in the deck's format: JPEG or BMP, turned as the model needs.
pub fn native(img: &Image, m: &Model) -> Vec<u8> {
    let n = img.w;
    match m.kind {
        Kind::Gen2 => {
            if m.rotate180 {
                let mut rgb = Vec::with_capacity(img.rgb.len());
                for p in img.rgb.chunks_exact(3).rev() {
                    rgb.extend_from_slice(p);
                }
                crate::jpeg::encode(&rgb, n, n, 92)
            } else {
                crate::jpeg::encode(&img.rgb, n, n, 92)
            }
        }
        Kind::Mini => {
            // Turned 90 degrees anticlockwise, rows from the top (the BMP stores them that way
            // up on this model), BGR.
            let mut out = Vec::with_capacity(54 + n * n * 3);
            let size = (54 + n * n * 3) as u32;
            out.extend_from_slice(b"BM");
            out.extend_from_slice(&size.to_le_bytes());
            out.extend_from_slice(&[0, 0, 0, 0, 54, 0, 0, 0, 40, 0, 0, 0]);
            out.extend_from_slice(&(n as u32).to_le_bytes());
            out.extend_from_slice(&(n as u32).to_le_bytes());
            out.extend_from_slice(&[1, 0, 24, 0, 0, 0, 0, 0]);
            out.extend_from_slice(&((n * n * 3) as u32).to_le_bytes());
            out.extend_from_slice(&[0x13, 0x0B, 0, 0, 0x13, 0x0B, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            for y in 0..n {
                for x in 0..n {
                    let (sx, sy) = (n - 1 - y, x);
                    let p = &img.rgb[(sy * n + sx) * 3..][..3];
                    out.extend_from_slice(&[p[2], p[1], p[0]]);
                }
            }
            out
        }
    }
}

/// The output reports that carry one key's image.
pub fn image_reports(m: &Model, key: u8, data: &[u8]) -> Vec<[u8; 1024]> {
    let header = if m.kind == Kind::Gen2 { 8 } else { 16 };
    let chunk = 1024 - header;
    let pages = data.len().div_ceil(chunk).max(1);
    (0..pages)
        .map(|page| {
            let part = &data[page * chunk..((page + 1) * chunk).min(data.len())];
            let last = u8::from(page + 1 == pages);
            let mut r = [0u8; 1024];
            match m.kind {
                Kind::Gen2 => r[..8].copy_from_slice(&[
                    0x02,
                    0x07,
                    key,
                    last,
                    part.len() as u8,
                    (part.len() >> 8) as u8,
                    page as u8,
                    (page >> 8) as u8,
                ]),
                Kind::Mini => r[..6].copy_from_slice(&[0x02, 0x01, page as u8, 0x00, last, key + 1]),
            }
            r[header..header + part.len()].copy_from_slice(part);
            r
        })
        .collect()
}

/// Key states (true = down) from an input report.
pub fn key_states(m: &Model, report: &[u8]) -> Option<Vec<bool>> {
    let n = (m.cols * m.rows) as usize;
    let off = if m.kind == Kind::Gen2 { 4 } else { 1 };
    // The + also reports dials and the touch strip: byte 1 is 0 for keys.
    if report.len() < off + n || report[0] != 0x01 || (m.kind == Kind::Gen2 && report[1] != 0x00) {
        return None;
    }
    Some(report[off..off + n].iter().map(|&b| b != 0).collect())
}

struct Deck {
    file: File,
    model: &'static Model,
}

impl Deck {
    fn feature(&self, data: &[u8]) -> std::io::Result<()> {
        // HIDIOCSFEATURE(len) = _IOC(_IOC_WRITE | _IOC_READ, 'H', 0x06, len)
        let req = (3u32 << 30) | ((data.len() as u32) << 16) | (u32::from(b'H') << 8) | 0x06;
        let r = unsafe { libc::ioctl(self.file.as_raw_fd(), req as _, data.as_ptr()) };
        if r < 0 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    fn reset(&self) -> std::io::Result<()> {
        match self.model.kind {
            Kind::Gen2 => {
                let mut r = [0u8; 32];
                r[..2].copy_from_slice(&[0x03, 0x02]);
                self.feature(&r)
            }
            Kind::Mini => {
                let mut r = [0u8; 17];
                r[..2].copy_from_slice(&[0x0B, 0x63]);
                self.feature(&r)
            }
        }
    }

    fn brightness(&self, pct: u8) -> std::io::Result<()> {
        let pct = pct.min(100);
        match self.model.kind {
            Kind::Gen2 => {
                let mut r = [0u8; 32];
                r[..3].copy_from_slice(&[0x03, 0x08, pct]);
                self.feature(&r)
            }
            Kind::Mini => {
                let mut r = [0u8; 17];
                r[..6].copy_from_slice(&[0x05, 0x55, 0xAA, 0xD1, 0x01, pct]);
                self.feature(&r)
            }
        }
    }

    fn image(&mut self, key: u8, data: &[u8]) -> std::io::Result<()> {
        for r in image_reports(self.model, key, data) {
            self.file.write_all(&r)?;
        }
        Ok(())
    }
}

fn set_status(app: &App, deck: Option<DeckInfo>, err: Option<String>) {
    let mut s = app.status.lock().unwrap();
    s.deck = deck;
    s.deck_error = err;
}

pub fn run(app: Arc<App>) {
    let mut last_err = String::new();
    loop {
        let Some(found) = find().into_iter().next() else {
            set_status(&app, None, None);
            std::thread::sleep(Duration::from_secs(2));
            continue;
        };
        let file = match std::fs::OpenOptions::new().read(true).write(true).open(&found.path) {
            Ok(f) => f,
            Err(e) => {
                let msg = format!("{}: {} ({e}; see the udev rule in deploy/)", found.model.name, found.path);
                if msg != last_err {
                    eprintln!("deck: {msg}");
                    last_err = msg.clone();
                }
                set_status(&app, None, Some(msg));
                std::thread::sleep(Duration::from_secs(2));
                continue;
            }
        };
        last_err.clear();
        let m = found.model;
        eprintln!("deck: {} at {} ({})", m.name, found.path, found.serial);
        let info = DeckInfo {
            model: m.name.into(),
            cols: m.cols,
            rows: m.rows,
            path: found.path.clone(),
            serial: found.serial.clone(),
            tested: m.tested,
        };
        set_status(&app, Some(info), None);
        if let Err(e) = drive(&app, file, m) {
            eprintln!("deck: {e}");
        }
        set_status(&app, None, None);
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// Runs a connected deck until it is unplugged (an error).
fn drive(app: &Arc<App>, file: File, m: &'static Model) -> std::io::Result<()> {
    let mut deck = Deck { file: file.try_clone()?, model: m };
    deck.reset()?;
    let n = (m.cols * m.rows) as usize;
    let held = Arc::new(Mutex::new(vec![false; n]));
    let gone = Arc::new(AtomicBool::new(false));
    {
        let (mut file, held, gone) = (file, held.clone(), gone.clone());
        let tx = app.engine_tx.lock().unwrap().clone();
        std::thread::Builder::new().name("deck-keys".into()).spawn(move || {
            let mut buf = [0u8; 512];
            loop {
                let len = match file.read(&mut buf) {
                    Ok(l) if l > 0 => l,
                    _ => break,
                };
                let Some(keys) = key_states(m, &buf[..len]) else { continue };
                let mut h = held.lock().unwrap();
                for (i, &down) in keys.iter().enumerate() {
                    if down && !h[i] {
                        let _ = tx.send(EngineMsg::Press(Trigger::Pos(i as u32)));
                    }
                }
                *h = keys;
            }
            gone.store(true, Ordering::SeqCst);
        })?;
    }
    let mut shown: Vec<Option<String>> = vec![None; n];
    let mut brightness = None;
    while !gone.load(Ordering::SeqCst) {
        let (buttons, want_brightness) = {
            let c = app.config.lock().unwrap();
            (c.buttons.clone(), c.deck_brightness)
        };
        if brightness != Some(want_brightness) {
            deck.brightness(want_brightness)?;
            brightness = Some(want_brightness);
        }
        let ctx = {
            let s = app.status.lock().unwrap();
            Ctx::new(&s, app.armed.load(Ordering::SeqCst), app.show.lock().unwrap().clone())
        };
        let h = held.lock().unwrap().clone();
        for key in 0..n {
            let b = buttons.iter().find(|b| b.pos as usize == key);
            // What the key shows, as text: redrawn only when it changes.
            let spec = match b {
                Some(b) => format!(
                    "{}|{}|{}|{}",
                    if feedback_on(b, &ctx) { &b.feedback_color } else { &b.color },
                    b.text_color,
                    h[key],
                    label_text(&b.label, &ctx)
                ),
                None => format!("-|{}", h[key]),
            };
            if shown[key].as_deref() == Some(spec.as_str()) {
                continue;
            }
            let img = render(b, &ctx, h[key], m.px);
            deck.image(key as u8, &native(&img, m))?;
            shown[key] = Some(spec);
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    Err(std::io::Error::other("unplugged"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports() {
        let m = &MODELS[0];
        let data = vec![7u8; 2500];
        let r = image_reports(m, 4, &data);
        assert_eq!(r.len(), 3);
        assert_eq!(&r[0][..8], &[0x02, 0x07, 4, 0, 0xF8, 0x03, 0, 0]);
        assert_eq!(&r[2][..8], &[0x02, 0x07, 4, 1, 0xD4, 0x01, 2, 0]); // 468 bytes
        let mut rep = vec![0u8; 512];
        rep[0] = 1;
        rep[4 + 6] = 1;
        let k = key_states(m, &rep).unwrap();
        assert_eq!(k.len(), 15);
        assert!(k[6] && !k[5]);
    }

    #[test]
    fn labels() {
        let s = Status { tc: "01:00:00:00".into(), tc_source: "mtc".into(), ..Default::default() };
        let c = Ctx::new(&s, true, Some("Tour".into()));
        assert_eq!(label_text("$(tc)\n$(show) $(cues) $(source)", &c), "01:00:00:00\nTour ACTIVE MTC");
        let b = Button { feedback: "cues_active".into(), label: "GO".into(), ..Default::default() };
        assert!(feedback_on(&b, &c));
        let img = render(Some(&b), &c, false, 72);
        assert_eq!(&img.rgb[..3], &parse_color(&b.feedback_color));
        if let Ok(dir) = std::env::var("LTC_MTC_TEST_OUT") {
            let mut img = render(Some(&Button { label: "Act 2\nBlackout".into(), color: "#1e5aa8".into(), ..Default::default() }), &c, true, 72);
            std::fs::write(format!("{dir}/key.jpg"), crate::jpeg::encode(&img.rgb, 72, 72, 92)).unwrap();
            img = render(Some(&Button { label: "$(tc)".into(), ..Default::default() }), &c, false, 72);
            std::fs::write(format!("{dir}/key-tc.jpg"), crate::jpeg::encode(&img.rgb, 72, 72, 92)).unwrap();
        }
    }
}
