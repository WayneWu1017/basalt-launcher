# basalt-launcher

> **Unofficial.** This project is not affiliated with, endorsed by, or sponsored by the authors of
> Basalt or Strata. "Basalt" is used only to say which program it launches.

[繁體中文說明](README.md)

A small Windows desktop launcher for [Basalt](https://github.com/jesdga95/basalt) (the Blackwell-only local LLM
server forked from [Strata](https://github.com/Niko1221/Strata)). One click starts or stops Basalt; no more
remembering environment variables. It also manages the host, port, API key and Tailscale binding, and embeds
Basalt's web page in one of its three tabs.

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
4. When ready, Basalt's web page appears in the first tab (Basalt) with the key already filled in. The second tab is Settings, the third is the console output of the running Basalt (or optionally the log from the previous run).
5. Settings save automatically. Rarely used options (environment variables, extra arguments, allowed Host
   names, key file location) are under **Advanced**.
6. **Language** can follow Windows or be set to English / 繁體中文. **Minimise to tray** and **When the window is
   closed** (stop Basalt and quit, or keep running in the tray) are in the Window section.
7. Closing the window hides it in the tray by default on new installs; quit from the tray menu, which also stops Basalt. The setting can still make closing quit. Existing settings keep their old choice.

However the launcher ends (even if it is killed), `basalt.exe` and its child processes end with it (a Windows
Job Object).

## Updates

The launcher checks for updates at start, every 24 hours, and when you press the 'check for updates' button. A notice shows when GitHub has a newer Basalt release.

One-click update: downloads the Windows zip, checks its SHA-256, unpacks into a NEW folder next to the old one, carries over the user's files (models as hard links, .venv, config files, extra DLLs in bin), runs pip install if requirements.txt changed, runs the optional after-update command ({dir} = new folder), then switches. The old folder is never touched, so you can point the folder setting back to it. If effort_end is on and the new folder has no patch, it does not switch.

The after-update command (for example to re-apply a local patch) is in Settings > Advanced. The updated Basalt is used from its next start.

## New model notice

The launcher checks for new model repositories by the author on Hugging Face, plus new or re-uploaded .basalt files in the repositories your config file uses. The first check only records what exists. A notice only, nothing is downloaded.

## Model loaded on startup

"Load on startup" on the settings tab follows the config (its first model) by default. For another model the launcher starts Basalt with `--lazy` and asks it to load that one once ready; "load nothing" is also an option. The order in the config file is not changed.

## Model library

The lower part of the settings tab lists the author's `.basalt` files on Hugging Face that you have not downloaded. Nothing is fetched until you press Download: it can be cancelled and resumed, the SHA-256 is checked, and an entry is added to `models[]` in the Basalt config (a `*.bak-launcher-*` backup is made first). Basalt picks it up on its next start.

### Version check and update

The author can re-upload a new version under the same file name. The launcher remembers the SHA-256 of what it downloads and marks "New version" once the published one differs; for files from elsewhere, "Check versions" hashes them once (roughly ten seconds to a minute per 10 GB) and keeps the result in the launcher's `hashes.json` until the file changes. "Update" downloads and verifies the new version before it replaces the old one, and leaves the config entry as it is.

### Deleting a model

"Delete" removes the file outright, **not to the Recycle Bin**, and removes its entry from the config (after a backup). When the launcher updates Basalt it carries `models` over with hard links, so one model often has several paths: deleting removes all of them (the confirmation lists them), and updating points them all at the new version. Config files in other folders are not edited.

Both deleting and updating need Basalt to be stopped.

## Network

The launcher contacts api.github.com, github.com and huggingface.co (including the CDN a download is redirected to) for the checks, updates and model downloads; it sends no personal data.

## Security

- Binds `127.0.0.1` by default. Binding `0.0.0.0` or a Tailscale address requires an API key; the launcher blocks
  the start otherwise.
- The key lives in a file readable only by the current user and is passed to Basalt as `--api-key-file <path>`;
  it never appears in the settings file, the logs or a child process's command line.
- This is a personal tool, not a security-reviewed product. Check the risk yourself before exposing a server to a
  LAN or tailnet.
- The Basalt tab loads Basalt's web page (remote content). It has no access to the launcher's commands.

## Status

Version 0.1. Tested on one machine (Windows 11, RTX 50 series, Basalt v0.7.1). What was tested and what was not
is in [`docs/verification.md`](docs/verification.md) (in Chinese). Not yet tried from another computer on the
LAN or tailnet, or on a machine without WebView2.

## Build

Windows only. Rust 1.100 or newer.

    cargo test              # unit tests and integration tests (the latter start and kill a fake basalt process)
    node tests/ui_lint.js   # static checks for the UI
    cargo build --release

UI behaviour tests (tests/ui_behavior.js) need jsdom (not a project dependency); the header comment of the file says how to run it.

The installer: `cargo install tauri-cli --version "^2" --locked` (once), then `python tools/build_release.py` (the same as `cargo tauri build`, but it strips the builder's user name out of the embedded paths and scans the exe); the result is in
`target\release\bundle\nsis\`. `python tools/gen_licenses.py` regenerates `THIRD-PARTY-LICENSES.md`;
`python tools/make_icon.py` redraws the icon.

## License

MIT, see [LICENSE](LICENSE). The licenses of the Rust crates it is built from are in
[THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md) (also installed next to the program).

Parts were written by a local model (`qwen4-35b-a3b-gsq-rco-iq3_s`) through
[llm-bridge](https://github.com/WayneWu1017/llm-bridge), each reviewed and re-tested by a person, and by Claude.
