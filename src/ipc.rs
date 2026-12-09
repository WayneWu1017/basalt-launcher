//! The Tauri commands the control window calls. Names and shapes are the contract with ui/app.js
//! (and with tests/ui_lint.js). Everything that touches the disk or runs a program goes through
//! `spawn_blocking`, because a sync command would run on the main thread and freeze the window.
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Manager, State, WebviewUrl, WebviewWindowBuilder};

use basalt_launcher::app::{base_url, key_init_script, view_url};
use basalt_launcher::checks::{self, Finding};
use basalt_launcher::health::{self, ModelStatus};
use basalt_launcher::keyfile;
use basalt_launcher::patch;
use basalt_launcher::process::{RunState, Supervisor};
use basalt_launcher::settings::{self, Settings};
use basalt_launcher::tailscale::{self, TailscaleState};
use basalt_launcher::command;
use basalt_launcher::discover;
use basalt_launcher::i18n::{self, pick, Lang};

/// How long to wait for /health before giving up on a start. `--lazy` is ready in about two seconds;
/// without it Basalt may prepare the first model before it answers.
const READY_TIMEOUT: Duration = Duration::from_secs(300);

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
        }
    }

    pub fn load_settings(&self) -> Result<Settings, String> {
        settings::load(&self.settings_path)
    }

    fn key(&self, s: &Settings) -> Option<String> {
        keyfile::read_key(std::path::Path::new(&s.key_file)).ok().flatten()
    }
}

/// The status window is built from the settings of one run (address and key are baked in), so it must
/// not survive into the next run: after a stop and a restart with another host, port or key it would
/// still show the old address. Destroying it here means `open_status` always builds a fresh one.
fn close_status_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("status") {
        let _ = w.destroy();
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
pub async fn start(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    close_status_window(&app);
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
pub async fn stop(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    close_status_window(&app);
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

#[tauri::command]
pub async fn open_status(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let st = state.inner().clone();
    let (url, key) = blocking(move || {
        let s = st.started_with.lock().unwrap().clone().map(Ok).unwrap_or_else(|| st.load_settings())?;
        let key = st.key(&s);
        Ok((view_url(&s), key))
    })
    .await?;
    if let Some(w) = app.get_webview_window("status") {
        let _ = w.show();
        let _ = w.set_focus();
        return Ok(());
    }
    let parsed = url.parse().map_err(|e| format!("{}{e}", pick("網址不正確：", "Invalid address: ")))?;
    let mut builder = WebviewWindowBuilder::new(&app, "status", WebviewUrl::External(parsed))
        .title("Basalt")
        .inner_size(1280.0, 860.0);
    if let Some(key) = key {
        // Runs before the page's own scripts, so the page finds the key and does not ask for it.
        builder = builder.initialization_script(key_init_script(&key));
    }
    builder.build().map_err(|e| format!("{}{e}", pick("無法開啟視窗：", "Cannot open the window: ")))?;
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
