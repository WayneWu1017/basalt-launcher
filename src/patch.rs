use std::fs;
use std::path::Path;

/// 偵測 Basalt 資料夾裡有沒有 effort_end patch：
/// 讀 `<basalt_dir>\serve\service.py`，內容含 `BASALT_EFFORT_END` 才算有 patch；
/// 檔案不存在回 None（無法判斷）。
pub fn detect(basalt_dir: &Path) -> Option<bool> {
    let path = basalt_dir.join("serve").join("service.py");
    let text = fs::read_to_string(path).ok()?;
    Some(text.contains("BASALT_EFFORT_END"))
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

    fn write_service_py(dir: &Path, content: &str) -> PathBuf {
        let serve = dir.join("serve");
        fs::create_dir_all(&serve).unwrap();
        let path = serve.join("service.py");
        fs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn detects_a_patched_service_py() {
        let dir = temp_dir("patched");
        write_service_py(&dir, PATCHED);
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
    fn missing_file_is_none() {
        let dir = temp_dir("missing");
        // serve\service.py 不存在（連 serve 目錄也沒有）。
        assert_eq!(super::detect(&dir), None);
        cleanup(&dir);
    }
}