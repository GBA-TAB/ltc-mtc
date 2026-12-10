#!/bin/bash
# End-to-end test of MTC as the source and of the LTC output, with snd-aloop and Midi Through:
#   LTC file -> loopback -> instance A (LTC in) -> MTC -> Midi Through
#   -> instance B (MTC in: cues, LTC out) -> loopback -> recorded -> decoded.
# Usage: scripts/mtc-ltc-test.sh [BINARY] [FPS]   (needs sudo for modprobe)
set -u
BIN=$(realpath "${1:-./target/release/ltc-mtc}")
FPS=${2:-25}
DIR=${LTC_TEST_DIR:-$HOME/ltc-mtc-test}/mtc-ltc
mkdir -p "$DIR/a" "$DIR/b"
lsmod | grep -q snd_aloop || sudo modprobe snd-aloop || exit 1
sleep 1
THRU="Midi Through:Midi Through Port-0"
cat > "$DIR/a/config.json" <<JSON
{ "tc_source": "ltc", "audio_device": "hw:CARD=Loopback,DEV=1,SUBDEV=0", "audio_channel": 1,
  "midi_output": "", "mtc_enabled": true, "mtc_output": "$THRU", "events": [] }
JSON
cat > "$DIR/b/config.json" <<JSON
{ "tc_source": "mtc", "mtc_input": "$THRU", "midi_output": "", "mtc_enabled": false,
  "ltc_out_enabled": true, "ltc_out_device": "hw:CARD=Loopback,DEV=0,SUBDEV=1", "ltc_out_channel": 1,
  "ltc_out_level_db": -10,
  "events": [
    { "name": "start", "time": "00:59:55:00", "commands": [ { "type": "pc", "channel": 1, "program": 5 } ] },
    { "name": "cue 2", "time": "00:59:58:12", "commands": [ { "type": "cc", "channel": 2, "controller": 7, "value": 100 } ] },
    { "name": "after", "time": "01:00:01:00", "commands": [ { "type": "cc", "channel": 16, "controller": 64, "value": 0 } ] }
  ] }
JSON
echo '{"armed": true}' > "$DIR/b/state.json"
"$BIN" gen "$DIR/ltc.wav" --start 00:59:50:00 --fps "$FPS" --seconds 13 --level -18 >/dev/null
"$BIN" --config "$DIR/a/config.json" --listen 127.0.0.1:8093 > "$DIR/a.log" 2>&1 &
A=$!
"$BIN" --config "$DIR/b/config.json" --listen 127.0.0.1:8094 > "$DIR/b.log" 2>&1 &
B=$!
sleep 3
arecord -q -D hw:CARD=Loopback,DEV=1,SUBDEV=1 -f S16_LE -r 48000 -c 2 -d 15 "$DIR/out.wav" &
REC=$!
sleep 0.5
aplay -q -D plughw:CARD=Loopback,DEV=0,SUBDEV=0 "$DIR/ltc.wav" &
PLAY=$!
sleep 7
curl -s 127.0.0.1:8094/api/status > "$DIR/b-running.json"
wait $PLAY
wait $REC
curl -s 127.0.0.1:8094/api/status > "$DIR/b-after.json"
kill $A $B
wait 2>/dev/null
echo "--- B (MTC in) while running"
python3 -c "import json,sys; s=json.load(open(sys.argv[1])); print({k:s.get(k) for k in ['tc','running','fps','speed','tc_source','mtc_in_port','mtc_in_error','mtc_in_quarter_frames','ltc_out_port','ltc_out_running','ltc_out_error']})" "$DIR/b-running.json"
echo "--- B fired"
python3 -c "import json,sys; s=json.load(open(sys.argv[1])); [print(' ', l['tc'], l['name'], l['commands']) for l in reversed(s['log'])]" "$DIR/b-after.json"
echo "--- LTC out, decoded"
"$BIN" decode "$DIR/out.wav" > "$DIR/decoded.txt" 2>&1
python3 - "$DIR/decoded.txt" "$FPS" <<'PY'
import sys
lines = [l.split() for l in open(sys.argv[1]) if " s  " in l]
tcs = [l[2] for l in lines]
def idx(t, fps):
    h, m, s, f = map(int, t.split(":"))
    return ((h * 60 + m) * 60 + s) * fps + f
fps = 30 if sys.argv[2].startswith("29") else int(sys.argv[2])
jumps = [(a, b) for a, b in zip(tcs, tcs[1:]) if idx(b, fps) - idx(a, fps) != 1]
print(f"{len(tcs)} frames, {tcs[0] if tcs else '-'} .. {tcs[-1] if tcs else '-'}, discontinuities: {len(jumps)} {jumps[:5]}")
# Latency: the recording and the played file start about together (0.5 s apart), so the
# offset between the recorded LTC and the source file at the same moment shows the output's
# timing: where the recording's time (s) says the source was vs what the output says.
src0 = idx("00:59:50:00", fps)
offs = [idx(l[2], fps) - src0 - (float(l[0]) - 0.5) * fps for l in lines]
if offs:
    print(f"output vs source: {min(offs):+.1f} .. {max(offs):+.1f} frames (includes the ~0.5 s start offset of the test)")
PY
