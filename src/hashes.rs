//! 模型檔的雜湊記錄：一個 JSON 檔，key 是檔案的「volume:index」（[`crate::links::file_id`]），value 是
//! 最近一次算過時的 {size, mtime, sha256}。查詢時 size 與 mtime 都相同才算數——大小或修改時間變了
//! 就當作沒記錄（檔案被換掉了）。記錄檔寫入方式是先寫 `<檔名>.tmp` 再 rename 蓋過，不會留半份。
//! 記錄檔不存在或壞掉都當作空的。

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::{Map, Value};

use crate::i18n::pick;
use crate::links::file_id;

/// 記錄檔的 key："volume:index"（[`file_id`]）。檔案不存在或讀不到身分回 `None`。
fn key(file: &Path) -> Option<String> {
    let id = file_id(file)?;
    Some(format!("{}:{}", id.volume, id.index))
}

/// 檔案的修改時間（UNIX_EPOCH 起的奈秒）；早於 UNIX_EPOCH 算 0，讀不到回 `None`。
fn mtime_nanos(file: &Path) -> Option<u64> {
    let modified = fs::metadata(file).ok()?.modified().ok()?;
    Some(match modified.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(d) => d.as_nanos() as u64,
        Err(_) => 0,
    })
}

/// 讀記錄檔；不存在、壞掉或不是物件都當作空的。
fn load(cache_file: &Path) -> Value {
    fs::read_to_string(cache_file)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| Value::Object(Map::new()))
}

/// `file` 記下的 sha256：檔案不在、沒有記錄、或記錄的 size 與 mtime 跟現在的任何一樣都不算，回 `None`。
/// 大小或修改時間都相同才算數。
pub fn cached(cache_file: &Path, file: &Path) -> Option<String> {
    let file_id = key(file)?;
    let size = fs::metadata(file).ok()?.len();
    let mtime = mtime_nanos(file)?;
    let entry = load(cache_file).get(&file_id)?.clone();
    let size_ok = entry.get("size").and_then(|v| v.as_u64()) == Some(size);
    let mtime_ok = entry.get("mtime").and_then(|v| v.as_u64()) == Some(mtime);
    if size_ok && mtime_ok {
        entry
            .get("sha256")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(String::from)
    } else {
        None
    }
}

/// 把 `file` 的現在大小、修改時間與 `sha256` 記進 `cache_file`（同一個檔案的舊記錄直接蓋掉）。
/// 先寫 `<cache_file>.tmp` 再 rename 蓋過；任何一步失敗回 `Err`（訊息含路徑），檔案不在回 `Err`。
pub fn record(cache_file: &Path, file: &Path, sha256: &str) -> Result<(), String> {
    let file_id = key(file).ok_or_else(|| {
        pick(
            &format!("無法讀取檔案資訊：{}", file.display()),
            &format!("Failed to read file information: {}", file.display()),
        )
    })?;
    let meta = fs::metadata(file).map_err(|e| {
        format!(
            "{}{}: {e}",
            pick("無法讀取檔案大小 ", "Failed to read the file size "),
            file.display()
        )
    })?;
    let mtime = mtime_nanos(file).ok_or_else(|| {
        format!(
            "{}{}: {}",
            pick("無法讀取檔案修改時間 ", "Failed to read the modified time "),
            file.display(),
            pick("找不到", "not found")
        )
    })?;
    let mut obj = load(cache_file);
    let mut entry = Map::new();
    entry.insert("size".into(), Value::from(meta.len()));
    entry.insert("mtime".into(), Value::from(mtime));
    entry.insert("sha256".into(), Value::String(sha256.to_string()));
    obj.as_object_mut()
        .expect("load only returns objects")
        .insert(file_id, Value::Object(entry));
    let text = serde_json::to_string_pretty(&obj).map_err(|e| {
        format!(
            "{}{}: {e}",
            pick("無法序列化雜湊記錄 ", "Failed to serialize the hash record "),
            cache_file.display()
        )
    })?;
    write_temp(cache_file, &text)
}

/// 先寫 `<cache_file>.tmp` 再 rename 蓋過 `cache_file`；失敗時删掉暫存檔。
fn write_temp(cache_file: &Path, text: &str) -> Result<(), String> {
    let mut tmp = cache_file.as_os_str().to_os_string();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let result = (|| -> Result<(), String> {
        let mut out = File::create(&tmp).map_err(|e| {
            format!(
                "{}{}: {e}",
                pick("無法寫入 ", "Failed to write "),
                tmp.display()
            )
        })?;
        out.write_all(text.as_bytes()).map_err(|e| {
            format!(
                "{}{}: {e}",
                pick("無法寫入 ", "Failed to write "),
                tmp.display()
            )
        })?;
        out.sync_all().map_err(|e| {
            format!(
                "{}{}: {e}",
                pick("無法寫入 ", "Failed to write "),
                tmp.display()
            )
        })?;
        fs::rename(&tmp, cache_file).map_err(|e| {
            format!(
                "{}{}: {e}",
                pick("無法取代 ", "Failed to replace "),
                cache_file.display()
            )
        })
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use std::fs::FileTimes;
    use std::path::PathBuf;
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
            "basalt-launcher-hashes-{name}-{}-{nanos}-{n}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn cleanup(dir: &Path) {
        let _ = fs::remove_dir_all(dir);
    }

    /// 把檔案的修改時間設成固定時鐘，確認記錄跟的是檔案而不是「讀取的瞬間」。
    fn set_mtime(path: &Path, when: SystemTime) {
        fs::OpenOptions::new()
            .write(true)
            .open(path)
            .unwrap()
            .set_times(FileTimes::new().set_modified(when))
            .unwrap();
    }

    /// 固定時鐘：1000 秒（比一般安裝時間晚不了的未來不用怕，只要和「現在」不同）。
    fn clock(secs: u64) -> SystemTime {
        UNIX_EPOCH + std::time::Duration::from_secs(secs)
    }

    #[test]
    fn hash_cache_roundtrip() {
        let dir = temp_dir("roundtrip");
        let cache = dir.join("hashes.json");
        let file = dir.join("a.basalt");
        fs::write(&file, b"content").unwrap();
        // 沒有記錄檔 → 查不到。
        assert_eq!(cached(&cache, &file), None);
        record(&cache, &file, "abc123").unwrap();
        assert_eq!(cached(&cache, &file).as_deref(), Some("abc123"));
        // 同一個檔案再記一次：蓋掉舊的，不長出第二筆。
        fs::write(&file, b"other content").unwrap();
        set_mtime(&file, clock(2));
        record(&cache, &file, "def456").unwrap();
        assert_eq!(cached(&cache, &file).as_deref(), Some("def456"));
        let text = fs::read_to_string(&cache).unwrap();
        assert_eq!(text.matches("\"sha256\"").count(), 1);
        let parsed: Value = serde_json::from_str(&text).unwrap();
        // 記錄檔沒有暫存檔殘留。
        assert!(!dir.join("hashes.json.tmp").exists());
        assert!(parsed.as_object().unwrap().len() >= 1);
        // 記錄檔壞掉 → 當作空的。
        fs::write(&cache, "not json").unwrap();
        assert_eq!(cached(&cache, &file), None);
        // 檔案不在 → 記不了也查不到。
        fs::remove_file(&file).unwrap();
        assert!(record(&cache, &file, "x").is_err());
        cleanup(&dir);
    }

    #[test]
    fn hash_cache_forgets_a_changed_file() {
        let dir = temp_dir("changed");
        let cache = dir.join("hashes.json");
        let file = dir.join("a.basalt");
        fs::write(&file, b"old").unwrap();
        let when = clock(1000);
        set_mtime(&file, when);
        record(&cache, &file, "aaa").unwrap();
        assert_eq!(cached(&cache, &file).as_deref(), Some("aaa"));
        // 只有大小變了 → 不算。
        fs::write(&file, b"newer").unwrap();
        set_mtime(&file, when);
        assert_eq!(cached(&cache, &file), None);
        // 大小變回來但 mtime 不同 → 也不算。
        fs::write(&file, b"old").unwrap();
        set_mtime(&file, clock(1001));
        assert_eq!(cached(&cache, &file), None);
        // size 與 mtime 都相同 → 又算。
        set_mtime(&file, when);
        assert_eq!(cached(&cache, &file).as_deref(), Some("aaa"));
        cleanup(&dir);
    }

    #[test]
    fn hash_cache_follows_a_hard_link() {
        let dir = temp_dir("hardlink");
        let cache = dir.join("hashes.json");
        let a = dir.join("a.basalt");
        let b = dir.join("sub").join("b.basalt");
        fs::create_dir_all(b.parent().unwrap()).unwrap();
        fs::write(&a, b"shared").unwrap();
        record(&cache, &a, "shared-hash").unwrap();
        // 硬連結是同一個檔案（volume:index 相同）：從 b 查得到同一筆記錄。
        fs::hard_link(&a, &b).unwrap();
        assert_eq!(cached(&cache, &b).as_deref(), Some("shared-hash"));
        // 內容相同的複本（不是同一個檔案）則查不到。
        let copy = dir.join("copy.basalt");
        fs::write(&copy, b"shared").unwrap();
        assert_eq!(cached(&cache, &copy), None);
        cleanup(&dir);
    }
}