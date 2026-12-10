"""Builds the installer without the builder's paths in it.

    python tools/build_release.py          # needs tauri-cli: cargo install tauri-cli --version "^2" --locked

A Rust release build embeds the source path of every panic site (the cargo registry folder under the user
profile), so the Windows user name would travel inside the exe. This script builds with --remap-path-prefix for
the cargo home, the rustup home, this folder and the user profile, then scans the exe and fails if the user name
(or the profile path) is still in it, in ASCII or UTF-16.
"""
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
HOME = Path.home()


def main():
    cargo_home = Path(os.environ.get("CARGO_HOME") or HOME / ".cargo")
    rustup_home = Path(os.environ.get("RUSTUP_HOME") or HOME / ".rustup")
    flags = [f"--remap-path-prefix={cargo_home}=cargo-home", f"--remap-path-prefix={rustup_home}=rustup-home",
             f"--remap-path-prefix={ROOT}=src-root", f"--remap-path-prefix={HOME}=~"]
    env = dict(os.environ)
    # Paths may contain spaces, so use the encoded form (flags separated by 0x1f) instead of RUSTFLAGS.
    previous = env.get("CARGO_ENCODED_RUSTFLAGS", "")
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(([previous] if previous else []) + flags)
    subprocess.run(["cargo", "tauri", "build"], cwd=ROOT, env=env, check=True)

    release = Path(os.environ.get("CARGO_TARGET_DIR") or ROOT / "target").resolve() / "release"
    exe = (release / "basalt-launcher.exe").read_bytes()
    needles = {str(HOME): "the user profile path", HOME.name: "the user name"}
    bad = []
    for text, what in needles.items():
        for label, raw in (("ascii", text.encode("utf-8")), ("utf-16", text.encode("utf-16-le"))):
            n = exe.count(raw)
            if n:
                bad.append(f"{what} found {n} times ({label})")
    if bad:
        sys.exit("The exe still contains the builder's identity: " + "; ".join(bad))
    print("scan ok: neither the user name nor the profile path is in the exe")
    for f in sorted((release / "bundle" / "nsis").glob("*-setup.exe")):
        print("installer:", f)


if __name__ == "__main__":
    main()
