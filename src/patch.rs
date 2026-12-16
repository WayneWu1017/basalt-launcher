use std::fs;
use std::path::Path;

/// 偵測 Basalt 資料夾裡有沒有 effort_end patch：
/// Basalt 0.8+ 把 `effort_end` 拆到 `serve\service_core.py`，舊版在 `serve\service.py`；
/// 任一個檔案存在且含 `BASALT_EFFORT_END` 才算有 patch，兩個檔案都不存在回 None（無法判斷）。
pub fn detect(basalt_dir: &Path) -> Option<bool> {
    let serve = basalt_dir.join("serve");
    let mut found_any = false;
    for name in ["service_core.py", "service.py"] {
        if let Ok(text) = fs::read_to_string(serve.join(name)) {
            found_any = true;
            if text.contains("BASALT_EFFORT_END") {
                return Some(true);
            }
        }
    }
    found_any.then_some(false)
}

#[cfg(test)]
mod tests {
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
            "basalt-launcher-patch-{}-{}-{}-{}",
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

    ///  patched 版的 service.py 片段：讀 BASALT_EFFORT_END 環境變數。
    const PATCHED: &str = "\
import os

EFFORT_END = os.environ.get(\"BASALT_EFFORT_END\") == \"1\"
";

    ///  原版 service.py 片段（service.py.orig-before-effortend 同款）。
    const ORIGINAL: &str = "\
class EngineConfig:
    def __init__(self):
        self.effort_end = False
";

    fn write_serve_file(dir: &Path, name: &str, content: &str) -> PathBuf {
        let serve = dir.join("serve");
        fs::create_dir_all(&serve).unwrap();
        let path = serve.join(name);
        fs::write(&path, content).unwrap();
        path
    }

    fn write_service_py(dir: &Path, content: &str) -> PathBuf {
        write_serve_file(dir, "service.py", content)
    }

    #[test]
    fn detects_a_patched_service_py() {
        let dir = temp_dir("patched");
        write_service_py(&dir, PATCHED);
        assert_eq!(super::detect(&dir), Some(true));
        cleanup(&dir);
    }

    #[test]
    fn detects_a_patched_service_core_py() {
        let dir = temp_dir("patched-core");
        // Basalt 0.8.0+：service.py 存在但沒有 effort_end，patch 打在 service_core.py。
        write_service_py(&dir, "class Service:\n    pass\n");
        write_serve_file(&dir, "service_core.py", PATCHED);
        assert_eq!(super::detect(&dir), Some(true));
        cleanup(&dir);
    }

    #[test]
    fn detects_an_original_service_py() {
        let dir = temp_dir("original");
        write_service_py(&dir, ORIGINAL);
        assert_eq!(super::detect(&dir), Some(false));
        cleanup(&dir);
    }

    #[test]
    fn detects_an_original_split_layout() {
        let dir = temp_dir("original-split");
        write_service_py(&dir, "class Service:\n    pass\n");
        write_serve_file(&dir, "service_core.py", ORIGINAL);
        assert_eq!(super::detect(&dir), Some(false));
        cleanup(&dir);
    }

    #[test]
    fn missing_file_is_none() {
        let dir = temp_dir("missing");
        // serve\service_core.py 與 serve\service.py 都不存在（連 serve 目錄也沒有）。
        assert_eq!(super::detect(&dir), None);
        cleanup(&dir);
    }
}