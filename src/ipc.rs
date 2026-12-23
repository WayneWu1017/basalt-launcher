//! The Tauri commands the control window calls. Names and shapes are the contract with ui/app.js
//! (and with tests/ui_lint.js). Everything that touches the disk or runs a program goes through
//! `spawn_blocking`, because a sync command would run on the main thread and freeze the window.
use std::ffi::OsString;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, State, WebviewBuilder, WebviewUrl};

use basalt_launcher::app::{base_url, key_init_script, may_navigate, view_url};
use basalt_launcher::checks::{self, Finding};
use basalt_launcher::download;
use basalt_launcher::health::{self, ModelStatus};
use basalt_launcher::i18n::{self, pick, Lang};
use basalt_launcher::{hashes, links};
use basalt_launcher::keyfile;
use basalt_launcher::logtail;
use basalt_launcher::models;
use basalt_launcher::modelopts;
use basalt_launcher::net;
use basalt_launcher::portcheck;
use basalt_launcher::news::{self, Snapshot};
use basalt_launcher::patch;
use basalt_launcher::process::{RunState, Supervisor};
use basalt_launcher::settings::{self, Settings};
use basalt_launcher::tailscale::{self, TailscaleState};
use basalt_launcher::update::{self, Release, Step};
use basalt_launcher::{command, discover};

/// How long to wait for /health before giving up on a start. `--lazy` is ready in about two seconds;
/// without it Basalt may prepare the first model before it answers.
const READY_TIMEOUT: Duration = Duration::from_secs(300);

/// 顯示 Basalt 網頁的子 WebView。capability 只給 `control` WebView 權限，它沒有任何指令可用。
const VIEW_LABEL: &str = "basalt";

/// 讀 log 尾巴時最多讀這麼多 bytes。
const LOG_TAIL_BYTES: u64 = 200 * 1024;

/// 抓不到 release 時 `page` 用的地址。
const RELEASES_PAGE: &str = "https://github.com/jesdga95/basalt/releases";

/// 只有這兩個來源的連結可以用檔案總管開啟；其他一律拒絕。
const LINK_PREFIXES: [&str; 2] = [
    "https://github.com/jesdga95/basalt/",
    "https://huggingface.co/",
];

#[derive(Clone)]
pub struct AppState {
    pub supervisor: Supervisor,
    pub settings_path: PathBuf,
    /// The settings of the run in progress. The UI locks the form while running, but the file on
    /// disk could still change; the status shown must describe what was actually started.
    started_with: Arc<Mutex<Option<Settings>>>,
    /// Mirrors `minimize_to_tray` so the window-event handler need not read the file on every resize.
    pub minimize_to_tray: Arc<AtomicBool>,
    /// The tray and its two menu items, kept so their text can follow the language.
    tray: Arc<Mutex<Option<TrayParts>>>,
    /// The last snapshot of the new-model check. `dismiss_news` marks it as seen so the notice goes away.
    news_seen: Arc<Mutex<Option<Snapshot>>>,
    /// Where the update thread reports itself. `None` when nothing runs.
    update_progress: Arc<Mutex<Option<UpdateProgress>>>,
    /// Bumped on every start and stop. The background model-load thread gives itself up when it
    /// changes, so a stale load never touches a run that is not the one it started for.
    load_generation: Arc<AtomicU64>,
    /// Why the model the settings asked for failed to load, if it did.
    load_error: Arc<Mutex<Option<String>>>,
    /// Where the download thread reports itself. Idle by default.
    download_progress: Arc<Mutex<DownloadProgress>>,
    /// Set by `cancel_download`; the download thread stops at the next chunk boundary.
    download_cancel: Arc<AtomicBool>,
    /// The download speed limit in bytes per second (0 = no limit), read by the download thread on
    /// every chunk. `start_download` fills it from the settings, `set_download_limit` and
    /// `save_settings` keep it in step with the file.
    download_limit: Arc<AtomicU64>,
    /// The address the Basalt child webview was created for; its key script is bound to it.
    view_made_for: Arc<Mutex<Option<String>>>,
}

/// 1 MB 是 1024*1024 bytes；`Settings.download_limit_mbs` 換成 bytes／秒用。
const MB: u64 = 1024 * 1024;

pub struct TrayParts {
    pub icon: tauri::tray::TrayIcon,
    pub show: tauri::menu::MenuItem<tauri::Wry>,
    pub quit: tauri::menu::MenuItem<tauri::Wry>,
}

impl AppState {
    pub fn new() -> Self {
        let dir = settings::settings_dir();
        AppState {
            supervisor: Supervisor::new(dir.clone()),
            settings_path: dir.join("settings.json"),
            started_with: Arc::new(Mutex::new(None)),
            minimize_to_tray: Arc::new(AtomicBool::new(false)),
            tray: Arc::new(Mutex::new(None)),
            news_seen: Arc::new(Mutex::new(None)),
            update_progress: Arc::new(Mutex::new(None)),
            load_generation: Arc::new(AtomicU64::new(0)),
            load_error: Arc::new(Mutex::new(None)),
            download_progress: Arc::new(Mutex::new(DownloadProgress::idle())),
            download_cancel: Arc::new(AtomicBool::new(false)),
            download_limit: Arc::new(AtomicU64::new(0)),
            view_made_for: Arc::new(Mutex::new(None)),
        }
    }

    pub fn load_settings(&self) -> Result<Settings, String> {
        settings::load(&self.settings_path)
    }

    /// `<basalt_dir>\<config_file>` and the `models` folder next to it.
    fn paths(s: &Settings) -> (PathBuf, PathBuf) {
        let config_path = Path::new(&s.basalt_dir).join(&s.config_file);
        let models_dir = config_path.parent().unwrap_or(Path::new("")).join("models");
        (config_path, models_dir)
    }

    /// While something runs, the settings it was started with, not whatever the file says now.
    fn settings_of_run(&self, run: &RunState) -> Result<Settings, String> {
        let snapshot = if *run == RunState::Stopped { None } else { self.started_with.lock().unwrap().clone() };
        match snapshot {
            Some(s) => Ok(s),
            None => self.load_settings(),
        }
    }

    fn key(&self, s: &Settings) -> Option<String> {
        keyfile::read_key(std::path::Path::new(&s.key_file)).ok().flatten()
    }
}

/// 雜湊記錄檔的位置（[`hashes`] 用）。
fn hash_cache() -> PathBuf {
    settings::settings_dir().join("hashes.json")
}

/// 下載執行緒的 state 是否算「進行中」：下載、驗證、檢查版本都擋更新與刪除。
fn is_busy(state: &str) -> bool {
    state == "downloading" || state == "verifying" || state == "checking"
}

/// Basalt 是否在跑：本啟動器的 supervisor 是 Starting／Ready，或設定的 host:port 被
/// `basalt.exe`（大小寫不拘）占用（外部啟動的）。
fn basalt_active(st: &AppState, s: &Settings) -> bool {
    match st.supervisor.state() {
        RunState::Starting | RunState::Ready => return true,
        _ => {}
    }
    portcheck::find_owner(&s.host, s.port)
        .is_some_and(|owner| owner.name.eq_ignore_ascii_case("basalt.exe"))
}

/// The language the settings ask for, with `auto` resolved against Windows' display language.
pub fn resolved_lang(s: &Settings) -> Lang {
    i18n::resolve(&s.language, i18n::system_lang())
}

/// 把設定套用到頁面畫不出來的東西：後端的訊息語言、最小化到系統匣、系統匣與控制視窗的文字，
/// 以及下載限速（[`AppState::download_limit`]）。
pub fn apply_settings(app: &AppHandle, st: &AppState, s: &Settings) {
    i18n::set_current(resolved_lang(s));
    st.minimize_to_tray.store(s.minimize_to_tray, Ordering::Relaxed);
    st.download_limit.store(limit_bytes(s), Ordering::Relaxed);
    if let Some(parts) = st.tray.lock().unwrap().as_ref() {
        let _ = parts.show.set_text(pick("顯示", "Show"));
        let _ = parts.quit.set_text(pick("結束（並停止 Basalt）", "Quit (and stop Basalt)"));
        let _ = parts.icon.set_tooltip(Some(pick("Basalt 啟動器", "Basalt Launcher")));
    }
    if let Some(w) = app.get_window("control") {
        let _ = w.set_title(&pick("Basalt 啟動器", "Basalt Launcher"));
    }
}

/// 把設定檔的下載限速換成 [`AppState::download_limit`] 的值（bytes／秒）。
fn limit_bytes(s: &Settings) -> u64 {
    u64::from(s.download_limit_mbs) * MB
}

impl AppState {
    pub fn set_tray(&self, parts: TrayParts) {
        *self.tray.lock().unwrap() = Some(parts);
    }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| format!("{}{e}", pick("內部錯誤：", "Internal error: ")))?
}

#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>) -> Result<Settings, String> {
    let st = state.inner().clone();
    blocking(move || st.load_settings()).await
}

#[tauri::command]
pub async fn save_settings(app: AppHandle, state: State<'_, AppState>, settings: Settings) -> Result<(), String> {
    let st = state.inner().clone();
    let saved = settings.clone();
    blocking(move || {
        let problems = settings::validate(&settings);
        if !problems.is_empty() {
            return Err(problems.join("\n"));
        }
        settings::save(&st.settings_path, &settings)
    })
    .await?;
    apply_settings(&app, state.inner(), &saved);
    Ok(())
}

/// The language the page should draw itself in: `zh-TW` or `en`.
#[tauri::command]
pub async fn ui_language(state: State<'_, AppState>) -> Result<String, String> {
    let st = state.inner().clone();
    blocking(move || Ok(resolved_lang(&st.load_settings()?).code().to_string())).await
}

#[derive(Serialize)]
pub struct KeyStatus {
    present: bool,
}

#[tauri::command]
pub async fn key_status(state: State<'_, AppState>) -> Result<KeyStatus, String> {
    let st = state.inner().clone();
    blocking(move || {
        let s = st.load_settings()?;
        Ok(KeyStatus { present: st.key(&s).is_some() })
    })
    .await
}

#[tauri::command]
pub async fn generate_key(state: State<'_, AppState>) -> Result<(), String> {
    let st = state.inner().clone();
    blocking(move || {
        let s = st.load_settings()?;
        keyfile::write_key(std::path::Path::new(&s.key_file), &keyfile::generate_key())
            .map_err(|e| format!("{}{e}", pick("無法寫入 key 檔：", "Cannot write the key file: ")))
    })
    .await
}

#[tauri::command]
pub async fn set_key(state: State<'_, AppState>, key: String) -> Result<(), String> {
    let st = state.inner().clone();
    blocking(move || {
        let key = key.trim().to_string();
        if key.is_empty() || key.contains('\n') || key.contains('\r') {
            return Err(pick("key 不可為空，也不能含換行", "The key cannot be empty or contain a line break"));
        }
        let s = st.load_settings()?;
        keyfile::write_key(std::path::Path::new(&s.key_file), &key).map_err(|e| format!("{}{e}", pick("無法寫入 key 檔：", "Cannot write the key file: ")))
    })
    .await
}

#[tauri::command]
pub async fn reveal_key(state: State<'_, AppState>) -> Result<Option<String>, String> {
    let st = state.inner().clone();
    blocking(move || {
        let s = st.load_settings()?;
        Ok(st.key(&s))
    })
    .await
}

#[tauri::command]
pub async fn run_checks(state: State<'_, AppState>) -> Result<Vec<Finding>, String> {
    let st = state.inner().clone();
    blocking(move || {
        let s = st.load_settings()?;
        Ok(checks::evaluate(&s, &checks::gather_facts(&s)))
    })
    .await
}

#[tauri::command]
pub async fn detect_tailscale() -> Result<TailscaleState, String> {
    blocking(|| Ok(tailscale::detect())).await
}

#[tauri::command]
pub async fn start(state: State<'_, AppState>) -> Result<(), String> {
    let st = state.inner().clone();
    blocking(move || {
        let s = st.load_settings()?;
        let problems = settings::validate(&s);
        if !problems.is_empty() {
            return Err(problems.join("\n"));
        }
        let findings = checks::evaluate(&s, &checks::gather_facts(&s));
        if checks::has_block(&findings) {
            let lines: Vec<String> = findings
                .iter()
                .filter(|f| f.severity == checks::Severity::Block)
                .map(|f| f.message.clone())
                .collect();
            return Err(lines.join("\n"));
        }
        // 設定讀不到就當空字串；規劃啟動要看 `startup_model` 在不在設定裡。
        let (config_path, _models_dir) = AppState::paths(&s);
        let text = std::fs::read_to_string(&config_path).unwrap_or_default();
        let plan = models::startup_plan(&models::config_models(&text, config_path.parent().unwrap_or(Path::new(""))), &s.startup_model);
        let mut spec = command::build(&s, st.key(&s).is_some())?;
        if plan.lazy && !spec.args.iter().any(|a| a == "--lazy") {
            spec.args.push(OsString::from("--lazy"));
        }
        // 先 bump 世代並清錯誤：新的啟動作廢舊的載入執行緒，UI 也不再看到上次的錯。
        st.load_generation.fetch_add(1, Ordering::SeqCst);
        *st.load_error.lock().unwrap() = None;
        st.supervisor.start(spec, base_url(&s), READY_TIMEOUT)?;
        *st.started_with.lock().unwrap() = Some(s.clone());
        if let Some(name) = plan.load {
            let st_for_load = st.clone();
            let generation = st.load_generation.load(Ordering::SeqCst);
            let base = base_url(&s);
            let key = st.key(&s);
            std::thread::spawn(move || {
                // 等 Basalt 就緒再載入模型；任何時候世代變了就代表又有新的啟動或停止。
                loop {
                    if st_for_load.load_generation.load(Ordering::SeqCst) != generation {
                        return;
                    }
                    match st_for_load.supervisor.state() {
                        RunState::Starting => std::thread::sleep(Duration::from_millis(500)),
                        RunState::Ready => break,
                        _ => return,
                    }
                }
                if st_for_load.load_generation.load(Ordering::SeqCst) != generation {
                    return;
                }
                if let Err(e) = health::load_model(&base, key.as_deref(), &name) {
                    if st_for_load.load_generation.load(Ordering::SeqCst) == generation {
                        *st_for_load.load_error.lock().unwrap() = Some(e);
                    }
                }
            });
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn stop(state: State<'_, AppState>) -> Result<(), String> {
    let st = state.inner().clone();
    blocking(move || {
        // 停止也要 bump：還在等的載入執行緒就此作廢。
        st.load_generation.fetch_add(1, Ordering::SeqCst);
        st.supervisor.stop();
        Ok(())
    })
    .await
}

#[derive(Serialize)]
pub struct Status {
    state: RunState,
    models: Vec<ModelStatus>,
    effort_end_on: bool,
    vision_on: bool,
    idle_unload_min: u32,
    conversation_cache_gib: u32,
    patch_present: Option<bool>,
    view_url: String,
    load_error: Option<String>,
}

#[tauri::command]
pub async fn status(state: State<'_, AppState>) -> Result<Status, String> {
    let st = state.inner().clone();
    blocking(move || {
        let run = st.supervisor.state();
        let s = st.settings_of_run(&run)?;
        let models = if run == RunState::Ready {
            health::fetch_models(&base_url(&s), st.key(&s).as_deref()).unwrap_or_default()
        } else {
            Vec::new()
        };
        Ok(Status {
            state: run,
            models,
            effort_end_on: s.effort_end,
            vision_on: s.vision,
            idle_unload_min: s.idle_unload_min,
            conversation_cache_gib: s.conversation_cache_gib,
            patch_present: patch::detect(std::path::Path::new(&s.basalt_dir)),
            view_url: view_url(&s),
            load_error: st.load_error.lock().unwrap().clone(),
        })
    })
    .await
}

/// Where the Basalt page goes in the control window, in physical pixels.
#[derive(Deserialize)]
pub struct ViewPlace {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    visible: bool,
}

/// The Basalt page is a child webview laid over the control window, not an iframe: Basalt 0.9 and later
/// refuse to be framed by another origin (`frame-ancestors`). `None` closes it. The page only says where
/// it goes; the address and the key are decided here.
#[tauri::command]
pub async fn basalt_view(app: AppHandle, state: State<'_, AppState>, view: Option<ViewPlace>) -> Result<(), String> {
    let fail = |e: tauri::Error| format!("{}{e}", pick("無法顯示 Basalt 頁面：", "Cannot show the Basalt page: "));
    let existing = app.get_webview(VIEW_LABEL);
    let Some(place) = view else {
        return match existing {
            Some(webview) => webview.close().map_err(fail),
            None => Ok(()),
        };
    };
    if !place.visible {
        return match existing {
            Some(webview) => webview.hide().map_err(fail),
            None => Ok(()),
        };
    }
    let st = state.inner().clone();
    let (url, key) = blocking(move || {
        let s = st.settings_of_run(&st.supervisor.state())?;
        Ok((view_url(&s), st.key(&s)))
    })
    .await?;
    let position = PhysicalPosition::new(place.x, place.y);
    let size = PhysicalSize::new(place.width, place.height);
    let made_for = state.view_made_for.lock().unwrap().clone();
    if let Some(webview) = existing {
        if made_for.as_deref() == Some(url.as_str()) {
            webview.set_position(position).map_err(fail)?;
            webview.set_size(size).map_err(fail)?;
            return webview.show().map_err(fail);
        }
        webview.close().map_err(fail)?;
    }
    let address = url.parse().map_err(|e| format!("{}{e}", pick("網址無效：", "Invalid address: ")))?;
    let allowed = url.clone();
    let mut builder = WebviewBuilder::new(VIEW_LABEL, WebviewUrl::External(address))
        // Files dropped on Basalt's chat page must reach the page.
        .disable_drag_drop_handler()
        .on_navigation(move |to| may_navigate(&allowed, to.as_str()));
    if let Some(key) = key {
        builder = builder.initialization_script(key_init_script(&url, &key));
    }
    let window = app
        .get_window("control")
        .ok_or_else(|| pick("找不到控制視窗", "The control window is gone"))?;
    window.add_child(builder, position, size).map_err(fail)?;
    *state.view_made_for.lock().unwrap() = Some(url);
    Ok(())
}

/// Places worth looking at for a Basalt folder: next to the launcher, the user's usual folders, and the
/// top level of every fixed drive (network and removable drives are skipped, a dead one can block for
/// seconds). `find_basalt_dirs` then looks one level into each, and two levels into `basalt*` folders.
fn search_roots() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            roots.push(dir.to_path_buf());
            if let Some(up) = dir.parent() {
                roots.push(up.to_path_buf());
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd);
    }
    if let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        for sub in ["Downloads", "Desktop", "Documents", ""] {
            roots.push(home.join(sub));
        }
    }
    if let Some(p) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        roots.push(p.join("Programs"));
    }
    if let Some(p) = std::env::var_os("ProgramFiles").map(PathBuf::from) {
        roots.push(p);
    }
    roots.extend(fixed_drive_roots());
    // The same folder under two spellings (D:\x and d:\x) must be scanned once.
    let mut seen = std::collections::HashSet::new();
    roots.retain(|r| seen.insert(r.to_string_lossy().to_lowercase()));
    roots
}

fn fixed_drive_roots() -> Vec<PathBuf> {
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    const DRIVE_FIXED: u32 = 3;
    let mask = unsafe { GetLogicalDrives() };
    (0..26u32)
        .filter(|i| mask & (1 << i) != 0)
        .filter_map(|i| {
            let root = format!("{}:\\", (b'A' + i as u8) as char);
            let wide: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
            (unsafe { GetDriveTypeW(PCWSTR(wide.as_ptr())) } == DRIVE_FIXED).then(|| PathBuf::from(root))
        })
        .collect()
}

#[tauri::command]
pub async fn detect_basalt() -> Result<Vec<String>, String> {
    blocking(|| {
        let mut seen = std::collections::HashSet::new();
        Ok(discover::find_basalt_dirs(&search_roots())
            .into_iter()
            .map(|p| p.to_string_lossy().into_owned())
            .filter(|p| seen.insert(p.to_lowercase()))
            .collect())
    })
    .await
}

/// Pasted paths often come wrapped in quotes ("D:\basalt"); accept them.
fn unquote(s: &str) -> &str {
    s.trim().trim_matches('"').trim()
}

#[tauri::command]
pub async fn pick_folder(app: AppHandle, start: String) -> Result<Option<String>, String> {
    let owner = app.get_window("control");
    blocking(move || {
        let mut dialog = rfd::FileDialog::new().set_title(pick("選擇 Basalt 資料夾", "Choose the Basalt folder"));
        let start = unquote(&start);
        if !start.is_empty() && std::path::Path::new(start).is_dir() {
            dialog = dialog.set_directory(start);
        }
        if let Some(w) = owner.as_ref() {
            dialog = dialog.set_parent(w);
        }
        Ok(dialog.pick_folder().map(|p| p.to_string_lossy().into_owned()))
    })
    .await
}

#[tauri::command]
pub async fn list_configs(dir: String) -> Result<Vec<String>, String> {
    blocking(move || Ok(discover::list_configs(std::path::Path::new(unquote(&dir))))).await
}

// ---- 更新與新模型通知 ----

/// 檢查更新與新模型：兩件事各自失敗各自記到 `errors`，不整個回 `Err`。`current` 用
/// `update::current_version`；`page` 是 release 的 `page`，抓不到就用 release 頁的地址。
/// 模型部分讀 `<basalt_dir>\<config_file>`，seen 檔是 `settings_dir()/news.json`，`get` 傳
/// `net::get_text`；回來的 `Snapshot` 記在 `AppState` 給 `dismiss_news` 用。
/// 沒設 `basalt_dir` 就兩者都略過。
#[derive(Serialize)]
pub struct UpdateInfo {
    current: Option<String>,
    latest: Option<String>,
    newer: bool,
    page: String,
    news: news::News,
    errors: Vec<String>,
}

#[tauri::command]
pub async fn check_updates(state: State<'_, AppState>) -> Result<UpdateInfo, String> {
    let st = state.inner().clone();
    blocking(move || {
        let settings = st.load_settings()?;
        let mut errors: Vec<String> = Vec::new();
        // 沒設 basalt_dir：更新與新模型檢查都略過。
        if settings.basalt_dir.trim().is_empty() {
            return Ok(UpdateInfo {
                current: None,
                latest: None,
                newer: false,
                page: RELEASES_PAGE.to_string(),
                news: news::News::default(),
                errors,
            });
        }
        let current = update::current_version(Path::new(&settings.basalt_dir));
        let mut latest = None;
        let mut newer = false;
        let mut page = RELEASES_PAGE.to_string();
        let release: Result<Release, String> = net::get_text(update::LATEST_URL)
            .and_then(|json| update::parse_release(&json));
        match release {
            Ok(release) => {
                if let Some(text) = current.as_deref() {
                    newer = update::is_newer(&release.tag, text);
                }
                if !release.page.is_empty() {
                    page = release.page;
                }
                latest = Some(release.tag);
            }
            Err(e) => errors.push(e),
        }
        let mut news = news::News::default();
        let config_path = Path::new(&settings.basalt_dir).join(&settings.config_file);
        match std::fs::read_to_string(&config_path) {
            Ok(config) => {
                let seen_path = settings::settings_dir().join("news.json");
                match news::check(&config, &seen_path, &net::get_text) {
                    Ok((result, snapshot)) => {
                        news = result;
                        *st.news_seen.lock().unwrap() = Some(snapshot);
                    }
                    Err(e) => errors.push(e),
                }
            }
            Err(e) => errors.push(format!(
                "{}{}: {e}",
                pick("無法讀取設定檔 ", "Failed to read the config file "),
                config_path.display()
            )),
        }
        Ok(UpdateInfo { current, latest, newer, page, news, errors })
    })
    .await
}

/// `start_update` 與 `update_status` 共用：更新執行緒回報的進度。`step` 是
/// `download|verify|extract|carry|requirements|hook` 或空字串；`percent` 是下載百分比
/// （不知道就 `None`）。
#[derive(Serialize, Clone)]
pub struct UpdateProgress {
    state: String,
    step: String,
    percent: Option<u8>,
    message: String,
}

impl UpdateProgress {
    fn running() -> Self {
        UpdateProgress {
            state: "running".to_string(),
            step: String::new(),
            percent: None,
            message: String::new(),
        }
    }
}

fn step_name(step: Step) -> String {
    match step {
        Step::Download => "download".to_string(),
        Step::Verify => "verify".to_string(),
        Step::Extract => "extract".to_string(),
        Step::CarryOver => "carry".to_string(),
        Step::Requirements => "requirements".to_string(),
        Step::Hook => "hook".to_string(),
    }
}

/// 開始更新。已在 `running` → `Err`。重新抓 `LATEST_URL`（不信任前端傳來的東西）；不比目前新 →
/// `Err`。開背景執行緒跑 `update::install`，`need_effort_end = settings.effort_end`，下載百分比用
/// `net::download` 的 progress 更新。成功後**重新讀設定**、只改 `basalt_dir`、存檔，
/// `state="done"`、`message`=新資料夾路徑；失敗 `state="failed"`、`message`=錯誤。
#[tauri::command]
pub async fn start_update(state: State<'_, AppState>) -> Result<(), String> {
    let st = state.inner().clone();
    let st_for_blocking = st.clone();
    // 檢查與標記 running 在同一個 lock 裡完成，任何網路工作之前。下載在跑時不更新。
    {
        let download = state.download_progress.lock().unwrap();
        if is_busy(&download.state) {
            return Err(pick("下載進行中，無法更新", "A download is running; cannot update"));
        }
        let mut guard = state.update_progress.lock().unwrap();
        if guard.as_ref().is_some_and(|p| p.state == "running") {
            return Err(pick("更新已在進行中", "An update is already running"));
        }
        *guard = Some(UpdateProgress::running());
    }
    let result = blocking(move || -> Result<(String, Release, bool, String), String> {
        let st = st_for_blocking;
        let s = st.load_settings()?;
        if s.basalt_dir.trim().is_empty() {
            return Err(pick("尚未設定 Basalt 資料夾", "The Basalt folder is not set yet"));
        }
        // 不信任前端傳來的東西：重新抓 release，並確認真的比較新。
        let release = update::parse_release(&net::get_text(update::LATEST_URL)?)?;
        let current = update::current_version(Path::new(&s.basalt_dir)).ok_or_else(|| {
            pick("無法判斷目前的 Basalt 版本，請確認資料夾內容完整", "Cannot determine the current Basalt version; check that the folder is intact")
        })?;
        if !update::is_newer(&release.tag, &current) {
            return Err(pick("已經是目前最新版本", "Already up to date"));
        }
        Ok((s.basalt_dir, release, s.effort_end, s.after_update))
    })
    .await;
    let (old_dir, release, need_effort_end, after_update) = match result {
        Ok(value) => value,
        Err(e) => {
            // 執行緒還沒開始：把進度清回 idle。
            *state.update_progress.lock().unwrap() = None;
            return Err(e);
        }
    };
    let progress = state.update_progress.clone();
    std::thread::spawn(move || {
        let uv = update::find_uv();
        // 只有 install、重讀設定、存檔全部成功才算 done；任何失敗都不留 `?` 在執行緒裡。
        let result: Result<PathBuf, String> = update::install(
            &update::InstallRequest {
                old_dir: Path::new(&old_dir),
                release: &release,
                after_update: &after_update,
                need_effort_end,
                uv: uv.as_deref(),
            },
            &|url, dest| {
                let progress = progress.clone();
                net::download(url, dest, &move |done, total| {
                    let percent = total
                        .filter(|t| *t > 0)
                        .map(|t| ((done.saturating_mul(100) / t).min(100)) as u8);
                    let mut guard = progress.lock().unwrap();
                    if let Some(p) = guard.as_mut() {
                        p.percent = percent;
                    }
                })
            },
            &|step| {
                let mut guard = progress.lock().unwrap();
                if let Some(p) = guard.as_mut() {
                    p.step = step_name(step);
                    p.percent = None;
                }
            },
        ).and_then(|new_dir| {
            // 重新讀設定、只改 basalt_dir、存檔；其他欄位保持檔案上的樣子。
            let mut updated = st.load_settings()?;
            updated.basalt_dir = new_dir.to_string_lossy().into_owned();
            settings::save(&st.settings_path, &updated)?;
            Ok(new_dir)
        });
        let mut guard = progress.lock().unwrap();
        if let Some(p) = guard.as_mut() {
            p.step = String::new();
            p.percent = None;
            match result {
                Ok(dir) => {
                    p.state = "done".to_string();
                    p.message = dir.to_string_lossy().into_owned();
                }
                Err(e) => {
                    p.state = "failed".to_string();
                    p.message = e;
                }
            }
        }
    });
    Ok(())
}

/// 更新進度。沒在更新時 `state` 是 `idle`。
#[tauri::command]
pub async fn update_status(state: State<'_, AppState>) -> Result<UpdateProgress, String> {
    let guard = state.update_progress.lock().unwrap();
    Ok(match guard.as_ref() {
        Some(p) => p.clone(),
        None => UpdateProgress {
            state: "idle".to_string(),
            step: String::new(),
            percent: None,
            message: String::new(),
        },
    })
}

/// 把上次新模型檢查的 Snapshot 記進 seen 檔（通知就此消失）。
#[tauri::command]
pub async fn dismiss_news(state: State<'_, AppState>) -> Result<(), String> {
    let st = state.inner().clone();
    blocking(move || {
        let snapshot = st.news_seen.lock().unwrap().clone();
        match snapshot {
            Some(snapshot) => news::mark_seen(&settings::settings_dir().join("news.json"), &snapshot),
            None => Ok(()),
        }
    })
    .await
}

/// 用檔案總管開連結。只接受 `https://github.com/jesdga95/basalt/` 或 `https://huggingface.co/`
/// 開頭，其他回 `Err`。
#[tauri::command]
pub async fn open_link(url: String) -> Result<(), String> {
    if !LINK_PREFIXES.iter().any(|p| url.starts_with(p)) {
        return Err(pick("不支援的連結", "Unsupported link"));
    }
    blocking(move || {
        std::process::Command::new("explorer.exe")
            .arg(&url)
            .creation_flags(0x0800_0000)
            .spawn()
            .map_err(|e| format!("{}{e}", pick("無法開啟連結：", "Cannot open the link: ")))?;
        Ok(())
    })
    .await
}

/// Basalt 的 log 尾巴（最後 200 * 1024 bytes）。`previous` 是上一次啟動的
/// `basalt.prev.log`，否則 `basalt.log`。檔案不存在回空字串。
#[tauri::command]
pub async fn read_log(previous: bool) -> Result<String, String> {
    blocking(move || {
        let name = if previous { "basalt.prev.log" } else { "basalt.log" };
        Ok(logtail::read_tail(
            &settings::settings_dir().join(name),
            LOG_TAIL_BYTES,
        ))
    })
    .await
}

// ---- 模型設定與下載 ----

/// 目前設定檔裡列了哪些模型。讀不到設定檔回空清單，不報錯。
#[tauri::command]
pub async fn config_models(state: State<'_, AppState>) -> Result<Vec<models::ConfigModel>, String> {
    let st = state.inner().clone();
    blocking(move || {
        let s = st.load_settings()?;
        let (config_path, _models_dir) = AppState::paths(&s);
        let text = std::fs::read_to_string(&config_path).unwrap_or_default();
        Ok(models::config_models(&text, config_path.parent().unwrap_or(Path::new(""))))
    })
    .await
}

/// 模型庫：各 repo 的檔案、本機狀態、磁碟剩餘空間，以及抓 tree 時的錯誤。
/// `basalt_dir` 沒設就回空清單，不碰網路。
#[derive(Serialize)]
pub struct Library {
    files: Vec<LibraryFile>,
    free_bytes: Option<u64>,
    errors: Vec<String>,
}

#[derive(Serialize)]
pub struct LibraryFile {
    repo: String,
    file: String,
    size: u64,
    state: models::LocalState,
    part_bytes: u64,
    in_config: bool,
    version: models::Version,
}

#[tauri::command]
pub async fn model_library(state: State<'_, AppState>) -> Result<Library, String> {
    let st = state.inner().clone();
    blocking(move || {
        let s = st.load_settings()?;
        if s.basalt_dir.trim().is_empty() {
            return Ok(Library { files: Vec::new(), free_bytes: None, errors: Vec::new() });
        }
        let free = download::free_bytes(Path::new(&s.basalt_dir));
        let (config_path, models_dir) = AppState::paths(&s);
        let text = std::fs::read_to_string(&config_path).unwrap_or_default();
        let in_config: std::collections::HashSet<String> =
            models::config_models(&text, config_path.parent().unwrap_or(Path::new("")))
                .into_iter()
                .map(|m| m.file)
                .collect();
        let (files, errors) = models::fetch_library(&net::get_text);
        let mut files = files
            .into_iter()
            .map(|f| {
                let (state, part_bytes) = models::local_state(&models_dir, &f.file, f.size);
                // 版本：本機檔在且大小相同 → 看雜湊記錄；大小不同 → 有新版；其他 → 查不出來。
                let version = match state {
                    models::LocalState::Present => {
                        models::version_of(hashes::cached(&hash_cache(), &models_dir.join(&f.file)).as_deref(), &f.sha256)
                    }
                    models::LocalState::Different => models::Version::Outdated,
                    _ => models::Version::Unknown,
                };
                LibraryFile {
                    in_config: in_config.contains(&f.file),
                    repo: f.repo,
                    file: f.file,
                    size: f.size,
                    state,
                    part_bytes,
                    version,
                }
            })
            .collect::<Vec<_>>();
        files.sort_by(|a, b| (&a.repo, &a.file).cmp(&(&b.repo, &b.file)));
        Ok(Library { files, free_bytes: free, errors })
    })
    .await
}

/// 下載執行緒回報的進度。`state` 是 `idle|downloading|verifying|done|failed|cancelled`。
#[derive(Serialize, Clone)]
pub struct DownloadProgress {
    state: String,
    file: String,
    done: u64,
    total: u64,
    message: String,
}

impl DownloadProgress {
    fn idle() -> Self {
        DownloadProgress {
            state: "idle".to_string(),
            file: String::new(),
            done: 0,
            total: 0,
            message: String::new(),
        }
    }
}

/// repo 只接受 `jesdga/<名字>`：恰好一個 `/`，其餘字元限 ASCII 英數字與 `-`、`_`、`.`。
fn valid_repo(repo: &str) -> bool {
    if !repo.starts_with("jesdga/") {
        return false;
    }
    let name = &repo["jesdga/".len()..];
    !name.is_empty()
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
}

/// 下載一個模型檔：重新抓 tree 確認檔案在、檢查空間，然後開執行緒下載、驗證、寫進設定檔。
/// 檢查與標記 downloading 在任何網路工作之前的同一個 lock 裡完成；後面的檢查失敗就清回 idle。
/// `?` 不會把狀態留在 downloading。
/// `max_context` 是下載時選的 context 長度（None = 不寫）：下載完成後讀模型檔的上限，
/// 寫進設定檔的值是 `min(選的值, context_length)`；讀不到上限就寫選的值。下載限速用
/// [`AppState::download_limit`]，開始時用設定值重新初始化。
#[tauri::command]
pub async fn start_download(state: State<'_, AppState>, repo: String, file: String, max_context: Option<u64>) -> Result<(), String> {
    let st = state.inner().clone();
    let st_for_blocking = st.clone();
    let s = blocking(move || st.load_settings()).await?;
    if s.basalt_dir.trim().is_empty() {
        return Err(pick("尚未設定 Basalt 資料夾", "The Basalt folder is not set yet"));
    }
    // 下載或更新其一在跑就不開始；檢查與標記在同一個 lock 裡完成。
    {
        let mut guard = state.download_progress.lock().unwrap();
        if is_busy(&guard.state) {
            return Err(pick("已有下載進行中", "A download is already running"));
        }
        if state.update_progress.lock().unwrap().as_ref().is_some_and(|p| p.state == "running") {
            return Err(pick("更新進行中，無法下載模型", "An update is running; cannot download a model"));
        }
        *guard = DownloadProgress { state: "downloading".to_string(), file: file.clone(), ..DownloadProgress::idle() };
        state.download_cancel.store(false, Ordering::SeqCst);
        state.download_limit.store(limit_bytes(&s), Ordering::Relaxed);
    }
    let file_for_blocking = file.clone();
    let repo_for_blocking = repo.clone();
    let result = blocking(move || {
        if !valid_repo(&repo_for_blocking) {
            return Err(pick("不支援的 repo", "Unsupported repository"));
        }
        if !models::is_safe_model_file(&file_for_blocking) {
            return Err(pick("不支援的檔案名稱", "Unsupported file name"));
        }
        let (config_path, models_dir) = AppState::paths(&s);
        // 不信任前端傳來的東西：重新抓 tree，確認檔案真的在。
        let tree = models::parse_remote_tree(&repo_for_blocking, &net::get_text(&news::tree_url(&repo_for_blocking))?)?;
        let remote = tree
            .iter()
            .find(|f| f.file == file_for_blocking)
            .ok_or_else(|| pick("模型庫裡找不到這個檔案", "The file is not in the model library"))?
            .clone();
        let dest = models_dir.join(&file_for_blocking);
        let (state, part) = models::local_state(&models_dir, &file_for_blocking, remote.size);
        // 更新：目標檔已存在，且（大小不同，或記錄的雜湊與遠端不同，大小寫不拘）。
        let replace = dest.exists()
            && (state == models::LocalState::Different
                || (state == models::LocalState::Present
                    && hashes::cached(&hash_cache(), &dest)
                        .is_some_and(|sha| !sha.eq_ignore_ascii_case(&remote.sha256))));
        if replace && basalt_active(&st_for_blocking, &s) {
            return Err(pick("請先停止 Basalt 再更新模型", "Stop Basalt before updating a model"));
        }
        let need_download = state != models::LocalState::Present || replace;
        if need_download {
            std::fs::create_dir_all(&models_dir)
                .map_err(|e| format!("{}{e}", pick("無法建立 models 資料夾：", "Cannot create the models folder: ")))?;
            // Different／Present 的目標只算 .part 檔的大小；free_bytes 回報 None（算不出來）就跳過空間檢查。
            let part = if state == models::LocalState::Different || state == models::LocalState::Present {
                let part = download::part_path(&dest);
                std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0)
            } else {
                part
            };
            if let Some(free) = download::free_bytes(Path::new(&s.basalt_dir)) {
                let need = remote.size.saturating_sub(part) + (1_u64 << 30);
                if free < need {
                    let gb = 1_u64 << 30;
                    return Err(pick(
                        &format!("空間不足：需要 {:.1} GB，剩餘 {:.1} GB", need as f64 / gb as f64, free as f64 / gb as f64),
                        &format!("Not enough space: need {:.1} GB, {:.1} GB free", need as f64 / gb as f64, free as f64 / gb as f64),
                    ));
                }
            }
        }
        // 執行緒只要知道要不要下載（以及是不是更新），以及同 repo 的所有檔案名稱。
        let same_repo: Vec<String> = tree.into_iter().map(|f| f.file).collect();
        Ok((config_path, models_dir, remote, same_repo, need_download, replace))
    })
    .await;
    let (config_path, models_dir, remote, same_repo, need_download, replace) = match result {
        Ok(value) => value,
        Err(e) => {
            // 執行緒還沒開始：把進度清回 idle。
            *state.download_progress.lock().unwrap() = DownloadProgress::idle();
            return Err(e);
        }
    };
    let progress = state.download_progress.clone();
    let cancel = state.download_cancel.clone();
    let limit = state.download_limit.clone();
    progress.lock().unwrap().total = remote.size;
    std::thread::spawn(move || {
        // 下載、重讀設定、寫進設定檔全部收在同一個 Result：任何一步失敗都不留 `?`，
        // 最後一律把 state 寫成 done / cancelled / failed。
        let result: Result<(), String> = (|| {
            // 下載前先記下同一個檔案的其他連結，下載成功後再讓它們改指新檔。
            let dest = models_dir.join(&file);
            let others = if replace { links::other_links(&dest)? } else { Vec::new() };
            if need_download {
                let url = format!("https://huggingface.co/{repo}/resolve/main/{file}");
                let fetcher = net::ranged_fetcher(&url);
                let progress = progress.clone();
                let cancel = cancel.clone();
                let limit = limit.clone();
                download::download(
                    &download::DownloadRequest {
                        dest: &models_dir.join(&file),
                        size: remote.size,
                        sha256: &remote.sha256,
                        chunk: download::CHUNK,
                        retry_delay: Duration::from_secs(5),
                        limit: &move || limit.load(Ordering::Relaxed),
                    },
                    &move |start, end| fetcher(start, end),
                    &move |phase, done| {
                        let mut p = progress.lock().unwrap();
                        p.state = match phase {
                            download::Phase::Downloading => "downloading".to_string(),
                            download::Phase::Verifying => "verifying".to_string(),
                        };
                        p.done = done;
                    },
                    &move || cancel.load(Ordering::SeqCst),
                )
                .map_err(|e| match e {
                    download::DownloadError::Cancelled => String::new(),
                    download::DownloadError::Failed(msg) => msg,
                })?;
                // 下載成功：把其他連結換成指向新檔（舊資料才會清掉），再記下雜湊。記錄寫不進去只是
                // 之後要多按一次「檢查版本」，不能讓整個更新算失敗。
                links::relink(&others, &dest)?;
                let _ = hashes::record(&hash_cache(), &dest, &remote.sha256);
            }
            // 下載完成（或本來就在）：重新讀設定檔，把這個檔加進去。`max_context` 是下載時選的
            // context：讀模型檔的上限，寫 min(選的值, 上限)；讀不到就寫選的值。既有的 entry 不動。
            let chosen = max_context.map(|v| {
                modelopts::read_model_info(&models_dir.join(&file))
                    .and_then(|info| info.context_length)
                    .map(|limit| v.min(limit))
                    .unwrap_or(v)
            });
            let text = std::fs::read_to_string(&config_path).unwrap_or_default();
            match models::add_to_config(&text, &file, &same_repo, chosen) {
                Ok(Some(new)) => {
                    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
                    models::save_config(&config_path, &new, stamp)?;
                }
                Ok(None) => {}
                Err(e) => return Err(e),
            }
            Ok(())
        })();
        let mut p = progress.lock().unwrap();
        match result {
            Ok(()) => {
                p.done = remote.size;
                p.state = "done".to_string();
            }
            Err(msg) if msg.is_empty() => p.state = "cancelled".to_string(),
            Err(msg) => {
                p.state = "failed".to_string();
                p.message = msg;
            }
        }
    });
    Ok(())
}

/// 下載進度。沒在下載時 `state` 是 `idle`。
#[tauri::command]
pub async fn download_status(state: State<'_, AppState>) -> Result<DownloadProgress, String> {
    Ok(state.download_progress.lock().unwrap().clone())
}

/// 請下載執行緒在下一個 chunk 邊界停下。
#[tauri::command]
pub async fn cancel_download(state: State<'_, AppState>) -> Result<(), String> {
    state.download_cancel.store(true, Ordering::SeqCst);
    Ok(())
}

/// 下載限速（MB/s，0 = 不限）：讀設定、改 `download_limit_mbs`、validate、存檔，再更新
/// [`AppState::download_limit`]（下載執行緒每次讀它，限速改變就重新起算）。Basalt 執行中與下載中
/// 都能用。存檔失敗時不改 atomic。
#[tauri::command]
pub async fn set_download_limit(state: State<'_, AppState>, mbps: u32) -> Result<(), String> {
    let st = state.inner().clone();
    blocking(move || {
        let mut s = st.load_settings()?;
        s.download_limit_mbs = mbps;
        let problems = settings::validate(&s);
        if !problems.is_empty() {
            return Err(problems.join("\n"));
        }
        settings::save(&st.settings_path, &s)?;
        st.download_limit.store(limit_bytes(&s), Ordering::Relaxed);
        Ok(())
    })
    .await
}

/// 檢查版本：models 資料夾裡檔名過 [`models::is_safe_model_file`]、又沒有雜湊記錄的檔案，
/// 開執行緒逐一算 [`download::file_sha256`] 並 [`hashes::record`]。進度沿用 `DownloadProgress`，
/// `state` 是 `"checking"`（file／done／total 是目前那個檔），結束寫成 `done`／`cancelled`／`failed`。
/// 檢查與標記 checking 在任何工作之前的同一個 lock 裡完成；`basalt_dir` 沒設就清回 idle 並回 `Err`。
#[tauri::command]
pub async fn check_versions(state: State<'_, AppState>) -> Result<(), String> {
    let st = state.inner().clone();
    // 下載或更新其一在跑就不開始；檢查與標記在同一個 lock 裡完成。
    {
        let mut guard = state.download_progress.lock().unwrap();
        if is_busy(&guard.state) {
            return Err(pick("已有下載或檢查進行中", "A download or check is already running"));
        }
        if state.update_progress.lock().unwrap().as_ref().is_some_and(|p| p.state == "running") {
            return Err(pick("更新進行中，無法檢查版本", "An update is running; cannot check versions"));
        }
        *guard = DownloadProgress { state: "checking".to_string(), ..DownloadProgress::idle() };
        state.download_cancel.store(false, Ordering::SeqCst);
    }
    // 已經標成 checking：之後任何一步失敗都要清回 idle。
    let s = match blocking(move || st.load_settings()).await {
        Ok(s) if !s.basalt_dir.trim().is_empty() => s,
        other => {
            *state.download_progress.lock().unwrap() = DownloadProgress::idle();
            return Err(other.err().unwrap_or_else(|| pick("尚未設定 Basalt 資料夾", "The Basalt folder is not set yet")));
        }
    };
    let (_config_path, models_dir) = AppState::paths(&s);
    let progress = state.download_progress.clone();
    let cancel = state.download_cancel.clone();
    std::thread::spawn(move || {
        // 任何一步失敗都不留 `?`，最後一律把 state 寫成 done / cancelled / failed。
        let result: Result<(), String> = (|| {
            let entries = std::fs::read_dir(&models_dir)
                .map_err(|e| format!("{}{e}", pick("無法讀取 models 資料夾：", "Cannot read the models folder: ")))?;
            for entry in entries {
                let entry = entry.map_err(|e| format!("{}{e}", pick("無法讀取 models 資料夾：", "Cannot read the models folder: ")))?;
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().into_owned();
                if !models::is_safe_model_file(&name) {
                    continue;
                }
                // 已有記錄（大小與 mtime 相同）就跳過。
                if hashes::cached(&hash_cache(), &path).is_some() {
                    continue;
                }
                {
                    let mut p = progress.lock().unwrap();
                    p.file = name.clone();
                    p.total = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                    p.done = 0;
                }
                let sha = download::file_sha256(
                    &path,
                    &|done| {
                        let mut p = progress.lock().unwrap();
                        p.done = done;
                    },
                    &|| cancel.load(Ordering::SeqCst),
                )
                .map_err(|e| match e {
                    download::DownloadError::Cancelled => String::new(),
                    download::DownloadError::Failed(msg) => msg,
                })?;
                hashes::record(&hash_cache(), &path, &sha)?;
            }
            Ok(())
        })();
        let mut p = progress.lock().unwrap();
        match result {
            Ok(()) => {
                p.file = String::new();
                p.state = "done".to_string();
            }
            Err(msg) if msg.is_empty() => p.state = "cancelled".to_string(),
            Err(msg) => {
                p.state = "failed".to_string();
                p.message = msg;
            }
        }
    });
    Ok(())
}

// ---- 刪除模型 ----

/// 設定檔 models[] 裡檔名等於 `file` 的 entry 的 path；沒有就 `models_dir/file`。
fn model_path(config_path: &Path, models_dir: &Path, file: &str) -> PathBuf {
    let text = std::fs::read_to_string(config_path).unwrap_or_default();
    let config_dir = config_path.parent().unwrap_or(Path::new(""));
    models::config_models(&text, config_dir)
        .into_iter()
        .find(|m| m.file == file)
        .map(|m| m.path)
        .unwrap_or_else(|| models_dir.join(file))
}

/// 刪除前的資訊：檔案大小（不存在為 0）、同一個檔案的其他連結（完整路徑）、Basalt 是否在跑。
#[derive(Serialize)]
pub struct DeleteInfo {
    size: u64,
    other_links: Vec<String>,
    running: bool,
}

#[tauri::command]
pub async fn delete_info(state: State<'_, AppState>, file: String) -> Result<DeleteInfo, String> {
    let st = state.inner().clone();
    blocking(move || {
        if !models::is_safe_model_file(&file) {
            return Err(pick("不支援的檔案名稱", "Unsupported file name"));
        }
        let s = st.load_settings()?;
        let (config_path, models_dir) = AppState::paths(&s);
        let path = model_path(&config_path, &models_dir, &file);
        // 檔案不在：大小 0、沒有連結，仍然回報 Basalt 是否在跑。
        let (size, other_links) = if path.exists() {
            let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            let other_links = links::other_links(&path)?
                .into_iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
            (size, other_links)
        } else {
            (0, Vec::new())
        };
        Ok(DeleteInfo { size, other_links, running: basalt_active(&st, &s) })
    })
    .await
}

/// 刪除後空出的空間。
#[derive(Serialize)]
pub struct Deleted {
    freed: u64,
}

/// 刪除一個模型檔：檔名要過 [`models::is_safe_model_file`]；下載／檢查／更新進行中就拒絕；
/// Basalt 在跑就拒絕（要先停 Basalt）。檔案在就刪除它與所有硬連結、順手刪 `<path>.part`；
/// 再把設定檔裡該檔名的 entry 移除；`startup_model` 是被移除的 alias 就改回 "" 存檔。
/// 整個過程持有 `download_progress` 與 `update_progress` 的 lock（順序同 `start_update`）。
#[tauri::command]
pub async fn delete_model(state: State<'_, AppState>, file: String) -> Result<Deleted, String> {
    let st = state.inner().clone();
    blocking(move || {
        if !models::is_safe_model_file(&file) {
            return Err(pick("不支援的檔案名稱", "Unsupported file name"));
        }
        // 兩個 lock 一路拿到做完，刪除途中不會有下載或更新插進來。
        let download = st.download_progress.lock().unwrap();
        if is_busy(&download.state) {
            return Err(pick("下載或檢查進行中，無法刪除", "A download or check is running; cannot delete"));
        }
        let update = st.update_progress.lock().unwrap();
        if update.as_ref().is_some_and(|p| p.state == "running") {
            return Err(pick("更新進行中，無法刪除模型", "An update is running; cannot delete a model"));
        }
        let s = st.load_settings()?;
        if basalt_active(&st, &s) {
            return Err(pick("請先停止 Basalt", "Stop Basalt first"));
        }
        let (config_path, models_dir) = AppState::paths(&s);
        let path = model_path(&config_path, &models_dir, &file);
        // 檔案在：先記大小，再刪它與所有硬連結。
        let freed = if path.exists() {
            let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            links::remove_file_and_links(&path)?;
            size
        } else {
            0
        };
        // 沒下載完的部分檔一起清掉。
        let part = download::part_path(&path);
        if part.exists() {
            std::fs::remove_file(&part)
                .map_err(|e| format!("{}{}: {e}", pick("無法刪除 ", "Failed to delete "), part.display()))?;
        }
        // 設定檔：移除所有檔名等於 file 的 entry；startup_model 是被移除的 alias 就改回 ""。
        let text = std::fs::read_to_string(&config_path).unwrap_or_default();
        if let Some((new_text, removed)) = models::remove_from_config(&text, &file)? {
            let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
            models::save_config(&config_path, &new_text, stamp)?;
            if removed.contains(&s.startup_model) {
                let mut updated = st.load_settings()?;
                updated.startup_model = String::new();
                settings::save(&st.settings_path, &updated)?;
            }
        }
        drop(update);
        drop(download);
        Ok(Deleted { freed })
    })
    .await
}

// ---- 模型選項 ----

/// 設定檔裡 models[] 第 `index` 個 entry：檔名要等於 `file`，index 也要對得上；
/// 沒有就 Err。回 (設定檔路徑, entry)。
fn find_config_entry(st: &AppState, index: usize, file: &str) -> Result<(PathBuf, models::ConfigModel), String> {
    let s = st.load_settings()?;
    let (config_path, _models_dir) = AppState::paths(&s);
    let config_dir = config_path.parent().unwrap_or(Path::new(""));
    let text = std::fs::read_to_string(&config_path).unwrap_or_default();
    match models::config_models(&text, config_dir).into_iter().find(|m| m.index == index && m.file == file) {
        Some(entry) => Ok((config_path, entry)),
        None => Err(pick("設定檔已變更，請重新整理後再試", "The config changed; refresh and try again")),
    }
}

/// 模型選項對話框要的資訊：自己的與繼承的選項、context 長度、可用的 kv 格式、
/// 支不支持 max-running、extra_args 裡已設的旗標。
#[derive(Serialize)]
pub struct ModelOptionsView {
    own: modelopts::Options,
    inherited: modelopts::Options,
    context_length: Option<u64>,
    kv_choices: Vec<String>,
    max_running_supported: bool,
    overridden: Vec<String>,
}

/// 讀取 models[] 第 `index` 個 entry（檔名要等於 `file`）的模型選項。
#[tauri::command]
pub async fn model_options(state: State<'_, AppState>, index: usize, file: String) -> Result<ModelOptionsView, String> {
    let st = state.inner().clone();
    blocking(move || {
        let (_config_path, entry) = find_config_entry(&st, index, &file)?;
        let s = st.load_settings()?;
        let text = std::fs::read_to_string(AppState::paths(&s).0).unwrap_or_default();
        let info = modelopts::read_model_info(&entry.path);
        let (own, inherited) = modelopts::entry_options(&text, index).unwrap_or_default();
        let arch = info.as_ref().and_then(|i| i.arch.as_deref()).unwrap_or("");
        Ok(ModelOptionsView {
            own,
            inherited,
            context_length: info.as_ref().and_then(|i| i.context_length),
            kv_choices: modelopts::kv_choices(arch).iter().map(|s| s.to_string()).collect(),
            max_running_supported: !arch.is_empty() && modelopts::supports_max_running(arch),
            overridden: modelopts::overridden_flags(&s.extra_args),
        })
    })
    .await
}

/// 把 models[] 第 `index` 個 entry（檔名要等於 `file`）的選項改成 `options` 並寫回設定檔。
/// 下載／檢查／更新進行中就拒絕（Basalt 在跑不擋）。與目前相同就不寫檔。
/// 整個過程持有 `download_progress` 與 `update_progress` 的 lock（順序同 `delete_model`）。
#[tauri::command]
pub async fn set_model_options(
    state: State<'_, AppState>,
    index: usize,
    file: String,
    options: modelopts::Options,
) -> Result<(), String> {
    let st = state.inner().clone();
    blocking(move || {
        // 兩個 lock 一路拿到做完。
        let download = st.download_progress.lock().unwrap();
        if is_busy(&download.state) {
            return Err(pick("下載或檢查進行中，無法修改模型選項", "A download or check is running; cannot change model options"));
        }
        let update = st.update_progress.lock().unwrap();
        if update.as_ref().is_some_and(|p| p.state == "running") {
            return Err(pick("更新進行中，無法修改模型選項", "An update is running; cannot change model options"));
        }
        let (config_path, entry) = find_config_entry(&st, index, &file)?;
        let text = std::fs::read_to_string(&config_path).unwrap_or_default();
        let info = modelopts::read_model_info(&entry.path);
        let (own, _inherited) = modelopts::entry_options(&text, index).unwrap_or_default();
        if options == own {
            return Ok(());
        }
        modelopts::check_options(info.as_ref(), &own, &options)?;
        let new_text = modelopts::set_entry_options(&text, index, &file, &options)?;
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        models::save_config(&config_path, &new_text, stamp)?;
        drop(update);
        drop(download);
        Ok(())
    })
    .await
}
