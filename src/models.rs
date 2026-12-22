//! 模型庫的純函式：讀 Basalt 設定檔的 models[]、啟動時載入哪個模型、HF 上有哪些 `.basalt` 檔、
//! 本端下載到哪裡、把新模型寫回設定檔。不依賴 Tauri；網路由呼叫端傳进来的 `get` 負責（[`crate::net::get_text`]）。

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Map, Value};

use crate::i18n::pick;
use crate::modelopts;
use crate::news;

/// 設定檔 `models[]` 的一項。`path` 是解析後的完整路徑（相對路徑以設定檔資料夾為基準），
/// 只給後端用、不序列化；`size` 是檔案大小，檔案不存在為 `None`。`index` 是它在 models[]
/// 裡的位置（跳過的 entry 也計入）；`max_context`／`kv`／`max_running` 是有效值（自己的，沒有就用頂層
/// `engine` 的）；`kv_default` 是這個模型架構的第一個 [`modelopts::kv_choices`]，架構未知為 `None`；
/// `max_running_supported` 是這個模型的架構支不支持平行槽位（[`modelopts::supports_max_running`]）。
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ConfigModel {
    pub index: usize,
    pub alias: String,
    pub file: String,
    #[serde(skip)]
    pub path: PathBuf,
    pub size: Option<u64>,
    pub max_context: Option<u64>,
    pub kv: Option<String>,
    pub max_running: Option<u32>,
    pub max_running_supported: bool,
    pub kv_default: Option<String>,
}

/// 設定檔 `models[]` 依序。`config_dir` 是設定檔所在資料夾；相對的 model 路徑以它為基準。
/// alias 缺少時用檔名；file 是路徑最後一段（/ 和 \ 都算分隔）；size 是檔案大小，不存在為 None。
/// 壞 JSON 回空。
pub fn config_models(config_json: &str, config_dir: &Path) -> Vec<ConfigModel> {
    let Ok(parsed) = serde_json::from_str::<Value>(config_json) else {
        return Vec::new();
    };
    let mut models = Vec::new();
    let Some(entries) = parsed.get("models").and_then(|m| m.as_array()) else {
        return models;
    };
    for (index, entry) in entries.iter().enumerate() {
        let Some(model) = entry.get("model").and_then(|v| v.as_str()) else {
            continue;
        };
        let file = model.rsplit(['/', '\\']).next().unwrap_or(model);
        if file.is_empty() {
            continue;
        }
        let alias = entry
            .get("alias")
            .and_then(|v| v.as_str())
            .filter(|a| !a.is_empty())
            .unwrap_or(file);
        let path = PathBuf::from(model);
        let path = if path.is_absolute() { path } else { config_dir.join(path) };
        let size = fs::metadata(&path).ok().map(|m| m.len());
        // 有效值：entry 自己的，沒有就用頂層 engine 的。
        let (own, engine) = modelopts::entry_options(config_json, index).unwrap_or_default();
        let max_context = own.max_context.or(engine.max_context);
        let kv = own.kv.or(engine.kv);
        let max_running = own.max_running.or(engine.max_running);
        let info = modelopts::read_model_info(&path);
        let arch = info.as_ref().and_then(|i| i.arch.as_deref());
        let kv_default = arch.and_then(|arch| modelopts::kv_choices(arch).first().copied()).map(String::from);
        let max_running_supported = arch.is_some_and(modelopts::supports_max_running);
        models.push(ConfigModel {
            index,
            alias: alias.to_string(),
            file: file.to_string(),
            path,
            size,
            max_context,
            kv,
            max_running,
            max_running_supported,
            kv_default,
        });
    }
    models
}

/// 啟動時載入哪個模型的決定。`lazy` 是啟動參數要不要加 `--lazy`；`load` 是有值就要 `POST /v1/load`。
#[derive(Debug, PartialEq)]
pub struct StartupPlan {
    pub lazy: bool,
    pub load: Option<String>,
}

/// choice ""、或等於第一個 alias、或設定檔沒有這個 alias → {lazy:false, load:None}；
/// choice "(none)" → {lazy:true, load:None}；其他 alias → {lazy:true, load:Some(alias)}。
pub fn startup_plan(models: &[ConfigModel], choice: &str) -> StartupPlan {
    let none = StartupPlan { lazy: false, load: None };
    if choice.is_empty() {
        return none;
    }
    if choice == LOAD_NOTHING {
        return StartupPlan { lazy: true, load: None };
    }
    match models.first() {
        // 第一個模型不用 --lazy，也不用另外載入。
        Some(first) if choice == first.alias => none,
        None => none,
        Some(_) if !models.iter().any(|m| m.alias == choice) => none,
        Some(_) => StartupPlan { lazy: true, load: Some(choice.to_string()) },
    }
}

/// 「先不載入」的 choice 值。
pub const LOAD_NOTHING: &str = "(none)";

/// 檔名安不安全：結尾 ".basalt"，不含 '/'、'\\'、':'、".."，不以 '.' 開頭。
pub fn is_safe_model_file(name: &str) -> bool {
    name.ends_with(".basalt")
        && !name.is_empty()
        && !name.starts_with('.')
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains(':')
        && !name.contains("..")
}

/// HF 檔案樹裡的一個 `.basalt` 檔。`sha256` 就是 `lfs.oid`。
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct RemoteFile {
    pub repo: String,
    pub file: String,
    pub size: u64,
    pub sha256: String,
}

fn tree_fail(text: &str) -> String {
    format!(
        "{}{text}",
        pick("無法解析 Hugging Face 回應: ", "Failed to parse the Hugging Face response: ")
    )
}

/// HF `/api/models/{repo}/tree/main` 的 JSON。只收 type=="file"、is_safe_model_file(path)、
/// 有 lfs.oid（就是 sha256）和 size 的項目。壞 JSON 回 Err。
pub fn parse_remote_tree(repo: &str, json: &str) -> Result<Vec<RemoteFile>, String> {
    let data: Vec<Value> = serde_json::from_str(json).map_err(|e| tree_fail(&e.to_string()))?;
    let mut files = Vec::new();
    for item in data {
        if item.get("type").and_then(|v| v.as_str()) != Some("file") {
            continue;
        }
        let Some(path) = item.get("path").and_then(|v| v.as_str()) else {
            continue;
        };
        if !is_safe_model_file(path) {
            continue;
        }
        let lfs = item.get("lfs");
        let Some(oid) = lfs.and_then(|l| l.get("oid")).and_then(|v| v.as_str()) else {
            continue;
        };
        let size = lfs
            .and_then(|l| l.get("size"))
            .or_else(|| item.get("size"))
            .and_then(|v| v.as_u64());
        let Some(size) = size else { continue };
        files.push(RemoteFile {
            repo: repo.to_string(),
            file: path.to_string(),
            size,
            sha256: oid.to_string(),
        });
    }
    Ok(files)
}

/// 用 [`news::LIST_URL`] → [`news::parse_repos`]，對每個有 .basalt 檔的 repo 抓 [`news::tree_url`] →
/// [`parse_remote_tree`]。清單抓不到：回 (空, [錯誤])。單一 repo 失敗：錯誤記進第二個回傳值，其他照列。
pub fn fetch_library(get: &dyn Fn(&str) -> Result<String, String>) -> (Vec<RemoteFile>, Vec<String>) {
    let repos = match get(news::LIST_URL) {
        Ok(text) => match news::parse_repos(&text) {
            Ok(repos) => repos,
            Err(e) => return (Vec::new(), vec![e]),
        },
        Err(e) => return (Vec::new(), vec![e]),
    };
    let mut files = Vec::new();
    let mut errors = Vec::new();
    for repo in &repos {
        if repo.files.is_empty() {
            continue;
        }
        match get(&news::tree_url(&repo.id)) {
            Ok(text) => match parse_remote_tree(&repo.id, &text) {
                Ok(found) => files.extend(found),
                Err(e) => errors.push(format!(
                    "{}{}: {}",
                    pick("無法讀取 repo ", "Failed to read repo "),
                    repo.id,
                    e
                )),
            },
            Err(e) => errors.push(format!(
                "{}{}: {}",
                pick("無法讀取 repo ", "Failed to read repo "),
                repo.id,
                e
            )),
        }
    }
    (files, errors)
}

/// 本端的下載狀態。`Partial` 時附帶的 byte 數是 `.part` 的大小。
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum LocalState {
    Absent,
    Partial,
    Present,
    Different,
}

/// `models_dir/file` 大小等於 size → (Present, 0)；存在但大小不同 → (Different, 0)；
/// 否則有 `models_dir/file.part` → (Partial, 它的大小)；都沒有 → (Absent, 0)。
pub fn local_state(models_dir: &Path, file: &str, size: u64) -> (LocalState, u64) {
    let dest = models_dir.join(file);
    if let Ok(meta) = fs::metadata(&dest) {
        if meta.len() == size {
            return (LocalState::Present, 0);
        }
        return (LocalState::Different, 0);
    }
    let part = models_dir.join(format!("{file}.part"));
    match fs::metadata(&part) {
        Ok(meta) => (LocalState::Partial, meta.len()),
        Err(_) => (LocalState::Absent, 0),
    }
}

/// 設定檔既有 entry 的檔名（model 路徑最後一段）。沒有 model 或空字串回 ""。
fn entry_file(entry: &Value) -> String {
    entry
        .get("model")
        .and_then(|v| v.as_str())
        .map(|m| m.rsplit(['/', '\\']).next().unwrap_or(m).to_string())
        .unwrap_or_default()
}

/// 從既有 entry 複製到新 entry 的欄位（有才複製，其他欄位不複製）。
const COPY_FIELDS: [&str; 3] = ["gpu", "kv", "max-context"];

/// 在 models[] 加一筆。已有任何 entry 的檔名等於 `file` → Ok(None)（不動那個 entry）。
/// alias = file 去掉 ".basalt"，撞名就加 "-2"、"-3"…；model = "models/<file>"。
/// 從第一個「檔名在 same_repo_files 裡」的既有 entry 複製 "gpu"、"kv"、"max-context"（有才複製，
/// 其他欄位不複製）。`max_context` 是 Some 時覆蓋（沒有就加上）"max-context"，從同 repo 複製來的
/// 也被蓋掉；None 維持原行為。回傳 pretty JSON（2 空格，結尾換行），既有 key 順序保持不變。
/// 不是物件或沒有 models 陣列 → Err。
pub fn add_to_config(config_json: &str, file: &str, same_repo_files: &[String], max_context: Option<u64>) -> Result<Option<String>, String> {
    let bad = || {
        pick(
            "設定檔格式不良：需要物件與 models 陣列",
            "Bad config: expected an object with a models array",
        )
    };
    let mut root: Value = serde_json::from_str(config_json).map_err(|_| bad())?;
    let obj = root.as_object_mut().ok_or_else(bad)?;
    // 既有 entry 的檔名與 alias（先算好，再動 models 陣列）。
    let existing: Vec<Value> = obj
        .get("models")
        .and_then(|m| m.as_array())
        .cloned()
        .ok_or_else(bad)?;
    if existing.iter().any(|e| entry_file(e) == file) {
        return Ok(None);
    }
    let taken: Vec<String> = existing
        .iter()
        .filter_map(|e| e.get("alias").and_then(|v| v.as_str()))
        .filter(|a| !a.is_empty())
        .map(String::from)
        .collect();
    let base = file.strip_suffix(".basalt").unwrap_or(file);
    let mut alias = base.to_string();
    let mut n = 2;
    while taken.iter().any(|a| *a == alias) {
        alias = format!("{base}-{n}");
        n += 1;
    }
    let mut entry = Map::new();
    entry.insert("alias".into(), Value::String(alias));
    entry.insert("model".into(), Value::String(format!("models/{file}")));
    // 同 repo 的既有 entry：gpu／kv／max-context 有才複製。
    if let Some(source) = existing
        .iter()
        .find(|e| same_repo_files.iter().any(|f| *f == entry_file(e)))
    {
        for field in COPY_FIELDS {
            if let Some(value) = source.get(field) {
                entry.insert(field.into(), value.clone());
            }
        }
    }
    // 下載時選的 context：蓋過從同 repo 複製來的值。
    if let Some(value) = max_context {
        entry.insert("max-context".into(), Value::Number(value.into()));
    }
    obj.get_mut("models")
        .and_then(|m| m.as_array_mut())
        .ok_or_else(bad)?
        .push(Value::Object(entry));
    let mut text = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    text.push('\n');
    Ok(Some(text))
}

/// 本端模型檔相對遠端的版本：Current（最新）、Outdated（有新版）、Unknown（查不出來）。
#[derive(Serialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Version {
    Current,
    Outdated,
    Unknown,
}

/// 用雜湊記錄判斷版本：`cached` 是 [`crate::hashes::cached`] 記下的 sha256，`remote_sha` 是遠端的
/// sha256。大小寫不拘：相同 → Current，不同 → Outdated，沒有記錄（None）→ Unknown。
pub fn version_of(cached: Option<&str>, remote_sha: &str) -> Version {
    match cached {
        Some(hash) if hash.eq_ignore_ascii_case(remote_sha) => Version::Current,
        Some(_) => Version::Outdated,
        None => Version::Unknown,
    }
}

/// 移除 models[] 裡所有檔名等於 `file` 的 entry，回 (新的 JSON, 被移除的 alias)。沒有就 Ok(None)。
/// 被移除的 alias 缺少或空字串就用檔名。格式與 [`add_to_config`] 相同：pretty JSON（2 空格，結尾
/// 換行），key 順序保持不變。不是物件或沒有 models 陣列 → Err。
pub fn remove_from_config(config_json: &str, file: &str) -> Result<Option<(String, Vec<String>)>, String> {
    let bad = || {
        pick(
            "設定檔格式不良：需要物件與 models 陣列",
            "Bad config: expected an object with a models array",
        )
    };
    let mut root: Value = serde_json::from_str(config_json).map_err(|_| bad())?;
    let obj = root.as_object_mut().ok_or_else(bad)?;
    let models = obj
        .get_mut("models")
        .and_then(|m| m.as_array_mut())
        .ok_or_else(bad)?;
    let mut removed = Vec::new();
    models.retain(|entry| {
        if entry_file(entry) != file {
            return true;
        }
        let alias = entry
            .get("alias")
            .and_then(|v| v.as_str())
            .filter(|a| !a.is_empty())
            .unwrap_or(file);
        removed.push(alias.to_string());
        false
    });
    if removed.is_empty() {
        return Ok(None);
    }
    let mut text = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    text.push('\n');
    Ok(Some((text, removed)))
}

/// 先把原檔複製成 `<檔名>.bak-launcher-<stamp>`，再寫 `<檔名>.tmp` 並 rename 蓋過原檔。
pub fn save_config(path: &Path, new_text: &str, stamp: u64) -> Result<(), String> {
    let backup = path.with_file_name(format!(
        "{}.bak-launcher-{stamp}",
        path.file_name().unwrap_or_default().to_string_lossy()
    ));
    fs::copy(path, &backup).map_err(|e| {
        format!(
            "{}{}: {e}",
            pick("無法備份 ", "Failed to back up "),
            path.display()
        )
    })?;
    let tmp = path.with_file_name(format!("{}.tmp", path.file_name().unwrap_or_default().to_string_lossy()));
    fs::write(&tmp, new_text).map_err(|e| {
        format!(
            "{}{}: {e}",
            pick("無法寫入 ", "Failed to write "),
            tmp.display()
        )
    })?;
    fs::rename(&tmp, path).map_err(|e| {
        format!(
            "{}{}: {e}",
            pick("無法取代 ", "Failed to replace "),
            path.display()
        )
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::news::{tree_url, LIST_URL};

    /// 每次測試用自己的獨立資料夾，避免互相干擾。
    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "basalt-launcher-models-{}-{name}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn cm(alias: &str, file: &str) -> ConfigModel {
        ConfigModel {
            index: 0,
            alias: alias.into(),
            file: file.into(),
            path: PathBuf::from(file),
            size: None,
            max_context: None,
            kv: None,
            max_running: None,
            max_running_supported: false,
            kv_default: None,
        }
    }

    /// 設定檔：alias＋相對路徑（檔案存在）、沒有 alias、指向不存在的檔案。
    fn config_json() -> String {
        r#"{
          "models": [
            {"alias": "Alpha", "model": "models/alpha.basalt"},
            {"model": "beta.basalt"},
            {"alias": "Gamma", "model": "no/such/gamma.basalt"}
          ]
        }"#
        .to_string()
    }

    #[test]
    fn config_models_reads_alias_file_and_size() {
        let dir = temp_dir("config-models");
        fs::create_dir_all(dir.join("models")).unwrap();
        fs::write(dir.join("models").join("alpha.basalt"), b"abc").unwrap();
        let models = super::config_models(&config_json(), &dir);
        assert_eq!(models.len(), 3);
        // alias 有就用 alias，沒有就用檔名；file 只取最後一段。
        assert_eq!(models[0].alias, "Alpha");
        assert_eq!(models[0].file, "alpha.basalt");
        assert_eq!(models[0].size, Some(3));
        assert_eq!(models[0].path, dir.join("models").join("alpha.basalt"));
        assert_eq!(models[1].alias, "beta.basalt");
        assert_eq!(models[1].file, "beta.basalt");
        assert_eq!(models[1].path, dir.join("beta.basalt"));
        // 檔案不存在 → size 為 None。
        assert_eq!(models[2].size, None);
        // 壞 JSON、沒有 models → 空。
        assert!(super::config_models("not json", &dir).is_empty());
        assert!(super::config_models("{}", &dir).is_empty());
    }

    /// index 算進跳過的 entry；max_context／kv 用自己的，沒有就繼承 engine 的。
    #[test]
    fn config_models_reports_index_and_options() {
        let dir = temp_dir("config-models-index");
        let json = r#"{
          "engine": {"max-context": 8192, "kv": "fp16"},
          "models": [
            {"alias": "Broken"},
            {"alias": "Alpha", "model": "models/alpha.basalt"},
            {"alias": "Beta", "model": "models/beta.basalt", "max-context": 4096, "kv": "int8"}
          ]
        }"#
        .to_string();
        let models = super::config_models(&json, &dir);
        // 沒有 model 的 entry 被跳過，但 index 仍然計入。
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].index, 1);
        assert_eq!(models[0].alias, "Alpha");
        // engine 的值被繼承；檔案不存在 → kv_default 為 None。
        assert_eq!(models[0].max_context, Some(8192));
        assert_eq!(models[0].kv.as_deref(), Some("fp16"));
        assert_eq!(models[0].kv_default, None);
        // entry 自己設的就用自己設的。
        assert_eq!(models[1].index, 2);
        assert_eq!(models[1].max_context, Some(4096));
        assert_eq!(models[1].kv.as_deref(), Some("int8"));
        assert_eq!(models[1].max_running, None);
    }

    /// 建一個假的 `.basalt` 檔，`meta` 只給 `gguf_kv`（和 `modelopts` 的測試同一個格式）。
    fn fake_basalt(dir: &Path, name: &str, gguf: &str) -> PathBuf {
        let meta = format!(r#"{{"gguf_kv":{gguf}}}"#);
        const HEADER_LEN: usize = 64;
        const ENTRY_LEN: usize = 128;
        const NAME_LEN: usize = 64;
        let weights = b"fake weight bytes";
        let weights_offset = (HEADER_LEN + 2 * ENTRY_LEN) as u64;
        let meta_offset = weights_offset + weights.len() as u64;
        let entry = |name: &str, offset: u64, size: u64| -> [u8; ENTRY_LEN] {
            let mut e = [0u8; ENTRY_LEN];
            e[..name.len()].copy_from_slice(name.as_bytes());
            e[NAME_LEN..NAME_LEN + 8].copy_from_slice(&offset.to_le_bytes());
            e[NAME_LEN + 8..NAME_LEN + 16].copy_from_slice(&size.to_le_bytes());
            e
        };
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"BASALTMF");
        bytes.extend_from_slice(&2u32.to_le_bytes());
        bytes.extend_from_slice(&2u32.to_le_bytes());
        bytes.extend_from_slice(&[0u8; 48]);
        bytes.extend_from_slice(&entry("weights", weights_offset, weights.len() as u64));
        bytes.extend_from_slice(&entry("meta", meta_offset, meta.len() as u64));
        bytes.extend_from_slice(weights);
        bytes.extend_from_slice(meta.as_bytes());
        let path = dir.join(name);
        fs::write(&path, &bytes).unwrap();
        path
    }

    /// `max_running` 是 entry 自己的，沒有就繼承 engine 的；`max_running_supported` 看模型的架構。
    #[test]
    fn config_models_reports_max_running_and_support() {
        let dir = temp_dir("config-models-running");
        fs::create_dir_all(dir.join("models")).unwrap();
        let qwen = fake_basalt(&dir.join("models"), "alpha.basalt", r#"{"general.architecture":"qwen35","qwen35.context_length":32768}"#);
        let ernie = fake_basalt(&dir.join("models"), "beta.basalt", r#"{"general.architecture":"ernie55"}"#);
        assert!(modelopts::read_model_info(&qwen).is_some());
        assert!(modelopts::read_model_info(&ernie).is_some());
        let json = r#"{
          "engine": {"max-running": 2},
          "models": [
            {"alias": "Alpha", "model": "models/alpha.basalt", "max-running": 8},
            {"alias": "Beta", "model": "models/beta.basalt"}
          ]
        }"#
        .to_string();
        let models = super::config_models(&json, &dir);
        // 自己的優先；qwen35 支援平行槽位。
        assert_eq!(models[0].max_running, Some(8));
        assert!(models[0].max_running_supported);
        // 沒有就繼承 engine 的；ernie55 不支援。
        assert_eq!(models[1].max_running, Some(2));
        assert!(!models[1].max_running_supported);
        // KV 預設值仍照舊。
        assert_eq!(models[0].kv_default.as_deref(), Some("fp16"));
        assert_eq!(models[1].kv_default.as_deref(), Some("fp8"));
    }

    #[test]
    fn startup_plan_cases() {
        let models = vec![cm("Alpha", "alpha.basalt"), cm("Beta", "beta.basalt")];
        let none = StartupPlan { lazy: false, load: None };
        // 五種情況：空、第一個 alias、設定檔沒有的 alias、"(none)"、其他 alias。
        assert_eq!(super::startup_plan(&models, ""), none);
        assert_eq!(super::startup_plan(&models, "Alpha"), none);
        assert_eq!(super::startup_plan(&models, "Zed"), none);
        assert_eq!(
            super::startup_plan(&models, LOAD_NOTHING),
            StartupPlan { lazy: true, load: None }
        );
        assert_eq!(
            super::startup_plan(&models, "Beta"),
            StartupPlan { lazy: true, load: Some("Beta".into()) }
        );
        // 空的 models 清單也不應該panic。
        assert_eq!(super::startup_plan(&[], ""), none);
        assert_eq!(super::startup_plan(&[], "Beta").load, None);
    }

    #[test]
    fn unsafe_model_file_names_are_refused() {
        for ok in ["a.basalt", "my-model.basalt", "Qwen3_30B-A3B.basalt"] {
            assert!(super::is_safe_model_file(ok), "{ok}");
        }
        for bad in [
            "sub/a.basalt",
            "sub\\a.basalt",
            "C:a.basalt",
            "../a.basalt",
            "a..basalt",
            ".hidden.basalt",
            ".basalt",
            "a.basalt.exe",
            "a.txt",
            "",
        ] {
            assert!(!super::is_safe_model_file(bad), "{bad}");
        }
    }

    /// alpha 的樹：有 lfs 的 a.basalt、只有 oid 的 b.basalt、沒 size 的 c.basalt、
    /// 路徑有斜線的 d.basalt、資料夾、非 .basalt 檔。
    fn tree_json() -> String {
        r#"[
          {"type": "directory", "path": "sub"},
          {"type": "file", "path": "a.basalt", "lfs": {"oid": "aaa", "size": 10}},
          {"type": "file", "path": "b.basalt", "oid": "plain", "size": 5},
          {"type": "file", "path": "c.basalt", "lfs": {"oid": "ccc"}},
          {"type": "file", "path": "sub/d.basalt", "lfs": {"oid": "ddd", "size": 7}},
          {"type": "file", "path": "readme.md", "lfs": {"oid": "x", "size": 1}}
        ]"#
        .to_string()
    }

    #[test]
    fn remote_tree_keeps_only_basalt_files_with_sha() {
        let files = super::parse_remote_tree("jesdga/alpha", &tree_json()).unwrap();
        assert_eq!(
            files,
            vec![RemoteFile {
                repo: "jesdga/alpha".into(),
                file: "a.basalt".into(),
                size: 10,
                sha256: "aaa".into(),
            }]
        );
        // 壞 JSON → Err（預設語系是繁中）。
        assert!(super::parse_remote_tree("jesdga/alpha", "not json").is_err());
    }

    /// 清單：alpha、beta（沒有 .basalt）、gamma。
    fn list_json() -> String {
        r#"[
          {"id": "jesdga/alpha", "siblings": [{"rfilename": "a.basalt"}]},
          {"id": "jesdga/beta", "siblings": [{"rfilename": "notes.txt"}]},
          {"id": "jesdga/gamma", "siblings": [{"rfilename": "g.basalt"}]}
        ]"#
        .to_string()
    }

    #[test]
    fn library_keeps_going_when_one_repo_fails() {
        let get = |url: &str| -> Result<String, String> {
            match url {
                u if u == LIST_URL => Ok(list_json()),
                u if u == tree_url("jesdga/alpha") => Ok(tree_json()),
                u if u == tree_url("jesdga/gamma") => Err("offline".into()),
                u => Err(format!("no fake for {u}")),
            }
        };
        let (files, errors) = super::fetch_library(&get);
        // gamma 失敗，alpha 照列；beta 沒有 .basalt，不抓也不報錯。
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].file, "a.basalt");
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("gamma"), "{}", errors[0]);
        // 清單抓不到：回 (空, [錯誤])。
        let down = |_: &str| -> Result<String, String> { Err("offline".into()) };
        let (files, errors) = super::fetch_library(&down);
        assert!(files.is_empty());
        assert_eq!(errors.len(), 1);
    }

    #[test]
    fn local_state_cases() {
        let dir = temp_dir("local-state");
        let file = "m.basalt";
        // 都沒有 → Absent。
        assert_eq!(super::local_state(&dir, file, 10), (LocalState::Absent, 0));
        // 大小相同 → Present；不同 → Different。
        fs::write(dir.join(file), b"0123456789").unwrap();
        assert_eq!(super::local_state(&dir, file, 10), (LocalState::Present, 0));
        fs::write(dir.join(file), b"0123").unwrap();
        assert_eq!(super::local_state(&dir, file, 10), (LocalState::Different, 0));
        // 正式檔不在、有 .part → Partial＋它的大小。
        fs::remove_file(dir.join(file)).unwrap();
        fs::write(dir.join(format!("{file}.part")), b"012345").unwrap();
        assert_eq!(super::local_state(&dir, file, 10), (LocalState::Partial, 6));
    }

    /// 三個既有 entry：A 有 gpu、kv；B（同 repo）有 max-context、tail-role-token（不可複製）；
    /// C 的檔名不在 same_repo_files，即使有 gpu 也不可複製。
    fn two_entry_config() -> String {
        r#"{
          "models": [
            {"alias": "A", "model": "models/alpha.basalt", "gpu": "0", "kv": false},
            {"alias": "B", "model": "models/beta.basalt", "max-context": 8192, "tail-role-token": "x"},
            {"alias": "C", "model": "models/gamma.basalt", "gpu": "1"}
          ]
        }"#
        .to_string()
    }

    #[test]
    fn add_copies_gpu_settings_from_same_repo() {
        let out = super::add_to_config(
            &two_entry_config(),
            "z.basalt",
            &["beta.basalt".to_string(), "z.basalt".to_string()],
            None,
        )
        .unwrap()
        .expect("有新 entry");
        let parsed: Value = serde_json::from_str(&out).unwrap();
        let added = parsed["models"].as_array().unwrap().last().unwrap();
        // 從 B 複製 max-context；gpu、kv 在 B 沒有就不複製（即使 C 有 gpu）；tail-role-token 一定不複製。
        assert_eq!(added["alias"], "z");
        assert_eq!(added["model"], "models/z.basalt");
        assert_eq!(added["max-context"], 8192);
        assert!(added.get("gpu").is_none());
        assert!(added.get("kv").is_none());
        assert!(added.get("tail-role-token").is_none());
        // 不是物件或沒有 models 陣列 → Err。
        assert!(super::add_to_config("[]", "x.basalt", &[], None).is_err());
        assert!(super::add_to_config("{}", "x.basalt", &[], None).is_err());
        assert!(super::add_to_config("not json", "x.basalt", &[], None).is_err());
    }

    /// `max_context` 是 Some 時蓋過從同 repo 複製來的 `max-context`；沒有的就加上；None 維持原行為。
    #[test]
    fn add_max_context_overrides_the_copied_one() {
        // B 有 max-context 8192，蓋成 131072。
        let out = super::add_to_config(&two_entry_config(), "z.basalt", &["beta.basalt".to_string()], Some(131072))
            .unwrap()
            .expect("有新 entry");
        let parsed: Value = serde_json::from_str(&out).unwrap();
        let added = parsed["models"].as_array().unwrap().last().unwrap();
        assert_eq!(added["max-context"], 131072);
        // 既有的 entry 不動。
        assert_eq!(parsed["models"][1]["max-context"], 8192);
        // 沒有同 repo 的 entry：沒有就加上，位置在 alias／model 之後。
        let out = super::add_to_config(&two_entry_config(), "z.basalt", &[], Some(4096)).unwrap().unwrap();
        let parsed: Value = serde_json::from_str(&out).unwrap();
        let added = parsed["models"].as_array().unwrap().last().unwrap();
        assert_eq!(added["max-context"], 4096);
        // 沒有同 repo 的 entry 時 key 依插入順序：alias、model、max-context。
        // 檔名已在設定檔裡 → Ok(None)，不管傳不傳 context。
        assert_eq!(super::add_to_config(&two_entry_config(), "beta.basalt", &[], Some(131072)).unwrap(), None);
    }

    #[test]
    fn add_without_sibling_has_only_alias_and_model() {
        let config = r#"{"models": [{"alias": "A", "model": "models/alpha.basalt", "gpu": "0"}]}"#;
        let out = super::add_to_config(config, "x.basalt", &[], None).unwrap().expect("有新 entry");
        let parsed: Value = serde_json::from_str(&out).unwrap();
        let added = parsed["models"].as_array().unwrap().last().unwrap();
        assert_eq!(
            added,
            &serde_json::json!({"alias": "x", "model": "models/x.basalt"})
        );
        // 既有 entry 原封不動。
        assert_eq!(parsed["models"][0]["gpu"], "0");
    }

    #[test]
    fn add_is_none_when_file_already_listed() {
        let config = r#"{"models": [{"alias": "A", "model": "models/alpha.basalt"}]}"#;
        // 檔名相同就是已有，不管路徑寫法。
        assert_eq!(super::add_to_config(config, "alpha.basalt", &[], None).unwrap(), None);
        let backslash = r#"{"models": [{"alias": "A", "model": "sub\\alpha.basalt"}]}"#;
        assert_eq!(super::add_to_config(backslash, "alpha.basalt", &[], None).unwrap(), None);
    }

    #[test]
    fn add_keeps_key_order() {
        let config = r#"{"api_key": "k", "models": [{"model": "alpha.basalt", "alias": "A"}], "port": 8080}"#;
        let out = super::add_to_config(config, "b.basalt", &[], None).unwrap().expect("有新 entry");
        // 頂層 key 順序不變：api_key → models → port。
        let key_at = |needle: &str| out.find(needle).unwrap_or_else(|| panic!("missing {needle}"));
        assert!(key_at("\"api_key\"") < key_at("\"models\""));
        assert!(key_at("\"models\"") < key_at("\"port\""));
        // 既有 entry 的 key 順序（model 在前、alias 在後）也不變。
        assert!(out.find(r#""model": "alpha.basalt""#).unwrap() < out.find(r#""alias": "A""#).unwrap());
        // 新 entry 加在 models[] 最後，結尾是換行。
        assert!(out.trim_end().ends_with('}'));
        assert!(out.ends_with('\n'));
        assert!(out.contains(r#""model": "models/b.basalt""#));
    }

    #[test]
    fn add_suffixes_a_taken_alias() {
        let config = r#"{"models": [
          {"alias": "beta", "model": "other.basalt"},
          {"alias": "beta-2", "model": "elsewhere.basalt"}
        ]}"#;
        let out = super::add_to_config(config, "beta.basalt", &[], None).unwrap().expect("有新 entry");
        let parsed: Value = serde_json::from_str(&out).unwrap();
        let added = parsed["models"].as_array().unwrap().last().unwrap();
        // beta、beta-2 都被占用 → beta-3。
        assert_eq!(added["alias"], "beta-3");
        // 沒撞名就是檔名本身。
        let out = super::add_to_config(r#"{"models": []}"#, "beta.basalt", &[], None).unwrap().unwrap();
        let parsed: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(parsed["models"][0]["alias"], "beta");
    }

    #[test]
    fn version_of_cases() {
        // 相同 → Current（大小寫不拘）；不同 → Outdated；沒有記錄 → Unknown。
        assert_eq!(super::version_of(Some("abc123"), "ABC123"), super::Version::Current);
        assert_eq!(super::version_of(Some("abc123"), "abc123"), super::Version::Current);
        assert_eq!(super::version_of(Some("abc123"), "def456"), super::Version::Outdated);
        assert_eq!(super::version_of(None, "abc123"), super::Version::Unknown);
    }

    #[test]
    fn remove_takes_matching_entries_and_keeps_order() {
        let config = r#"{"api_key": "k", "models": [
          {"alias": "A", "model": "models/a.basalt"},
          {"alias": "B", "model": "models/b.basalt"},
          {"model": "sub/a.basalt", "gpu": "0"},
          {"alias": "D", "model": "models/d.basalt"}
        ], "port": 8080}"#;
        let (out, removed) = super::remove_from_config(config, "a.basalt").unwrap().expect("有移除");
        // 兩個檔名相同的 entry 都移除；沒有 alias 的那筆用檔名；順序與頂層 key 不變。
        assert_eq!(removed, vec!["A".to_string(), "a.basalt".to_string()]);
        let parsed: Value = serde_json::from_str(&out).unwrap();
        let files: Vec<String> = parsed["models"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["model"].as_str().unwrap().rsplit('/').next().unwrap().to_string())
            .collect();
        assert_eq!(files, vec!["b.basalt".to_string(), "d.basalt".to_string()]);
        let key_at = |needle: &str| out.find(needle).unwrap_or_else(|| panic!("missing {needle}"));
        assert!(key_at("\"api_key\"") < key_at("\"models\""));
        assert!(key_at("\"models\"") < key_at("\"port\""));
        // 格式與 add_to_config 相同：pretty、結尾換行。
        assert!(out.ends_with('\n'));
        assert!(out.contains("\n  \"models\""));
        // 不是物件或沒有 models 陣列 → Err。
        assert!(super::remove_from_config("[]", "a.basalt").is_err());
        assert!(super::remove_from_config("{}", "a.basalt").is_err());
        assert!(super::remove_from_config("not json", "a.basalt").is_err());
    }

    #[test]
    fn remove_is_none_when_not_listed() {
        let config = r#"{"models": [{"alias": "A", "model": "models/a.basalt"}]}"#;
        // 檔名不同 → Ok(None)，設定檔原封不動。
        assert_eq!(super::remove_from_config(config, "zzz.basalt").unwrap(), None);
        // 空的 models 陣列也是 None。
        assert_eq!(super::remove_from_config(r#"{"models": []}"#, "a.basalt").unwrap(), None);
    }

    #[test]
    fn save_config_keeps_a_backup() {
        let dir = temp_dir("save-config");
        let path = dir.join("config.json");
        fs::write(&path, "old").unwrap();
        super::save_config(&path, "new", 123).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
        let backup = dir.join("config.json.bak-launcher-123");
        assert_eq!(fs::read_to_string(&backup).unwrap(), "old");
        // 暫存檔不留在目錄裡。
        assert!(!dir.join("config.json.tmp").exists());
        // 原檔寫不進去 → Err。
        let file_as_dir = dir.join("file.txt");
        fs::write(&file_as_dir, "x").unwrap();
        assert!(super::save_config(&file_as_dir.join("sub").join("config.json"), "n", 1).is_err());
    }
}