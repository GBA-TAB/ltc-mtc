//! Settings and the event list, stored as JSON.

use crate::osc::{OscArg, OscTarget};
use crate::tc::{Fps, Tc};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Where the timecode comes from: "ltc" (the audio input) or "mtc" (`mtc_input`).
    pub tc_source: String,
    /// MIDI input for MTC: sequencer port name "Client:Port"; empty = none.
    pub mtc_input: String,
    /// ALSA PCM name, e.g. "default" or "plughw:CARD=USB,DEV=0".
    pub audio_device: String,
    /// Input channel carrying LTC, 1-based.
    pub audio_channel: u32,
    pub sample_rate: u32,
    /// Default output for the event commands: sequencer port name "Client:Port" (or
    /// "client:port"); empty = no connection (other programs can still connect to LTC-MTC:out).
    pub midi_output: String,
    pub mtc_enabled: bool,
    /// Output for MIDI Time Code; empty = no connection (LTC-MTC:mtc can still be connected).
    /// Missing in configs from before 0.2, which sent MTC to `midi_output`.
    pub mtc_output: Option<String>,
    /// LTC output: timecode written as LTC to an audio output (from either source).
    pub ltc_out_enabled: bool,
    /// ALSA PCM name for the LTC output.
    pub ltc_out_device: String,
    /// Output channel, 1-based.
    pub ltc_out_channel: u32,
    /// Level of the LTC output in dBFS.
    pub ltc_out_level_db: f32,
    /// OSC destinations, chosen by name in OSC commands.
    pub osc_targets: Vec<OscTarget>,
    /// "auto", "24", "25", "29.97df" or "30".
    pub fps_mode: String,
    /// Frames the reader may miss and still treat playback as continuous (events
    /// in the gap still fire).
    pub max_gap_frames: u32,
    /// How program numbers are shown and typed: 0 = as sent (0-127, MIDI), 1 = one more
    /// (1-128, as DiGiCo and many devices count). Commands always hold the value sent.
    pub program_base: u8,
    pub events: Vec<CueEvent>,
    /// Buttons: commands on a key press (web page, Stream Deck, keyboard, GPIO).
    pub buttons: Vec<Button>,
    /// The button grid when no Stream Deck is connected (a connected one has its own).
    pub button_cols: u32,
    pub button_rows: u32,
    /// Stream Deck brightness, 0-100 %.
    pub deck_brightness: u8,
    /// Keyboards' key presses go only to ltc-mtc (not to the desktop or a kiosk browser).
    pub keyboard_grab: bool,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            tc_source: "ltc".into(),
            mtc_input: String::new(),
            audio_device: "default".into(),
            audio_channel: 1,
            sample_rate: 48000,
            midi_output: String::new(),
            mtc_enabled: true,
            mtc_output: None,
            ltc_out_enabled: false,
            ltc_out_device: String::new(),
            ltc_out_channel: 1,
            ltc_out_level_db: -10.0,
            osc_targets: Vec::new(),
            fps_mode: "auto".into(),
            max_gap_frames: 4,
            program_base: 0,
            events: Vec::new(),
            buttons: Vec::new(),
            button_cols: 5,
            button_rows: 3,
            deck_brightness: 70,
            keyboard_grab: false,
        }
    }
}

/// A button: what its key shows and what it sends when pressed.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Button {
    pub id: String,
    /// Place in the grid, row by row from the top left: the Stream Deck key.
    pub pos: u32,
    /// Text on the key; lines split with a line break. Variables: $(tc), $(show), $(cues),
    /// $(next), $(next_time), $(next_in), $(fps), $(source).
    pub label: String,
    /// "#rrggbb"
    pub color: String,
    pub text_color: String,
    /// When the key shows `feedback_color` instead: "" (never), "cues_active",
    /// "cues_stopped", "running" (timecode running) or "stopped".
    pub feedback: String,
    pub feedback_color: String,
    /// Keyboard key that presses it, e.g. "KP1" or "F5"; empty = none.
    pub key: String,
    /// GPIO line (BCM number) with a button to ground; None = none.
    pub gpio: Option<u32>,
    pub commands: Vec<Command>,
}

impl Default for Button {
    fn default() -> Button {
        Button {
            id: String::new(),
            pos: 0,
            label: String::new(),
            color: "#202020".into(),
            text_color: "#ffffff".into(),
            feedback: String::new(),
            feedback_color: "#c0392b".into(),
            key: String::new(),
            gpio: None,
            commands: Vec::new(),
        }
    }
}

pub const FEEDBACKS: [&str; 5] = ["", "cues_active", "cues_stopped", "running", "stopped"];

/// GPIO 14 and 15 are the serial MIDI port (UART); taking them as inputs would stop it.
pub const GPIO_RESERVED: [u32; 2] = [14, 15];

fn color_ok(c: &str) -> bool {
    c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|x| x.is_ascii_hexdigit())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CueEvent {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// "HH:MM:SS:FF"
    pub time: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub commands: Vec<Command>,
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum Command {
    /// Control Change; channel 1..16, controller and value 0..127.
    #[serde(rename = "cc")]
    ControlChange {
        channel: u8,
        controller: u8,
        value: u8,
        /// Output port name; empty = the default output.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        output: String,
    },
    /// Program Change; channel 1..16, program 0..127.
    #[serde(rename = "pc")]
    ProgramChange {
        channel: u8,
        program: u8,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        output: String,
    },
    /// Note On; channel 1..16, note 0..127, velocity 0..127 (0 = Note Off).
    #[serde(rename = "note")]
    Note {
        channel: u8,
        note: u8,
        velocity: u8,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        output: String,
    },
    /// OSC message to a target from `osc_targets`.
    #[serde(rename = "osc")]
    Osc {
        target: String,
        address: String,
        #[serde(default)]
        args: Vec<OscArg>,
    },
    /// The start/stop switch of the cues: "start", "stop" or "toggle".
    #[serde(rename = "cues")]
    Cues { action: String },
    /// Makes a saved show the active one.
    #[serde(rename = "show")]
    Show { name: String },
}

impl Command {
    pub fn describe(&self) -> String {
        self.describe_base(0)
    }

    /// Like `describe`, with program numbers counted from `program_base` (0 or 1).
    pub fn describe_base(&self, program_base: u8) -> String {
        let (text, output) = match self {
            Command::ControlChange { channel, controller, value, output } => (format!("CC ch{channel} #{controller}={value}"), output),
            Command::ProgramChange { channel, program, output } => {
                (format!("PC ch{channel} {}", u16::from(*program) + u16::from(program_base)), output)
            }
            Command::Note { channel, note, velocity, output } => (format!("Note ch{channel} {note} vel {velocity}"), output),
            Command::Cues { action } => return format!("Cues {action}"),
            Command::Show { name } => return format!("Load show \"{name}\""),
            Command::Osc { target, address, args } => {
                let a: Vec<String> = args.iter().map(OscArg::describe).collect();
                let text = if a.is_empty() { format!("OSC {address}") } else { format!("OSC {address} {}", a.join(" ")) };
                return format!("{text} -> {target}");
            }
        };
        if output.is_empty() {
            text
        } else {
            format!("{text} -> {output}")
        }
    }

    /// The MIDI output of a MIDI command ("" = default; also "" for OSC).
    pub fn output(&self) -> &str {
        match self {
            Command::ControlChange { output, .. } | Command::ProgramChange { output, .. } | Command::Note { output, .. } => output,
            Command::Osc { .. } | Command::Cues { .. } | Command::Show { .. } => "",
        }
    }
}

impl Config {
    pub fn load(path: &Path) -> Result<Config, String> {
        match std::fs::read_to_string(path) {
            Ok(s) => {
                let mut c: Config = serde_json::from_str(&s).map_err(|e| format!("{}: {e}", path.display()))?;
                c.validate()?;
                Ok(c)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    /// Writes through a temporary file, so a power cut never leaves half a file.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let tmp = path.with_extension("json.tmp");
        let body = serde_json::to_string_pretty(self).unwrap();
        std::fs::write(&tmp, body).map_err(|e| format!("{}: {e}", tmp.display()))?;
        if let Ok(f) = std::fs::File::open(&tmp) {
            let _ = f.sync_all();
        }
        std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn fixed_fps(&self) -> Option<Fps> {
        Fps::parse(&self.fps_mode)
    }

    /// Checks values and fills in missing event ids; events are kept sorted by time.
    pub fn validate(&mut self) -> Result<(), String> {
        if self.audio_channel == 0 || self.audio_channel > 64 {
            return Err("audio channel must be 1..64".into());
        }
        if !(8000..=192000).contains(&self.sample_rate) {
            return Err("sample rate must be 8000..192000".into());
        }
        if self.ltc_out_channel == 0 || self.ltc_out_channel > 64 {
            return Err("LTC output channel must be 1..64".into());
        }
        if !(-40.0..=0.0).contains(&self.ltc_out_level_db) {
            return Err("LTC output level must be -40..0 dBFS".into());
        }
        if self.ltc_out_enabled && self.ltc_out_device.is_empty() {
            return Err("LTC output: choose an audio output".into());
        }
        if self.program_base > 1 {
            return Err("program numbers start at 0 or 1".into());
        }
        if !["ltc", "mtc"].contains(&self.tc_source.as_str()) {
            return Err(format!("unknown timecode source '{}' (ltc or mtc)", self.tc_source));
        }
        if self.fps_mode != "auto" && Fps::parse(&self.fps_mode).is_none() {
            return Err(format!("unknown frame rate '{}'", self.fps_mode));
        }
        self.max_gap_frames = self.max_gap_frames.clamp(1, 30);
        let mut names = HashSet::new();
        for t in self.osc_targets.iter_mut() {
            t.name = t.name.trim().to_string();
            t.host = t.host.trim().to_string();
            if t.name.is_empty() || !names.insert(t.name.clone()) {
                return Err(format!("OSC target names must be set and unique ('{}')", t.name));
            }
            if t.host.is_empty() || t.host.contains(char::is_whitespace) {
                return Err(format!("OSC target '{}': host missing", t.name));
            }
            if t.port == 0 {
                return Err(format!("OSC target '{}': port 1-65535", t.name));
            }
            if !crate::osc::PROTOCOLS.contains(&t.protocol.as_str()) {
                return Err(format!("OSC target '{}': unknown protocol '{}'", t.name, t.protocol));
            }
        }
        if self.mtc_output.is_none() {
            self.mtc_output = Some(self.midi_output.clone());
        }
        // Existing ids are kept; only missing or duplicate ones get a new one.
        let mut taken: HashSet<String> = self.events.iter().map(|e| e.id.clone()).collect();
        let mut seen = HashSet::new();
        let mut n = 0u32;
        for e in &self.events {
            for c in &e.commands {
                self.check_command(c).map_err(|m| format!("event '{}': {m}", e.name))?;
            }
        }
        for e in self.events.iter_mut() {
            let tc = Tc::parse(&e.time).ok_or_else(|| format!("event '{}': bad time '{}' (HH:MM:SS:FF)", e.name, e.time))?;
            if let Some(fps) = Fps::parse(&self.fps_mode) {
                if u32::from(tc.f) >= fps.nominal() {
                    return Err(format!("event '{}': frame {} does not exist at {} fps", e.name, tc.f, fps.name()));
                }
            }
            e.time = tc.to_string();
            if e.id.is_empty() || !seen.insert(e.id.clone()) {
                loop {
                    n += 1;
                    let id = format!("e{n}");
                    if taken.insert(id.clone()) {
                        seen.insert(id.clone());
                        e.id = id;
                        break;
                    }
                }
            }
        }
        self.events.sort_by_key(|e| Tc::parse(&e.time).unwrap());
        self.validate_buttons()
    }

    fn check_command(&self, c: &Command) -> Result<(), String> {
        let (ch, a, b) = match c {
            Command::ControlChange { channel, controller, value, .. } => (*channel, *controller, *value),
            Command::ProgramChange { channel, program, .. } => (*channel, *program, 0),
            Command::Note { channel, note, velocity, .. } => (*channel, *note, *velocity),
            Command::Osc { target, address, args } => {
                if !self.osc_targets.iter().any(|t| &t.name == target) {
                    return Err(format!("OSC target '{target}' is not in the target list"));
                }
                if !crate::osc::valid_address(address) {
                    return Err(format!("OSC address '{address}' must start with / and have no spaces or * ? , # [ ] {{ }}"));
                }
                for a in args {
                    match a {
                        OscArg::Float(f) if !f.is_finite() => return Err("OSC float must be a number".into()),
                        OscArg::Str(s) if s.contains('\0') => return Err("OSC string with a NUL".into()),
                        _ => {}
                    }
                }
                return Ok(());
            }
            Command::Cues { action } => {
                return if ["start", "stop", "toggle"].contains(&action.as_str()) {
                    Ok(())
                } else {
                    Err(format!("cues action '{action}' (start, stop or toggle)"))
                };
            }
            Command::Show { name } => {
                return if crate::shows::valid_name(name) { Ok(()) } else { Err(format!("'{name}' is not a show name")) };
            }
        };
        if !(1..=16).contains(&ch) || a > 127 || b > 127 {
            return Err(format!("{} out of range (channel 1-16, values 0-127)", c.describe()));
        }
        Ok(())
    }

    fn validate_buttons(&mut self) -> Result<(), String> {
        self.button_cols = self.button_cols.clamp(1, 16);
        self.button_rows = self.button_rows.clamp(1, 16);
        self.deck_brightness = self.deck_brightness.min(100);
        let mut taken: HashSet<String> = self.buttons.iter().map(|b| b.id.clone()).collect();
        let (mut seen, mut pos, mut keys, mut pins) = (HashSet::new(), HashSet::new(), HashSet::new(), HashSet::new());
        let mut n = 0u32;
        for i in 0..self.buttons.len() {
            let b = &self.buttons[i];
            let what = format!("button {} '{}'", b.pos + 1, b.label.lines().next().unwrap_or(""));
            if b.pos >= 256 {
                return Err(format!("{what}: place {} (1-256)", b.pos + 1));
            }
            if !pos.insert(b.pos) {
                return Err(format!("{what}: two buttons in place {}", b.pos + 1));
            }
            for c in [&b.color, &b.text_color, &b.feedback_color] {
                if !color_ok(c) {
                    return Err(format!("{what}: colour '{c}' (#rrggbb)"));
                }
            }
            if !FEEDBACKS.contains(&b.feedback.as_str()) {
                return Err(format!("{what}: unknown feedback '{}'", b.feedback));
            }
            if !b.key.is_empty() && !keys.insert(b.key.clone()) {
                return Err(format!("{what}: key {} is used by another button", b.key));
            }
            if let Some(g) = b.gpio {
                if g > 53 {
                    return Err(format!("{what}: GPIO {g} (0-53)"));
                }
                if GPIO_RESERVED.contains(&g) {
                    return Err(format!("{what}: GPIO {g} is the serial MIDI port"));
                }
                if !pins.insert(g) {
                    return Err(format!("{what}: GPIO {g} is used by another button"));
                }
            }
            for c in &b.commands {
                self.check_command(c).map_err(|m| format!("{what}: {m}"))?;
            }
            if b.id.is_empty() || !seen.insert(b.id.clone()) {
                loop {
                    n += 1;
                    let id = format!("b{n}");
                    if taken.insert(id.clone()) {
                        seen.insert(id.clone());
                        self.buttons[i].id = id;
                        break;
                    }
                }
            }
        }
        self.buttons.sort_by_key(|b| b.pos);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(id: &str, time: &str) -> CueEvent {
        CueEvent { id: id.into(), name: String::new(), time: time.into(), enabled: true, commands: vec![] }
    }

    #[test]
    fn ids_kept_and_filled() {
        let mut c = Config { events: vec![ev("", "00:00:00:00"), ev("e1", "1:0:0:0"), ev("e1", "02:00:00:00")], ..Default::default() };
        c.validate().unwrap();
        let ids: Vec<&str> = c.events.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids[1], "e1");
        assert_eq!(c.events[1].time, "01:00:00:00");
        assert!(ids[0] != "e1" && ids[2] != "e1" && ids[0] != ids[2]);
    }

    #[test]
    fn old_config_keeps_mtc_on_its_port() {
        let mut c: Config = serde_json::from_str(r#"{"midi_output": "X:1", "events": [
            {"time": "01:00:00:00", "commands": [{"type": "cc", "channel": 1, "controller": 2, "value": 3}]}]}"#).unwrap();
        c.validate().unwrap();
        assert_eq!(c.mtc_output.as_deref(), Some("X:1"));
        assert_eq!(c.events[0].commands[0].output(), "");
        let json = serde_json::to_string(&c).unwrap();
        assert!(!json.contains(r#""output""#), "empty outputs are not written");
    }

    #[test]
    fn buttons() {
        let mut c: Config = serde_json::from_str(r##"{"buttons": [
            {"pos": 3, "label": "GO", "key": "KP1", "gpio": 17,
             "commands": [{"type": "note", "channel": 1, "note": 60, "velocity": 127}, {"type": "cues", "action": "toggle"}]},
            {"pos": 0, "label": "Act 2", "commands": [{"type": "show", "name": "Act 2"}]}]}"##).unwrap();
        c.validate().unwrap();
        assert_eq!(c.buttons[0].pos, 0);
        assert_eq!(c.buttons[0].color, "#202020");
        assert!(c.buttons[0].id != c.buttons[1].id && !c.buttons[1].id.is_empty());
        assert_eq!(c.buttons[1].commands[1].describe(), "Cues toggle");
        let pc = Command::ProgramChange { channel: 1, program: 4, output: String::new() };
        assert_eq!((pc.describe(), pc.describe_base(1)), ("PC ch1 4".to_string(), "PC ch1 5".to_string()), "DiGiCo counts from 1");
        let mut bad = c.clone();
        bad.program_base = 2;
        assert!(bad.validate().is_err());
        assert_eq!(c.tc_source, "ltc");
        let mut bad = c.clone();
        bad.buttons[0].pos = 3;
        assert!(bad.validate().is_err(), "two buttons in one place");
        let mut bad = c.clone();
        bad.buttons[1].gpio = Some(14);
        assert!(bad.validate().is_err(), "the MIDI UART");
        let mut bad = c.clone();
        bad.buttons[0].key = "KP1".into();
        assert!(bad.validate().is_err(), "one key, two buttons");
        let mut bad = c.clone();
        bad.buttons[1].commands[1] = Command::Cues { action: "maybe".into() };
        assert!(bad.validate().is_err());
        let mut bad = c;
        bad.buttons[0].color = "red".into();
        assert!(bad.validate().is_err());
    }

    #[test]
    fn osc_commands() {
        let mut c: Config = serde_json::from_str(r#"{
            "osc_targets": [{"name": "QLab", "host": "10.0.0.2", "port": 53000}],
            "events": [{"time": "01:00:00:00", "commands": [
                {"type": "osc", "target": "QLab", "address": "/cue/1/go"},
                {"type": "osc", "target": "QLab", "address": "/x", "args": [{"type": "float", "value": 0.5}]}]}]}"#).unwrap();
        c.validate().unwrap();
        assert_eq!(c.osc_targets[0].protocol, "udp");
        assert_eq!(c.events[0].commands[1].describe(), "OSC /x 0.5 -> QLab");
        let mut bad = c.clone();
        bad.events[0].commands[0] = Command::Osc { target: "Nope".into(), address: "/a".into(), args: vec![] };
        assert!(bad.validate().is_err());
        let mut bad = c.clone();
        bad.events[0].commands[0] = Command::Osc { target: "QLab".into(), address: "cue".into(), args: vec![] };
        assert!(bad.validate().is_err());
        let mut bad = c;
        bad.osc_targets.push(bad.osc_targets[0].clone());
        assert!(bad.validate().is_err());
    }
}
