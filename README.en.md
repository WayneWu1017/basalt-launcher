# basalt-launcher

> **Unofficial.** This project is not affiliated with, endorsed by, or sponsored by the authors of
> Basalt or Strata. "Basalt" is used only to say which program it launches.

[繁體中文說明](README.md)

A small Windows desktop launcher for [Basalt](https://github.com/jesdga95/basalt) (the Blackwell-only local LLM
server forked from [Strata](https://github.com/Niko1221/Strata)). One click starts or stops Basalt; no more
remembering environment variables. It also manages the host, port, API key and Tailscale binding, and embeds
Basalt's own web page in a second window.

## Install

Download `Basalt Launcher_x.y.z_x64-setup.exe` from the [Releases](../../releases) page and run it.

- Installs for the current user only (`%LOCALAPPDATA%\Basalt Launcher`), **no administrator rights needed**.
  Creates Start menu and desktop shortcuts.
- The installer is **not code-signed**, so Windows SmartScreen may warn: choose "More info" → "Run anyway".
- Needs WebView2 (built into Windows 11; the installer downloads it if missing).
- Uninstalling removes the program only. Settings and logs stay in `%APPDATA%\basalt-launcher`
  (the API key file is there too; delete it yourself if you want everything gone).
- Silent install: `setup.exe /S`, optionally `/D=<install path>` (must be the last argument).

## Use

1. On first start the launcher looks for Basalt in the usual places (next to itself, your user folders, the top
   level of each fixed drive and `basalt*` folders). Use **Auto-detect** or **Browse…** if it finds none or
   several. The config file is a menu listing only real Basalt configs.
2. **Who can connect** is a menu: only this computer / everything on the same network / my Tailscale device.
   To expose Basalt beyond this computer, press **Generate new key** first.
3. Press **Start**. The pre-start checks list what blocks it (no key on a non-local address, port in use,
   cannot bind the address, a model file in the config does not exist…) and what only deserves a warning
   (VRAM already in use, Basalt without the effort_end patch…).
4. When ready, Basalt's web page opens in its own window with the key already filled in.
5. Settings save automatically. Rarely used options (environment variables, extra arguments, allowed Host
   names, key file location) are under **Advanced**.
6. **Language** can follow Windows or be set to English / 繁體中文. **Minimise to tray** and **When the window is
   closed** (stop Basalt and quit, or keep running in the tray) are in the Window section.

However the launcher ends (even if it is killed), `basalt.exe` and its child processes end with it (a Windows
Job Object).

## Security

- Binds `127.0.0.1` by default. Binding `0.0.0.0` or a Tailscale address requires an API key; the launcher blocks
  the start otherwise.
- The key lives in a file readable only by the current user and is passed to Basalt as `--api-key-file <path>`;
  it never appears in the settings file, the logs or a child process's command line.
- This is a personal tool, not a security-reviewed product. Check the risk yourself before exposing a server to a
  LAN or tailnet.
- The Basalt window loads Basalt's web page (remote content). It has no access to the launcher's commands.

## Status

Version 0.1. Tested on one machine (Windows 11, RTX 50 series, Basalt v0.7.1). What was tested and what was not
is in [`docs/verification.md`](docs/verification.md) (in Chinese). Not yet tried from another computer on the
LAN or tailnet, or on a machine without WebView2.

## Build

Windows only. Rust 1.100 or newer.

    cargo test              # unit tests and integration tests (the latter start and kill a fake basalt process)
    node tests/ui_lint.js   # static checks for the UI
    cargo build --release

The installer: `cargo install tauri-cli --version "^2" --locked` (once), then `python tools/build_release.py` (the same as `cargo tauri build`, but it strips the builder's user name out of the embedded paths and scans the exe); the result is in
`target\release\bundle\nsis\`. `python tools/gen_licenses.py` regenerates `THIRD-PARTY-LICENSES.md`;
`python tools/make_icon.py` redraws the icon.

## License

MIT, see [LICENSE](LICENSE). The licenses of the Rust crates it is built from are in
[THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md) (also installed next to the program).

Parts were written by a local model (`qwen4-35b-a3b-gsq-rco-iq3_s`) through
[llm-bridge](https://github.com/WayneWu1017/llm-bridge), each reviewed and re-tested by a person, and by Claude.
