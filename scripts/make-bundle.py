#!/usr/bin/env python3
"""Cross-builds ltc-mtc for the Raspberry Pi (arm64 and armhf) and packs an install bundle:
ltc-mtc-<variant>-<version>.tar.gz with the binaries, deploy/pi-install.sh as install.sh and
the service files. On the Pi: tar xzf it, then sudo ./install.sh (see deploy/pi-install.sh).

usage: make-bundle.py --cross CROSS.toml [--target-dir DIR] [--out DIR]
  run from the source directory. CROSS.toml is a cargo config with, per target, the linker
  (gcc for aarch64-linux-gnu / arm-linux-gnueabihf; the binaries must not need more than
  glibc 2.34, which Raspberry Pi OS Bookworm has) and an override for the
  `alsa` link (rustc-link-lib = ["asound"], rustc-link-search = a dir with libasound.so for
  that architecture), since cross builds have no pkg-config.
"""
import argparse
import io
import os
import subprocess
import tarfile
import time

TARGETS = {"arm64": "aarch64-unknown-linux-gnu", "armhf": "armv7-unknown-linux-gnueabihf"}
DEPLOY = ["ltc-mtc.service", "50-ltc-mtc-streamdeck.rules", "serial-midi.service"]


def git(*a):
    return subprocess.run(["git", *a], capture_output=True, text=True, check=True).stdout.strip()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--cross", required=True)
    ap.add_argument("--target-dir", default="target")
    ap.add_argument("--out", default=".")
    o = ap.parse_args()

    version = next(l.split('"')[1] for l in open("Cargo.toml") if l.startswith("version"))
    branch = git("rev-parse", "--abbrev-ref", "HEAD")
    variant = "midi-only" if branch == "midi-only" else "ltc-mtc"
    commit = git("rev-parse", "--short", "HEAD") + ("+dirty" if git("status", "--porcelain", "--untracked-files=no") else "")
    name = f"ltc-mtc-{variant}-{version}" if variant != "ltc-mtc" else f"ltc-mtc-{version}"

    for t in TARGETS.values():
        subprocess.run(["cargo", "build", "--release", "--target", t, "--config", o.cross,
                        "--target-dir", o.target_dir], check=True)

    now = int(time.time())

    def add(tf, path, data, mode):
        ti = tarfile.TarInfo(f"{name}/{path}")
        ti.size, ti.mode, ti.mtime = len(data), mode, now
        tf.addfile(ti, io.BytesIO(data))

    def text(p):
        return open(p, "rb").read().replace(b"\r\n", b"\n")

    out = os.path.join(o.out, name + ".tar.gz")
    with tarfile.open(out, "w:gz") as tf:
        add(tf, "VERSION", f"{name} ({branch} {commit}, built {time.strftime('%Y-%m-%d', time.gmtime(now))})\n".encode(), 0o644)
        add(tf, "install.sh", text("deploy/pi-install.sh"), 0o755)
        add(tf, "README.md", text("README.md"), 0o644)
        for f in DEPLOY:
            add(tf, f"deploy/{f}", text(f"deploy/{f}"), 0o644)
        for arch, t in TARGETS.items():
            for b in ["ltc-mtc", "serial-midi"]:
                add(tf, f"bin/{arch}/{b}", open(os.path.join(o.target_dir, t, "release", b), "rb").read(), 0o755)
    print(out)


if __name__ == "__main__":
    main()
