//! GPIO push buttons: a button between a GPIO pin and ground presses the button that names
//! that pin (BCM numbering). The line is an input with the pull-up on, active low, debounced
//! by the kernel; a press is the edge to active.
//!
//! Uses the GPIO character device (uAPI v2, /dev/gpiochipN, group `gpio`), on the chip of
//! the 40-pin header.

use crate::{App, EngineMsg, Trigger};
use std::fs::File;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::Arc;
use std::time::Duration;

const LINE_INPUT: u64 = 1 << 2;
const LINE_ACTIVE_LOW: u64 = 1 << 1;
const LINE_EDGE_RISING: u64 = 1 << 4;
const LINE_BIAS_PULL_UP: u64 = 1 << 8;
const ATTR_DEBOUNCE: u32 = 3;
const DEBOUNCE_US: u32 = 20_000;

#[repr(C)]
struct ChipInfo {
    name: [u8; 32],
    label: [u8; 32],
    lines: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct LineAttribute {
    id: u32,
    padding: u32,
    value: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct LineConfigAttribute {
    attr: LineAttribute,
    mask: u64,
}

#[repr(C)]
struct LineConfig {
    flags: u64,
    num_attrs: u32,
    padding: [u32; 5],
    attrs: [LineConfigAttribute; 10],
}

#[repr(C)]
struct LineRequest {
    offsets: [u32; 64],
    consumer: [u8; 32],
    config: LineConfig,
    num_lines: u32,
    event_buffer_size: u32,
    padding: [u32; 5],
    fd: i32,
}

#[repr(C)]
struct LineEvent {
    timestamp_ns: u64,
    id: u32,
    offset: u32,
    seqno: u32,
    line_seqno: u32,
    padding: [u32; 6],
}

const fn ioc(dir: u32, nr: u32, size: usize) -> u32 {
    (dir << 30) | ((size as u32) << 16) | (0xB4 << 8) | nr
}
const GET_CHIPINFO: u32 = ioc(2, 0x01, std::mem::size_of::<ChipInfo>());
const GET_LINE: u32 = ioc(3, 0x07, std::mem::size_of::<LineRequest>());

fn cstr(b: &[u8]) -> String {
    String::from_utf8_lossy(&b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())]).into_owned()
}

/// The chip of the 40-pin header (Pi 1-4: pinctrl-bcm2835/2711, Pi 5: pinctrl-rp1), else
/// the first chip.
fn header_chip() -> Option<File> {
    let mut chips: Vec<String> = std::fs::read_dir("/dev")
        .ok()?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("gpiochip"))
        .collect();
    chips.sort();
    let mut first = None;
    for n in chips {
        let Ok(f) = File::open(format!("/dev/{n}")) else { continue };
        let mut info: ChipInfo = unsafe { std::mem::zeroed() };
        if unsafe { libc::ioctl(f.as_raw_fd(), GET_CHIPINFO as _, &mut info) } < 0 {
            continue;
        }
        if cstr(&info.label).starts_with("pinctrl-") {
            return Some(f);
        }
        first.get_or_insert(f);
    }
    first
}

fn request(chip: &File, pin: u32) -> Result<OwnedFd, String> {
    let mut req: LineRequest = unsafe { std::mem::zeroed() };
    req.offsets[0] = pin;
    req.num_lines = 1;
    let name = b"ltc-mtc";
    req.consumer[..name.len()].copy_from_slice(name);
    req.config.flags = LINE_INPUT | LINE_ACTIVE_LOW | LINE_EDGE_RISING | LINE_BIAS_PULL_UP;
    req.config.num_attrs = 1;
    req.config.attrs[0] = LineConfigAttribute { attr: LineAttribute { id: ATTR_DEBOUNCE, padding: 0, value: u64::from(DEBOUNCE_US) }, mask: 1 };
    if unsafe { libc::ioctl(chip.as_raw_fd(), GET_LINE as _, &mut req) } < 0 {
        return Err(format!("GPIO {pin}: {}", std::io::Error::last_os_error()));
    }
    Ok(unsafe { OwnedFd::from_raw_fd(req.fd) })
}

pub fn run(app: Arc<App>) {
    let mut current: Vec<u32> = Vec::new();
    let mut lines: Vec<(u32, OwnedFd)> = Vec::new();
    let tx = app.engine_tx.lock().unwrap().clone();
    loop {
        let mut want: Vec<u32> = app.config.lock().unwrap().buttons.iter().filter_map(|b| b.gpio).collect();
        want.sort();
        if want != current {
            lines.clear(); // closing the fds releases the lines
            current = want.clone();
            let mut errors = Vec::new();
            if !want.is_empty() {
                match header_chip() {
                    None => errors.push("no GPIO chip (/dev/gpiochip*, group gpio)".to_string()),
                    Some(chip) => {
                        for &p in &want {
                            match request(&chip, p) {
                                Ok(fd) => lines.push((p, fd)),
                                Err(e) => errors.push(e),
                            }
                        }
                    }
                }
            }
            for e in &errors {
                eprintln!("gpio: {e}");
            }
            let mut s = app.status.lock().unwrap();
            s.gpio_pins = lines.iter().map(|(p, _)| *p).collect();
            s.gpio_error = if errors.is_empty() { None } else { Some(errors.join("; ")) };
        }
        if lines.is_empty() {
            std::thread::sleep(Duration::from_millis(500));
            continue;
        }
        let mut fds: Vec<libc::pollfd> = lines.iter().map(|(_, fd)| libc::pollfd { fd: fd.as_raw_fd(), events: libc::POLLIN, revents: 0 }).collect();
        if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, 500) } <= 0 {
            continue;
        }
        for (i, pfd) in fds.iter().enumerate() {
            if pfd.revents & libc::POLLIN == 0 {
                continue;
            }
            let mut ev: LineEvent = unsafe { std::mem::zeroed() };
            let n = unsafe { libc::read(pfd.fd, (&mut ev as *mut LineEvent).cast(), std::mem::size_of::<LineEvent>()) };
            // id 1 = rising edge = pressed (active low)
            if n == std::mem::size_of::<LineEvent>() as isize && ev.id == 1 {
                let _ = tx.send(EngineMsg::Press(Trigger::Gpio(lines[i].0)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uapi_sizes() {
        assert_eq!(std::mem::size_of::<LineAttribute>(), 16);
        assert_eq!(std::mem::size_of::<LineConfig>(), 272);
        assert_eq!(std::mem::size_of::<LineRequest>(), 592);
        assert_eq!(std::mem::size_of::<LineEvent>(), 48);
        assert_eq!(std::mem::size_of::<ChipInfo>(), 68);
    }
}
