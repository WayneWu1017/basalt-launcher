//! 模型選項的純函式：從 `.basalt` 模型檔的二進位格式讀 `meta` 段（架構與 context 長度），以及讀寫
//! Basalt 設定檔裡每個 model entry 的選項（`max-context`／`kv`／`max-running`）。不依賴 Tauri。

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use serde_json::{Map, Value};

use crate::i18n::pick;

const HEADER_LEN: usize = 64;
const ENTRY_LEN: usize = 128;
const NAME_LEN: usize = 64;
const MAGIC: &[u8; 8] = b"BASALTMF";
const FORMAT_VERSION: u32 = 2;
/// section table 必須整個落在檔案前 64 KiB 內。
const TABLE_LIMIT: usize = 65536;
/// `meta` 段超過 64 MiB 就拒讀。
const META_MAX: u64 = 64 * 1024 * 1024;
const MAX_CONTEXT_MIN: u64 = 1024;
const MAX_RUNNING_MIN: u32 = 1;
const MAX_RUNNING_MAX: u32 = 64;

/// `.basalt` 檔 `meta` 段裡的模型資訊。
#[derive(Debug, Clone, PartialEq)]
pub struct ModelInfo {
    pub arch: Option<String>,
    pub context_length: Option<u64>,
}

fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    let mut buf = [0u8; 8];
    buf.copy_from_slice(bytes.get(at..at + 8)?);
    Some(u64::from_le_bytes(buf))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    let mut buf = [0u8; 4];
    buf.copy_from_slice(bytes.get(at..at + 4)?);
    Some(u32::from_le_bytes(buf))
}

/// 從 `.basalt` 檔讀模型資訊：只讀檔頭、section table 與 `meta` 段（模型檔可能好幾 GB，其他部分不碰）。
/// 檔案不存在、太短、magic／version 不對、section count 超出前 64 KiB、`meta` 太大或讀不出、JSON
/// 壞掉 → None，不 panic。合法但沒有相關 key → Some（欄位為 None）。
pub fn read_model_info(path: &Path) -> Option<ModelInfo> {
    let mut file = File::open(path).ok()?;

    let mut header = [0u8; HEADER_LEN];
    file.read_exact(&mut header).ok()?;
    if &header[..8] != MAGIC {
        return None;
    }
    if u32_at(&header, 8)? != FORMAT_VERSION {
        return None;
    }
    let count = u32_at(&header, 12)? as usize;
    // table 必須整個落在前 TABLE_LIMIT  bytes 內。
    if HEADER_LEN + count * ENTRY_LEN > TABLE_LIMIT {
        return None;
    }

    let mut table = vec![0u8; count * ENTRY_LEN];
    file.seek(SeekFrom::Start(HEADER_LEN as u64)).ok()?;
    file.read_exact(&mut table).ok()?;

    let mut meta: Option<(u64, u64)> = None;
    for i in 0..count {
        let base = i * ENTRY_LEN;
        let name_bytes = &table[base..base + NAME_LEN];
        let end = name_bytes.iter().position(|b| *b == 0).unwrap_or(NAME_LEN);
        let name = String::from_utf8_lossy(&name_bytes[..end]);
        if name == "meta" {
            meta = Some((u64_at(&table, base + NAME_LEN)?, u64_at(&table, base + NAME_LEN + 8)?));
            break;
        }
    }
    let (offset, size) = meta?;
    if size > META_MAX {
        return None;
    }

    file.seek(SeekFrom::Start(offset)).ok()?;
    let mut text = Vec::new();
    file.take(size).read_to_end(&mut text).ok()?;
    let parsed: Value = serde_json::from_slice(&text).ok()?;

    let gguf = parsed.get("gguf_kv");
    let arch = gguf
        .and_then(|g| g.get("general.architecture"))
        .and_then(|v| v.as_str())
        .map(String::from);
    let context_length = match &arch {
        Some(a) => gguf.and_then(|g| g.get(&format!("{a}.context_length"))).and_then(|v| v.as_u64()),
        None => None,
    };
    Some(ModelInfo { arch, context_length })
}

/// 每個架構可用的 kv 格式（第一個是 Basalt 的預設值）。未知的架構回空。
pub fn kv_choices(arch: &str) -> &'static [&'static str] {
    match arch {
        "qwen4exp" | "qwen35" | "qwen35moe" => &["fp16", "int8", "nvfp4"],
        "deepseek41" | "ernie55" => &["fp8", "fp16"],
        "hy4flash" | "hy_v4_flash" | "gemma4" => &["fp16", "fp8"],
        "inkling2" => &["fp16", "fp8", "int8", "nvfp4"],
        "glm5next" | "glm5-next" => &["fp16"],
        _ => &[],
    }
}

/// 這個架構支不支援 max-running（平行槽位）。ernie55、GLM、未知架構都不支援。
pub fn supports_max_running(arch: &str) -> bool {
    matches!(
        arch,
        "qwen4exp"
            | "qwen35"
            | "qwen35moe"
            | "deepseek41"
            | "hy4flash"
            | "hy_v4_flash"
            | "gemma4"
            | "inkling2"
    )
}

/// model entry（或 `engine` 物件）裡設過的三個選項。
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Options {
    pub max_context: Option<u64>,
    pub kv: Option<String>,
    pub max_running: Option<u32>,
}

/// key 名稱正規化：trim、小寫、`_` → `-`、去掉開頭的 `--`。所以 "max_context" 與 "--max-context"
/// 都是 "max-context"。
fn normalized_key(key: &str) -> String {
    let lower = key.trim().to_lowercase().replace('_', "-");
    lower.strip_prefix("--").unwrap_or(&lower).to_string()
}

/// 值可能是 JSON 數字或數字字串；其他型別算沒設。
fn as_u64_value(v: &Value) -> Option<u64> {
    match v {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn as_u32_value(v: &Value) -> Option<u32> {
    match v {
        Value::Number(n) => n.as_u64().and_then(|u| u32::try_from(u).ok()),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// 物件裡正規化後等於 `canonical` 的值；正典拼法優先，其他拼法當後备。
fn slot_value<'a>(map: &'a Map<String, Value>, canonical: &str) -> Option<&'a Value> {
    let mut fallback = None;
    for (key, value) in map {
        if normalized_key(key) != canonical {
            continue;
        }
        if key == canonical {
            return Some(value);
        }
        if fallback.is_none() {
            fallback = Some(value);
        }
    }
    fallback
}

fn options_of(map: &Map<String, Value>) -> Options {
    Options {
        max_context: slot_value(map, "max-context").and_then(as_u64_value),
        kv: slot_value(map, "kv").and_then(|v| v.as_str()).map(String::from),
        max_running: slot_value(map, "max-running").and_then(as_u32_value),
    }
}

/// 讀設定檔第 `index` 個 model entry 自己的選項，以及頂層 `engine` 物件的選項。JSON 壞掉、沒有
/// models 陣列、index 超出範圍 → None。
pub fn entry_options(config_json: &str, index: usize) -> Option<(Options, Options)> {
    let root: Value = serde_json::from_str(config_json).ok()?;
    let models = root.get("models")?.as_array()?;
    let entry = models.get(index)?.as_object()?;
    let engine = root
        .get("engine")
        .and_then(|e| e.as_object())
        .map(options_of)
        .unwrap_or_default();
    Some((options_of(entry), engine))
}

/// 檢查把 entry 的選項從 `current` 改成 `new` 可不可以。只檢查與 `current` 不同的值（手動寫死的
/// 舊值一定接受）；設成 None 一律允許。錯誤訊息會點出 key 名稱。
pub fn check_options(info: Option<&ModelInfo>, current: &Options, new: &Options) -> Result<(), String> {
    if let Some(v) = new.max_context.filter(|v| Some(*v) != current.max_context) {
        let bad = || {
            pick(
                "max-context 必須是介於 1024 與模型 context 長度之間的數字",
                "max-context must be a number between 1024 and the model's context length",
            )
        };
        if v < MAX_CONTEXT_MIN {
            return Err(bad());
        }
        if let Some(limit) = info.and_then(|i| i.context_length) {
            if v > limit {
                return Err(bad());
            }
        }
    }
    if let Some(k) = new.kv.as_ref().filter(|k| Some(*k) != current.kv.as_ref()) {
        let allowed = info
            .and_then(|i| i.arch.as_deref())
            .is_some_and(|a| kv_choices(a).contains(&k.as_str()));
        if !allowed {
            return Err(pick(
                "kv 不在這個模型可用的格式裡",
                "kv is not one of the formats this model supports",
            ));
        }
    }
    if let Some(v) = new.max_running.filter(|v| Some(*v) != current.max_running) {
        let arch = info.and_then(|i| i.arch.as_deref());
        let ok = arch.is_some_and(supports_max_running) && (MAX_RUNNING_MIN..=MAX_RUNNING_MAX).contains(&v);
        if !ok {
            return Err(pick(
                "max-running 必須是 1 到 64，且這個模型要支援平行槽位",
                "max-running must be between 1 and 64, and this model must support it",
            ));
        }
    }
    Ok(())
}

/// entry 目前的 max-running（正規化 key 讀，讀不出來算 None）。
fn entry_max_running(entry: &Map<String, Value>) -> Option<u32> {
    slot_value(entry, "max-running").and_then(as_u32_value)
}

/// entry 有沒有正規化後叫 "kv-pool" 且值是 false 的 key。
fn kv_pool_off(entry: &Map<String, Value>) -> bool {
    entry
        .iter()
        .any(|(k, v)| normalized_key(k) == "kv-pool" && matches!(v, Value::Bool(false)))
}

fn config_bad() -> String {
    pick(
        "設定檔格式不良：需要物件與 models 陣列",
        "Bad config: expected an object with a models array",
    )
}

/// 把設定檔第 `index` 個 model entry 的選項改成 `new`，回傳 pretty JSON（2 空格，結尾換行），其他
/// key 與順序不變。
///
/// - JSON 不是物件或沒有 models 陣列 → Err。
/// - index 超出範圍，或 models[index] 的 model 檔名（'/' 與 '\\' 的最後一段）不等於 `file` → Err。
/// - entry 有 "kv-pool": false 且目前 max-running >= 2，而 `new.max_running` 是 None 或小於 2 → Err。
///
/// 每個 key：新值是 Some → 正典拼法存在就地換值（保持位置），其他拼法移除，沒有就附加；新值是
/// None → 移除所有拼法。移除用 retain（preserve_order 的 Map::remove 會打亂順序）。
pub fn set_entry_options(config_json: &str, index: usize, file: &str, new: &Options) -> Result<String, String> {
    let mut root: Value = serde_json::from_str(config_json).map_err(|_| config_bad())?;
    let obj = root.as_object_mut().ok_or_else(config_bad)?;
    let models = obj.get_mut("models").and_then(|m| m.as_array_mut()).ok_or_else(config_bad)?;
    let entry_name = models.get(index).and_then(|e| e.as_object()).ok_or_else(|| {
        pick("設定檔已變更，請重新整理後再試", "The config changed; refresh and try again")
    })?;
    let entry_file = entry_name
        .get("model")
        .and_then(|v| v.as_str())
        .map(|m| m.rsplit(['/', '\\']).next().unwrap_or(m))
        .unwrap_or("");
    if entry_file != file {
        return Err(pick(
            "設定檔已變更，請重新整理後再試",
            "The config changed; refresh and try again",
        ));
    }
    if kv_pool_off(entry_name) && entry_max_running(entry_name).is_some_and(|v| v >= 2) {
        let drops = new.max_running.is_none_or(|v| v < 2);
        if drops {
            return Err(pick(
                "這個模型關閉了 kv-pool，必須保留至少 2 個平行槽位（max-running）",
                "kv-pool is off for this model; max-running must stay at least 2",
            ));
        }
    }

    let entry = models.get_mut(index).and_then(|e| e.as_object_mut()).ok_or_else(config_bad)?;
    for (canonical, value) in [
        ("max-context", new.max_context.map(|v| Value::Number(v.into()))),
        ("kv", new.kv.as_deref().map(|k| Value::String(k.to_string()))),
        ("max-running", new.max_running.map(|v| Value::Number(u64::from(v).into()))),
    ] {
        match value {
            Some(value) => {
                // 移除其他拼法（retain 保持順序），再把值放進正典 key（存在就地換值、保持位置）。
                entry.retain(|key, _| key == canonical || normalized_key(key) != canonical);
                entry.insert(canonical.to_string(), value);
            }
            None => {
                entry.retain(|key, _| normalized_key(key) != canonical);
            }
        }
    }

    let mut text = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    text.push('\n');
    Ok(text)
}

/// `extra_args` 斷詞後已設了哪幾個旗標（`--flag` 或 `--flag=...`），依 --max-context、--kv、
/// --max-running 的順序。斷詞失敗 → 空。
pub fn overridden_flags(extra_args: &str) -> Vec<String> {
    let Ok(words) = shell_words::split(extra_args) else {
        return Vec::new();
    };
    const FLAGS: [&str; 3] = ["--max-context", "--kv", "--max-running"];
    FLAGS
        .iter()
        .filter(|flag| {
            words
                .iter()
                .any(|w| w == *flag || w.starts_with(&format!("{flag}=")))
        })
        .map(|f| f.to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overridden_flags_finds_both_forms() {
        assert_eq!(overridden_flags(""), Vec::<String>::new());
        // 兩種寫法都算。
        assert_eq!(
            overridden_flags("--kv int8 --max-context=4096 --foo"),
            vec!["--max-context".to_string(), "--kv".to_string()]
        );
        // --kv-resident 不算 --kv。
        assert_eq!(overridden_flags("--kv-resident 5"), Vec::<String>::new());
        // --max-running 也算。
        assert_eq!(
            overridden_flags("--max-running 4 --max-context 2048 --kv fp8"),
            vec!["--max-context".to_string(), "--kv".to_string(), "--max-running".to_string()]
        );
        // 斷詞失敗 → 空。
        assert_eq!(overridden_flags("--kv \"a b"), Vec::<String>::new());
    }

    /// 每次測試用自己的獨立資料夾，避免互相干擾。
    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "basalt-launcher-modelopts-{}-{name}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn table_entry(name: &str, offset: u64, size: u64) -> [u8; ENTRY_LEN] {
        let mut entry = [0u8; ENTRY_LEN];
        entry[..name.len()].copy_from_slice(name.as_bytes());
        entry[NAME_LEN..NAME_LEN + 8].copy_from_slice(&offset.to_le_bytes());
        entry[NAME_LEN + 8..NAME_LEN + 16].copy_from_slice(&size.to_le_bytes());
        entry
    }

    /// 建一個假的 .basalt 檔：先一個別的 section（"weights"），再 "meta"。
    fn fake_basalt(dir: &std::path::Path, name: &str, meta: &[u8], version: u32, count_override: Option<u32>) -> std::path::PathBuf {
        let weights = b"fake weight bytes";
        let header_len = HEADER_LEN;
        let count = count_override.unwrap_or(2) as usize;
        let table_len = count * ENTRY_LEN;
        let weights_offset = (header_len + table_len) as u64;
        let meta_offset = weights_offset + weights.len() as u64;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&version.to_le_bytes());
        bytes.extend_from_slice(&(count as u32).to_le_bytes());
        bytes.extend_from_slice(&[0u8; 48]);
        let mut table = Vec::new();
        table.extend_from_slice(&table_entry("weights", weights_offset, weights.len() as u64));
        if count_override.is_none() {
            table.extend_from_slice(&table_entry("meta", meta_offset, meta.len() as u64));
        }
        bytes.extend_from_slice(&table);
        bytes.extend_from_slice(weights);
        bytes.extend_from_slice(meta);
        let path = dir.join(name);
        std::fs::write(&path, &bytes).unwrap();
        path
    }

    #[test]
    fn read_model_info_reads_arch_and_length() {
        let dir = temp_dir("read-ok");
        let meta = br#"{"gguf_kv":{"general.architecture":"qwen35","qwen35.context_length":32768}}"#;
        let path = fake_basalt(&dir, "a.basalt", meta, 2, None);
        assert_eq!(
            read_model_info(&path),
            Some(ModelInfo {
                arch: Some("qwen35".into()),
                context_length: Some(32768),
            })
        );

        // 合法檔但沒有那些 key → Some，欄位都是 None。
        let path = fake_basalt(&dir, "b.basalt", br#"{"gguf_kv":{}}"#, 2, None);
        assert_eq!(read_model_info(&path), Some(ModelInfo { arch: None, context_length: None }));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_model_info_refuses_bad_files() {
        let dir = temp_dir("read-bad");
        // 檔案不存在。
        assert_eq!(read_model_info(&dir.join("missing.basalt")), None);
        // 檔太短（連檔頭都不完整）。
        let short = dir.join("short.basalt");
        std::fs::write(&short, b"BASALTMF").unwrap();
        assert_eq!(read_model_info(&short), None);
        // magic 不對。
        let bad_magic = dir.join("magic.basalt");
        let mut bytes = vec![0u8; HEADER_LEN + ENTRY_LEN];
        bytes[..8].copy_from_slice(b"NOTAMGIC");
        bytes[8..12].copy_from_slice(&2u32.to_le_bytes());
        bytes[12..16].copy_from_slice(&1u32.to_le_bytes());
        std::fs::write(&bad_magic, &bytes).unwrap();
        assert_eq!(read_model_info(&bad_magic), None);
        // version 1。
        let v1 = fake_basalt(&dir, "v1.basalt", br#"{}"#, 1, None);
        assert_eq!(read_model_info(&v1), None);
        // section count 超出前 64 KiB。
        //（count 太大時，read_exact 讀 table 也會失敗。）
        let huge = fake_basalt(&dir, "huge.basalt", br#"{}"#, 2, Some(600));
        assert_eq!(read_model_info(&huge), None);
        // meta 的 offset／size 超出檔案範圍。
        let path = dir.join("oob.basalt");
        let mut bytes = Vec::new();
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&2u32.to_le_bytes());
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&[0u8; 48]);
        bytes.extend_from_slice(&table_entry("meta", 1_000_000, 100));
        bytes.extend_from_slice(b"short");
        std::fs::write(&path, &bytes).unwrap();
        assert_eq!(read_model_info(&path), None);
        // meta 大小超過 64 MiB 也拒讀（offset 正確但 size 爆大）。
        let path = dir.join("bigmeta.basalt");
        let mut bytes = Vec::new();
        let meta = br#"{}"#;
        let table_len = ENTRY_LEN;
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&2u32.to_le_bytes());
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&[0u8; 48]);
        bytes.extend_from_slice(&table_entry("meta", (HEADER_LEN + table_len) as u64, META_MAX + 1));
        bytes.extend_from_slice(meta);
        std::fs::write(&path, &bytes).unwrap();
        assert_eq!(read_model_info(&path), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn kv_and_slot_tables() {
        assert_eq!(kv_choices("qwen4exp"), ["fp16", "int8", "nvfp4"]);
        assert_eq!(kv_choices("qwen35"), ["fp16", "int8", "nvfp4"]);
        assert_eq!(kv_choices("qwen35moe"), ["fp16", "int8", "nvfp4"]);
        assert_eq!(kv_choices("deepseek41"), ["fp8", "fp16"]);
        assert_eq!(kv_choices("ernie55"), ["fp8", "fp16"]);
        assert_eq!(kv_choices("hy4flash"), ["fp16", "fp8"]);
        assert_eq!(kv_choices("hy_v4_flash"), ["fp16", "fp8"]);
        assert_eq!(kv_choices("gemma4"), ["fp16", "fp8"]);
        assert_eq!(kv_choices("inkling2"), ["fp16", "fp8", "int8", "nvfp4"]);
        assert_eq!(kv_choices("glm5next"), ["fp16"]);
        assert_eq!(kv_choices("glm5-next"), ["fp16"]);
        assert_eq!(kv_choices("unknown"), &[] as &[&str]);
        for arch in [
            "qwen4exp", "qwen35", "qwen35moe", "deepseek41", "hy4flash", "hy_v4_flash", "gemma4", "inkling2",
        ] {
            assert!(supports_max_running(arch), "{arch}");
        }
        for arch in ["ernie55", "glm5next", "glm5-next", "unknown"] {
            assert!(!supports_max_running(arch), "{arch}");
        }
    }

    #[test]
    fn entry_options_reads_own_and_engine() {
        let config = r#"{
  "version": 2,
  "engine": {"max_context": 8192, "--kv": "fp16"},
  "models": [
    {"alias": "a", "model": "models/x.basalt", "max_context": "4096", "--max-running": 4}
  ]
}"#;
        assert_eq!(
            entry_options(config, 0),
            Some((
                Options {
                    max_context: Some(4096),
                    kv: None,
                    max_running: Some(4),
                },
                Options {
                    max_context: Some(8192),
                    kv: Some("fp16".into()),
                    max_running: None,
                },
            ))
        );
        assert_eq!(entry_options(config, 1), None);
        assert_eq!(entry_options("not json", 0), None);
        assert_eq!(entry_options(r#"{"version":2}"#, 0), None);
        // engine 沒有 → 第二個是空的 Options。
        let (own, engine) = entry_options(r#"{"models":[{"kv":"int8"}]}"#, 0).unwrap();
        assert_eq!(own.kv.as_deref(), Some("int8"));
        assert_eq!(engine, Options::default());
    }

    #[test]
    fn check_options_cases() {
        let info = Some(&ModelInfo {
            arch: Some("qwen35".into()),
            context_length: Some(8192),
        });
        let none = Options::default();
        // 設成 None 一律允許。
        let current = Options {
            max_context: Some(4096),
            kv: Some("fp16".into()),
            max_running: Some(8),
        };
        assert!(check_options(info, &current, &none).is_ok());
        // 與 current 相同（沒變）的值一定接受，即使本身不合法。
        assert!(check_options(info, &current, &current).is_ok());
        let same = Options {
            max_context: Some(10),
            ..none.clone()
        };
        assert!(check_options(info, &same, &none).is_ok());
        // max-context：低於 1024 或超過 context 長度都不行。
        assert!(check_options(info, &none, &Options { max_context: Some(1023), ..none.clone() }).is_err());
        assert!(check_options(info, &none, &Options { max_context: Some(8193), ..none.clone() }).is_err());
        assert!(check_options(info, &none, &Options { max_context: Some(8192), ..none.clone() }).is_ok());
        // 沒有 info 時 max-context 只檢查 >= 1024。
        assert!(check_options(None, &none, &Options { max_context: Some(4096), ..none.clone() }).is_ok());
        // kv：未知架構或沒有 info 都拒。
        assert!(check_options(info, &none, &Options { kv: Some("int8".into()), ..none.clone() }).is_ok());
        assert!(check_options(info, &none, &Options { kv: Some("fp8".into()), ..none.clone() }).is_err());
        assert!(check_options(None, &none, &Options { kv: Some("fp16".into()), ..none.clone() }).is_err());
        // max-running：1..=64 且架構要支援。
        assert!(check_options(info, &none, &Options { max_running: Some(64), ..none.clone() }).is_ok());
        assert!(check_options(info, &none, &Options { max_running: Some(0), ..none.clone() }).is_err());
        assert!(check_options(info, &none, &Options { max_running: Some(65), ..none.clone() }).is_err());
        let glm = Some(&ModelInfo {
            arch: Some("glm5next".into()),
            context_length: None,
        });
        assert!(check_options(glm, &none, &Options { max_running: Some(4), ..none.clone() }).is_err());
        assert!(check_options(None, &none, &Options { max_running: Some(4), ..none.clone() }).is_err());
    }

    fn one_model(entry_json: &str) -> String {
        format!(r#"{{"version":2,"engine":{{}},"models":[{entry_json}],"server":{{}}}}"#)
    }

    #[test]
    fn set_adds_replaces_removes_and_keeps_order() {
        let config = one_model(
            r#"{"alias":"a","model":"models/x.basalt","max-context":2048,"kv":"fp8","gpu":"0"}"#,
        );
        // 取代：正典拼法就地換值（保持位置），kv 換值。
        let out = set_entry_options(
            &config,
            0,
            "x.basalt",
            &Options {
                max_context: Some(4096),
                kv: Some("int8".into()),
                max_running: None,
            },
        )
        .unwrap();
        let ctx_pos = out.find("\"max-context\"").expect("canonical key kept");
        let kv_pos = out.find("\"kv\"").expect("kv kept");
        let gpu_pos = out.find("\"gpu\"").expect("gpu kept");
        assert!(ctx_pos < kv_pos && kv_pos < gpu_pos, "order kept: {out}");
        assert!(out.contains("\"max-context\": 4096"), "{out}");
        assert!(out.contains("\"kv\": \"int8\""), "{out}");
        // 非正典拼法 "--max-context" 會被收掉，改成正典拼法附加在 entry 最後。
        let out = set_entry_options(
            &one_model(r#"{"alias":"a","model":"models/x.basalt","--max-context":2048,"gpu":"0"}"#),
            0,
            "x.basalt",
            &Options { max_context: Some(4096), ..Options::default() },
        )
        .unwrap();
        assert!(!out.contains("--max-context"), "{out}");
        assert_eq!(out.matches("\"max-context\"").count(), 1, "{out}");
        let ctx_pos = out.find("\"max-context\": 4096").expect("appended");
        let gpu_pos = out.find("\"gpu\"").expect("gpu kept");
        assert!(gpu_pos < ctx_pos, "appended after gpu: {out}");
        // 附加：max-running 原本沒有 → 加在 entry 最後。
        let out = set_entry_options(
            &out,
            0,
            "x.basalt",
            &Options {
                max_context: Some(4096),
                kv: Some("int8".into()),
                max_running: Some(4),
            },
        )
        .unwrap();
        let mr_pos = out.find("\"max-running\"").expect("appended");
        let closing = out.rfind('}').expect("closing brace");
        assert!(mr_pos < closing, "appended inside the entry: {out}");
        // 移除：kv 設 None → 所有拼法移除，其他 key 順序不變。
        let out = set_entry_options(
            &out,
            0,
            "x.basalt",
            &Options {
                max_context: None,
                kv: None,
                max_running: Some(4),
            },
        )
        .unwrap();
        assert!(!out.contains("max-context"), "{out}");
        assert!(!out.contains("\"kv\""), "{out}");
        let gpu_pos = out.find("\"gpu\"").expect("gpu kept");
        let mr_pos = out.find("\"max-running\"").expect("max-running kept");
        assert!(gpu_pos < mr_pos, "gpu still before max-running: {out}");
        assert!(out.ends_with('\n'), "trailing newline");
        // 結尾換行、2 空格 pretty。
        assert!(out.contains("\n  \"version\": 2"), "{out}");
    }

    #[test]
    fn set_collapses_other_spellings() {
        let config = one_model(
            r#"{"alias":"a","model":"models/x.basalt","Max_Context":2048,"max-context":1024,"--max_context":999}"#,
        );
        let out = set_entry_options(
            &config,
            0,
            "x.basalt",
            &Options {
                max_context: Some(4096),
                ..Options::default()
            },
        )
        .unwrap();
        assert!(out.contains("\"max-context\": 4096"), "{out}");
        assert!(!out.contains("Max_Context"), "{out}");
        assert!(!out.contains("--max_context"), "{out}");
        assert_eq!(out.matches("\"max-context\"").count(), 1, "{out}");
        // 設成 None → 全部移除。
        let out = set_entry_options(
            &out,
            0,
            "x.basalt",
            &Options::default(),
        )
        .unwrap();
        assert!(!out.contains("max-context"), "{out}");
        assert!(!out.contains("max_context"), "{out}");
    }

    #[test]
    fn set_refuses_a_changed_config() {
        let config = one_model(r#"{"alias":"a","model":"models/x.basalt"}"#);
        assert!(set_entry_options(&config, 0, "y.basalt", &Options::default()).is_err());
        assert!(set_entry_options(&config, 1, "x.basalt", &Options::default()).is_err());
        assert!(set_entry_options("not json", 0, "x.basalt", &Options::default()).is_err());
        assert!(set_entry_options(r#"{"version":2}"#, 0, "x.basalt", &Options::default()).is_err());
        // 子路徑也算檔名。
        let config = one_model(r#"{"alias":"a","model":"models\\dir\\x.basalt"}"#);
        assert!(set_entry_options(&config, 0, "x.basalt", &Options::default()).is_ok());
    }

    #[test]
    fn set_refuses_dropping_slots_with_kv_pool_off() {
        let config = one_model(
            r#"{"alias":"a","model":"models/x.basalt","kv-pool":false,"max-running":4}"#,
        );
        // 目前 max-running >= 2 且 kv-pool 關掉 → 拿掉或降到 1 以下都不行。
        let err = set_entry_options(&config, 0, "x.basalt", &Options::default()).unwrap_err();
        assert!(err.contains("kv-pool"), "{err}");
        assert!(set_entry_options(
            &config,
            0,
            "x.basalt",
            &Options { max_running: Some(1), ..Options::default() }
        )
        .is_err());
        // 保留 >= 2 → 可以。
        assert!(set_entry_options(
            &config,
            0,
            "x.basalt",
            &Options { max_running: Some(2), ..Options::default() }
        )
        .is_ok());
        // 目前 max-running < 2 → 拿掉也可以。
        let config = one_model(r#"{"alias":"a","model":"models/x.basalt","kv_pool":false,"max-running":1}"#);
        assert!(set_entry_options(&config, 0, "x.basalt", &Options::default()).is_ok());
        // 沒有 kv-pool → 隨便拿。
        let config = one_model(r#"{"alias":"a","model":"models/x.basalt","max-running":8}"#);
        assert!(set_entry_options(&config, 0, "x.basalt", &Options::default()).is_ok());
    }
}