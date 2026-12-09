use std::fs;
use std::io;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;

use base64::Engine;

use crate::i18n::pick;

/// CREATE_NO_WINDOW：執行 icacls 時不閃出主控台視窗。
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 32 位元組隨機，base64url 無填補 → 固定 43 個字元。
pub fn generate_key() -> String {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("getrandom 應可取用隨機位元組");
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// 建目錄、寫入 key，再用 icacls 把權限限縮到目前使用者。
/// icacls 失敗要回 Err，不能默默留下人人可讀的檔案。
pub fn write_key(path: &Path, key: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    // 先建空檔並收權限，最後才寫入 key：這樣 key 從來沒有以預設權限存在過磁碟上。
    fs::write(path, "")?;

    let user = std::env::var("USERNAME").map_err(|_| {
        io::Error::new(
            io::ErrorKind::Other,
            pick(
                "缺少 USERNAME 環境變數",
                "The USERNAME environment variable is missing.",
            ),
        )
    })?;
    let grant = format!("{}:F", user);
    // /reset 先清掉建檔時被展開成「明確項目」的父目錄權限（/inheritance:r 只移除繼承來的），
    // 再關掉繼承並只授權給目前使用者。
    run_icacls(path, &["/reset"])?;
    run_icacls(path, &["/inheritance:r", "/grant:r", &grant])?;
    fs::write(path, key)
}

fn run_icacls(path: &Path, args: &[&str]) -> io::Result<()> {
    let output = Command::new("icacls")
        .arg(path)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()?;
    if output.status.success() {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::Other,
        pick(
            &format!(
                "icacls {} 失敗（exit {}）：{}",
                args.join(" "),
                output.status.code().unwrap_or(-1),
                String::from_utf8_lossy(&output.stdout).trim()
            ),
            &format!(
                "icacls {} failed (exit {}): {}",
                args.join(" "),
                output.status.code().unwrap_or(-1),
                String::from_utf8_lossy(&output.stdout).trim()
            ),
        ),
    ))
}

/// 去掉前後空白與換行；缺檔或空內容回 None。
pub fn read_key(path: &Path) -> io::Result<Option<String>> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    Ok(Some(trimmed.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{self, Lang};
    use std::path::PathBuf;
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
            "basalt-launcher-keyfile-{}-{}-{}-{}",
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

    fn run_icacls_no_window(file: &Path) -> Command {
        let mut cmd = Command::new("icacls");
        cmd.arg(file).creation_flags(CREATE_NO_WINDOW);
        cmd
    }

    #[test]
    fn generated_keys_are_43_url_safe_chars_and_differ() {
        let a = generate_key();
        let b = generate_key();
        assert_eq!(a.len(), 43, "key 長度應為 43：{}", a);
        assert_eq!(b.len(), 43);
        assert!(a
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
        assert!(b
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
        assert_ne!(a, b, "兩次產出的 key 不可相同");
    }

    #[test]
    fn write_then_read_round_trips() {
        let dir = temp_dir("round-trip");
        let path = dir.join("api-key.txt");
        let key = generate_key();
        write_key(&path, &key).unwrap();
        let read = read_key(&path).unwrap();
        assert_eq!(read, Some(key));
        cleanup(&dir);
    }

    #[test]
    fn read_trims_crlf_and_trailing_newline() {
        let dir = temp_dir("trim");
        let path = dir.join("api-key.txt");
        fs::write(&path, "abc\r\n").unwrap();
        assert_eq!(read_key(&path).unwrap(), Some("abc".to_string()));
        cleanup(&dir);
    }

    #[test]
    fn read_missing_or_empty_is_none() {
        let dir = temp_dir("none");
        let missing = dir.join("nope").join("api-key.txt");
        assert_eq!(read_key(&missing).unwrap(), None);

        let empty = dir.join("api-key.txt");
        fs::write(&empty, "  \r\n\n").unwrap();
        assert_eq!(read_key(&empty).unwrap(), None);

        let blank = dir.join("blank.txt");
        fs::write(&blank, "").unwrap();
        assert_eq!(read_key(&blank).unwrap(), None);
        cleanup(&dir);
    }

    #[test]
    fn written_file_is_private() {
        let dir = temp_dir("private");
        let path = dir.join("api-key.txt");
        write_key(&path, &generate_key()).unwrap();

        let output = run_icacls_no_window(&path)
            .output()
            .expect("icacls 應可執行");
        assert!(output.status.success(), "icacls 應成功");
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(!text.contains("Everyone"), "ACL 不可含 Everyone：{}", text);
        assert!(
            !text.contains(r"BUILTIN\Users"),
            "ACL 不可含 BUILTIN\\Users：{}",
            text
        );
        assert!(
            !text.contains("Authenticated Users"),
            "ACL 不可含 Authenticated Users：{}",
            text
        );
        // 檔案路徑裡也有使用者名稱，所以不能只查 contains(user)：要求存取控制項正好一條，且是「使用者:(F)」。
        let user = std::env::var("USERNAME").unwrap();
        let aces = text.matches(":(").count();
        assert_eq!(aces, 1, "ACL 應只剩一條存取控制項：{}", text);
        assert!(
            text.contains(&format!("{}:(F)", user)),
            "ACL 應是 {}:(F)：{}",
            user,
            text
        );
        cleanup(&dir);
    }

    #[test]
    fn write_into_a_path_with_spaces_and_unicode_works() {
        let dir = temp_dir("unicode");
        let path = dir.join("my keys 測試").join("api-key.txt");
        let key = generate_key();
        write_key(&path, &key).unwrap();
        assert_eq!(read_key(&path).unwrap(), Some(key));
        cleanup(&dir);
    }

    #[test]
    fn the_icacls_failure_message_is_english_without_cjk() {
        let dir = temp_dir("icacls-fail");
        // 不存在的檔案讓 icacls 失敗，錯誤文字會走 pick() 的分支。
        let missing = dir.join("nope").join("api-key.txt");
        i18n::with_lang(Lang::En, || {
            let text = run_icacls(&missing, &["/reset"]).unwrap_err().to_string();
            assert!(!i18n::has_cjk(&text), "英文錯誤含中文：{}", text);
            assert!(text.contains("icacls"), "應含 icacls：{}", text);
            assert!(text.contains("failed"), "應含 failed：{}", text);
        });
        cleanup(&dir);
    }
}