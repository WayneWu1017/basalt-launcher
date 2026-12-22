use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::i18n::pick;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct EnvVar {
    pub name: String,
    pub value: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub basalt_dir: String,
    pub config_file: String,
    pub host: String,
    pub port: u16,
    pub allowed_hosts: Vec<String>,
    pub env: Vec<EnvVar>,
    pub effort_end: bool,
    /// Start Basalt with `--vision dynamic` so models can read images.
    pub vision: bool,
    pub extra_args: String,
    pub close_stops_basalt: bool,
    /// Minimising the control window hides it in the tray instead of leaving a taskbar button.
    pub minimize_to_tray: bool,
    /// `auto` (follow Windows), `zh-TW` or `en`.
    pub language: String,
    pub key_file: String,
    /// 更新完成後要執行的指令；`{dir}` 代表新版資料夾。空字串代表不執行。
    pub after_update: String,
    /// 啟動時載入哪個模型（設定檔 `models[]` 的 alias，或 [`crate::models::LOAD_NOTHING`]）。
    /// 空字串代表照設定檔的順序（第一個）。
    pub startup_model: String,
    /// Unload the model after this many idle minutes; 0 = never.
    pub idle_unload_min: u32,
    /// RAM for parked conversations in GiB; 0 = Basalt's default.
    pub conversation_cache_gib: u32,
    /// Download speed limit in MB/s (1 MB = 1024*1024 bytes); 0 = no limit, at most 10000.
    pub download_limit_mbs: u32,
}

/// `%APPDATA%\basalt-launcher`
pub fn settings_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("basalt-launcher")
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            basalt_dir: String::new(),
            config_file: "basalt_config.json".to_string(),
            host: "127.0.0.1".to_string(),
            port: 8080,
            allowed_hosts: Vec::new(),
            env: Vec::new(),
            effort_end: false,
            vision: false,
            extra_args: String::new(),
            close_stops_basalt: false,
            minimize_to_tray: false,
            language: "auto".to_string(),
            after_update: String::new(),
            startup_model: String::new(),
            key_file: settings_dir()
                .join("api-key.txt")
                .to_string_lossy()
                .into_owned(),
            idle_unload_min: 0,
            conversation_cache_gib: 0,
            download_limit_mbs: DEFAULT_DOWNLOAD_LIMIT_MBS,
        }
    }
}

/// 下載限速的預設值（MB/s）；`Settings.download_limit_mbs` 用。
pub const DEFAULT_DOWNLOAD_LIMIT_MBS: u32 = 10;
/// `download_limit_mbs` 的上限（MB/s）。
pub const DOWNLOAD_LIMIT_MAX_MBS: u32 = 10000;

/// 讀取設定檔；檔案不存在時回傳預設值。錯誤訊息一律含檔案路徑。
pub fn load(path: &Path) -> Result<Settings, String> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Settings::default()),
        Err(e) => return Err(format!("{}: {}", path.display(), e)),
    };
    parse_settings(&text).map_err(|e| format!("{}: {}", path.display(), e))
}

/// 存檔（自動建立目錄）。用 `serde_json::to_string_pretty`；結構裡沒有 key 欄位，
/// 所以舊檔案手寫的 `api_key` 之類內容不會被寫回。
pub fn save(path: &Path, s: &Settings) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("{}: {}", parent.display(), e))?;
        }
    }
    let text = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    fs::write(path, text).map_err(|e| format!("{}: {}", path.display(), e))
}

/// 回傳欄位問題列表；空 vec 代表通過。
pub fn validate(s: &Settings) -> Vec<String> {
    let mut problems = Vec::new();
    if s.port == 0 {
        problems.push(pick("port 不可為 0", "port cannot be 0"));
    }
    if s.host.trim().is_empty() {
        problems.push(pick("host 不可為空", "host cannot be empty"));
    }
    if !crate::i18n::is_valid_setting(&s.language) {
        problems.push(pick(
            "language 只能是 auto、zh-TW 或 en",
            "language must be auto, zh-TW or en",
        ));
    }
    for entry in &s.allowed_hosts {
        if entry.is_empty() {
            problems.push(pick("allowed_hosts 有空白項目", "allowed_hosts has an empty entry"));
        } else if entry.contains("://") {
            problems.push(pick(
                &format!("allowed_hosts 項目含網址 scheme：{}", entry),
                &format!("allowed_hosts entry contains a URL scheme: {}", entry),
            ));
        } else if entry.chars().any(char::is_whitespace) {
            problems.push(pick(
                &format!("allowed_hosts 項目含空白：{}", entry),
                &format!("allowed_hosts entry contains whitespace: {}", entry),
            ));
        } else if has_port(entry) {
            problems.push(pick(
                &format!("allowed_hosts 項目含連接埠：{}", entry),
                &format!("allowed_hosts entry contains a port: {}", entry),
            ));
        }
    }
    if s.idle_unload_min > 1440 {
        problems.push(pick(
            "idle_unload_min 不可超過 1440 分鐘",
            "idle_unload_min cannot be more than 1440 minutes",
        ));
    }
    if s.conversation_cache_gib > 1024 {
        problems.push(pick(
            "conversation_cache_gib 不可超過 1024 GiB",
            "conversation_cache_gib cannot be more than 1024 GiB",
        ));
    }
    if s.download_limit_mbs > DOWNLOAD_LIMIT_MAX_MBS {
        problems.push(pick(
            "download_limit_mbs 不可超過 10000 MB/s",
            "download_limit_mbs cannot be more than 10000 MB/s",
        ));
    }
    problems
}

/// `127.0.0.1:8080` 這種「host:port」寫法；IPv6（`::1`）有多個冒號，不算。
fn has_port(entry: &str) -> bool {
    if entry.matches(':').count() != 1 {
        return false;
    }
    let (_, port) = entry.rsplit_once(':').unwrap();
    !port.is_empty() && port.chars().all(|c| c.is_ascii_digit())
}

fn parse_settings(text: &str) -> Result<Settings, String> {
    match serde_json::from_str::<Settings>(text) {
        Ok(s) => Ok(s),
        Err(e) => {
            // serde_json 的錯誤不含欄位名，逐欄位單獨解析來找出壞掉的欄位。
            let detail = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(text)
                .ok()
                .and_then(|map| pinpoint_bad_field(&map))
                .map(|field| {
                    pick(
                        &format!("欄位 {} 的值無效", field),
                        &format!("Invalid value for field {}", field),
                    )
                })
                .unwrap_or_else(|| e.to_string());
            Err(detail)
        }
    }
}

fn pinpoint_bad_field(map: &serde_json::Map<String, serde_json::Value>) -> Option<String> {
    for (key, value) in map {
        let mut single = serde_json::Map::new();
        single.insert(key.clone(), value.clone());
        if serde_json::from_str::<Settings>(&serde_json::Value::Object(single).to_string()).is_err()
        {
            return Some(key.clone());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{self, Lang};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "basalt-launcher-{}-{}-{}-{}",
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

    #[test]
    fn defaults_match_the_spec() {
        let s = Settings::default();
        assert_eq!(s.basalt_dir, "");
        assert_eq!(s.config_file, "basalt_config.json");
        assert_eq!(s.host, "127.0.0.1");
        assert_eq!(s.port, 8080);
        assert!(s.allowed_hosts.is_empty());
        assert!(s.env.is_empty());
        assert!(!s.effort_end);
        assert_eq!(s.extra_args, "");
        assert!(!s.close_stops_basalt);
        assert!(!s.vision);
        assert_eq!(s.idle_unload_min, 0);
        assert_eq!(s.conversation_cache_gib, 0);
        assert_eq!(s.download_limit_mbs, DEFAULT_DOWNLOAD_LIMIT_MBS);
        assert!(!s.key_file.is_empty());
    }

    #[test]
    fn download_limit_defaults_to_ten_and_old_files_get_it_too() {
        assert_eq!(Settings::default().download_limit_mbs, 10);
        let dir = temp_dir("old-download-limit");
        let path = dir.join("settings.json");
        fs::write(&path, r#"{"port": 9000}"#).unwrap();
        let s = load(&path).unwrap();
        assert_eq!(s.download_limit_mbs, 10);
        cleanup(&dir);
    }

    #[test]
    fn validate_limits_the_download_limit() {
        let s = Settings { download_limit_mbs: DOWNLOAD_LIMIT_MAX_MBS, ..Default::default() };
        assert!(validate(&s).is_empty(), "{:?}", validate(&s));
        let s = Settings { download_limit_mbs: 0, ..Default::default() };
        assert!(validate(&s).is_empty(), "0 means no limit");
        let s = Settings { download_limit_mbs: 10001, ..Default::default() };
        let problems = validate(&s);
        assert_eq!(problems.len(), 1, "{:?}", problems);
        assert!(problems[0].contains("download_limit_mbs"), "{:?}", problems);
        crate::i18n::with_lang(Lang::En, || {
            let p = validate(&s);
            assert!(!i18n::has_cjk(&p[0]), "{p:?}");
            assert!(p[0].contains("download_limit_mbs"), "{p:?}");
        });
    }

    #[test]
    fn new_settings_hide_to_tray_on_close() {
        let s = Settings::default();
        assert!(!s.close_stops_basalt);
        assert_eq!(s.after_update, "");
    }

    #[test]
    fn old_settings_file_keeps_its_close_choice() {
        let dir = temp_dir("old-close");
        let path = dir.join("settings.json");
        fs::write(&path, r#"{"close_stops_basalt": true}"#).unwrap();
        let s = load(&path).unwrap();
        assert!(s.close_stops_basalt);
        cleanup(&dir);
    }

    #[test]
    fn save_then_load_round_trips() {
        let dir = temp_dir("round-trip");
        let path = dir.join("settings.json");
        let s = Settings {
            basalt_dir: r"C:\basalt".to_string(),
            host: "localhost".to_string(),
            port: 9000,
            allowed_hosts: vec!["127.0.0.1".to_string(), "::1".to_string()],
            env: vec![EnvVar {
                name: "LLAMA_ARG_N_CTX".to_string(),
                value: "4096".to_string(),
            }],
            effort_end: true,
            vision: true,
            extra_args: "--verbose".to_string(),
            close_stops_basalt: false,
            ..Default::default()
        };
        save(&path, &s).unwrap();
        let loaded = load(&path).unwrap();
        assert_eq!(loaded, s);
        cleanup(&dir);
    }

    #[test]
    fn load_missing_file_gives_defaults() {
        let dir = temp_dir("missing");
        let path = dir.join("nope").join("settings.json");
        let s = load(&path).unwrap();
        assert_eq!(s, Settings::default());
        cleanup(&dir);
    }

    #[test]
    fn load_ignores_unknown_fields_and_old_files() {
        let dir = temp_dir("old-file");
        let path = dir.join("settings.json");
        fs::write(&path, r#"{"port": 9000, "api_key": "SECRET"}"#).unwrap();
        let s = load(&path).unwrap();
        assert_eq!(s.port, 9000);
        assert_eq!(s.host, "127.0.0.1");
        assert_eq!(s.config_file, "basalt_config.json");
        assert_eq!(s.startup_model, "");
        assert!(!s.close_stops_basalt);
        assert!(!s.vision);
        assert_eq!(s.idle_unload_min, 0);
        assert_eq!(s.conversation_cache_gib, 0);
        cleanup(&dir);
    }

    #[test]
    fn saved_file_never_contains_a_key() {
        let dir = temp_dir("no-key");
        let path = dir.join("settings.json");
        save(&path, &Settings::default()).unwrap();
        let raw = fs::read_to_string(&path).unwrap();
        assert!(!raw.contains("api_key"));
        assert!(!raw.contains("SECRET"));

        // A stale key hand-written into an old file must not be written back.
        fs::write(&path, r#"{"port": 9000, "api_key": "SECRET"}"#).unwrap();
        let loaded = load(&path).unwrap();
        save(&path, &loaded).unwrap();
        let raw = fs::read_to_string(&path).unwrap();
        assert!(!raw.contains("api_key"));
        assert!(!raw.contains("SECRET"));
        cleanup(&dir);
    }

    #[test]
    fn validate_rejects_port_zero_and_empty_host() {
        let s = Settings {
            port: 0,
            ..Default::default()
        };
        let problems = validate(&s);
        assert_eq!(problems.len(), 1, "port 0 應回一則訊息");

        let s = Settings {
            host: "".to_string(),
            ..Default::default()
        };
        let problems = validate(&s);
        assert_eq!(problems.len(), 1, "host 空字串應回一則訊息");

        assert!(validate(&Settings::default()).is_empty());
    }

    #[test]
    fn validate_rejects_bad_allowed_hosts() {
        let s = Settings {
            allowed_hosts: vec![
                "http://example.com".to_string(),
                "has space".to_string(),
                "127.0.0.1:8080".to_string(),
            ],
            ..Default::default()
        };
        let problems = validate(&s);
        assert_eq!(problems.len(), 3);

        let s = Settings {
            allowed_hosts: vec![
                "127.0.0.1".to_string(),
                "::1".to_string(),
                "localhost".to_string(),
            ],
            ..Default::default()
        };
        assert!(validate(&s).is_empty());
    }

    #[test]
    fn validate_rejects_an_empty_allowed_host() {
        let s = Settings {
            allowed_hosts: vec!["".to_string()],
            ..Default::default()
        };
        assert_eq!(validate(&s).len(), 1);
    }

    #[test]
    fn load_rejects_port_65536() {
        let dir = temp_dir("bad-port");
        let path = dir.join("settings.json");
        fs::write(&path, r#"{"port": 65536}"#).unwrap();
        let err = load(&path).unwrap_err();
        assert!(err.contains("port"), "錯誤訊息應提到 port：{}", err);
        cleanup(&dir);
    }

    #[test]
    fn validation_problems_are_english_without_cjk() {
        let s = Settings {
            port: 0,
            host: "".to_string(),
            allowed_hosts: vec![
                "".to_string(),
                "http://example.com".to_string(),
                "has space".to_string(),
                "127.0.0.1:8080".to_string(),
            ],
            ..Default::default()
        };
        i18n::with_lang(Lang::En, || {
            let problems = validate(&s);
            assert_eq!(problems.len(), 6, "{:?}", problems);
            for text in &problems {
                assert!(!i18n::has_cjk(text), "英文訊息含中文：{}", text);
            }
            let joined = problems.join("\n");
            for word in ["port", "host", "empty", "scheme", "whitespace", "allowed_hosts"] {
                assert!(joined.contains(word), "應含 {}: {:?}", word, joined);
            }
            assert!(joined.contains("127.0.0.1:8080"), "{:?}", joined);
        });
    }

    #[test]
    fn a_bad_field_names_the_field_in_english() {
        let dir = temp_dir("bad-field-en");
        let path = dir.join("settings.json");
        fs::write(&path, r#"{"port": "not-a-port"}"#).unwrap();
        i18n::with_lang(Lang::En, || {
            let err = load(&path).unwrap_err();
            assert!(
                err.contains("Invalid value for field port"),
                "英文錯誤應點出欄位：{}",
                err
            );
            assert!(!i18n::has_cjk(&err), "英文錯誤含中文：{}", err);
            assert!(err.contains(&path.display().to_string()), "錯誤應含路徑：{}", err);
        });
        cleanup(&dir);
    }

    #[test]
    fn validate_limits_the_memory_settings() {
        let s = Settings { idle_unload_min: 1441, ..Default::default() };
        let problems = validate(&s);
        assert_eq!(problems.len(), 1, "{:?}", problems);
        assert!(problems[0].contains("idle_unload_min"), "{:?}", problems);

        let s = Settings { conversation_cache_gib: 1025, ..Default::default() };
        let problems = validate(&s);
        assert_eq!(problems.len(), 1, "{:?}", problems);
        assert!(problems[0].contains("conversation_cache_gib"), "{:?}", problems);

        let s = Settings { idle_unload_min: 1440, conversation_cache_gib: 1024, ..Default::default() };
        assert!(validate(&s).is_empty(), "{:?}", validate(&s));
    }

    #[test]
    fn validate_checks_the_language_and_old_files_default_to_auto() {
        for ok in ["auto", "zh-TW", "en"] {
            let s = Settings { language: ok.to_string(), ..Default::default() };
            assert!(validate(&s).is_empty(), "{ok}");
        }
        let s = Settings { language: "klingon".to_string(), ..Default::default() };
        assert_eq!(validate(&s).len(), 1);
        crate::i18n::with_lang(crate::i18n::Lang::En, || {
            let p = validate(&s);
            assert!(!crate::i18n::has_cjk(&p[0]), "{p:?}");
        });
        // A settings file written before the language and tray options existed still loads.
        let old = parse_settings(r#"{"port": 9000, "host": "127.0.0.1"}"#).unwrap();
        assert_eq!(old.language, "auto");
        assert!(!old.minimize_to_tray);
        assert_eq!(old.port, 9000);
    }
}