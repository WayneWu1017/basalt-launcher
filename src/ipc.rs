//! The Tauri commands the control window calls. Names and shapes are the contract with ui/app.js
//! (and with tests/ui_lint.js). Everything that touches the disk or runs a program goes through
//! `spawn_blocking`, because a sync command would run on the main thread and freeze the window.
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Manager, State};

use basalt_launcher::app::{base_url, view_url};
use basalt_launcher::checks::{self, Finding};
use basalt_launcher::health::{self, ModelStatus};
use basalt_launcher::i18n::{self, pick, Lang};
use basalt_launcher::keyfile;
use basalt_launcher::logtail;
use basalt_launcher::net;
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
}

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
        }
    }

    pub fn load_settings(&self) -> Result<Settings, String> {
        settings::load(&self.settings_path)
    }

    fn key(&self, s: &Settings) -> Option<String> {
        keyfile::read_key(std::path::Path::new(&s.key_file)).ok().flatten()
    }
}

/// The language the settings ask for, with `auto` resolved against Windows' display language.
pub fn resolved_lang(s: &Settings) -> Lang {
    i18n::resolve(&s.language, i18n::system_lang())
}

/// Makes the settings take effect for things the page does not draw: the backend's message language, the
/// minimise-to-tray switch, and the texts of the tray and of the control window.
pub fn apply_settings(app: &AppHandle, st: &AppState, s: &Settings) {
    i18n::set_current(resolved_lang(s));
    st.minimize_to_tray.store(s.minimize_to_tray, Ordering::Relaxed);
    if let Some(parts) = st.tray.lock().unwrap().as_ref() {
        let _ = parts.show.set_text(pick("顯示", "Show"));
        let _ = parts.quit.set_text(pick("結束（並停止 Basalt）", "Quit (and stop Basalt)"));
        let _ = parts.icon.set_tooltip(Some(pick("Basalt 啟動器", "Basalt Launcher")));
    }
    if let Some(w) = app.get_webview_window("control") {
        let _ = w.set_title(&pick("Basalt 啟動器", "Basalt Launcher"));
    }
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
        let spec = command::build(&s, st.key(&s).is_some())?;
        st.supervisor.start(spec, base_url(&s), READY_TIMEOUT)?;
        *st.started_with.lock().unwrap() = Some(s);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn stop(state: State<'_, AppState>) -> Result<(), String> {
    let st = state.inner().clone();
    blocking(move || {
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
    patch_present: Option<bool>,
    view_url: String,
}

#[tauri::command]
pub async fn status(state: State<'_, AppState>) -> Result<Status, String> {
    let st = state.inner().clone();
    blocking(move || {
        let run = st.supervisor.state();
        // While something runs, describe what was started, not whatever the file says now.
        let snapshot = if run == RunState::Stopped { None } else { st.started_with.lock().unwrap().clone() };
        let s = match snapshot {
            Some(s) => s,
            None => st.load_settings()?,
        };
        let models = if run == RunState::Ready {
            health::fetch_models(&base_url(&s), st.key(&s).as_deref()).unwrap_or_default()
        } else {
            Vec::new()
        };
        Ok(Status {
            state: run,
            models,
            effort_end_on: s.effort_end,
            patch_present: patch::detect(std::path::Path::new(&s.basalt_dir)),
            view_url: view_url(&s),
        })
    })
    .await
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
    let owner = app.get_webview_window("control");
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
    // 檢查與標記 running 在同一個 lock 裡完成，任何網路工作之前。
    {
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
        // 只有 install、重讀設定、存檔全部成功才算 done；任何失敗都不留 `?` 在執行緒裡。
        let result: Result<PathBuf, String> = update::install(
            &update::InstallRequest {
                old_dir: Path::new(&old_dir),
                release: &release,
                after_update: &after_update,
                need_effort_end,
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
