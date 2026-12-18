#!/bin/bash
# Builds ltc-mtc on this machine (a Raspberry Pi) and installs it as a systemd service.
# Usage: deploy/install.sh [--port N] [--no-build]
#   run from the source directory; asks for sudo.
#   --port N     web interface port (default 8088)
#   --no-build   install target/release/ltc-mtc as it is
set -euo pipefail
cd "$(dirname "$0")/.."

PORT=8088
BUILD=1
while [ $# -gt 0 ]; do
  case "$1" in
    --port) PORT=$2; shift 2;;
    --no-build) BUILD=0; shift;;
    *) echo "unknown option $1" >&2; exit 1;;
  esac
done
# Another program on the port? (Not ltc-mtc itself, which is replaced below.)
if ss -ltnH "sport = :$PORT" 2>/dev/null | grep -q . && ! systemctl is-active -q ltc-mtc 2>/dev/null; then
  echo "Port $PORT is already in use:" >&2
  ss -ltnH "sport = :$PORT" >&2
  echo "Choose another one with --port N." >&2
  exit 1
fi

if [ $BUILD = 1 ]; then
  [ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
  # What the build needs from apt: a C compiler (Rust links with cc), the ALSA headers with
  # pkg-config, curl for rustup.
  PKGS=""
  command -v cc >/dev/null || PKGS="$PKGS gcc libc6-dev"
  pkg-config --exists alsa 2>/dev/null || PKGS="$PKGS libasound2-dev pkg-config"
  command -v cargo >/dev/null || command -v curl >/dev/null || PKGS="$PKGS curl"
  if [ -n "$PKGS" ]; then
    echo "Installing$PKGS"
    sudo apt-get update -qq
    sudo DEBIAN_FRONTEND=noninteractive apt-get install -y$PKGS
  fi
  if ! command -v cargo >/dev/null; then
    echo "Installing Rust (rustup, for this user)"
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
    . "$HOME/.cargo/env"
  fi
  # -j2 keeps a 1 GB Pi 3 out of swap.
  nice cargo build --release -j2
fi

sudo install -m 755 target/release/ltc-mtc /usr/local/bin/ltc-mtc
# Groups for the buttons: keyboards (input), GPIO buttons (gpio), Stream Deck (plugdev);
# only those the system has, or the service would not start.
GRPS=audio
for g in input gpio plugdev; do getent group $g >/dev/null && GRPS="$GRPS $g"; done
sed -e "s/--listen 0.0.0.0:8088/--listen 0.0.0.0:$PORT/" -e "s/^SupplementaryGroups=audio$/SupplementaryGroups=$GRPS/" \
  deploy/ltc-mtc.service | sudo tee /etc/systemd/system/ltc-mtc.service >/dev/null
# Stream Deck access (hidraw to the group plugdev).
sudo install -m 644 deploy/50-ltc-mtc-streamdeck.rules /etc/udev/rules.d/
sudo udevadm control --reload
sudo udevadm trigger --subsystem-match=hidraw
# A deck plugged in before the rule existed may carry a desktop-seat ACL whose group entry
# predates the rule (the trigger only changes the mask): give the group its access there too.
sleep 1
for d in /sys/class/hidraw/hidraw*; do
  [ -e "$d" ] && grep -qi "HID_ID=0003:00000FD9" "$d/device/uevent" 2>/dev/null \
    && command -v setfacl >/dev/null && sudo setfacl -m g::rw "/dev/$(basename "$d")"
done
sudo modprobe snd-seq 2>/dev/null || true
grep -qx snd-seq /etc/modules 2>/dev/null || echo snd-seq | sudo tee -a /etc/modules >/dev/null
sudo systemctl daemon-reload
sudo systemctl enable ltc-mtc
sudo systemctl restart ltc-mtc
sleep 1
systemctl --no-pager --lines=5 status ltc-mtc || true
ip=$(hostname -I 2>/dev/null | awk '{print $1}')
echo
echo "Open http://${ip:-<this-pi>}:$PORT/"
