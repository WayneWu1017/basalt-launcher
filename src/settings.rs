use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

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
    pub extra_args: String,
    pub close_stops_basalt: bool,
    pub key_file: String,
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
            extra_args: String::new(),
            close_stops_basalt: true,
            key_file: settings_dir()
                .join("api-key.txt")
                .to_string_lossy()
                .into_owned(),
        }
    }
}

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
        problems.push("port 不可為 0".to_string());
    }
    if s.host.trim().is_empty() {
        problems.push("host 不可為空".to_string());
    }
    for entry in &s.allowed_hosts {
        if entry.is_empty() {
            problems.push("allowed_hosts 有空白項目".to_string());
        } else if entry.contains("://") {
            problems.push(format!("allowed_hosts 項目含網址 scheme：{}", entry));
        } else if entry.chars().any(char::is_whitespace) {
            problems.push(format!("allowed_hosts 項目含空白：{}", entry));
        } else if has_port(entry) {
            problems.push(format!("allowed_hosts 項目含連接埠：{}", entry));
        }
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
                .map(|field| format!("欄位 {} 的值無效", field))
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
        assert!(s.close_stops_basalt);
        assert!(!s.key_file.is_empty());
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
        assert!(s.close_stops_basalt);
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
}