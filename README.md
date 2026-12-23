# basalt-launcher

> **Unofficial.** This project is not affiliated with, endorsed by, or sponsored by the authors of
> Basalt or Strata. "Basalt" is used only to say which program it launches.

[繁體中文說明](README.zh-TW.md)

A Windows desktop launcher for [Basalt](https://github.com/jesdga95/basalt) (the Blackwell-only local LLM
server forked from [Strata](https://github.com/Niko1221/Strata)). Start and stop Basalt with one click, no
environment variables to remember; connection settings, model downloads and model versions live in the same window.

![Basalt tab: use Basalt's web page right inside the window](docs/images/en-basalt.png)

## Features

- One-click start and stop, with checks for the problems that would make a start fail
- Basalt's web page embedded in the window, with the API key filled in
- Host, port, API key and Tailscale settings, saved automatically
- Model library: download, update and delete models, and set each model's context length and KV format
- Free VRAM when idle and keep conversations cached in RAM
- Notices for new Basalt releases and new models from the author; one-click Basalt update
- Traditional Chinese and English, minimises to the tray

## Install

You need Windows, an NVIDIA Blackwell GPU that can run Basalt, and your own copy of Basalt.

Download `Basalt-Launcher_x.y.z_x64-setup.exe` from [Releases](../../releases/latest) and run it.

- Installs for the current user only (`%LOCALAPPDATA%\Basalt Launcher`), **no administrator rights needed**.
  Creates Start menu and desktop shortcuts.
- The installer is **not code-signed**, so Windows SmartScreen may warn: choose "More info" → "Run anyway".
- Needs WebView2 (built into Windows 11; the installer downloads it if missing).
- Uninstalling removes the program only. Settings, logs and the API key file stay in `%APPDATA%\basalt-launcher`;
  delete that folder yourself if you want everything gone.
- Silent install: `setup.exe /S`, optionally `/D=<install path>` (must be the last argument).

The launcher does not update itself. To upgrade, run the newer installer over the old one; settings are kept.

## Use

![Settings tab: pre-start checks, model status, Basalt folder and the model loaded on startup](docs/images/en-settings.png)

1. On first start the launcher looks for Basalt in the usual places. Use **Detect** or **Browse…** if it finds
   none or several. The config file menu lists only real Basalt configs.
2. **Who can connect**: only this computer / everything on the same network / my Tailscale device. To expose Basalt
   beyond this computer, press **Generate new key** first.
3. Press **Start**. The pre-start checks list what blocks it (no key on a non-local address, port in use, a model
   file in the config does not exist…) and what only deserves a warning (VRAM already in use and so on).
4. When ready, use the web page in the **Basalt** tab; the **Log** tab shows the console output of this run or the
   previous one.

To let models read images, turn on **Let models read images (vision)** under Model behaviour (off by default).
It starts Basalt with `--vision dynamic`, which takes no VRAM at rest. It applies to every model in the config,
and a model file without a vision encoder will not load while it is on. If Basalt is running, restart it for the
change to take effect.

Under **Memory and VRAM** (both off at 0; they apply at the next start of Basalt):

- **Idle unload (minutes)**: unload the model after this long without requests, which frees the VRAM. The next request
  loads it again. Unloading also drops the conversations cached in RAM.
- **Conversation cache (GB)**: RAM for keeping several conversations, so switching between agents or chats does not
  make Basalt read a long prompt again.

Rarely used options (environment variables, extra arguments) are under **Advanced**. On new installs closing the
window keeps the launcher in the tray; the Window section can make closing stop Basalt and quit instead. However
the launcher ends (even if it is killed), Basalt and its child processes end with it.

## Managing models

![Model library: version state, update and delete for downloaded models, and models not yet downloaded](docs/images/en-library.png)

- **Download**: lists the author's `.basalt` files on Hugging Face that you do not have. Downloads can be cancelled
  and resumed, the SHA-256 is checked, and the model is added to the Basalt config (backed up first). The download
  question asks for the model's context length (131,072 by default; the value is capped at what the model file
  supports). **Download speed limit (MB/s)** next to the library caps how fast models are fetched (10 by default,
  0 = no limit) and can be changed while a download runs; the Basalt update itself is not limited.
- **Models table**: while Basalt is ready, the table at the top of the Settings tab lists the models Basalt knows,
  their settings (context, KV, requests at once; values that are not set are marked as the default) and an **Options**
  button that opens the same dialog as the one in the model library.
- **Versions and updates**: the author can re-upload a new version under the same file name. The launcher remembers
  the SHA-256 of what it downloads and marks "New version" once the published one differs; for files from elsewhere,
  **Check versions** hashes them once (roughly ten seconds to a minute per 10 GB). **Update** downloads and verifies
  the new file before it replaces the old one.
- **Delete**: removes the file outright, **not to the Recycle Bin**, and removes its config entry (after a backup).
  A model can have several hard-linked paths (common after the launcher updates Basalt); the confirmation lists them
  and all are deleted, which is what actually frees the space. Config files in other folders are not edited.
- **Load on startup**: the config's first model by default, another model of your choice, or nothing.
- **Options**: context length, KV format and requests at once, per model. Only the choices the model file supports are
  listed, and **Not set** leaves Basalt's default (a context of 8,192). Saved to the Basalt config (backed up first)
  and applied at the next start. A newly downloaded model gets the context you picked at download time and nothing
  else, so check this after downloading one. More
  context, or more requests at once, takes more VRAM.

Stop Basalt before updating or deleting a model.

## Updating Basalt

The launcher checks for a newer Basalt at start, every 24 hours, and when you press **Check for updates**.

One-click update downloads the Windows zip, checks its SHA-256, unpacks it into a **new folder** next to the old
one, carries over models (as hard links, no extra space), `.venv`, config files and extra DLLs in `bin`, brings the
`.venv` packages in line with the new Basalt (pip for a release that ships `requirements.txt`; otherwise `uv sync` when
`uv.lock` changed, or pip with the pins in `pyproject.toml` if uv is not found), then switches. Basalt 0.11 refuses to
start when its packages do not match `uv.lock`, so this step matters. **The old folder is left untouched**, so going
back is just a matter of changing the folder setting.

Anything that has to be redone after an update (for example re-applying a local patch) goes in **Settings >
Advanced > after-update command**, where `{dir}` is the new folder. If effort_end is on and the new folder has no
patch, the launcher does not switch.

## Network and security

- The launcher contacts api.github.com, github.com and huggingface.co (including the CDN a download is redirected
  to) only for update checks, model notices and downloads; **it sends no personal data**.
- **Binds `127.0.0.1` by default.** Binding `0.0.0.0` or a Tailscale address requires an API key.
- The key lives in a file readable only by the current user and is passed to Basalt as `--api-key-file <path>`;
  it never appears in the settings file, the logs or a process command line.
- The Basalt tab loads Basalt's own web page, which cannot call the launcher's commands.
- This project has not been security-reviewed. Check the risk yourself before exposing a server to a LAN or tailnet.

## Build from source

Windows only. Rust 1.100 or newer.

    cargo build --release   # target\release\basalt-launcher.exe
    cargo test              # unit and integration tests
    node tests/ui_lint.js   # static checks for the UI

The UI behaviour test `tests/ui_behavior.js` needs jsdom; its header comment says how to run it.

For the installer: `cargo install tauri-cli --version "^2" --locked`, then `python tools/build_release.py` (it
strips the builder's user name out of the paths embedded in the exe). The result is in
`target\release\bundle\nsis\`.

## License

MIT, see [LICENSE](LICENSE). The license texts of the Rust crates used are in
[THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md) (also installed next to the program). Most dependencies are MIT
or Apache-2.0; a few are MPL-2.0.
