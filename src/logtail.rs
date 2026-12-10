//! 讀 log 檔尾巴：只讀需要的部分（用 `Seek`），不整個檔案讀進來。

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// 讀 `path` 的最後 `max_bytes` bytes。檔案不存在或讀不了回 `""`。
/// - 檔案大於 `max_bytes` 時只讀最後 `max_bytes` bytes，並丟掉開頭那一行不完整的部分；
///   剛好從行首開始切時，那一行保留。
/// - 非 UTF-8 用 `String::from_utf8_lossy`。
/// - `\r\n` 轉成 `\n`；一行裡單獨的 `\r`（進度列）只留最後一個 `\r` 之後的內容。
pub fn read_tail(path: &Path, max_bytes: u64) -> String {
    let Ok(file) = File::open(path) else {
        return String::new();
    };
    let mut file = file;
    let Ok(len) = file.seek(SeekFrom::End(0)) else {
        return String::new();
    };
    // 起點：檔尾往前 max_bytes bytes；檔案不大時整個讀。
    // 比 max_bytes 大時多留 1 byte，用來判斷開頭是不是切在行中間。
    let start = len.saturating_sub(max_bytes + 1);
    if file.seek(SeekFrom::Start(start)).is_err() {
        return String::new();
    }
    let mut bytes = Vec::new();
    if file.read_to_end(&mut bytes).is_err() {
        return String::new();
    }
    // 多讀的那 1 byte 讓兩種情況用同一條規則：丟到第一個換行為止。它本身是換行時
    // （剛好切在行首），丟掉的只有它。整段沒有換行就留最後 max_bytes bytes。
    let tail: &[u8] = if bytes.len() as u64 > max_bytes {
        match bytes.iter().position(|&b| b == b'\n') {
            Some(pos) => &bytes[pos + 1..],
            None => &bytes[1..],
        }
    } else {
        &bytes[..]
    };
    let text = String::from_utf8_lossy(tail);
    clean(&text)
}

/// `\r\n` 轉成 `\n`；一行裡單獨的 `\r`（進度列）只留最後一個 `\r` 之後的內容。
fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (i, line) in text.replace("\r\n", "\n").split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str(line.rsplit('\r').next().unwrap_or(""));
    }
    out
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::path::Path;

    /// 每次測試用自己的獨立資料夾，避免互相干擾。
    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "basalt-launcher-logtail-{}-{name}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_bytes(path: &Path, bytes: &[u8]) {
        let mut file = std::fs::File::create(path).unwrap();
        file.write_all(bytes).unwrap();
    }

    #[test]
    fn missing_file_is_empty() {
        let dir = temp_dir("missing");
        let path = dir.join("no-such.log");
        assert_eq!(super::read_tail(&path, 1024), "");
    }

    #[test]
    fn short_file_is_returned_whole() {
        let dir = temp_dir("short");
        let path = dir.join("small.log");
        write_bytes(&path, b"line1\nline2\n");
        assert_eq!(super::read_tail(&path, 1024), "line1\nline2\n");
    }

    #[test]
    fn long_file_keeps_only_whole_lines_from_the_end() {
        let dir = temp_dir("long");
        let path = dir.join("big.log");
        // 15 bytes；最後 11 bytes 從 "aaaa" 中間開始切。
        write_bytes(&path, b"aaaa\nbbbb\ncccc\n");
        assert_eq!(super::read_tail(&path, 11), "bbbb\ncccc\n");
    }

    #[test]
    fn cut_on_a_line_boundary_keeps_that_line() {
        let dir = temp_dir("boundary");
        let path = dir.join("cut.log");
        write_bytes(&path, b"aa\nbb\ncc\n");
        // 最後 6 bytes 剛好從行首開始。
        assert_eq!(super::read_tail(&path, 6), "bb\ncc\n");
    }

    #[test]
    fn carriage_return_keeps_last_segment() {
        let dir = temp_dir("cr");
        let path = dir.join("progress.log");
        write_bytes(&path, b"start\r50%\rdone\r\nnext\n");
        assert_eq!(super::read_tail(&path, 1024), "done\nnext\n");
    }

    #[test]
    fn invalid_utf8_does_not_panic() {
        let dir = temp_dir("bad-utf8");
        let path = dir.join("broken.log");
        // 切在中間字元上，也不能 panic。
        write_bytes(&path, &[0xE4, b'\n', 0xC3, 0xA9, b'\n', 0xFF]);
        let tail = super::read_tail(&path, 3);
        assert!(tail.contains('\n') || !tail.is_empty());
    }
}