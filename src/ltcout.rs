//! LTC output: writes the timecode (from LTC or MTC) as an LTC signal to an audio output.
//!
//! The engine hands over every frame as it starts. Each one becomes one frame of LTC audio,
//! queued for the output. The device plays it later (its buffer plus the queue), so the
//! frames are written ahead by that latency, counted in frames when a run starts and kept for
//! the run, so the output stays continuous. The input and the audio device run on different
//! clocks: a queue that grows or shrinks is evened out by playing the frames up to 2 %
//! faster or slower, which LTC readers follow like varispeed. When the timecode stops, the
//! output plays silence.

use crate::ltc::LtcEncoder;
use crate::tc::{Fps, Tc};
use crate::App;
use alsa::pcm::{Access, Format, HwParams, PCM};
use alsa::{Direction, ValueOr};
use std::collections::VecDeque;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub struct Frame {
    /// The frame that starts now.
    pub tc: Tc,
    pub fps: Fps,
    pub reverse: bool,
    pub dur: Duration,
    pub user_bits: u32,
}

pub fn spawn(app: Arc<App>) -> Sender<Frame> {
    let (tx, rx) = channel();
    std::thread::Builder::new().name("ltc-out".into()).spawn(move || run(app, rx)).unwrap();
    tx
}

enum Buf {
    I16(Vec<i16>),
    I32(Vec<i32>),
    F32(Vec<f32>),
}

struct Output {
    pcm: PCM,
    rate: u32,
    channels: usize,
    period: usize,
    buf: Buf,
}

fn open(device: &str, channel: u32) -> Result<Output, String> {
    let pcm = PCM::new(device, Direction::Playback, false).map_err(|e| format!("open {device}: {e}"))?;
    let (rate, channels, format) = {
        let hwp = HwParams::any(&pcm).map_err(|e| e.to_string())?;
        hwp.set_access(Access::RWInterleaved).map_err(|e| format!("access: {e}"))?;
        let format = [Format::s16(), Format::s32(), Format::float()]
            .into_iter()
            .find(|f| hwp.set_format(*f).is_ok())
            .ok_or("no supported sample format (use a plughw: device)")?;
        let chans = hwp.set_channels_near(channel.max(2)).map_err(|e| format!("channels: {e}"))?;
        if chans < channel {
            return Err(format!("{device} has {chans} channel(s), channel {channel} chosen"));
        }
        let rate = hwp.set_rate_near(48000, ValueOr::Nearest).map_err(|e| format!("rate: {e}"))?;
        let period = (rate / 200).max(64) as alsa::pcm::Frames;
        hwp.set_period_size_near(period, ValueOr::Nearest).map_err(|e| format!("period: {e}"))?;
        hwp.set_buffer_size_near(period * 8).map_err(|e| format!("buffer: {e}"))?;
        pcm.hw_params(&hwp).map_err(|e| format!("hw params: {e}"))?;
        (rate, chans as usize, format)
    };
    let period = pcm.hw_params_current().and_then(|h| h.get_period_size()).unwrap_or(256) as usize;
    let n = period * channels;
    let buf = if format == Format::s16() {
        Buf::I16(vec![0; n])
    } else if format == Format::s32() {
        Buf::I32(vec![0; n])
    } else {
        Buf::F32(vec![0.0; n])
    };
    Ok(Output { pcm, rate, channels, period, buf })
}

fn step(mut tc: Tc, fps: Fps, n: u32, reverse: bool) -> Tc {
    for _ in 0..n {
        tc = if reverse { tc.prev(fps) } else { tc.next(fps) };
    }
    tc
}

/// Playback speed for the next frame: the input's speed, corrected by how far the queue is
/// from one frame (in frames), at most 2 %.
fn speed(dur: Duration, fps: Fps, queued: usize, frame_samples: f64) -> f64 {
    let base = 1.0 / dur.as_secs_f64() / fps.real();
    let err = (queued as f64 - frame_samples) / frame_samples;
    base * (1.0 + (err * 0.02).clamp(-0.02, 0.02))
}

fn run(app: Arc<App>, rx: Receiver<Frame>) {
    crate::set_realtime(70);
    loop {
        let want = {
            let c = app.config.lock().unwrap();
            (c.ltc_out_enabled, c.ltc_out_device.clone(), c.ltc_out_channel, c.ltc_out_level_db)
        };
        let (on, device, channel, level_db) = want.clone();
        if !on {
            while rx.try_recv().is_ok() {}
            {
                let mut s = app.status.lock().unwrap();
                s.ltc_out_port = None;
                s.ltc_out_running = false;
                s.ltc_out_error = None;
            }
            std::thread::sleep(Duration::from_millis(100));
            continue;
        }
        let mut out = match open(&device, channel) {
            Ok(o) => o,
            Err(e) => {
                eprintln!("ltc out: {e}");
                {
                    let mut s = app.status.lock().unwrap();
                    s.ltc_out_port = None;
                    s.ltc_out_running = false;
                    s.ltc_out_error = Some(e);
                }
                let until = Instant::now() + Duration::from_secs(2);
                while Instant::now() < until {
                    while rx.try_recv().is_ok() {}
                    std::thread::sleep(Duration::from_millis(50));
                }
                continue;
            }
        };
        eprintln!("ltc out: {device} channel {channel}, {} Hz", out.rate);
        {
            let mut s = app.status.lock().unwrap();
            s.ltc_out_port = Some(device.clone());
            s.ltc_out_error = None;
        }
        let level = 10f32.powf(level_db / 20.0);
        let mut enc = LtcEncoder::new(out.rate, Fps::F25, level);
        let mut queue: VecDeque<f32> = VecDeque::new();
        let mut tmp = Vec::new();
        let mut ahead: Option<u32> = None;
        let mut last: Option<(Instant, Duration)> = None;
        // Smoothed time between the frames arriving: the rate the queue is filled at.
        let mut period: Option<f64> = None;
        let mut was_running = false;
        let ch = (channel - 1) as usize;
        loop {
            let now_want = {
                let c = app.config.lock().unwrap();
                (c.ltc_out_enabled, c.ltc_out_device.clone(), c.ltc_out_channel, c.ltc_out_level_db)
            };
            if now_want != want {
                break;
            }
            while let Ok(f) = rx.try_recv() {
                let frame_samples = f64::from(out.rate) * f.dur.as_secs_f64();
                let n = *ahead.get_or_insert_with(|| {
                    let delay = out.pcm.delay().unwrap_or(0).max(0) as f64;
                    ((delay + queue.len() as f64) / frame_samples).round() as u32
                });
                enc.set(f.fps, level);
                enc.user_bits = f.user_bits;
                tmp.clear();
                let now = Instant::now();
                if let Some((t, _)) = last {
                    let d = now.duration_since(t).as_secs_f64();
                    if (d / f.dur.as_secs_f64() - 1.0).abs() < 0.5 {
                        period = Some(period.map_or(d, |p| p * 0.95 + d * 0.05));
                    }
                }
                let p = Duration::from_secs_f64(period.unwrap_or(f.dur.as_secs_f64()));
                enc.frame(step(f.tc, f.fps, n, f.reverse), speed(p, f.fps, queue.len(), frame_samples), f.reverse, &mut tmp);
                queue.extend(tmp.iter());
                last = Some((now, f.dur));
            }
            let running = last.is_some_and(|(t, d)| t.elapsed() < (d * 3).max(Duration::from_millis(120)));
            if !running {
                ahead = None;
                period = None;
            }
            if running != was_running {
                was_running = running;
                app.status.lock().unwrap().ltc_out_running = running;
            }
            let c = out.channels;
            let res = match &mut out.buf {
                Buf::I16(b) => {
                    b.iter_mut().for_each(|x| *x = 0);
                    for i in 0..out.period {
                        b[i * c + ch] = (queue.pop_front().unwrap_or(0.0).clamp(-1.0, 1.0) * 32767.0) as i16;
                    }
                    out.pcm.io_i16().and_then(|io| io.writei(b))
                }
                Buf::I32(b) => {
                    b.iter_mut().for_each(|x| *x = 0);
                    for i in 0..out.period {
                        b[i * c + ch] = (f64::from(queue.pop_front().unwrap_or(0.0).clamp(-1.0, 1.0)) * 2147483647.0) as i32;
                    }
                    out.pcm.io_i32().and_then(|io| io.writei(b))
                }
                Buf::F32(b) => {
                    b.iter_mut().for_each(|x| *x = 0.0);
                    for i in 0..out.period {
                        b[i * c + ch] = queue.pop_front().unwrap_or(0.0);
                    }
                    out.pcm.io_f32().and_then(|io| io.writei(b))
                }
            };
            if let Err(e) = res {
                if out.pcm.try_recover(e, true).is_err() {
                    app.status.lock().unwrap().ltc_out_error = Some(format!("write: {e}"));
                    std::thread::sleep(Duration::from_millis(500));
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_evens_out_the_queue() {
        let fps = Fps::F25;
        let dur = Duration::from_millis(40);
        let fs = 1920.0;
        assert!((speed(dur, fps, 1920, fs) - 1.0).abs() < 1e-9);
        assert!(speed(dur, fps, 3840, fs) > 1.0, "a long queue plays faster");
        assert!(speed(dur, fps, 0, fs) < 1.0);
        assert!((speed(dur, fps, 100_000, fs) - 1.02).abs() < 1e-9, "at most 2 %");
    }
}
