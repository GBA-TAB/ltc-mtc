# Changelog

## midi-only branch (2026-12-12)

- ltc-mtc without audio: MTC from a MIDI input is the only timecode source. Removed the LTC
  input (decoder, audio capture, level meter), the LTC output, the timecode source choice,
  and the `gen` and `decode` commands. Show files from `main` load (audio settings ignored).
- `ltc-mtc mtc-gen` sends MTC from its own port "MTC gen:mtc", for tests; the test scripts
  use it instead of LTC through `snd-aloop`.

## 0.5 (2026-12-10)

- **MIDI in** view: a monitor of the messages arriving on the MIDI inputs (all, or one), in
  words and bytes, newest first; timecode and clock counted but not listed unless asked for.
- The Settings and Buttons views say that they are read only, with an Edit button there.
- **Program numbers** setting: MIDI (0-127, as sent) or DiGiCo (1-128), for the page, the
  Fired log and MIDI in. The value sent and stored is the same either way.

- **MTC as the timecode source**: quarter frames and Full Frame messages from a MIDI input,
  instead of LTC. Cues, MTC out and LTC out follow it the same way.
- **LTC output** to an audio output (channel, level), from either input: LTC to MTC, MTC to
  LTC, or either regenerated, one or both outputs. Written ahead by the output's delay and
  following the input's speed.
- **Buttons** that send commands when pressed: on a **Stream Deck** plugged into the Pi
  (driven directly; labels with live values such as `$(tc)`, colours, a second colour while
  the cues are active or the timecode runs), with a **keyboard** key (with Learn, and an
  option to keep the keys from the desktop), a **GPIO** push button, in the web page, or with
  `POST /api/press`. Buttons are part of the show.
- New commands: **Note** (cues and buttons), **Cues start/stop** and **Load show** (buttons).
- **Web page**: three views (Cues, Buttons, Settings), read-only by default: the Cues view is
  an overview of the cues, the timecode and what was fired. **✎ Edit** unlocks editing,
  Save, Save as and Revert. The page follows changes made elsewhere (a button loading a show).
- `install.sh` adds a udev rule for Stream Decks and the service groups `input`, `gpio` and
  `plugdev` where they exist.
- Test scripts: `mtc-ltc-test.sh`; `ui-e2e.js` covers the new page. `mkfont.py` makes the key
  font (`src/font.bin`, DejaVu Sans Bold).
- No new crates: the key images use a small built-in JPEG encoder and bitmap font, so the Pi
  builds without internet.

## Earlier, unreleased

- **`serial-midi`**: a MIDI board on the Pi's serial port (GPIO 14/15, e.g. the OSA MIDI
  board) as the sequencer port **Serial MIDI:MIDI**, both directions, with the systemd unit
  `deploy/serial-midi.service`. Setup (`midi-uart0`, `disable-bt`, serial console off) in the
  README.
- `deploy/install.sh` is executable in the repository, so `deploy/install.sh` works as the
  README says after a fresh clone.
- Tested on a Raspberry Pi 3 with a USB audio interface (README, Status).

## 0.4 (2026-10-21)

- **Shows**: named snapshots of the whole device state (settings, MIDI/MTC routing, OSC
  targets, cues) in `shows/`, with **Load…**, **Save** and **Save as…** in the header. The
  Load dialog lists the shows (cues, date) and downloads, uploads and deletes show files.
- **Start/stop switch for the cues** (● CUES ACTIVE / ■ CUES STOPPED), immediate, kept over
  a restart. MTC and the Test buttons work while stopped, and starting again does not fire the
  cues that passed while stopped.
- **Cue sets**: Export cues includes the OSC targets the cues use. Import cues adds targets the
  show lacks and keeps the show's own settings for targets it has.
- `state.json` holds the current show and the switch. Test script: `shows-test.sh`.

## 0.3 (2026-10-20)

- **OSC commands** in events, mixed freely with MIDI commands. An OSC command has an address
  and typed arguments (int, float, string, bool), and goes to a target chosen from a list.
- **OSC targets**, defined once in the settings: name, host (IP address or name), port and
  protocol. Each shows its address, the number of messages sent, or its error.
- Protocols: **UDP**, **TCP with SLIP framing** (OSC 1.1, e.g. QLab) and **TCP with a length
  prefix** (OSC 1.0).
- Name lookups run in the background and never delay a cue. TCP targets are connected ahead
  of time and reconnected while they are down. A cue more than a second late is dropped.
- Test scripts: `osc-listen.py`, `osc-test.sh`, `osc-reconnect-test.sh`.

## 0.2 (2026-10-20)

- **MIDI outputs per command**: each CC/PC command goes to the default commands output or to
  a port of its own.
- **MTC on its own port** (`LTC-MTC:mtc`), with its own on/off switch and output. Configs
  from 0.1 keep MTC on the output they used.
- Web interface on port **8088** by default (8080 is often taken). `install.sh --port N`
  checks that the port is free.
- Test script: `routing-test.sh`.

## 0.1 (2026-10-20)

- LTC decoder: 24, 25, 29.97 drop-frame and 30 fps, detected or fixed. Reads reverse,
  varispeed and inverted polarity.
- MIDI Time Code: quarter frames, and Full Frame messages on start, locate and in reverse.
- Events at given timecodes with Control Change and Program Change commands. An event fires
  when the timecode crosses its time.
- Web interface, JSON API, systemd service (real-time priority), `install.sh` for the Pi.
- `gen`, `decode` and `devices` commands. Test scripts: `loopback-test.sh`, `ui-demo.sh`.
