use std::fs;
use std::path::{Path, PathBuf};

/// `dir/bin/basalt.exe` 存在且是檔案才回 true；任何 I/O 錯誤視為 false，不 panic。
pub fn is_basalt_dir(dir: &Path) -> bool {
    dir.join("bin").join("basalt.exe").is_file()
}

/// 在每個 root 找 Basalt 資料夾：root 本身就是 Basalt 資料夾就收；否則看它的直接子目錄，
/// 是 Basalt 資料夾就收；子目錄名稱以 `basalt` 開頭（不分大小寫）但不是 Basalt 資料夾，
/// 則再看它的子目錄一層，是 Basalt 資料夾就收。不再往下找。
/// 結果不重複（路徑照給定的樣子比較），依路徑字串降序排列（看起來像新版本的排前面）。
/// 不存在或不是目錄的 root 直接跳過。
pub fn find_basalt_dirs(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    for root in roots {
        if !root.is_dir() {
            continue;
        }
        if is_basalt_dir(root) {
            if !found.iter().any(|p| p == root) {
                found.push(root.clone());
            }
            continue;
        }
        let entries = match fs::read_dir(root) {
            Ok(entries) => entries,
            Err(_) => continue,
        };
        let mut children: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect();
        // 依名稱排序，讓掃描順序與之後的排序一致、可預測。
        children.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
        for path in &children {
            if is_basalt_dir(path) {
                if !found.iter().any(|p| p == path) {
                    found.push(path.clone());
                }
                continue;
            }
            let named_basalt = path
                .file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.to_lowercase().starts_with("basalt"))
                .unwrap_or(false);
            if !named_basalt {
                continue;
            }
            // 只看下一層，不再往下。
            let grandchildren = match fs::read_dir(path) {
                Ok(entries) => entries,
                Err(_) => continue,
            };
            for entry in grandchildren.flatten() {
                let child_path = entry.path();
                if child_path.is_dir() && is_basalt_dir(&child_path) {
                    if !found.iter().any(|p| p == &child_path) {
                        found.push(child_path);
                    }
                }
            }
        }
    }
    // 照路徑字串降序，看起來是新版本的排前面。
    found.sort_by(|a, b| b.to_string_lossy().cmp(&a.to_string_lossy()));
    found
}

/// 列出 `dir` 裡直接放的 Basalt 設定檔檔名（不是路徑）：`*.json`（附屬檔名不分大小寫）、
/// 檔案不大於 5 MiB、用 serde_json 解析得成物件、且物件有 `models` 鍵且值是陣列。
/// `basalt_config.json` 在清單中時排第一，其餘依名稱排序。目錄不存在或讀不到回空清單。
pub fn list_configs(dir: &Path) -> Vec<String> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return Vec::new(),
    };
    let mut names: Vec<String> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let is_json = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("json"))
            .unwrap_or(false);
        if !is_json || !is_basalt_config(&path) {
            continue;
        }
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            names.push(name.to_string());
        }
    }
    names.sort();
    if let Some(pos) = names
        .iter()
        .position(|n| n.eq_ignore_ascii_case("basalt_config.json"))
    {
        let first = names.remove(pos);
        names.insert(0, first);
    }
    names
}

/// 檔案不大於 5 MiB、解析成 JSON 物件、且有 `models` 陣列鍵才回 true；讀不到或格式不對都 false。
fn is_basalt_config(path: &Path) -> bool {
    let meta = match fs::metadata(path) {
        Ok(meta) => meta,
        Err(_) => return false,
    };
    if meta.len() > 5 * 1024 * 1024 {
        return false;
    }
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(_) => return false,
    };
    // 記事本存出來的 UTF-8 檔開頭可能有 BOM，serde_json 不收，不先拿掉的話真正的設定檔會被漏掉。
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    let value: serde_json::Value = match serde_json::from_slice(bytes) {
        Ok(value) => value,
        Err(_) => return false,
    };
    match value {
        serde_json::Value::Object(map) => {
            matches!(map.get("models"), Some(serde_json::Value::Array(_)))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "basalt-launcher-discover-{}-{}",
            name,
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn make_basalt(root: &Path, rel: &str) {
        let bin = root.join(rel).join("bin");
        fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join("basalt.exe"), b"stub").unwrap();
    }

    #[test]
    fn is_basalt_dir_needs_the_exe() {
        let dir = temp_dir("is_basalt_dir_needs_the_exe");
        let target = dir.join("folder");
        fs::create_dir_all(target.join("bin")).unwrap();

        // 沒有 exe 的資料夾不是 Basalt 資料夾。
        assert!(!is_basalt_dir(&target));

        fs::write(target.join("bin").join("basalt.exe"), b"stub").unwrap();
        assert!(is_basalt_dir(&target));

        // 把 exe 換成同名目錄就不算。
        fs::remove_file(target.join("bin").join("basalt.exe")).unwrap();
        fs::create_dir(target.join("bin").join("basalt.exe")).unwrap();
        assert!(!is_basalt_dir(&target));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn finds_the_root_itself() {
        let dir = temp_dir("finds_the_root_itself");
        let root = dir.join("basalt-v0.8.0");
        make_basalt(&root, "");

        assert_eq!(find_basalt_dirs(&[root.clone()]), vec![root]);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn finds_children_and_one_level_below_basalt_named_folders() {
        let dir = temp_dir("finds_children_and_one_level_below_basalt_named_folders");
        let root = dir.join("roots");
        fs::create_dir_all(&root).unwrap();
        make_basalt(&root, "a");
        make_basalt(&root, "basalt/v1");
        make_basalt(&root, "Basalt-old/v0");
        make_basalt(&root, "other/x");
        make_basalt(&root, "basalt/v1/deep/y");

        let found = find_basalt_dirs(&[root.clone()]);
        assert_eq!(
            found,
            vec![
                root.join("basalt/v1"),
                root.join("a"),
                root.join("Basalt-old/v0"),
            ]
        );
        assert!(!found.contains(&root.join("other/x")));
        assert!(!found.contains(&root.join("basalt/v1/deep/y")));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_duplicates_and_descending_order() {
        let dir = temp_dir("no_duplicates_and_descending_order");
        let root = dir.join("roots");
        fs::create_dir_all(&root).unwrap();
        make_basalt(&root, "basalt-v0.7.1");
        make_basalt(&root, "basalt-v0.8.0");

        let found = find_basalt_dirs(&[root.clone(), root.clone()]);
        assert_eq!(
            found,
            vec![
                root.join("basalt-v0.8.0"),
                root.join("basalt-v0.7.1"),
            ]
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_roots_are_skipped() {
        let dir = temp_dir("missing_roots_are_skipped");
        let missing = dir.join("no-such-root");

        let found = find_basalt_dirs(&[missing.clone()]);
        assert!(found.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn list_configs_keeps_only_real_configs() {
        let dir = temp_dir("list_configs_keeps_only_real_configs");
        fs::write(dir.join("basalt_config.json"), br#"{"models":[]}"#).unwrap();
        fs::write(
            dir.join("zeta.json"),
            br#"{"models":[{"alias":"a"}]}"#,
        )
        .unwrap();
        fs::write(dir.join("alpha.JSON"), br#"{"models":[]}"#).unwrap();
        fs::write(dir.join("totals.json"), br#"{"requests":3}"#).unwrap();
        fs::write(dir.join("broken.json"), b"{not json").unwrap();
        fs::write(dir.join("models_not_array.json"), br#"{"models":{}}"#).unwrap();
        fs::write(dir.join("list.json"), b"[1,2]").unwrap();
        fs::write(dir.join("notes.txt"), b"not json at all").unwrap();

        assert_eq!(
            list_configs(&dir),
            vec![
                "basalt_config.json".to_string(),
                "alpha.JSON".to_string(),
                "zeta.json".to_string(),
            ]
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn list_configs_accepts_a_utf8_bom() {
        let dir = std::env::temp_dir().join(format!("discover_bom_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut bytes = b"\xEF\xBB\xBF".to_vec();
        bytes.extend_from_slice(br#"{"models":[]}"#);
        fs::write(dir.join("basalt_config.json"), bytes).unwrap();
        let found = list_configs(&dir);
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(found, vec!["basalt_config.json".to_string()]);
    }

    #[test]
    fn list_configs_of_a_missing_dir_is_empty() {
        let dir = temp_dir("list_configs_of_a_missing_dir_is_empty");
        assert!(list_configs(&dir.join("no-such-dir")).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}