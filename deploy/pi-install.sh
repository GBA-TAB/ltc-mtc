#!/bin/bash
# Installs a prebuilt ltc-mtc bundle on a stock Raspberry Pi OS (Bookworm or newer, 32 or
# 64 bit) as a systemd service, with what it needs from apt. No Rust, no build.
# Usage: sudo ./install.sh [--port N] [--serial-midi] [--no-apt]
#   --port N        web interface port (default 8088)
#   --serial-midi   also set up a MIDI board on GPIO 14/15 (UART, switches Bluetooth off,
#                   needs a reboot), as the sequencer port "Serial MIDI:MIDI"
#   --no-apt        don't install packages (offline Pi; libasound2 must be there)
set -euo pipefail
cd "$(dirname "$0")"
[ "$(id -u)" = 0 ] || exec sudo "$0" "$@"

PORT=8088
SERIAL=0
APT=1
while [ $# -gt 0 ]; do
  case "$1" in
    --port) PORT=$2; shift 2;;
    --serial-midi) SERIAL=1; shift;;
    --no-apt) APT=0; shift;;
    *) echo "unknown option $1" >&2; exit 1;;
  esac
done
echo "Installing $(cat VERSION 2>/dev/null || echo ltc-mtc)"

case "$(dpkg --print-architecture 2>/dev/null || uname -m)" in
  arm64|aarch64) ARCH=arm64;;
  armhf|armv7l|armv8l) ARCH=armhf;;
  *) echo "Unsupported architecture $(uname -m): this bundle has arm64 and armhf." >&2; exit 1;;
esac
# The binaries need glibc 2.34 (Raspberry Pi OS Bookworm has 2.36; Bullseye's 2.31 is too old).
GLIBC=$(getconf GNU_LIBC_VERSION | awk '{print $2}')
if [ "$(printf '%s\n2.34\n' "$GLIBC" | sort -V | head -1)" != 2.34 ]; then
  echo "glibc $GLIBC is too old: use Raspberry Pi OS Bookworm or newer." >&2
  exit 1
fi
if ss -ltnH "sport = :$PORT" 2>/dev/null | grep -q . && ! systemctl is-active -q ltc-mtc 2>/dev/null; then
  echo "Port $PORT is already in use:" >&2
  ss -ltnH "sport = :$PORT" >&2
  echo "Choose another one with --port N." >&2
  exit 1
fi

if [ $APT = 1 ]; then
  # alsa-utils brings libasound2 (libasound2t64 on Trixie) and aconnect/aseqdump; acl for
  # the Stream Deck fix below.
  echo "Installing alsa-utils and acl"
  apt-get update -qq || echo "apt-get update failed, trying with the package lists there are" >&2
  DEBIAN_FRONTEND=noninteractive apt-get install -y -qq alsa-utils acl
fi
if ! ldconfig -p | grep -q 'libasound\.so\.2 '; then
  echo "libasound.so.2 is missing: apt-get install alsa-utils (needs the network)." >&2
  exit 1
fi

if systemctl is-active -q ltc-mtc 2>/dev/null; then systemctl stop ltc-mtc; fi
install -m 755 bin/$ARCH/ltc-mtc /usr/local/bin/ltc-mtc
install -m 755 bin/$ARCH/serial-midi /usr/local/bin/serial-midi
# Groups for the buttons: keyboards (input), GPIO buttons (gpio), Stream Deck (plugdev);
# only those the system has, or the service would not start.
GRPS=audio
for g in input gpio plugdev; do getent group $g >/dev/null && GRPS="$GRPS $g"; done
sed -e "s/--listen 0.0.0.0:8088/--listen 0.0.0.0:$PORT/" -e "s/^SupplementaryGroups=audio$/SupplementaryGroups=$GRPS/" \
  deploy/ltc-mtc.service > /etc/systemd/system/ltc-mtc.service
# Stream Deck access (hidraw to the group plugdev).
install -m 644 deploy/50-ltc-mtc-streamdeck.rules /etc/udev/rules.d/
udevadm control --reload
udevadm trigger --subsystem-match=hidraw
# A deck plugged in before the rule existed may carry a desktop-seat ACL whose group entry
# predates the rule (the trigger only changes the mask): give the group its access there too.
sleep 1
for d in /sys/class/hidraw/hidraw*; do
  [ -e "$d" ] && grep -qi "HID_ID=0003:00000FD9" "$d/device/uevent" 2>/dev/null \
    && command -v setfacl >/dev/null && setfacl -m g::rw "/dev/$(basename "$d")"
done
modprobe snd-seq 2>/dev/null || true
grep -qx snd-seq /etc/modules 2>/dev/null || echo snd-seq >> /etc/modules

REBOOT=0
if [ $SERIAL = 1 ]; then
  CFG=/boot/firmware/config.txt; [ -f $CFG ] || CFG=/boot/config.txt
  CMD=/boot/firmware/cmdline.txt; [ -f $CMD ] || CMD=/boot/cmdline.txt
  for line in enable_uart=1 dtoverlay=disable-bt dtoverlay=midi-uart0; do
    grep -qx "$line" $CFG || { echo "$line" >> $CFG; REBOOT=1; }
  done
  # No login console on the MIDI port.
  if grep -q 'console=serial0,[0-9]* ' $CMD; then sed -i 's/console=serial0,[0-9]* //' $CMD; REBOOT=1; fi
  systemctl disable -q --now hciuart 2>/dev/null || true
  install -m 644 deploy/serial-midi.service /etc/systemd/system/
fi

systemctl daemon-reload
if [ $SERIAL = 1 ]; then systemctl enable -q serial-midi; [ $REBOOT = 1 ] || systemctl restart serial-midi; fi
systemctl enable -q ltc-mtc
systemctl restart ltc-mtc
sleep 1
systemctl --no-pager --lines=5 status ltc-mtc || true
ip=$(hostname -I 2>/dev/null | awk '{print $1}')
echo
echo "Open http://${ip:-<this-pi>}:$PORT/"
[ $REBOOT = 1 ] && echo "Reboot for the serial MIDI port (UART settings changed): sudo reboot"
exit 0
