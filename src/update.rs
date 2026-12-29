//! 更新的零件：解析 GitHub release、比版本號、算 SHA-256、把使用者檔案帶到新資料夾、
//! 跑「更新後指令」、讓新資料夾的 Python 套件跟上新版 Basalt（requirements.txt 或 uv.lock），以及更新流程（[`install`]）。

use std::fs;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::i18n::pick;

/// CREATE_NO_WINDOW：執行外部指令時不閃出主控台視窗。
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// GitHub 上最新 release 的 API。
pub const LATEST_URL: &str = "https://api.github.com/repos/jesdga95/basalt/releases/latest";

/// 最新 release 裡我們要用來更新的那個 Windows 資產。
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Release {
    pub tag: String,
    pub asset_name: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
    pub page: String,
}

fn parse_fail(text: &str) -> String {
    format!(
        "{}{text}",
        pick("無法解析 GitHub 回應: ", "Failed to parse the GitHub response: ")
    )
}

/// release JSON：用 `tag_name`、`html_url`、`assets[]`。要 `name == "basalt-{tag}-windows-x64.zip"`
/// 的那個，取 `browser_download_url`、`size`、`digest`（格式 `sha256:<64 hex>`）。
/// 找不到或沒有 digest → `Err`。
pub fn parse_release(json: &str) -> Result<Release, String> {
    let data: serde_json::Value =
        serde_json::from_str(json).map_err(|e| parse_fail(&e.to_string()))?;
    let tag = data
        .get("tag_name")
        .and_then(|v| v.as_str())
        .ok_or_else(|| {
            pick(
                "release 缺少 tag_name",
                "The release is missing tag_name",
            )
        })?;
    let page = data
        .get("html_url")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let asset_name = format!("basalt-{tag}-windows-x64.zip");
    let assets = data
        .get("assets")
        .and_then(|v| v.as_array())
        .ok_or_else(|| {
            pick("release 缺少 assets", "The release is missing assets")
        })?;
    for asset in assets {
        if asset.get("name").and_then(|v| v.as_str()) != Some(asset_name.as_str()) {
            continue;
        }
        let url = asset
            .get("browser_download_url")
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                format!(
                    "{}{asset_name}",
                    pick("資產缺少 browser_download_url: ", "The asset is missing browser_download_url: ")
                )
            })?;
        let size = asset.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
        let digest = asset
            .get("digest")
            .and_then(|v| v.as_str())
            .filter(|d| d.starts_with("sha256:"))
            .map(|d| d["sha256:".len()..].to_string())
            .filter(|d| d.len() == 64 && d.chars().all(|c| c.is_ascii_hexdigit()))
            .ok_or_else(|| {
                format!(
                    "{}{asset_name} {}",
                    pick("資產缺少 SHA-256 digest: ", "The asset is missing its SHA-256 digest: "),
                    pick("（需要 sha256:<64 個十六進位字元>）", "(sha256:<64 hex characters> is required)")
                )
            })?;
        return Ok(Release {
            tag: tag.to_string(),
            asset_name,
            url: url.to_string(),
            size,
            sha256: digest,
            page: page.to_string(),
        });
    }
    Err(format!(
        "{}{asset_name}",
        pick("找不到資產 ", "Could not find the asset ")
    ))
}

/// `v0.7.1`、`0.7.1`、`v0.7.1\r\n` 都解析成 `(0, 7, 1)`；其他回 `None`。
pub fn parse_version(text: &str) -> Option<(u32, u32, u32)> {
    let text = text.trim();
    let text = text.strip_prefix(['v', 'V']).unwrap_or(text);
    let mut parts = text.split('.');
    let a = parts.next()?.trim().parse().ok()?;
    let b = parts.next()?.trim().parse().ok()?;
    let c = parts.next()?.trim().parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((a, b, c))
}

/// `latest` 是否比 `current` 新；任一解析不了回 `false`。
pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

/// `--version` 輸出的第一個詞（後面可能接 ` (commit)`）能 [`parse_version`] 就回傳它。
fn version_from_output(text: &str) -> Option<String> {
    let version = text.split_whitespace().next()?;
    parse_version(version)?;
    Some(version.to_string())
}

/// 執行 `<dir>\bin\basalt.exe --version`（不開主控台視窗），回傳輸出裡的版本號；
/// 讀不到回 `None`。
pub fn current_version(dir: &Path) -> Option<String> {
    let exe = dir.join("bin").join("basalt.exe");
    let output = Command::new(exe)
        .arg("--version")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    version_from_output(&String::from_utf8_lossy(&output.stdout))
}

/// 檔案的 SHA-256，小寫 hex；分塊讀，不整個檔案讀進來。
pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = fs::File::open(path).map_err(|e| {
        format!(
            "{}{}: {e}",
            pick("無法讀取 ", "Failed to read "),
            path.display()
        )
    })?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| {
            format!(
                "{}{}: {e}",
                pick("無法讀取 ", "Failed to read "),
                path.display()
            )
        })?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// 遞迴把 `from` 複製到 `to`：`to` 已有的檔案不覆蓋；`__pycache__` 整個跳過；
/// `from` 的資料夾在 `to` 一定建（空的也建）。回 `Err` 的訊息已含路徑。
fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    if from
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n == "__pycache__")
        .unwrap_or(false)
    {
        return Ok(());
    }
    fs::create_dir_all(to).map_err(|e| {
        format!(
            "{}{}: {e}",
            pick("無法建立資料夾 ", "Failed to create the folder "),
            to.display()
        )
    })?;
    let entries = fs::read_dir(from).map_err(|e| {
        format!(
            "{}{}: {e}",
            pick("無法讀取資料夾 ", "Failed to read the folder "),
            from.display()
        )
    })?;
    for entry in entries {
        let entry = entry.map_err(|e| {
            format!(
                "{}{}: {e}",
                pick("無法讀取資料夾 ", "Failed to read the folder "),
                from.display()
            )
        })?;
        let src = entry.path();
        let dst = to.join(entry.file_name());
        // is_dir 會跟著 junction/symlink 走，使用者的 models 可能是 junction。
        if src.is_dir() {
            copy_tree(&src, &dst)?;
        } else {
            if dst.exists() {
                // 絕不覆蓋新資料夾已有的檔案。
                continue;
            }
            fs::copy(&src, &dst).map_err(|e| {
                format!(
                    "{}{}: {e}",
                    pick("無法複製 ", "Failed to copy "),
                    src.display()
                )
            })?;
        }
    }
    Ok(())
}

/// 把使用者檔案帶到新資料夾（絕不覆蓋 `new` 已有的檔案，也絕不改 `old`）：
/// 1. `old` 最上層的每個項目，`new` 沒有的整個複製過去（例如 `.venv`、`basalt_config.json`、`*.bak`）。
/// 2. `models`、`data` 兩個資料夾即使 `new` 有，也要遞迴補上缺的檔案。
/// 3. `bin` 裡 `new` 沒有的 `*.dll` 補過去（使用者自己放的 CUDA DLL）。
/// 4. `models` 底下的檔案用 `std::fs::hard_link`（失敗才複製），其他用複製。
///    略過任何 `__pycache__`。
pub fn carry_over(old: &Path, new: &Path) -> Result<(), String> {
    let entries = fs::read_dir(old).map_err(|e| {
        format!(
            "{}{}: {e}",
            pick("無法讀取舊資料夾 ", "Failed to read the old folder "),
            old.display()
        )
    })?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let src = entry.path();
        let dst = new.join(&name);
        if dst.exists() {
            // models、data、bin 之外的項目：新資料夾已有就不動。
            match name.to_str() {
                Some("models") | Some("data") | Some("bin") => {}
                _ => continue,
            }
        }
        // is_dir 會跟著 junction/symlink 走，使用者的 models 可能是 junction。
        if src.is_dir() {
            let name_str = name.to_string_lossy().to_string();
            if name_str == "models" {
                hard_link_tree(&src, &dst)?;
            } else if name_str == "bin" {
                carry_dlls(&src, &dst)?;
            } else {
                copy_tree(&src, &dst)?;
            }
        } else {
            if dst.exists() {
                // 絕不覆蓋新資料夾已有的檔案。
                continue;
            }
            fs::copy(&src, &dst).map_err(|e| {
                format!(
                    "{}{}: {e}",
                    pick("無法複製 ", "Failed to copy "),
                    src.display()
                )
            })?;
        }
    }
    Ok(())
}

/// `old\bin` 裡 `new\bin` 沒有的 `*.dll` 複製過去（使用者自己放的 CUDA DLL）。
fn carry_dlls(old_bin: &Path, new_bin: &Path) -> Result<(), String> {
    fs::create_dir_all(new_bin).map_err(|e| {
        format!(
            "{}{}: {e}",
            pick("無法建立資料夾 ", "Failed to create the folder "),
            new_bin.display()
        )
    })?;
    let entries = fs::read_dir(old_bin).map_err(|e| {
        format!(
            "{}{}: {e}",
            pick("無法讀取資料夾 ", "Failed to read the folder "),
            old_bin.display()
        )
    })?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let is_dll = name
            .to_str()
            .map(|n| n.to_lowercase().ends_with(".dll"))
            .unwrap_or(false);
        if !is_dll || !entry.path().is_file() {
            continue;
        }
        let dst = new_bin.join(&name);
        if dst.exists() {
            continue;
        }
        fs::copy(entry.path(), &dst).map_err(|e| {
            format!(
                "{}{}: {e}",
                pick("無法複製 ", "Failed to copy "),
                entry.path().display()
            )
        })?;
    }
    Ok(())
}

/// 遞迴把 `from` 的檔案補到 `to`：檔案先試硬連結（失敗才複製）、目標已有就不動、
/// `__pycache__` 整個跳過。
fn hard_link_tree(from: &Path, to: &Path) -> Result<(), String> {
    if from
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n == "__pycache__")
        .unwrap_or(false)
    {
        return Ok(());
    }
    fs::create_dir_all(to).map_err(|e| {
        format!(
            "{}{}: {e}",
            pick("無法建立資料夾 ", "Failed to create the folder "),
            to.display()
        )
    })?;
    let entries = fs::read_dir(from).map_err(|e| {
        format!(
            "{}{}: {e}",
            pick("無法讀取資料夾 ", "Failed to read the folder "),
            from.display()
        )
    })?;
    for entry in entries.flatten() {
        let src = entry.path();
        let dst = to.join(entry.file_name());
        // is_dir 會跟著 junction/symlink 走，使用者的 models 可能是 junction。
        if src.is_dir() {
            hard_link_tree(&src, &dst)?;
        } else if !dst.exists() {
            // models 的檔案用硬連結省空間；失敗退回複製，但只限小檔——
            // 動輒幾十 GB 的模型靜默複製過去不能接受。
            if fs::hard_link(&src, &dst).is_err() {
                let size = fs::metadata(&src).map(|m| m.len()).unwrap_or(u64::MAX);
                if size > 100 * 1024 * 1024 {
                    return Err(format!(
                        "{}{} {}",
                        pick(
                            "模型檔無法建立硬連結（models 是在別的磁碟上嗎？）: ",
                            "Could not hard-link the model file (is models on another drive?): "
                        ),
                        src.display(),
                        pick("（超過 100 MB，不靜默複製）", "(over 100 MB, not copying silently)")
                    ));
                }
                fs::copy(&src, &dst).map_err(|e| {
                    format!(
                        "{}{}: {e}",
                        pick("無法複製 ", "Failed to copy "),
                        src.display()
                    )
                })?;
            }
        }
    }
    Ok(())
}

fn read_requirements(dir: &Path) -> Option<String> {
    let text = fs::read_to_string(dir.join("requirements.txt")).ok()?;
    Some(text.replace("\r\n", "\n"))
}

/// 兩邊 `requirements.txt` 內容是否不同（忽略 `\r\n` 與 `\n` 差異）。
/// 任一邊讀不到都算「沒有差」。
pub fn requirements_changed(old: &Path, new: &Path) -> bool {
    match (read_requirements(old), read_requirements(new)) {
        (Some(a), Some(b)) => a != b,
        _ => false,
    }
}

/// `new\.venv\Scripts\python.exe -m pip install -r requirements.txt`，cwd=`new`，
/// 不開主控台視窗。結束碼非 0 → `Err`，訊息含輸出最後 20 行。
pub fn pip_install(new: &Path) -> Result<(), String> {
    let python = new.join(r".venv\Scripts\python.exe");
    let output = Command::new(&python)
        .arg("-m")
        .arg("pip")
        .arg("install")
        .arg("-r")
        .arg("requirements.txt")
        .current_dir(new)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| {
            format!(
                "{}{}: {e}",
                pick("無法執行 ", "Failed to run "),
                python.display()
            )
        })?;
    if !output.status.success() {
        return Err(format!(
            "{}{}",
            pick("pip install 失敗: ", "pip install failed: "),
            tail(&output)
        ));
    }
    Ok(())
}

/// 新資料夾的 Python 套件要怎麼跟上新版 Basalt。
#[derive(Debug, PartialEq)]
pub enum Deps {
    None,
    /// release 附 `requirements.txt`（0.7.x 以前）而且內容變了：`pip install -r`。
    Requirements,
    /// release 沒有 `requirements.txt`、用 `uv.lock` 鎖版本（0.8.0 起），而且 `uv.lock` 變了。
    Lock,
}

fn read_lock(dir: &Path) -> Option<String> {
    let text = fs::read_to_string(dir.join("uv.lock")).ok()?;
    Some(text.replace("\r\n", "\n"))
}

/// `ships_requirements` 是 release 本身有沒有附 `requirements.txt`：要在 [`carry_over`] 之前量，
/// 因為帶入檔案會把舊資料夾的 `requirements.txt` 複製進沒有這個檔的新資料夾，那份舊檔
/// 對新版 Basalt 沒有任何意義。
pub fn deps_needed(old: &Path, new: &Path, ships_requirements: bool) -> Deps {
    if ships_requirements {
        return if requirements_changed(old, new) { Deps::Requirements } else { Deps::None };
    }
    match read_lock(new) {
        Some(lock) if read_lock(old).as_deref() != Some(lock.as_str()) => Deps::Lock,
        _ => Deps::None,
    }
}

/// 沒有 uv 時用：讀 `pyproject.toml` 裡釘好版本的依賴，交給 pip。單行，不怕任何 shell；
/// Basalt 要 Python 3.12 以上，所以有 `tomllib`。
const PIP_PINS_SCRIPT: &str = "import pathlib, subprocess, sys, tomllib; \
pins = tomllib.loads(pathlib.Path('pyproject.toml').read_text(encoding='utf-8'))['project']['dependencies']; \
subprocess.check_call([sys.executable, '-m', 'pip', 'install', '--disable-pip-version-check', '--quiet', *pins])";

/// 在 `dir` 裡執行 `program`（不開主控台視窗）；失敗回含輸出最後 20 行的訊息。
fn run_in(program: &Path, args: &[&str], dir: &Path) -> Result<(), String> {
    let output = Command::new(program)
        .args(args)
        .current_dir(dir)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("{}{}: {e}", pick("無法執行 ", "Failed to run "), program.display()))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!("{} {}", program.display(), tail(&output)))
    }
}

/// 讓新資料夾的 `.venv` 裝齊 `uv.lock` 要的套件：先試 `uv sync --locked --inexact`（Basalt
/// 文件的做法，手動裝的套件留著），沒有 uv 或失敗就試 pip 裝 `pyproject.toml` 的釘版依賴
/// （用 uv 建的 venv 沒有 pip，所以 uv 優先）。兩條都失敗回 `Err`，訊息說明怎麼辦。
pub fn sync_packages(new: &Path, uv: Option<&Path>, python: &Path) -> Result<(), String> {
    let mut problems = Vec::new();
    if let Some(uv) = uv {
        match run_in(uv, &["sync", "--locked", "--inexact"], new) {
            Ok(()) => return Ok(()),
            Err(e) => problems.push(e),
        }
    }
    match run_in(python, &["-I", "-c", PIP_PINS_SCRIPT], new) {
        Ok(()) => return Ok(()),
        Err(e) => problems.push(e),
    }
    Err(format!(
        "{}\n{}",
        pick(
            "新版 Basalt 需要的 Python 套件沒有裝成功（`uv sync`，再試 pip）。請安裝 uv（https://docs.astral.sh/uv/）或檢查網路，再更新一次。舊版照常使用。",
            "The Python packages the new Basalt needs could not be installed (`uv sync`, then pip). Install uv (https://docs.astral.sh/uv/) or check the network, then update again. The old version stays in use.",
        ),
        problems.join("\n")
    ))
}

/// 在這些資料夾裡依序找 `uv.exe`。
pub fn uv_in(dirs: &[PathBuf]) -> Option<PathBuf> {
    dirs.iter().map(|d| d.join("uv.exe")).find(|p| p.is_file())
}

/// PATH 加上 uv 常見的安裝位置（安裝程式、cargo、scoop、winget）；啟動器的 PATH 可能比使用者的舊。
pub fn find_uv() -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    if let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        dirs.push(home.join(".local").join("bin"));
        dirs.push(home.join(".cargo").join("bin"));
        dirs.push(home.join("scoop").join("shims"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        dirs.push(local.join("Microsoft").join("WinGet").join("Links"));
    }
    uv_in(&dirs)
}

/// 執行「更新後指令」：空白字串 → `Ok`。用 `shell_words::split` 切詞，**切完之後**
/// 把每個詞裡的 `{dir}` 換成 `new_dir`（這樣路徑的反斜線不會被吃掉）。第一個詞是程式；
/// cwd=`new_dir`、不開主控台視窗。結束碼非 0 → `Err`，訊息含輸出（stdout+stderr）最後 20 行。
pub fn run_hook(command_line: &str, new_dir: &Path) -> Result<(), String> {
    if command_line.trim().is_empty() {
        return Ok(());
    }
    let words = shell_words::split(command_line).map_err(|e| {
        format!(
            "{}{e}",
            pick("無法解析更新後指令: ", "Failed to parse the after-update command: ")
        )
    })?;
    if words.is_empty() {
        return Ok(());
    }
    let dir = new_dir.to_string_lossy().to_string();
    let mut args: Vec<String> = Vec::with_capacity(words.len());
    for word in words {
        args.push(word.replace("{dir}", &dir));
    }
    let output = Command::new(&args[0])
        .args(&args[1..])
        .current_dir(new_dir)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| {
            format!(
                "{}{}: {e}",
                pick("無法執行 ", "Failed to run "),
                args[0]
            )
        })?;
    if !output.status.success() {
        return Err(format!(
            "{}{}",
            pick("更新後指令失敗: ", "The after-update command failed: "),
            tail(&output)
        ));
    }
    Ok(())
}

/// 指令輸出的最後 20 行（stdout + stderr）。
fn tail(output: &std::process::Output) -> String {
    let mut text = String::from_utf8_lossy(&output.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(20);
    lines[start..].join("\n")
}

/// 更新流程進行到這一步（回報給使用者看）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Download,
    Verify,
    Extract,
    CarryOver,
    Requirements,
    Hook,
}

/// 一次更新要用的東西。
pub struct InstallRequest<'a> {
    pub old_dir: &'a Path,
    pub release: &'a Release,
    pub after_update: &'a str,
    pub need_effort_end: bool,
    /// `uv.exe` for the package step, `find_uv()` in the app; `None` goes straight to pip.
    pub uv: Option<&'a Path>,
}

/// 新資料夾位置：`old_dir` 的上一層 / `asset_name` 去掉 ".zip"；
/// `old_dir` 結尾有沒有反斜線結果一樣。
pub fn new_dir_for(old_dir: &Path, release: &Release) -> Result<PathBuf, String> {
    let trimmed = old_dir.to_string_lossy().trim_end_matches('\\').to_string();
    let trimmed = trimmed.trim_end_matches('/');
    let parent = Path::new(trimmed)
        .parent()
        .ok_or_else(|| {
            format!(
                "{}{}",
                pick("無法判斷舊資料夾的上一層: ", "Cannot find the parent of the old folder: "),
                old_dir.display()
            )
        })?;
    if parent.as_os_str().is_empty() {
        // 路徑是單一节（例如 "C"）：沒有上一層可用。
        return Err(format!(
            "{}{}",
            pick("無法判斷舊資料夾的上一層: ", "Cannot find the parent of the old folder: "),
            old_dir.display()
        ));
    }
    let folder = release
        .asset_name
        .strip_suffix(".zip")
        .unwrap_or(&release.asset_name);
    Ok(parent.join(folder))
}

/// 更新流程：下載到工作資料夾、驗 SHA-256、解壓、[`carry_over`]、必要的套件安裝（pip 或 uv）、
/// 「更新後指令」，最後視需要檢查 effort_end patch。任何失敗（改名之後的除外）都
/// 清掉工作資料夾；改名之後的失敗連新資料夾一起刪。`old_dir` 永遠不動。
pub fn install(
    req: &InstallRequest,
    fetch: &dyn Fn(&str, &Path) -> Result<(), String>,
    step: &dyn Fn(Step),
) -> Result<PathBuf, String> {
    // 1. 目的資料夾已存在：拒絕，不覆蓋也不刪。
    let new_dir = new_dir_for(req.old_dir, req.release)?;
    if new_dir.exists() {
        return Err(format!(
            "{}{} {}",
            pick("資料夾已存在，拒絕更新: ", "The folder already exists, refusing to update: "),
            new_dir.display(),
            pick("（不會覆蓋也不會刪除它）", "(it will not be overwritten or deleted)")
        ));
    }

    // 2. 工作資料夾（存在就先清掉），下載到裡面。
    let parent = new_dir
        .parent()
        .ok_or_else(|| {
            pick("無法判斷新資料夾的上一層", "Cannot find the parent of the new folder").to_string()
        })?
        .to_path_buf();
    let work = parent.join(".basalt-update-tmp");
    if work.exists() {
        fs::remove_dir_all(&work).map_err(|e| {
            format!(
                "{}{}: {e}",
                pick("無法清除工作資料夾 ", "Failed to clear the update folder "),
                work.display()
            )
        })?;
    }
    fs::create_dir_all(&work).map_err(|e| {
        format!(
            "{}{}: {e}",
            pick("無法建立工作資料夾 ", "Failed to create the update folder "),
            work.display()
        )
    })?;
    let zip_path = work.join(&req.release.asset_name);
    let download = || -> Result<(), String> {
        step(Step::Download);
        fetch(&req.release.url, &zip_path)?;
        // 3. 驗 SHA-256（不分大小寫）。
        step(Step::Verify);
        let hash = sha256_file(&zip_path)?;
        if !hash.eq_ignore_ascii_case(&req.release.sha256) {
            return Err(format!(
                "{}{}{}{}",
                pick("SHA-256 不符，已丟棄下載: ", "SHA-256 mismatch, the download was discarded: "),
                zip_path.display(),
                pick("（期望 ", " (expected "),
                req.release.sha256
            ));
        }
        Ok(())
    };
    if let Err(e) = download() {
        let _ = fs::remove_dir_all(&work);
        return Err(e);
    }

    // 4-8. 改名之後的任何失敗都刪掉新資料夾；工作資料夾不論成敗都刪掉。
    match run_install_steps(req, &work, &zip_path, &new_dir, step) {
        Ok(path) => {
            let _ = fs::remove_dir_all(&work);
            Ok(path)
        }
        Err(e) => {
            let _ = fs::remove_dir_all(&new_dir);
            let _ = fs::remove_dir_all(&work);
            Err(e)
        }
    }
}

/// `install` 的第 4-8 步：解壓、改名、carry_over、套件、hook、patch 檢查。
fn run_install_steps(
    req: &InstallRequest,
    work: &Path,
    zip_path: &Path,
    new_dir: &Path,
    step: &dyn Fn(Step),
) -> Result<PathBuf, String> {
    // 4. 解壓：一定用 %SystemRoot% 的完整路徑（PATH 上可能有別的 tar），不開主控台視窗。
    step(Step::Extract);
    let system_root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let tar = system_root.join(r"System32\tar.exe");
    let output = Command::new(&tar)
        .arg("-xf")
        .arg(zip_path)
        .arg("-C")
        .arg(work)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| {
            format!(
                "{}{}: {e}",
                pick("無法執行 ", "Failed to run "),
                tar.display()
            )
        })?;
    if !output.status.success() {
        return Err(format!(
            "{}{}",
            pick("解壓失敗: ", "Failed to extract the archive: "),
            tail(&output)
        ));
    }
    // 解出來要有 <asset_name 去掉 .zip>\bin\basalt.exe，再 rename 成新資料夾。
    let stem = req
        .release
        .asset_name
        .strip_suffix(".zip")
        .ok_or_else(|| {
            format!(
                "{}{}",
                pick("資產名稱不是 .zip: ", "The asset name is not a .zip: "),
                req.release.asset_name
            )
        })?;
    let unpacked = work.join(stem);
    if !unpacked.join("bin").join("basalt.exe").is_file() {
        return Err(format!(
            "{}{}\\bin\\basalt.exe {}",
            pick("解壓後找不到 ", "Did not find "),
            stem,
            pick("（zip 內容不對嗎？）", "(is the zip layout wrong?)")
        ));
    }
    fs::rename(&unpacked, new_dir).map_err(|e| {
        format!(
            "{}{}: {e}",
            pick("無法改名成新資料夾 ", "Failed to rename the extracted folder to "),
            new_dir.display()
        )
    })?;

    // 5. 把使用者檔案帶過去。先記下 release 有沒有附 requirements.txt：帶過去之後，這個檔
    // 在沒附的新資料夾裡也會出現（舊的那份）。
    let ships_requirements = new_dir.join("requirements.txt").is_file();
    step(Step::CarryOver);
    carry_over(req.old_dir, new_dir)?;

    // 6. 新資料夾有 venv 且套件要跟上新版才安裝：0.7.x 以前看 requirements.txt，之後看 uv.lock
    // （Basalt 啟動前會用 uv.lock 檢查套件版本，不符就不啟動）。
    let python = new_dir.join(r".venv\Scripts\python.exe");
    if python.is_file() {
        match deps_needed(req.old_dir, new_dir, ships_requirements) {
            Deps::None => {}
            Deps::Requirements => {
                step(Step::Requirements);
                pip_install(new_dir)?;
            }
            Deps::Lock => {
                step(Step::Requirements);
                sync_packages(new_dir, req.uv, &python)?;
            }
        }
    }

    // 7. 更新後指令。
    step(Step::Hook);
    run_hook(req.after_update, new_dir)?;

    // 8. 需要 effort_end patch 而新版沒有：報錯、不切換。
    if req.need_effort_end && crate::patch::detect(new_dir) != Some(true) {
        return Err(pick(
            "新版沒有 effort_end patch，所以沒有切換，舊版照常使用。請在「更新後指令」填入重打 patch 的指令，再更新一次。",
            "The new version has no effort_end patch, so nothing was switched and the old version stays in use. Put the command that re-applies the patch in the after-update command, then update again.",
        ));
    }
    Ok(new_dir.to_path_buf())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    /// 每次測試用自己的獨立資料夾，避免互相干擾。
    fn temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "basalt-launcher-update-{}-{}-{}-{}",
            name,
            std::process::id(),
            nanos,
            n
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn cleanup(dir: &Path) {
        let _ = fs::remove_dir_all(dir);
    }

    fn write(path: &Path, content: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    /// v0.9.0 的 release JSON：Windows 資產有 digest，另外兩個資產干擾比對。
    fn release_json() -> String {
        r#"{
          "tag_name": "v0.9.0",
          "html_url": "https://github.com/jesdga95/basalt/releases/tag/v0.9.0",
          "assets": [
            {"name": "basalt-v0.9.0-windows-x64.zip",
             "browser_download_url": "https://github.com/jesdga95/basalt/releases/download/v0.9.0/basalt-v0.9.0-windows-x64.zip",
             "size": 1234,
             "digest": "sha256:aaaa1111aaaa1111aaaa1111aaaa1111aaaa1111aaaa1111aaaa1111aaaa1111"},
            {"name": "basalt-v0.9.0-source.zip",
             "browser_download_url": "https://example.invalid/source.zip",
             "size": 99,
             "digest": "sha256:bbbb"},
            {"name": "basalt-v0.9.0-linux-x64.zip",
             "browser_download_url": "https://example.invalid/linux.zip",
             "size": 7}
          ]
        }"#
        .to_string()
    }

    #[test]
    fn parses_the_windows_asset() {
        let release = super::parse_release(&release_json()).unwrap();
        assert_eq!(release.tag, "v0.9.0");
        assert_eq!(release.asset_name, "basalt-v0.9.0-windows-x64.zip");
        assert_eq!(
            release.url,
            "https://github.com/jesdga95/basalt/releases/download/v0.9.0/basalt-v0.9.0-windows-x64.zip"
        );
        assert_eq!(release.size, 1234);
        assert_eq!(
            release.sha256,
            "aaaa1111aaaa1111aaaa1111aaaa1111aaaa1111aaaa1111aaaa1111aaaa1111"
        );
        assert_eq!(
            release.page,
            "https://github.com/jesdga95/basalt/releases/tag/v0.9.0"
        );
    }

    #[test]
    fn release_without_digest_is_an_error() {
        // Windows 資產沒有 digest。
        let no_digest = r#"{
          "tag_name": "v0.9.0",
          "html_url": "https://github.com/jesdga95/basalt/releases/tag/v0.9.0",
          "assets": [
            {"name": "basalt-v0.9.0-windows-x64.zip",
             "browser_download_url": "https://example.invalid/win.zip",
             "size": 1}
          ]
        }"#;
        let err = super::parse_release(no_digest).unwrap_err();
        assert!(err.contains("basalt-v0.9.0-windows-x64.zip"));
        // digest 不是 sha256 前綴也一樣。
        let bad_digest = release_json().replace("sha256:aaaa", "sha512:aaaa");
        assert!(super::parse_release(&bad_digest).is_err());
        // 連 Windows 資產都沒有。
        let no_asset = r#"{"tag_name": "v0.9.0", "html_url": "", "assets": []}"#;
        assert!(super::parse_release(no_asset).is_err());
    }

    #[test]
    fn version_compare() {
        assert!(super::is_newer("v0.7.2", "v0.7.1"));
        assert!(super::is_newer("v0.10.0", "v0.9.9"));
        assert!(!super::is_newer("v0.7.1", "v0.7.1"));
        assert!(!super::is_newer("v0.7.1", "v0.7.2"));
        // 任一解析不了就不算新。
        assert!(!super::is_newer("garbage", "v0.7.1"));
        assert!(!super::is_newer("v0.7.1", "garbage"));
        // 帶換行與前綴空白也讀得懂。
        assert_eq!(super::parse_version("v0.7.1\r\n"), Some((0, 7, 1)));
        assert_eq!(super::parse_version("0.7.1"), Some((0, 7, 1)));
        assert_eq!(super::parse_version("v1.2.3"), Some((1, 2, 3)));
        assert_eq!(super::parse_version("v1.2"), None);
        assert_eq!(super::parse_version("1.2.3.4"), None);
        assert_eq!(super::parse_version("v"), None);
    }

    #[test]
    fn version_output_may_carry_the_commit() {
        // 0.11.0 起 `basalt.exe --version` 在版本號後面加上 commit。
        let read = super::version_from_output;
        assert_eq!(read("v0.11.0 (14a54d7236)\r\n").as_deref(), Some("v0.11.0"));
        assert_eq!(read("v0.10.0\r\n").as_deref(), Some("v0.10.0"));
        assert_eq!(read("garbage (14a54d7236)"), None);
        assert_eq!(read(""), None);
    }

    #[test]
    fn sha256_of_abc() {
        let dir = temp_dir("sha256_of_abc");
        let file = dir.join("abc.txt");
        fs::write(&file, b"abc").unwrap();
        assert_eq!(
            super::sha256_file(&file).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        // 壞路徑回 Err，不 panic。
        assert!(super::sha256_file(&dir.join("no-such-file.txt")).is_err());
        cleanup(&dir);
    }

    #[test]
    fn carry_over_brings_user_files_and_never_overwrites() {
        let root = temp_dir("carry_over");
        let old = root.join("old");
        let new = root.join("new");
        // 舊資料夾：使用者檔案、備份、venv、models、data、bin。
        write(&old.join("basalt_config.json"), r#"{"models": []}"#);
        write(&old.join("notes.txt"), "mine");
        write(&old.join("basalt_config.json.bak"), "backup");
        write(&old.join(".venv").join("pyvenv.cfg"), "venv");
        write(&old.join("models").join("a.basalt"), "model-a");
        write(&old.join("data").join("db.sqlite"), "db");
        write(&old.join("bin").join("cudart.dll"), "dll");
        write(&old.join("bin").join("basalt.exe"), "old-exe");
        write(&old.join("serve").join("service.py"), "serve");
        // 新資料夾：同名檔案不能動。
        write(&new.join("basalt_config.json"), "fresh");
        write(&new.join("models").join("a.basalt"), "fresh-a");
        write(&new.join("bin").join("basalt.exe"), "new-exe");
        write(&new.join("bin").join("other.dll"), "other");

        super::carry_over(&old, &new).unwrap();

        // 使用者檔案與 .venv 帶過去。
        assert_eq!(fs::read_to_string(new.join("notes.txt")).unwrap(), "mine");
        assert_eq!(
            fs::read_to_string(new.join("basalt_config.json.bak")).unwrap(),
            "backup"
        );
        assert_eq!(
            fs::read_to_string(new.join(".venv").join("pyvenv.cfg")).unwrap(),
            "venv"
        );
        // 新資料夾已有的檔不覆蓋。
        assert_eq!(fs::read_to_string(new.join("basalt_config.json")).unwrap(), "fresh");
        assert_eq!(fs::read_to_string(new.join("models").join("a.basalt")).unwrap(), "fresh-a");
        assert_eq!(fs::read_to_string(new.join("bin").join("basalt.exe")).unwrap(), "new-exe");
        // models、data 遞迴補上缺的檔；bin 補 CUDA DLL。
        assert_eq!(fs::read_to_string(new.join("data").join("db.sqlite")).unwrap(), "db");
        assert_eq!(fs::read_to_string(new.join("bin").join("cudart.dll")).unwrap(), "dll");
        // 舊資料夾原封不動。
        assert!(old.join("serve").join("service.py").is_file());
        assert!(old.join("basalt_config.json").is_file());
        assert!(old.join("models").join("a.basalt").is_file());
        cleanup(&root);
    }

    #[test]
    fn carry_over_hard_links_models() {
        let root = temp_dir("carry_over_hard_links_models");
        let old = root.join("old");
        let new = root.join("new");
        write(&old.join("models").join("deep").join("a.basalt"), "model-a");
        write(&old.join("models").join("__pycache__").join("junk.pyc"), "junk");
        super::carry_over(&old, &new).unwrap();
        let copied = new.join("models").join("deep").join("a.basalt");
        assert_eq!(fs::read_to_string(&copied).unwrap(), "model-a");
        // 硬連結：對同一顆來源再硬連結一次，目標檔案會跟著變，代表是同一顆檔案。
        // 檔案系統不支持硬連結（carry_over 已退回複製）時這個檢查跳過。
        let src = old.join("models").join("deep").join("a.basalt");
        let copied = new.join("models").join("deep").join("a.basalt");
        let probe = root.join("probe.hlk");
        if fs::hard_link(&src, &probe).is_ok() {
            fs::write(&copied, "changed").unwrap();
            let _ = fs::remove_file(&probe);
            assert_eq!(fs::read_to_string(&src).unwrap(), "changed");
        }
        // __pycache__ 整個跳過。
        assert!(!new.join("models").join("__pycache__").exists());
        cleanup(&root);
    }

    #[test]
    fn carry_over_leaves_stale_serve_files_behind() {
        let root = temp_dir("carry_over_leaves_stale_serve_files");
        let old = root.join("old");
        let new = root.join("new");
        // 舊的 serve 有檔案、新的沒有；carry_over 不該把 serve 的檔補到新資料夾。
        write(&old.join("serve").join("service.py"), "old-serve");
        write(&new.join("serve").join("service.py"), "new-serve");
        super::carry_over(&old, &new).unwrap();
        // 舊資料夾沒動。
        assert_eq!(fs::read_to_string(old.join("serve").join("service.py")).unwrap(), "old-serve");
        assert_eq!(
            fs::read_to_string(new.join("serve").join("service.py")).unwrap(),
            "new-serve"
        );
        // 新的 serve 缺的檔也不補（只有 models、data、bin 會補）。
        write(&old.join("serve").join("extra.py"), "extra");
        super::carry_over(&old, &new).unwrap();
        assert!(!new.join("serve").join("extra.py").exists());
        cleanup(&root);
    }

    #[test]
    fn hook_replaces_dir_after_splitting() {
        let dir = temp_dir("hook_replaces_dir");
        // 引號裡的 {dir} 換成新資料夾路徑；切完才替換，反斜線不會被吃掉。
        let command = format!("cmd /c echo {{dir}}");
        super::run_hook(&command, &dir).unwrap();
        // 空白指令什麼都不做。
        super::run_hook("", &dir).unwrap();
        super::run_hook("   ", &dir).unwrap();
        // 壞的引號回 Err。
        assert!(super::run_hook("cmd \"unclosed", &dir).is_err());
        cleanup(&dir);
    }

    #[test]
    fn failing_hook_is_an_error() {
        let dir = temp_dir("failing_hook");
        let err = super::run_hook("cmd /c exit 3", &dir).unwrap_err();
        assert!(!err.is_empty());
        // 成功指令不 Err。
        super::run_hook("cmd /c echo", &dir).unwrap();
        cleanup(&dir);
    }

    #[test]
    fn requirements_compare_ignores_line_endings() {
        let root = temp_dir("requirements_compare");
        let old = root.join("old");
        let new = root.join("new");
        write(&old.join("requirements.txt"), "a==1\r\nb==2\r\n");
        write(&new.join("requirements.txt"), "a==1\nb==2\n");
        assert!(!super::requirements_changed(&old, &new));
        write(&new.join("requirements.txt"), "a==1\nb==3\n");
        assert!(super::requirements_changed(&old, &new));
        // 任一邊沒有 requirements.txt 都算沒有差。
        assert!(!super::requirements_changed(&old, &root));
        cleanup(&root);
    }

    /// 用 `tar.exe -a -cf test.zip <資料夾名>`（cwd 設在暫存資料夾）做出一個假的 release zip：
    /// zip 的內容路徑都包在 `basalt-v9.9.9-windows-x64/` 裡（bsdtar 包一層、gnu tar 不包，
    /// 兩種都收）；`_folder_name` 只是舊簽名遺留，忽略；回 zip 的路徑。
    fn make_release_zip(root: &Path, _folder_name: &str, patched: bool) -> PathBuf {
        make_release_zip_with(root, patched, Some("a==1\n"), &[])
    }

    /// Like [`make_release_zip`], with or without `requirements.txt` and with more files in the release.
    fn make_release_zip_with(root: &Path, patched: bool, requirements: Option<&str>, more: &[(&str, &str)]) -> PathBuf {
        let src = root.join("build");
        for (name, content) in more {
            write(&src.join("basalt-v9.9.9-windows-x64").join(name), content);
        }
        write(&src.join("basalt-v9.9.9-windows-x64").join("bin").join("basalt.exe"), "fake-exe");
        write(
            &src
                .join("basalt-v9.9.9-windows-x64")
                .join("serve")
                .join("service.py"),
            &service_content(patched),
        );
        if let Some(text) = requirements {
            write(&src.join("basalt-v9.9.9-windows-x64").join("requirements.txt"), text);
        }
        let zip = root.join("test.zip");
        let system_root = std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        let output = Command::new(system_root.join(r"System32\tar.exe"))
            .arg("-a")
            .arg("-cf")
            .arg(&zip)
            .arg("basalt-v9.9.9-windows-x64")
            .current_dir(&src)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .expect("tar.exe should run");
        assert!(
            output.status.success(),
            "tar failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        zip
    }

    fn test_release() -> super::Release {
        super::Release {
            tag: "v9.9.9".to_string(),
            asset_name: "basalt-v9.9.9-windows-x64.zip".to_string(),
            url: "https://example.invalid/basalt-v9.9.9-windows-x64.zip".to_string(),
            size: 0,
            sha256: String::new(),
            page: String::new(),
        }
    }

    /// 新版 service.py：tar 有沒有包一層資料夾都沒差的內容（有 patch / 沒有）。
    fn service_content(patched: bool) -> String {
        let head = if patched {
            "import os\nEFFORT_END = os.environ.get(\"BASALT_EFFORT_END\")\n"
        } else {
            "class EngineConfig:\n    pass\n"
        };
        format!("{head}# {}", "basalt-v9.9.9-windows-x64")
    }

    fn make_old_dir(old: &Path, patched: bool) {
        let service = if patched {
            "EFFORT_END = os.environ.get(\"BASALT_EFFORT_END\")\n"
        } else {
            "class EngineConfig:\n    pass\n"
        };
        write(&old.join("models").join("a.basalt"), "model-a");
        write(&old.join("notes.txt"), "mine");
        write(&old.join("serve").join("service.py"), service);
    }

    /// 一般情況的 fetch：把 zip 複製到指定位置。
    fn copy_fetch(zip: &Path) -> impl Fn(&str, &Path) -> Result<(), String> {
        let zip = zip.to_path_buf();
        move |_url, dest| {
            fs::copy(&zip, dest).map_err(|e| e.to_string())?;
            Ok(())
        }
    }

    /// 沒有步驟回訪時的 step。
    fn no_step(_step: Step) {}

    #[test]
    fn install_creates_the_new_folder_and_keeps_the_old() {
        let root = temp_dir("install_ok");
        let old = root.join("old");
        make_old_dir(&old, true);
        let zip = make_release_zip(&root, "basalt-v9.9.9-windows-x64", false);
        let mut release = test_release();
        release.sha256 = super::sha256_file(&zip).unwrap();
        let fetch = copy_fetch(&zip);
        let req = super::InstallRequest {
            old_dir: &old,
            release: &release,
            after_update: "",
            need_effort_end: false,
            uv: None,
        };
        let new_dir = super::install(&req, &fetch, &no_step).unwrap();
        // old_dir 結尾有沒有反斜線，new_dir_for 結果一樣。
        let old_with_slash = format!("{}/", old.display());
        assert_eq!(
            super::new_dir_for(Path::new(&old_with_slash), &release).unwrap(),
            root.join("basalt-v9.9.9-windows-x64")
        );
        assert_eq!(
            new_dir,
            root.join("basalt-v9.9.9-windows-x64"),
            "new folder is next to the old one"
        );
        // 新版檔案在、使用者檔案帶過去、舊資料夾原封不動、工作資料夾清掉。
        assert!(new_dir.join("bin").join("basalt.exe").is_file());
        assert_eq!(fs::read_to_string(new_dir.join("notes.txt")).unwrap(), "mine");
        assert!(old.join("notes.txt").is_file());
        assert!(old.join("models").join("a.basalt").is_file());
        assert!(!root.join(".basalt-update-tmp").exists());
        cleanup(&root);
    }

    #[test]
    fn wrong_hash_leaves_nothing_behind() {
        let root = temp_dir("install_bad_hash");
        let old = root.join("old");
        make_old_dir(&old, true);
        let zip = make_release_zip(&root, "basalt-v9.9.9-windows-x64", false);
        let mut release = test_release();
        // 錯的 sha256：驗證階段失敗。
        release.sha256 = "f".repeat(64);
        let fetch = copy_fetch(&zip);
        let req = super::InstallRequest {
            old_dir: &old,
            release: &release,
            after_update: "",
            need_effort_end: false,
            uv: None,
        };
        assert!(super::install(&req, &fetch, &no_step).is_err());
        // 新資料夾、工作資料夾都沒留下；舊資料夾與 zip 來源不動。
        assert!(!root.join("basalt-v9.9.9-windows-x64").exists());
        assert!(!root.join(".basalt-update-tmp").exists());
        assert!(old.join("notes.txt").is_file());
        cleanup(&root);
    }

    #[test]
    fn existing_destination_is_refused_and_untouched() {
        let root = temp_dir("install_exists");
        let old = root.join("old");
        make_old_dir(&old, true);
        let zip = make_release_zip(&root, "basalt-v9.9.9-windows-x64", false);
        let mut release = test_release();
        release.sha256 = super::sha256_file(&zip).unwrap();
        // 目的資料夾已經存在，裡面有使用者的东西。
        let target = root.join("basalt-v9.9.9-windows-x64");
        write(&target.join("keep.txt"), "keep");
        let fetch = copy_fetch(&zip);
        let req = super::InstallRequest {
            old_dir: &old,
            release: &release,
            after_update: "",
            need_effort_end: false,
            uv: None,
        };
        assert!(super::install(&req, &fetch, &no_step).is_err());
        // 不覆蓋也不刪。
        assert_eq!(fs::read_to_string(target.join("keep.txt")).unwrap(), "keep");
        assert!(!target.join("bin").exists());
        cleanup(&root);
    }

    #[test]
    fn failing_hook_removes_the_new_folder_but_not_the_models() {
        let root = temp_dir("install_hook_fails");
        let old = root.join("old");
        make_old_dir(&old, true);
        let zip = make_release_zip(&root, "basalt-v9.9.9-windows-x64", false);
        let mut release = test_release();
        release.sha256 = super::sha256_file(&zip).unwrap();
        let fetch = copy_fetch(&zip);
        let req = super::InstallRequest {
            old_dir: &old,
            release: &release,
            after_update: "cmd /c exit 3",
            need_effort_end: false,
            uv: None,
        };
        assert!(super::install(&req, &fetch, &no_step).is_err());
        // 改名之後失敗：新資料夾刪掉、模型與舊資料夾都沒動、工作資料夾清掉。
        assert!(!root.join("basalt-v9.9.9-windows-x64").exists());
        assert!(!root.join(".basalt-update-tmp").exists());
        assert!(old.join("models").join("a.basalt").is_file());
        assert!(old.join("notes.txt").is_file());
        cleanup(&root);
    }

    #[test]
    fn missing_patch_after_update_is_an_error() {
        let root = temp_dir("install_missing_patch");
        let old = root.join("old");
        make_old_dir(&old, true);
        // 新版 service.py 沒有 patch。
        let zip = make_release_zip(&root, "basalt-v9.9.9-windows-x64", false);
        let mut release = test_release();
        release.sha256 = super::sha256_file(&zip).unwrap();
        let fetch = copy_fetch(&zip);
        let req = super::InstallRequest {
            old_dir: &old,
            release: &release,
            after_update: "",
            need_effort_end: true,
            uv: None,
        };
        let err = super::install(&req, &fetch, &no_step).unwrap_err();
        // 訊息說明沒有 patch、沒有切換。
        assert!(!err.is_empty());
        assert!(!root.join("basalt-v9.9.9-windows-x64").exists());
        assert!(!root.join(".basalt-update-tmp").exists());
        assert!(old.join("notes.txt").is_file());
        cleanup(&root);
    }

    #[test]
    fn hook_that_patches_satisfies_effort_end() {
        let root = temp_dir("install_hook_patches");
        let old = root.join("old");
        make_old_dir(&old, true);
        let zip = make_release_zip(&root, "basalt-v9.9.9-windows-x64", false);
        let mut release = test_release();
        release.sha256 = super::sha256_file(&zip).unwrap();
        let fetch = copy_fetch(&zip);
        // cmd 的 copy /y <來源> "{dir}\serve\service.py"：切完才換 {dir}。
        let patcher = root.join("service.py");
        write(
            &patcher,
            "EFFORT_END = os.environ.get(\"BASALT_EFFORT_END\")\n# basalt-v9.9.9-windows-x64\n",
        );
        let after_update = format!(
            r#"cmd /c copy /y "{}" "{{dir}}\serve\service.py""#,
            patcher.display()
        );
        let req = super::InstallRequest {
            old_dir: &old,
            release: &release,
            after_update: &after_update,
            need_effort_end: true,
            uv: None,
        };
        let steps = std::cell::RefCell::new(Vec::new());
        let new_dir = super::install(&req, &fetch, &|s| steps.borrow_mut().push(s)).unwrap();
        // 新版資料夾留下、patch 打上了、步驟回報過 download 與 hook。
        assert_eq!(crate::patch::detect(&new_dir), Some(true));
        assert!(new_dir.join("bin").join("basalt.exe").is_file());
        assert!(steps.borrow().contains(&Step::Download));
        assert!(steps.borrow().contains(&Step::Hook));
        assert!(!root.join(".basalt-update-tmp").exists());
        assert!(old.join("notes.txt").is_file());
        cleanup(&root);
    }

    #[test]
    fn hook_that_patches_service_core_satisfies_effort_end() {
        let root = temp_dir("install_hook_patches_core");
        let old = root.join("old");
        make_old_dir(&old, true);
        let zip = make_release_zip(&root, "basalt-v9.9.9-windows-x64", false);
        let mut release = test_release();
        release.sha256 = super::sha256_file(&zip).unwrap();
        let fetch = copy_fetch(&zip);
        let patcher = root.join("service_core.py");
        write(
            &patcher,
            "EFFORT_END = os.environ.get(\"BASALT_EFFORT_END\")\n# basalt-v9.9.9-windows-x64\n",
        );
        let after_update = format!(
            r#"cmd /c copy /y "{}" "{{dir}}\serve\service_core.py""#,
            patcher.display()
        );
        let req = super::InstallRequest {
            old_dir: &old,
            release: &release,
            after_update: &after_update,
            need_effort_end: true,
            uv: None,
        };
        let new_dir = super::install(&req, &fetch, &no_step).unwrap();
        assert_eq!(crate::patch::detect(&new_dir), Some(true));
        assert!(new_dir.join("bin").join("basalt.exe").is_file());
        cleanup(&root);
    }

    // ---- the Python packages of the new folder ----

    #[test]
    fn deps_follow_requirements_when_the_release_ships_them() {
        let root = temp_dir("deps_requirements");
        let (old, new) = (root.join("old"), root.join("new"));
        write(&old.join("requirements.txt"), "a==1\n");
        write(&new.join("requirements.txt"), "a==1\r\n");
        assert_eq!(super::deps_needed(&old, &new, true), super::Deps::None);
        write(&new.join("requirements.txt"), "a==2\n");
        assert_eq!(super::deps_needed(&old, &new, true), super::Deps::Requirements);
        cleanup(&root);
    }

    #[test]
    fn deps_follow_the_lock_when_the_release_ships_no_requirements() {
        let root = temp_dir("deps_lock");
        let (old, new) = (root.join("old"), root.join("new"));
        // The old folder's requirements.txt was carried into the new one; it says nothing about this release.
        write(&old.join("requirements.txt"), "a==1\n");
        write(&new.join("requirements.txt"), "a==1\n");
        write(&old.join("uv.lock"), "lock 1\n");
        write(&new.join("uv.lock"), "lock 1\r\n");
        assert_eq!(super::deps_needed(&old, &new, false), super::Deps::None, "same lock, other line endings");
        write(&new.join("uv.lock"), "lock 2\n");
        assert_eq!(super::deps_needed(&old, &new, false), super::Deps::Lock, "another lock");
        fs::remove_file(old.join("uv.lock")).unwrap();
        assert_eq!(super::deps_needed(&old, &new, false), super::Deps::Lock, "an old folder from before the lock");
        fs::remove_file(new.join("uv.lock")).unwrap();
        assert_eq!(super::deps_needed(&old, &new, false), super::Deps::None, "nothing to follow");
        cleanup(&root);
    }

    /// A stand-in program: appends "<cwd>|<first three arguments>" to `record` and exits with `code`.
    fn fake_program(path: &Path, record: &Path, code: i32) {
        write(path, &format!("@echo off\r\necho %CD%^|%1 %2 %3>>\"{}\"\r\nexit /b {code}\r\n", record.display()));
    }

    fn recorded(record: &Path) -> String {
        fs::read_to_string(record).unwrap_or_default().to_lowercase()
    }

    #[test]
    fn uv_syncs_the_locked_packages_in_the_new_folder() {
        let root = temp_dir("sync_uv");
        let new = root.join("new");
        fs::create_dir_all(&new).unwrap();
        let (uv, python, record) = (root.join("uv.cmd"), root.join("python.cmd"), root.join("record.txt"));
        fake_program(&uv, &record, 0);
        fake_program(&python, &root.join("python-record.txt"), 0);
        super::sync_packages(&new, Some(&uv), &python).unwrap();
        let seen = recorded(&record);
        assert!(seen.contains(&new.display().to_string().to_lowercase()), "run in the new folder: {seen}");
        assert!(seen.contains("sync --locked --inexact"), "{seen}");
        assert!(!root.join("python-record.txt").exists(), "pip is only the fallback");
        cleanup(&root);
    }

    #[test]
    fn pip_installs_the_pyproject_pins_when_uv_is_missing_or_fails() {
        for uv_fails in [false, true] {
            let root = temp_dir("sync_pip");
            let new = root.join("new");
            fs::create_dir_all(&new).unwrap();
            let (uv, python) = (root.join("uv.cmd"), root.join("python.cmd"));
            let (uv_record, record) = (root.join("uv-record.txt"), root.join("python-record.txt"));
            fake_program(&uv, &uv_record, 1);
            fake_program(&python, &record, 0);
            super::sync_packages(&new, if uv_fails { Some(&uv) } else { None }, &python).unwrap();
            assert_eq!(uv_record.exists(), uv_fails, "uv is tried when there is one");
            let seen = recorded(&record);
            // Isolated mode (the folder is not on the path), then the script that reads pyproject.toml.
            assert!(seen.contains("-i -c "), "{seen}");
            assert!(seen.contains(&new.display().to_string().to_lowercase()), "run in the new folder: {seen}");
            assert!(super::PIP_PINS_SCRIPT.contains("pyproject.toml") && super::PIP_PINS_SCRIPT.contains("pip"));
            assert!(!super::PIP_PINS_SCRIPT.contains('\n'), "one line, so it survives any shell");
            cleanup(&root);
        }
    }

    #[test]
    fn failing_both_ways_says_how_to_fix_it() {
        let root = temp_dir("sync_fails");
        let new = root.join("new");
        fs::create_dir_all(&new).unwrap();
        let (uv, python) = (root.join("uv.cmd"), root.join("python.cmd"));
        fake_program(&uv, &root.join("a.txt"), 1);
        fake_program(&python, &root.join("b.txt"), 1);
        let err = super::sync_packages(&new, Some(&uv), &python).unwrap_err();
        assert!(err.contains("uv sync"), "{err}");
        let err = super::sync_packages(&new, None, &root.join("no-such-python.exe")).unwrap_err();
        assert!(err.contains("uv sync"), "{err}");
        cleanup(&root);
    }

    #[test]
    fn uv_is_looked_for_in_the_given_folders_in_order() {
        let root = temp_dir("find_uv");
        let (a, b) = (root.join("a"), root.join("b"));
        write(&b.join("uv.exe"), "x");
        assert_eq!(super::uv_in(&[a.clone(), b.clone()]), Some(b.join("uv.exe")));
        write(&a.join("uv.exe"), "x");
        assert_eq!(super::uv_in(&[a.clone(), b]), Some(a.join("uv.exe")));
        assert_eq!(super::uv_in(&[root.join("none")]), None);
        cleanup(&root);
    }

    /// An old folder that has a venv (a file that is no program) and a lock; the release ships no requirements.txt.
    fn lock_scenario(name: &str, old_lock: &str, new_lock: &str, venv: bool) -> (PathBuf, Result<PathBuf, String>) {
        let root = temp_dir(name);
        let old = root.join("old");
        make_old_dir(&old, false);
        write(&old.join("requirements.txt"), "a==1\n");
        write(&old.join("uv.lock"), old_lock);
        if venv {
            write(&old.join(".venv").join("Scripts").join("python.exe"), "not a program");
        }
        let zip = make_release_zip_with(&root, false, None, &[("uv.lock", new_lock)]);
        let mut release = test_release();
        release.sha256 = super::sha256_file(&zip).unwrap();
        let fetch = copy_fetch(&zip);
        let req = super::InstallRequest { old_dir: &old, release: &release, after_update: "", need_effort_end: false, uv: None };
        let result = super::install(&req, &fetch, &no_step);
        (root, result)
    }

    #[test]
    fn a_changed_lock_is_not_hidden_by_the_requirements_carried_over() {
        let (root, result) = lock_scenario("install_lock_changed", "lock 1\n", "lock 2\n", true);
        let err = result.unwrap_err();
        assert!(err.contains("uv sync"), "{err}");
        assert!(!root.join("basalt-v9.9.9-windows-x64").exists(), "nothing half-installed is left");
        cleanup(&root);
    }

    #[test]
    fn an_unchanged_lock_installs_nothing() {
        let (root, result) = lock_scenario("install_lock_same", "lock 1\n", "lock 1\n", true);
        assert!(result.is_ok(), "{:?}", result);
        cleanup(&root);
    }

    #[test]
    fn a_folder_without_a_venv_is_left_without_one() {
        let (root, result) = lock_scenario("install_lock_no_venv", "lock 1\n", "lock 2\n", false);
        let new_dir = result.unwrap();
        assert!(!new_dir.join(".venv").exists());
        cleanup(&root);
    }
}
