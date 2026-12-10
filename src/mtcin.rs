//! MIDI Time Code input: the timecode source when the settings choose MTC instead of LTC.
//!
//! A quarter frame cycle (pieces 0-7) spans two frames and carries the time of the frame in
//! which piece 0 was sent. Once a cycle is complete its time is known, and the next pieces 0
//! and 4 mark the start of the frames two and three after it: those are the frames handed to
//! the engine, like the LTC frames, at the moment they start. A Full Frame message is a
//! locate: the position changes without playing.
//!
//! The input is its own sequencer client, "LTC-MTC in", with one port "mtc in", connected to
//! the chosen MIDI input while MTC is the source.

use crate::tc::{Fps, Tc};
use crate::{App, EngineMsg, TcFrame, TcSource};
use alsa::poll::Descriptors;
use alsa::seq::{Addr, EvCtrl, EventType, PortCap, PortSubscribe, PortType, Seq};
use std::ffi::CString;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Quarter frames further apart than this break the cycle (the sender stopped).
const QF_TIMEOUT: Duration = Duration::from_millis(100);

#[derive(Debug, PartialEq)]
pub enum MtcIn {
    /// A frame starts now.
    Frame { tc: Tc, fps: Fps, reverse: bool, dur: Duration },
    /// A Full Frame message: the position, not playing.
    Locate { tc: Tc, fps: Fps },
}

#[derive(Default)]
pub struct Decoder {
    pieces: [u8; 8],
    have: u8,
    last: Option<(u8, Instant)>,
    reverse: bool,
    /// The time of the last complete cycle.
    anchor: Option<(Tc, Fps)>,
    /// When the last frame started, and the smoothed time between frames in seconds (single
    /// quarter frames are too jittery to measure the speed).
    last_frame: Option<Instant>,
    period: Option<f64>,
}

fn valid(tc: Tc, fps: Fps) -> bool {
    tc.h < 24 && tc.m < 60 && tc.s < 60 && u32::from(tc.f) < fps.nominal()
}

fn step(mut tc: Tc, fps: Fps, n: u32, reverse: bool) -> Tc {
    for _ in 0..n {
        tc = if reverse { tc.prev(fps) } else { tc.next(fps) };
    }
    tc
}

impl Decoder {
    /// A quarter frame message's data byte, received at `at`.
    pub fn quarter_frame(&mut self, data: u8, at: Instant) -> Option<MtcIn> {
        let piece = (data >> 4) & 7;
        let mut contiguous = false;
        if let Some((p, t)) = self.last {
            let dt = at.saturating_duration_since(t);
            let fwd = piece == (p + 1) % 8;
            let rev = piece == (p + 7) % 8;
            if dt <= QF_TIMEOUT && (fwd || rev) {
                contiguous = true;
                if rev != self.reverse {
                    self.reverse = rev;
                    self.have = 0;
                    self.anchor = None;
                }
            }
        }
        if !contiguous {
            self.have = 0;
            self.anchor = None;
            self.last_frame = None;
        }
        self.last = Some((piece, at));
        self.pieces[piece as usize] = data & 0x0F;
        self.have |= 1 << piece;

        let mut out = None;
        // Frames start at pieces 0 and 4 (7 and 3 in reverse).
        let (first, second) = if self.reverse { (7, 3) } else { (0, 4) };
        if let Some((t, fps)) = self.anchor {
            if piece == first || piece == second {
                let tc = step(t, fps, if piece == first { 2 } else { 3 }, self.reverse);
                let nominal = 1.0 / fps.real();
                if let Some(prev) = self.last_frame {
                    let d = at.saturating_duration_since(prev).as_secs_f64();
                    if (d / nominal - 1.0).abs() < 0.5 {
                        self.period = Some(match self.period {
                            Some(p) => p * 0.9 + d * 0.1,
                            None => d,
                        });
                    }
                }
                self.last_frame = Some(at);
                let dur = self.period.filter(|p| (p / nominal - 1.0).abs() < 0.5).unwrap_or(nominal);
                out = Some(MtcIn::Frame { tc, fps, reverse: self.reverse, dur: Duration::from_secs_f64(dur) });
            }
        }
        // A cycle is complete on piece 7 (piece 0 in reverse).
        if piece == if self.reverse { 0 } else { 7 } && self.have == 0xFF {
            let p = &self.pieces;
            let fps = Fps::from_mtc_code(p[7] >> 1);
            let tc = Tc::new(p[6] | ((p[7] & 1) << 4), p[4] | (p[5] << 4), p[2] | (p[3] << 4), p[0] | (p[1] << 4));
            self.anchor = valid(tc, fps).then_some((tc, fps));
            self.have = 0;
        }
        out
    }

    /// A SysEx message; a Full Frame message (F0 7F dev 01 01 hr mn sc fr F7) is a locate.
    pub fn sysex(&mut self, d: &[u8]) -> Option<MtcIn> {
        if d.len() < 10 || d[0] != 0xF0 || d[1] != 0x7F || d[3] != 0x01 || d[4] != 0x01 {
            return None;
        }
        let fps = Fps::from_mtc_code(d[5] >> 5);
        let tc = Tc::new(d[5] & 0x1F, d[6], d[7], d[8]);
        if !valid(tc, fps) {
            return None;
        }
        self.have = 0;
        self.anchor = None;
        self.last = None;
        self.last_frame = None;
        Some(MtcIn::Locate { tc, fps })
    }
}

/// The input's sequencer client and the port it is connected from.
struct Input {
    seq: Seq,
    client: i32,
    port: i32,
    from: Option<(Addr, String)>,
}

fn open() -> alsa::Result<Input> {
    let seq = Seq::open(None, Some(alsa::Direction::Capture), true)?;
    seq.set_client_name(&CString::new("LTC-MTC in").unwrap())?;
    let caps = PortCap::WRITE | PortCap::SUBS_WRITE;
    let port = seq.create_simple_port(&CString::new("mtc in").unwrap(), caps, PortType::MIDI_GENERIC | PortType::APPLICATION)?;
    let client = seq.client_id()?;
    Ok(Input { seq, client, port, from: None })
}

/// Connects the port named `want` to our input port ("" = none), replacing the previous one.
fn connect(i: &mut Input, want: &str) -> Result<(), String> {
    let me = Addr { client: i.client, port: i.port };
    let target = if want.is_empty() {
        None
    } else {
        let ports = crate::midi::list_inputs(&i.seq);
        match crate::midi::find(&ports, want) {
            Some(p) => Some((p.address(), p.name.clone())),
            None => {
                i.from = None;
                return Err(format!("MIDI input '{want}' not found"));
            }
        }
    };
    let same = match (&i.from, &target) {
        (Some((a, _)), Some((b, _))) => a.client == b.client && a.port == b.port,
        (None, None) => true,
        _ => false,
    };
    if same {
        return Ok(());
    }
    if let Some((old, _)) = i.from.take() {
        let _ = i.seq.unsubscribe_port(old, me);
    }
    if let Some((addr, name)) = target {
        let sub = PortSubscribe::empty().map_err(|e| e.to_string())?;
        sub.set_sender(addr);
        sub.set_dest(me);
        match i.seq.subscribe_port(&sub) {
            Ok(()) => {}
            Err(e) if e.errno() == libc::EBUSY => {}
            Err(e) => return Err(format!("connect from {name}: {e}")),
        }
        i.from = Some((addr, name));
    }
    Ok(())
}

pub fn run(app: Arc<App>) {
    crate::set_realtime(65);
    let mut dec = Decoder::default();
    let mut input: Option<Input> = None;
    let mut last_check: Option<Instant> = None;
    let mut want_prev = String::new();
    let tx = app.engine_tx.lock().unwrap().clone();
    loop {
        let (active, want) = {
            let c = app.config.lock().unwrap();
            (c.tc_source == "mtc", c.mtc_input.clone())
        };
        let want = if active { want } else { String::new() };
        let now = Instant::now();
        if input.is_none() {
            match open() {
                Ok(i) => input = Some(i),
                Err(e) => {
                    app.status.lock().unwrap().mtc_in_error = Some(format!("ALSA sequencer: {e}"));
                    std::thread::sleep(Duration::from_secs(2));
                    continue;
                }
            }
        }
        let i = input.as_mut().unwrap();
        if want != want_prev || last_check.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(2)) {
            last_check = Some(now);
            want_prev = want.clone();
            let r = connect(i, &want);
            let mut s = app.status.lock().unwrap();
            s.mtc_in_port = i.from.as_ref().map(|(_, n)| n.clone());
            s.mtc_in_error = if active && want.is_empty() { Some("MTC input: no MIDI input chosen".into()) } else { r.err() };
        }
        let mut fds = match (&i.seq, Some(alsa::Direction::Capture)).get() {
            Ok(f) => f,
            Err(_) => {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
        };
        if alsa::poll::poll(&mut fds, 100).unwrap_or(0) == 0 {
            continue;
        }
        let mut inp = i.seq.input();
        loop {
            let ev = match inp.event_input() {
                Ok(ev) => ev,
                Err(_) => break, // EAGAIN: nothing more
            };
            let at = Instant::now();
            let out = match ev.get_type() {
                EventType::Qframe => ev.get_data::<EvCtrl>().and_then(|c| dec.quarter_frame(c.value as u8, at)),
                EventType::Sysex => ev.get_ext().and_then(|d| dec.sysex(d)),
                _ => None,
            };
            if !active {
                continue;
            }
            if ev.get_type() == EventType::Qframe {
                app.status.lock().unwrap().mtc_in_quarter_frames += 1;
            }
            let msg = match out {
                Some(MtcIn::Frame { tc, fps, reverse, dur }) => EngineMsg::Frame(TcFrame {
                    tc,
                    complete: false,
                    fps: Some(fps),
                    drop_frame: fps.drop_frame(),
                    reverse,
                    at,
                    dur,
                    user_bits: None,
                    source: TcSource::Mtc,
                }),
                Some(MtcIn::Locate { tc, fps }) => EngineMsg::Locate { tc, fps },
                None => continue,
            };
            let _ = tx.send(msg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mtc::{full_frame, quarter_frame};

    /// Sends the quarter frames of `n` frames from `start`, as ltc-mtc's own MTC output does
    /// (a cycle every two frames), and returns what the decoder reports.
    fn play(dec: &mut Decoder, start: Tc, fps: Fps, n: u32, t0: Instant) -> Vec<(Tc, Duration)> {
        let q = Duration::from_secs_f64(1.0 / fps.real() / 4.0);
        let mut out = Vec::new();
        let mut cycle = start;
        let mut k = 0u32;
        for frame in 0..n {
            if frame % 2 == 0 {
                cycle = step(start, fps, frame, false);
            }
            let first = if frame % 2 == 0 { 0 } else { 4 };
            for j in 0..4 {
                let at = t0 + q * k;
                k += 1;
                if let Some(MtcIn::Frame { tc, reverse, dur, .. }) = dec.quarter_frame(quarter_frame(cycle, fps, first + j), at) {
                    assert!(!reverse);
                    out.push((tc, at.duration_since(t0)));
                    assert!((dur.as_secs_f64() * fps.real() - 1.0).abs() < 0.01);
                }
            }
        }
        out
    }

    #[test]
    fn frames_follow_the_cycles() {
        let t0 = Instant::now();
        for fps in [Fps::F24, Fps::F25, Fps::F2997Df, Fps::F30] {
            let mut dec = Decoder::default();
            let start = Tc::new(0, 59, 59, 20);
            let frames = play(&mut dec, start, fps, 20, t0);
            // The first cycle (frames 0 and 1) only teaches the time: frame 2 is the first out.
            assert_eq!(frames.len(), 18, "{fps:?}");
            for (i, (tc, at)) in frames.iter().enumerate() {
                let n = i as u32 + 2;
                assert_eq!(*tc, step(start, fps, n, false), "{fps:?} frame {n}");
                // Reported when the frame starts.
                let expect = n as f64 / fps.real();
                assert!((at.as_secs_f64() - expect).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn joins_mid_cycle_and_stops_on_a_gap() {
        let fps = Fps::F25;
        let t0 = Instant::now();
        let q = Duration::from_millis(10);
        let mut dec = Decoder::default();
        let tc = Tc::new(1, 0, 0, 0);
        // Pieces 5, 6, 7 of one cycle, then a whole cycle: nothing until that cycle is complete.
        let mut k = 0;
        let send = |dec: &mut Decoder, t: Tc, p: u8, k: &mut u32| {
            *k += 1;
            dec.quarter_frame(quarter_frame(t, fps, p), t0 + q * *k)
        };
        for p in 5..8 {
            assert_eq!(send(&mut dec, tc, p, &mut k), None);
        }
        let t2 = step(tc, fps, 2, false);
        for p in 0..8 {
            assert_eq!(send(&mut dec, t2, p, &mut k), None);
        }
        let t4 = step(tc, fps, 4, false);
        assert!(matches!(send(&mut dec, t4, 0, &mut k), Some(MtcIn::Frame { tc, .. }) if tc == t4));
        // A pause longer than QF_TIMEOUT: the time has to be learnt again.
        k += 20;
        assert_eq!(send(&mut dec, t4, 1, &mut k), None);
        assert_eq!(send(&mut dec, t4, 2, &mut k), None);
    }

    #[test]
    fn full_frame_is_a_locate() {
        let mut dec = Decoder::default();
        let tc = Tc::new(10, 20, 30, 29);
        assert_eq!(dec.sysex(&full_frame(tc, Fps::F2997Df)), Some(MtcIn::Locate { tc, fps: Fps::F2997Df }));
        assert_eq!(dec.sysex(&[0xF0, 0x7E, 0x7F, 0x06, 0x01, 0xF7]), None);
        let bad = Tc::new(10, 20, 30, 25);
        assert_eq!(dec.sysex(&full_frame(bad, Fps::F25)), None);
    }

    #[test]
    fn reverse() {
        let fps = Fps::F25;
        let t0 = Instant::now();
        let q = Duration::from_millis(10);
        let mut dec = Decoder::default();
        let mut k = 0u32;
        let mut got = Vec::new();
        let mut t = Tc::new(2, 0, 0, 0);
        for _ in 0..4 {
            for p in (0..8).rev() {
                k += 1;
                if let Some(MtcIn::Frame { tc, reverse, .. }) = dec.quarter_frame(quarter_frame(t, fps, p), t0 + q * k) {
                    assert!(reverse);
                    got.push(tc);
                }
            }
            t = step(t, fps, 2, true);
        }
        assert!(!got.is_empty());
        assert!(got.windows(2).all(|w| w[1] < w[0]), "{got:?}");
    }
}
