# ltc-mtc

An SMPTE timecode reader and converter for the Raspberry Pi (3 and later) and other Linux
machines:

- **reads LTC** from an ALSA audio input: 24, 25, 29.97 drop-frame and 30 fps, detected
  automatically or fixed. It also reads LTC played in reverse, at varispeed or with inverted
  polarity. **Or reads MTC** from a MIDI input instead (quarter frames and Full Frame);
- **sends MIDI Time Code** to the output you choose, or none: quarter frames while the
  timecode runs, and a Full Frame message when it starts, after a locate, and in reverse;
- **sends LTC** to an audio output, or not: from either input, so it converts LTC to MTC, MTC
  to LTC, or regenerates either, with one or both outputs;
- **fires MIDI events at given timecodes**. Each event is a time (HH:MM:SS:FF) with a list of
  Control Change (channel, controller, value) and Program Change (channel, program) commands.
  Each command goes to the default commands output or to an output of its own, so one event
  can drive several devices;
- **sends OSC messages at given timecodes**, in the same events as the MIDI commands: an OSC
  address with typed arguments, sent to a target from a list (QLab, a console, ...) over UDP
  or TCP;
- keeps **shows**: named snapshots of the whole device state (settings, routing, cues) with
  **Load**, **Save** and **Save as**. Show files can be downloaded and uploaded;
- has **buttons** that send commands when pressed: on a **Stream Deck** plugged into the Pi
  (driven directly, no Elgato or Companion software; each key shows its label, colour and live
  values such as the timecode), with a **keyboard** key (a USB keypad), a **GPIO** push button,
  or in the web page. A button sends MIDI and OSC commands, starts or stops the cues, or loads
  a show;
- has a **start/stop switch** for the cues. The timecode outputs keep running while the cues
  are stopped;
- has a **web interface**: a read-only overview of the cues for the show, the buttons, and the
  settings (timecode input, MIDI, MTC and LTC outputs, OSC targets). **✎ Edit** unlocks
  editing, testing, importing and exporting.

![screenshot](docs/screenshot.png)

## Hardware

The Pi has no audio input, so for LTC you need a USB audio interface (any class-compliant
one) with LTC on a line input. Levels from about -50 dBFS to full scale work. Its output (or
the Pi's headphone jack) can carry the LTC output. For MIDI in and out, use USB MIDI
interfaces (as many as needed), a MIDI board on the Pi's serial port (see
[MIDI board on the serial port](#midi-board-on-the-serial-port)), or any sequencer client on
the Pi.

For buttons: an Elgato Stream Deck (Original V2 tested; MK.2, XL, Neo, + and Mini follow the
same published protocol but are untested), any USB keyboard or keypad, and push buttons
between a GPIO pin and ground (no resistor needed; the pull-up is on).

ltc-mtc is the sequencer client **LTC-MTC** with two ports, which `aconnect` and other
programs can also connect to: **LTC-MTC:out** carries the commands that use the default
output, and **LTC-MTC:mtc** carries the MIDI Time Code.

## Install on the Pi

### From a bundle (no build)

A bundle (`ltc-mtc-<version>.tar.gz`, from `scripts/make-bundle.py`) holds prebuilt binaries
for 32 and 64 bit Raspberry Pi OS, Bookworm or later. On a stock Pi:

```sh
tar xzf ltc-mtc-0.5.0.tar.gz && cd ltc-mtc-0.5.0
sudo ./install.sh            # --port N, --serial-midi, --no-apt
```

It installs `alsa-utils` and `acl` with apt, the binary for the Pi's architecture, the
service, the Stream Deck rule and the groups. `--serial-midi` also sets up the MIDI board on
GPIO 14/15 (see below; the Pi then needs a reboot).

### From the source

Raspberry Pi OS (32 or 64 bit), Bookworm or later:

```sh
curl https://sh.rustup.rs -sSf | sh     # once; log in again afterwards
git clone <this repo> ltc-mtc && cd ltc-mtc
deploy/install.sh
```

`install.sh` installs `libasound2-dev` if needed, builds (a few minutes on a Pi 3), installs
`/usr/local/bin/ltc-mtc`, the systemd service `ltc-mtc` and a udev rule for Stream Decks, and
starts it. The build needs no internet beyond the crates of the first build. Then open
`http://<pi>:8088/`. If another program uses port 8088, choose another one with
`deploy/install.sh --port N` (the script checks that the port is free).

The service runs with real-time priority for the audio and MIDI threads, under a dynamic user
in the `audio` group, and in `input`, `gpio` and `plugdev` (keyboards, GPIO buttons, Stream
Deck) where the system has them. Its files are in `/var/lib/ltc-mtc/`:

| File | Holds |
|---|---|
| `config.json` | the active state: settings, routing, OSC targets, cues |
| `shows/<name>.json` | the saved shows, in the same format |
| `state.json` | the current show and whether the cues are active |

Each file is written through a temporary file and a rename, so a power cut never leaves half
a file.

To show the interface on a screen attached to the Pi, run
`chromium-browser --kiosk http://localhost:8088/`.

### MIDI board on the serial port

A MIDI board on the GPIO header (MIDI IN/OUT on GPIO 14/15, such as the OSA MIDI board for
the DACBerry) is a serial line, not an ALSA device. `serial-midi`, built along with ltc-mtc,
makes it the sequencer client **Serial MIDI** with one port, **Serial MIDI:MIDI**: what is
sent to the port goes out on MIDI OUT, and what comes in on MIDI IN is sent to the port's
subscribers.

1. In `/boot/firmware/config.txt`, give GPIO 14/15 the full UART at the MIDI rate. On a Pi 3
   and 4 this switches Bluetooth off:

   ```
   enable_uart=1
   dtoverlay=disable-bt
   dtoverlay=midi-uart0
   ```

   `midi-uart0` makes a requested 38400 baud come out as 31250, which is why `serial-midi`
   asks for 38400.
2. Remove `console=serial0,115200` from `/boot/firmware/cmdline.txt`, so no login console
   writes to the MIDI port, and reboot. `/dev/ttyAMA0` then exists.
3. Install and start the service (after `deploy/install.sh` has built everything):

   ```sh
   sudo install -m 755 target/release/serial-midi /usr/local/bin/
   sudo install -m 644 deploy/serial-midi.service /etc/systemd/system/
   sudo systemctl daemon-reload && sudo systemctl enable --now serial-midi
   ```
4. Choose **Serial MIDI:MIDI** as the commands output and/or the MTC output in the web page.

`serial-midi [--device /dev/ttyAMA0] [--baud 38400] [--name "Serial MIDI"]` runs it by hand.
It sends full status bytes on every message (no running status), so a receiver that starts
late locks on at the next message. `sudo cat /proc/tty/driver/ttyAMA` shows the bytes sent
(`tx`) and received (`rx`).

## Using it

The page has three views, **Cues**, **Buttons** and **Settings**. Without **✎ Edit** they only
show: the cues and what they send, the timecode, what was fired, the buttons (which can be
pressed) and the settings. The cues' start/stop switch, pressing buttons and **Load…** work
without edit mode. **✎ Edit** unlocks everything, with **Save**, **Save as…** and **Revert**;
**✓ Done** leaves edit mode (asking first if there are unsaved changes).

1. **Settings, Timecode input**: choose **LTC (audio)** with the audio input (prefer the card's
   `plughw:` entry; `dsnoop:` shares the input with other programs) and the channel carrying
   LTC, or **MTC (MIDI)** with the MIDI input it comes from.
2. **Settings, Outputs**: choose the default MIDI output for the commands. Switch **MIDI Time
   Code out** on or off and choose its output. Switch **LTC out** on or off and choose its
   audio output, channel and level. Press **Save**. The badges at the top show the input
   (`LTC locked`, `MTC locked`, the level meter for LTC) and where commands, MTC and LTC go.
3. **Settings, OSC targets** (if you use OSC): add each destination once with **+ Target**: a
   name, the host (IP address or name), the port and the protocol. Each target shows its
   address and the number of messages sent, or what is wrong.
4. **Cues**: use **+ Event**, or **+ At current TC** while the timecode runs. Set the time
   and add commands with **+ CC**, **+ PC**, **+ Note** and **+ OSC**. A MIDI command's **→**
   menu picks its output: *Default output* or a specific port. An OSC command picks its
   target, has an address (`/cue/12/go`) and any number of arguments (**+ arg**). **▶ Test**
   sends an event's commands immediately. **Save** (or Ctrl+S) stores the list and makes it
   active.
5. **Buttons**: see [Buttons](#buttons).
6. **Fired** lists what was sent (cues and buttons), with the wall clock time and the
   timecode.

### Timecode input and outputs

Either input feeds the same cues and both outputs:

| Input | MTC out | LTC out |
|---|---|---|
| LTC | LTC to MTC | LTC regenerated (clean levels and edges) |
| MTC | MTC regenerated | MTC to LTC |

The LTC output follows the timecode frame by frame. It is written ahead by the output's delay
(the audio buffer, about 2 frames), so it plays in time with the input, and it follows the
input's speed: a varispeed input gives varispeed LTC. When the timecode stops, the LTC output
is silent. MTC in and MTC out on the same device are fine unless the device passes its input
on to its output (MIDI thru), which loops; the page warns about it.

### Buttons

The **Buttons** view shows a grid of buttons: the Stream Deck's layout when one is connected
(5 × 3 on the Original and MK.2), else the size set in edit mode. Each place is the Stream
Deck key in the same place. Outside edit mode, clicking a button presses it.

In edit mode, click a button to edit it, or an empty place to add one:

- **Label**: the text on the key; a line break starts a new line. The text is fitted to the
  key. Variables show live values: `$(tc)`, `$(show)`, `$(cues)` (ACTIVE or STOPPED),
  `$(next)`, `$(next_time)`, `$(next_in)` (the next cue, its time, the time to it), `$(fps)`,
  `$(source)` (LTC or MTC).
- **Colour** and **Text** colour, and **Other colour…**: a second colour while the cues are
  active or stopped, or while the timecode runs or is stopped (a CUES button that is green
  when active and red when stopped, for example).
- **Place**: the key; choosing an occupied place swaps the two.
- **Keyboard key**: type its name (`KP1`, `F5`, `A`, `SPACE`, ...) or press **Learn** and
  then the key on a keyboard connected to the Pi. With **Keyboard keys go only to ltc-mtc**
  (in the **Stream Deck & keyboards** box), a keypad's keys do not also type into the Pi's
  desktop or a kiosk browser.
- **GPIO button**: the GPIO (BCM number, with the header pin) with a push button to ground.
  GPIO 14 and 15 are the serial MIDI port and cannot be used.
- **Commands**: MIDI (CC, PC, Note) and OSC as in the cues, plus **Cues start/stop** (start,
  stop or toggle the cue switch) and **Load show**. **▶ Test** sends them.

A button sends its commands whether the cues are active or not. A key held on the Stream Deck
shows a white frame. Buttons are part of the show.

### MIDI in

The **MIDI in** view lists the MIDI messages arriving on the Pi's MIDI inputs (all of them, or
the one chosen), newest first: the time, the port, the message (Note On/Off, Control Change,
Program Change, pitch bend, SysEx, MTC, transport, ...) in words, and its bytes. MTC, MIDI
clock and active sensing are counted but not listed unless **Hide timecode & clock** is off.
**Pause** stops the list, **Clear** empties it. Useful to find which CC or note a device sends
before putting it in a cue or button. ltc-mtc's own outputs are not listed.

### Shows

A show is the whole device state: the audio input, the MIDI and MTC routing, the OSC
targets and all the cues. The header shows the current show.

- **Save** (Ctrl+S) makes your edits active and writes them to the current show. If no show
  is loaded yet, it works like **Save as…**.
- **Save as…** asks for a name. It does not replace an existing show without asking.
- **Load…** lists the shows on the device, with their number of cues and the date they were
  saved. **Load** makes a show active (unsaved edits are discarded after a question). **⇩**
  downloads the show file and **✕** deletes it. **Upload show file…** stores a downloaded
  show on this or another device.
- **Revert** discards the edits since the last Save.

Show names may use letters (any language), digits, spaces and `- _ . ( ) + &`, up to 64
characters.

### Starting and stopping the cues

The button next to the title switches between **● CUES ACTIVE** and **■ CUES STOPPED**.
The change is immediate; it needs no Save. While the cues are stopped:

- no cue fires, and the timecode display is struck through;
- MTC keeps running, and **▶ Test** still sends;
- after a restart, the cues are still stopped.

When you start again, cues that passed while stopped do not fire afterwards. Firing goes on
from the current position.

### Cue sets

**Export cues** downloads the cues together with the OSC targets they use. **Import cues**
reads such a file (or a show file, or an older export) and replaces or adds to the cues. OSC
targets the cues need are added when the show does not have them. A target the show already
has keeps its own host and port, so a cue set moves between venues without changing their
addresses. The import is not saved until you press **Save**.

Outputs are stored by port name ("Client:Port"), so a USB MIDI interface is found again
after it is unplugged, plugged in elsewhere or renumbered. Missing outputs are shown in red at
the top of the page.

Channels are 1 to 16. Controller and value numbers are 0 to 127. Program numbers are 0 to 127
as sent, unless **Settings → Outputs → Program numbers** is **DiGiCo (1–128)**: then the page,
the Fired log and MIDI in count programs from 1, as DiGiCo consoles and many devices do
(DiGiCo's program 5 is sent as 4). Only the numbering changes; the config and show files keep
the value sent (`program_base` 0 or 1 in the config).

### OSC

| Protocol | Framing | For |
|---|---|---|
| UDP | one message per datagram | most devices and consoles |
| TCP (SLIP, OSC 1.1) | SLIP, an END byte on both sides | QLab and other OSC 1.1 software |
| TCP (length, OSC 1.0) | int32 length before each message | OSC 1.0 TCP receivers |

Arguments are `int` (32 bit), `float` (32 bit), `string` and `bool` (sent as the types `T`
and `F`). Every message is sent on its own; there are no bundles. Addresses start with `/`
and have no spaces or pattern characters (`* ? , # [ ] { }`).

Host names are looked up in the background at start, after every change and every 30
seconds, so a slow or failing lookup never delays a cue. A TCP target is connected ahead of
the first cue and reconnected every 2 seconds while it is down. If it restarts, the next cue
opens a new connection. A cue that could not be sent within a second is dropped rather than
sent late. Replies from the target are read and ignored.

### When events fire

- Events fire when the timecode **crosses** their time going forward, on the exact frame.
  Frames the reader missed (a dropout of up to *Gap tolerance* frames, 4 by default) do not
  lose an event.
- Stopping and continuing does not repeat events. Rolling back over an event (in reverse, or
  with a locate) and playing forward over it again fires it again.
- After a **locate** or a start, events in the last *Gap tolerance* frames before the first
  frame read also fire. This way a cue at the very start of a roll is not lost while the
  reader locks.
- Nothing fires in reverse.

### MTC

The MTC follows the LTC with about one audio period of delay (5 ms). The frame clock is
smoothed against the jitter of the audio blocks. A missed LTC frame, a jump or a start sends a
Full Frame message and restarts the quarter-frame cycle. In reverse, a Full Frame message is
sent for every frame. When the LTC stops, the quarter frames stop.

## Command line

```
ltc-mtc [--config FILE] [--listen ADDR:PORT]     run (default 0.0.0.0:8088, ~/.config/ltc-mtc/config.json)
ltc-mtc devices                                  list audio inputs and MIDI outputs
ltc-mtc gen FILE.wav [--start TC] [--fps 25] [--seconds 30] [--rate 48000] [--level -10]
                                                 write an LTC test signal
ltc-mtc decode FILE.wav                          print the timecode in a WAV file
```

The web page uses a small JSON API, which other tools can use too:

| Request | |
|---|---|
| `GET /api/status` | timecode, lock, frame rate, speed, level, MIDI and MTC ports, next event, fired log |
| `GET /api/devices` | audio inputs and outputs, MIDI outputs and inputs |
| `GET /api/config`, `PUT /api/config` | settings and events (validated and saved) |
| `POST /api/fire` | `{"id": "e3"}` fires a saved event; `{"commands": [...]}` sends commands |
| `POST /api/armed` | `{"armed": true\|false}` starts or stops the cues |
| `POST /api/press` | `{"id": "b1"}` or `{"pos": 0}` presses a button |
| `GET /api/midi-monitor?after=N` | the MIDI monitor: what it listens to, and the messages after number N |
| `POST /api/midi-monitor` | `{"source"?: "*" \| "" \| port, "hide_timecode"?, "clear"?}` |
| `GET /api/shows` | the current show and the list of shows |
| `POST /api/shows/save` | `{"name"?, "overwrite"?}` saves the active state (as the current show without a name) |
| `POST /api/shows/load` | `{"name"}` makes a show active |
| `POST /api/shows/get`, `/upload`, `/delete` | download, store (`{"name", "config", "overwrite"?}`) and delete show files |

An event in the config:

```json
{ "id": "e2", "name": "cue 2", "time": "00:59:58:12", "enabled": true,
  "commands": [ { "type": "cc", "channel": 2, "controller": 7, "value": 100 },
                { "type": "pc", "channel": 2, "program": 3, "output": "UM-ONE:UM-ONE MIDI 1" } ] }
```

A command without `output` uses `midi_output`, the default commands output. MTC uses
`mtc_enabled` and `mtc_output`. The timecode source is `tc_source` (`"ltc"` or `"mtc"`, with
`mtc_input`); the LTC output is `ltc_out_enabled`, `ltc_out_device`, `ltc_out_channel` and
`ltc_out_level_db`. Other commands, for cues and buttons:

```json
{ "type": "note", "channel": 1, "note": 60, "velocity": 127 }
{ "type": "cues", "action": "toggle" }
{ "type": "show", "name": "Act 2" }
```

A button:

```json
{ "id": "b1", "pos": 0, "label": "GO\n$(next)", "color": "#1e7a3c", "text_color": "#ffffff",
  "feedback": "cues_active", "feedback_color": "#c0392b", "key": "KP1", "gpio": 17,
  "commands": [ { "type": "osc", "target": "QLab", "address": "/go" } ] }
```

`button_cols` and `button_rows` (the grid without a Stream Deck), `deck_brightness` (0-100)
and `keyboard_grab` complete the button settings. OSC targets and an OSC command:

```json
"osc_targets": [ { "name": "QLab", "host": "192.168.1.20", "port": 53000, "protocol": "tcp" } ],
...
{ "type": "osc", "target": "QLab", "address": "/cue/12/go",
  "args": [ { "type": "float", "value": 0.75 }, { "type": "string", "value": "on" } ] }
```

## Testing without hardware

`scripts/loopback-test.sh` loads `snd-aloop`, plays a generated LTC file into the loopback,
runs ltc-mtc on it with Midi Through as the output, and shows what `aseqdump` received.
`scripts/routing-test.sh` checks the routing: default commands, a command with its own
output, and MTC on its own port, with MTC on and off. `scripts/osc-test.sh [BINARY udp|tcp|tcp-len]`
sends OSC to `scripts/osc-listen.py`. It covers all argument types, IP and named targets, a
name that does not resolve, and the timing. `scripts/osc-reconnect-test.sh` stops and restarts
a TCP target. `scripts/shows-test.sh` covers shows and the start/stop switch through the API:
save as, save, load, names, overwrite protection, upload, delete, stopped cues, and a
restart. `scripts/mtc-ltc-test.sh` covers MTC as the source and the LTC output: LTC into the loopback,
a first instance sends MTC, a second reads it, fires the cues and writes LTC to the loopback,
which is recorded and decoded (continuity, no jumps). `scripts/ui-e2e.js` clicks through the
page in headless Chromium (Node and `playwright-core`): the read-only views, edit mode, shows,
cues, settings and buttons.
`scripts/ui-demo.sh start|stop` keeps LTC running for a look at the web interface on port
8088 (`LTC_DEMO_PORT` to change it).

## Status

Version 0.4 (2026-10-21; changes in [CHANGELOG.md](CHANGELOG.md)). Tested on a Raspberry Pi 5 (Raspberry Pi OS trixie, arm64) with
LTC played through `snd-aloop` at 24, 25, 29.97 drop-frame and 30 fps. The tests cover
decoding, MTC (piece order, continuity, rate code), events on the exact frame, routing to
separate outputs, MTC on and off, OSC over UDP and both TCP framings (timing within a few
milliseconds, a TCP target restarting), shows and the start/stop switch (through the API and by clicking
through the page in a browser), the systemd sandbox (real-time priority, saved settings),
and the web interface.

Also tested on a Raspberry Pi 3 (Debian trixie, arm64; build 3.5 minutes): all of the tests
above except the browser click-through, and LTC through a USB audio interface (Sound Devices
USBPre2, LTC generated on the Pi and looped back from an analogue output to a line input,
locked at -7 dBFS, cues on the exact frame). Through `serial-midi` and an OSA MIDI board, the
UART sent exactly the bytes of the MTC and cues that ltc-mtc produced (2399 bytes for 12 s).
With a MIDI cable from the board's MIDI OUT to its MIDI IN, every byte came back (2407 of
2407) as the same events: the commands, the Full Frame, and 1192 quarter frames in order,
giving a continuous timecode at the 25 fps rate code.

Version 0.5 (2026-12-10), on the Pi 3: the tests above (the browser click-through from another
computer), and MTC as the source with the LTC output through `snd-aloop` and Midi Through
(`mtc-ltc-test.sh`): the cues fire on the exact frame from MTC, and the LTC output, recorded
and decoded, is continuous (318 frames, no jumps) at the input's speed (99.95 %). A Stream
Deck Original V2 is driven (keys drawn, brightness), and the keyboard is read. Unit tests
cover the MTC decoder (all rates, joining mid-cycle, gaps, reverse, Full Frame), the Stream
Deck reports, the JPEG encoder (its files decode with Pillow), the text fitting, the key names
and the GPIO structures.

Not yet tested: LTC from an external source, an external MIDI device on the board, USB MIDI
interfaces, real OSC devices (QLab, consoles), the LTC output's timing against an external
reader, Stream Deck models other than the Original V2, and GPIO buttons.

## Building

```sh
sudo apt install libasound2-dev pkg-config
cargo build --release
cargo test
```

`scripts/make-bundle.py --cross CROSS.toml` cross-builds both architectures on another
machine and packs a bundle: CROSS.toml is a cargo config with the linkers (gcc for
aarch64-linux-gnu and arm-linux-gnueabihf) and, since there is no pkg-config there, an
override of the `alsa` link pointing at a `libasound.so` for each architecture. The binaries
must not need more than glibc 2.34.

Building on the Pi itself is the simplest way to get a binary that matches its OS (armhf or
arm64). The program uses about 0.3 % of a Pi 5 core and 4 MB of memory.
