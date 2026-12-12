//! ltc-mtc, MIDI only: reads MIDI Time Code from a MIDI input, sends MTC and fires MIDI and
//! OSC commands at given timecodes and on button presses. No audio. Configured from a web page.

mod config;
mod deck;
mod engine;
mod font;
mod gpio;
mod jpeg;
mod keys;
mod midi;
mod monitor;
mod mtc;
mod mtcin;
mod osc;
mod shows;
mod tc;
mod web;

use config::{Command, Config};
use serde::Serialize;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tc::{Fps, Tc};

/// A frame from the MTC input, reported as it starts.
pub struct TcFrame {
    pub tc: Tc,
    /// The rate code in the MTC.
    pub fps: Fps,
    pub reverse: bool,
    /// When the frame started.
    pub at: Instant,
    /// Measured length of a frame.
    pub dur: std::time::Duration,
}

/// What pressed a button.
#[derive(Clone, Debug)]
pub enum Trigger {
    /// The web page or the API, by button id.
    Id(String),
    /// A Stream Deck key, by its place in the grid.
    Pos(u32),
    /// A keyboard key, by name.
    Key(String),
    /// A GPIO line.
    Gpio(u32),
}

pub enum EngineMsg {
    Frame(TcFrame),
    /// MTC Full Frame: the position, not playing.
    Locate { tc: Tc, fps: Fps },
    /// A button was pressed.
    Press(Trigger),
    ConfigChanged,
    /// Fire an event now (the UI's test button).
    Fire(String),
    /// Send commands now (the UI's test button on an unsaved event).
    Send(Vec<Command>),
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct NextEvent {
    pub id: String,
    pub name: String,
    pub time: String,
    pub seconds: f64,
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct LogEntry {
    pub wall: String,
    pub tc: String,
    pub event_id: String,
    pub name: String,
    pub commands: String,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct Status {
    pub tc: String,
    /// Filled in by the web server from App.
    pub armed: bool,
    pub show: Option<String>,
    pub running: bool,
    pub reverse: bool,
    pub fps: String,
    pub fps_detected: String,
    pub speed: f64,
    pub frames_decoded: u64,
    pub midi_ok: bool,
    /// Where the commands port is connected (the default output).
    pub midi_port: Option<String>,
    /// Where the MTC port is connected.
    pub mtc_port: Option<String>,
    pub midi_error: Option<String>,
    /// OSC targets: resolved address, errors, messages sent.
    pub osc: Vec<osc::TargetStatus>,
    pub next_event: Option<NextEvent>,
    pub last_fired: Option<String>,
    pub fired_seq: u64,
    pub log: VecDeque<LogEntry>,
    /// Bumped when the active config changes (a show loaded by a button, another browser).
    pub config_seq: u64,
    /// Where MTC comes from.
    pub mtc_in_port: Option<String>,
    pub mtc_in_error: Option<String>,
    pub mtc_in_quarter_frames: u64,
    /// The connected Stream Deck.
    pub deck: Option<deck::DeckInfo>,
    pub deck_error: Option<String>,
    /// Keyboards read for button keys.
    pub keyboards: Vec<String>,
    pub keys_error: Option<String>,
    /// The last key pressed on any keyboard (for "Learn"), and a counter.
    pub last_key: Option<String>,
    pub last_key_seq: u64,
    /// GPIO lines watched for buttons.
    pub gpio_pins: Vec<u32>,
    pub gpio_error: Option<String>,
}

pub struct App {
    pub config: Mutex<Config>,
    pub config_path: PathBuf,
    pub status: Mutex<Status>,
    pub engine_tx: Mutex<Sender<EngineMsg>>,
    /// Cues fire when true (the Start/Stop switch); kept in state.json.
    pub armed: AtomicBool,
    /// The current show (Save writes to it); kept in state.json.
    pub show: Mutex<Option<String>>,
    /// The MIDI monitor: what it listens to and what came in.
    pub monitor: Mutex<monitor::Monitor>,
}

/// Real-time scheduling for the calling thread, if allowed (systemd unit or rtprio limit).
pub fn set_realtime(prio: i32) {
    unsafe {
        let p = libc::sched_param { sched_priority: prio };
        if libc::pthread_setschedparam(libc::pthread_self(), libc::SCHED_FIFO, &p) != 0 {
            static WARNED: std::sync::Once = std::sync::Once::new();
            WARNED.call_once(|| eprintln!("note: no real-time priority (run as the systemd unit, or allow rtprio)"));
        }
    }
}

pub fn local_time() -> String {
    unsafe {
        let mut tv: libc::timeval = std::mem::zeroed();
        libc::gettimeofday(&mut tv, std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&tv.tv_sec, &mut tm);
        format!("{:02}:{:02}:{:02}.{:03}", tm.tm_hour, tm.tm_min, tm.tm_sec, tv.tv_usec / 1000)
    }
}

const USAGE: &str = "\
ltc-mtc (MIDI only): MTC reader -> MTC + MIDI/OSC events on timecode and buttons

usage:
  ltc-mtc [--config FILE] [--listen ADDR:PORT]
      run, with the web interface (default 0.0.0.0:8088,
      config ~/.config/ltc-mtc/config.json)
  ltc-mtc devices
      list MIDI (sequencer) ports, Stream Decks and keyboards
  ltc-mtc mtc-gen [--to PORT] [--start HH:MM:SS:FF] [--fps 24|25|29.97df|30]
                  [--seconds N] [--wait S]
      send MTC (a Full Frame, then quarter frames) from the port "MTC gen:mtc", to PORT
      and whatever connects to it, after S seconds; for tests
";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.first().map(String::as_str) {
        Some("mtc-gen") => mtc_gen(&args[1..]),
        Some("devices") => devices(),
        Some("-h") | Some("--help") | Some("help") => {
            print!("{USAGE}");
            Ok(())
        }
        _ => serve(&args),
    };
    if let Err(e) = r {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

fn opt<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(String::as_str)
}

fn serve(args: &[String]) -> Result<(), String> {
    for (i, a) in args.iter().enumerate() {
        if a.starts_with("--") && !["--config", "--listen"].contains(&a.as_str()) {
            return Err(format!("unknown option {a}\n\n{USAGE}"));
        }
        if !a.starts_with("--") && (i == 0 || !args[i - 1].starts_with("--")) {
            return Err(format!("unexpected argument {a}\n\n{USAGE}"));
        }
    }
    let config_path = match opt(args, "--config") {
        Some(p) => PathBuf::from(p),
        None => {
            let base = std::env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
                .unwrap_or_else(|| PathBuf::from("."));
            base.join("ltc-mtc").join("config.json")
        }
    };
    let listen = opt(args, "--listen").unwrap_or("0.0.0.0:8088").to_string();
    let config = Config::load(&config_path)?;
    eprintln!("config: {} ({} events)", config_path.display(), config.events.len());
    let state = shows::load_state(&config_path);
    eprintln!("show: {}, cues {}", state.show.as_deref().unwrap_or("(none)"), if state.armed { "active" } else { "stopped" });
    let (tx, rx) = channel();
    let app = Arc::new(App {
        config: Mutex::new(config),
        config_path,
        status: Mutex::new(Status { tc: "--:--:--:--".into(), ..Default::default() }),
        engine_tx: Mutex::new(tx),
        armed: AtomicBool::new(state.armed),
        show: Mutex::new(state.show),
        monitor: Mutex::new(monitor::Monitor::default()),
    });
    {
        let a = app.clone();
        std::thread::Builder::new().name("engine".into()).spawn(move || engine::run(a, rx)).unwrap();
    }
    let threads: [(&str, fn(Arc<App>)); 5] = [
        ("mtc-in", mtcin::run),
        ("deck", deck::run),
        ("keys", keys::run),
        ("gpio", gpio::run),
        ("midi-monitor", monitor::run),
    ];
    for (name, f) in threads {
        let a = app.clone();
        std::thread::Builder::new().name(name.into()).spawn(move || f(a)).unwrap();
    }
    web::run(app, &listen)
}

fn devices() -> Result<(), String> {
    println!("MIDI outputs (ALSA sequencer; ltc-mtc's own ports are LTC-MTC:out and LTC-MTC:mtc):");
    let m = midi::Midi::open().map_err(|e| format!("ALSA sequencer: {e}"))?;
    for p in m.ports() {
        println!("  {:<8} {}", p.addr, p.name);
    }
    println!("\nMIDI inputs (for MTC):");
    for p in m.inputs() {
        println!("  {:<8} {}", p.addr, p.name);
    }
    println!("\nStream Decks:");
    for d in deck::find() {
        println!("  {}  {} ({} keys)", d.path, d.model.name, d.model.cols * d.model.rows);
    }
    println!("\nKeyboards:");
    for k in keys::find() {
        println!("  {}  {}", k.path, k.name);
    }
    Ok(())
}

/// Sends MTC as ltc-mtc's MTC out does: a Full Frame, then a quarter frame cycle every two
/// frames, on time. From the port "MTC gen:mtc", to `--to` and to whatever connects to it.
fn mtc_gen(args: &[String]) -> Result<(), String> {
    let port = opt(args, "--to").unwrap_or("");
    let fps = Fps::parse(opt(args, "--fps").unwrap_or("25")).ok_or("bad --fps")?;
    let mut tc = Tc::parse(opt(args, "--start").unwrap_or("00:59:50:00")).ok_or("bad --start")?;
    if !tc.valid_for(fps) {
        return Err(format!("{tc} does not exist at {} fps", fps.name()));
    }
    let seconds: f64 = opt(args, "--seconds").unwrap_or("30").parse().map_err(|_| "bad --seconds")?;
    let wait: f64 = opt(args, "--wait").unwrap_or("0").parse().map_err(|_| "bad --wait")?;
    let mut m = midi::Midi::open_named("MTC gen").map_err(|e| format!("ALSA sequencer: {e}"))?;
    m.connect_mtc(port)?;
    std::thread::sleep(std::time::Duration::from_secs_f64(wait.max(0.0)));
    set_realtime(60);
    let frames = (seconds * fps.real()).round() as u32;
    let q = std::time::Duration::from_secs_f64(1.0 / fps.real() / 4.0);
    let t0 = Instant::now();
    m.sysex(&mtc::full_frame(tc, fps))?;
    let mut cycle = tc;
    for n in 0..frames {
        if n % 2 == 0 {
            cycle = tc;
        }
        for k in 0..4u32 {
            let due = t0 + q * (n * 4 + k + 4);
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
            m.quarter_frame(mtc::quarter_frame(cycle, fps, (n % 2 * 4 + k) as u8))?;
        }
        tc = tc.next(fps);
    }
    println!("MTC gen:mtc: {frames} frames of MTC at {} fps", fps.name());
    Ok(())
}
