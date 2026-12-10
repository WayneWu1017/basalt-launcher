//! 可續傳、驗 SHA-256 的模型下載：先寫 `<dest>.part`，抓滿驗完才改名成正式檔名。
//! 斷線、取消、關程式都留著 `.part`，下次從斷點接；雜湊不符就刪掉，不會變成正式檔名。
//! 網路由呼叫端傳進來的 [`Fetch`] 負責（[`crate::net::ranged_fetcher`]）。

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::i18n::pick;

/// 一次要求的位元組數（含頭含尾）。
pub const CHUNK: u64 = 256 * 1024 * 1024;
/// 讀、寫一塊的大小。
const BUF: usize = 128 * 1024;
/// 連續幾次完全沒有進展就放棄（`.part` 留著）。
const MAX_STALLS: usize = 5;

/// 一次下載要的東西。`dest` 是最終檔名，`.part` 由 [`part_path`] 算出來。
pub struct DownloadRequest<'a> {
    pub dest: &'a Path,
    pub size: u64,
    pub sha256: &'a str,
    pub chunk: u64,
    pub retry_delay: Duration,
}

#[derive(Debug, PartialEq)]
pub enum DownloadError {
    /// 使用者取消；`.part` 留著。
    Cancelled,
    Failed(String),
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Phase {
    Downloading,
    Verifying,
}

/// `<dest>.part`：在原副檔名後面加，不是取代。
pub fn part_path(dest: &Path) -> PathBuf {
    let mut path = dest.as_os_str().to_os_string();
    path.push(".part");
    PathBuf::from(path)
}

/// `dir` 所在磁碟剩下可用位元組數（GetDiskFreeSpaceExW），讀不到回 `None`。
pub fn free_bytes(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut free = 0u64;
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            PCWSTR(wide.as_ptr()),
            Some(&mut free),
            None,
            None,
        )
    };
    ok.ok().map(|_| free)
}

/// 抓 `url` 的一段（含頭含尾的 byte 位置）。
pub type Fetch<'a> = dyn Fn(u64, u64) -> Result<Box<dyn Read>, String> + 'a;

/// 把 `size` 個位元組下載到 `dest`：先寫 `.part`（有就續傳），驗 SHA-256（不分大小寫）才改名。
/// 每寫完一块呼叫 `progress(Downloading, 目前長度)`，算雜湊時呼叫 `progress(Verifying, 已算 bytes)`；
/// 兩次之間檢查 `cancelled()`，是就回 `Cancelled`（`.part` 留著）。fetch 失敗、讀取失敗、提早結束都
/// 等 `retry_delay` 從目前的長度再要；連續 [`MAX_STALLS`] 次長度没成長回 `Failed`。
pub fn download(
    req: &DownloadRequest,
    fetch: &Fetch,
    progress: &dyn Fn(Phase, u64),
    cancelled: &dyn Fn() -> bool,
) -> Result<(), DownloadError> {
    let part = part_path(req.dest);
    // 1. .part 比 size 大：伺服器上的檔案變了，刪掉重來。
    let mut len = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    if len > req.size {
        let _ = fs::remove_file(&part);
        len = 0;
    }
    // 2-3. 一段一段補到 size。fetch 失敗、讀取失敗或提早結束都重試：等 retry_delay 從
    // 目前的長度再要，長度没成長算一次停頓；連續 MAX_STALLS 次没進展就放棄（.part 留著）。
    let mut stalls = 0usize;
    let mut buffer = vec![0u8; BUF];
    while len < req.size {
        if cancelled() {
            return Err(DownloadError::Cancelled);
        }
        let start = len;
        let want = req.chunk.min(req.size - start);
        // fetch 失敗不影響進度：長度照樣重算，没成長就算一次停頓。
        if let Ok(mut reader) = fetch(start, start + want - 1) {
            write_range(&part, start, want, &mut *reader, &mut buffer, progress, cancelled)?;
        }
        let now = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
        if now > len {
            stalls = 0;
        } else {
            stalls += 1;
            if stalls >= MAX_STALLS {
                return Err(DownloadError::Failed(pick(
                    "下載一直沒有進展，已放棄。請確認網路後再試一次。",
                    "The download made no progress repeatedly and was given up on. Check the connection and try again.",
                )));
            }
            std::thread::sleep(req.retry_delay);
        }
        len = now;
    }
    // 4. 驗 SHA-256（大小寫不拘比對）。
    progress(Phase::Verifying, 0);
    let hash = file_sha256(&part, &|n| progress(Phase::Verifying, n), cancelled)?;
    if !hash.eq_ignore_ascii_case(req.sha256) {
        let _ = fs::remove_file(&part);
        return Err(DownloadError::Failed(pick(
            "SHA-256 不符，已丟棄下載的部分檔，請再試一次。",
            "SHA-256 mismatch; the partial file was discarded. Please try again.",
        )));
    }
    // 5. 改名蓋過舊檔；失敗留著 .part 讓使用者重試。
    if let Err(e) = fs::rename(&part, req.dest) {
        return Err(DownloadError::Failed(format!(
            "{}{}: {e} {}",
            pick("無法改名 ", "Failed to rename "),
            part.display(),
            pick("（請先停止 Basalt 再試一次）", "(stop Basalt first, then try again)")
        )));
    }
    Ok(())
}

/// 把 `reader` 的內容 append 到 `part` 後面，最多 `want` 個位元組；伺服器多給的直接丢掉。
/// 正常停下來（抓滿、伺服器提早結束、讀取錯）都回 `Ok(())`（都可重試）；取消回
/// `Err(Cancelled)`；開檔或寫檔失敗（磁碟滿之類）回 `Err(Failed(..))`，不重試。
fn write_range(
    part: &Path,
    start: u64,
    want: u64,
    reader: &mut dyn Read,
    buffer: &mut [u8],
    progress: &dyn Fn(Phase, u64),
    cancelled: &dyn Fn() -> bool,
) -> Result<(), DownloadError> {
    let mut file = OpenOptions::new().append(true).create(true).open(part).map_err(|e| {
        DownloadError::Failed(format!(
            "{}{}: {e}",
            pick("無法寫入 ", "Failed to write "),
            part.display()
        ))
    })?;
    let mut written = 0u64;
    while written < want {
        let take = ((want - written) as usize).min(buffer.len());
        match reader.read(&mut buffer[..take]) {
            // 伺服器提早結束或讀取錯：这一段算結束，外層看有沒有進展決定重試或放棄。
            Ok(0) | Err(_) => return Ok(()),
            Ok(n) => {
                file.write_all(&buffer[..n]).map_err(|e| {
                    DownloadError::Failed(format!(
                        "{}{}: {e}",
                        pick("無法寫入 ", "Failed to write "),
                        part.display()
                    ))
                })?;
                written += n as u64;
                progress(Phase::Downloading, start + written);
                if cancelled() {
                    return Err(DownloadError::Cancelled);
                }
            }
        }
    }
    Ok(())
}

/// 算 `path` 的 SHA-256（小寫十六進位），期間以 `progress(已算的 bytes)` 回報並檢查 `cancelled()`；
/// 開不了檔、讀取失敗回 `Err(Failed(..))`，取消回 `Err(Cancelled)`。
pub fn file_sha256(path: &Path, progress: &dyn Fn(u64), cancelled: &dyn Fn() -> bool) -> Result<String, DownloadError> {
    let mut file = File::open(path).map_err(|_| {
        DownloadError::Failed(pick(
            "找不到要計算 SHA-256 的檔案",
            "The file to hash was not found",
        ))
    })?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; BUF];
    let mut done = 0u64;
    loop {
        let n = file.read(&mut buf).map_err(|e| {
            DownloadError::Failed(format!(
                "{}{}: {e}",
                pick("無法讀取 ", "Failed to read "),
                path.display()
            ))
        })?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        done += n as u64;
        progress(done);
        if cancelled() {
            return Err(DownloadError::Cancelled);
        }
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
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
            "basalt-launcher-download-{name}-{}-{nanos}-{n}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn cleanup(dir: &Path) {
        let _ = fs::remove_dir_all(dir);
    }

    /// 測試用的固定資料：`DATA[i] = (i % 251) as u8`。
    fn data() -> Vec<u8> {
        (0..1000u32).map(|i| (i % 251) as u8).collect()
    }

    fn hex(bytes: &[u8]) -> String {
        let mut hasher = Sha256::new();
        hasher.update(bytes);
        hasher.finalize().iter().map(|b| format!("{b:02x}")).collect()
    }

    fn no_cancel() -> impl Fn() -> bool {
        || false
    }

    fn no_progress(_phase: Phase, _bytes: u64) {}

    /// `dest` 由呼叫端傳完整路徑，借用的生命週期和 request 一致。
    fn request<'a>(dest: &'a Path, size: u64, hash: &'a str) -> DownloadRequest<'a> {
        DownloadRequest {
            dest,
            size,
            sha256: hash,
            chunk: 100,
            retry_delay: Duration::ZERO,
        }
    }

    /// 一定成功、照要求的長度給資料的 fetch。
    fn good_fetch() -> impl Fn(u64, u64) -> Result<Box<dyn Read>, String> {
        let data = data();
        move |start, end| {
            let bytes: Vec<u8> = data[start as usize..=end as usize].to_vec();
            Ok(Box::new(Cursor::new(bytes)))
        }
    }

    /// 前 `fail_times` 次只給前 `first_len` 個位元組，之後都完整給；記錄每次的 (start, end)。
    fn flaky_fetch(first_len: usize, fail_times: usize) -> (Arc<Mutex<Vec<(u64, u64)>>>, impl Fn(u64, u64) -> Result<Box<dyn Read>, String>) {
        let data = data();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let log = calls.clone();
        let counter = Arc::new(AtomicUsize::new(0));
        let fetch = move |start: u64, end: u64| -> Result<Box<dyn Read>, String> {
            log.lock().unwrap().push((start, end));
            let full: Vec<u8> = data[start as usize..=end as usize].to_vec();
            let n = if counter.fetch_add(1, Ordering::SeqCst) < fail_times {
                first_len
            } else {
                full.len()
            };
            Ok(Box::new(Cursor::new(full[..n].to_vec())))
        };
        (calls, fetch)
    }

    /// 一定失敗的 fetch；記錄被呼叫的次數。
    fn bad_fetch() -> (Arc<AtomicUsize>, impl Fn(u64, u64) -> Result<Box<dyn Read>, String>) {
        let calls = Arc::new(AtomicUsize::new(0));
        let log = calls.clone();
        let fetch = move |_start: u64, _end: u64| {
            log.fetch_add(1, Ordering::SeqCst);
            Err("server said no".to_string())
        };
        (calls, fetch)
    }

    #[test]
    fn downloads_in_chunks_and_renames() {
        let dir = temp_dir("chunks");
        let bytes = data();
        let hash = hex(&bytes);
        let dest = dir.join("model.basalt");
        let req = request(&dest, bytes.len() as u64, &hash);
        let fetch = good_fetch();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = seen.clone();
        let result = download(&req, &fetch, &|p, n| sink.lock().unwrap().push((p, n)), &no_cancel());
        assert_eq!(result, Ok(()));
        assert_eq!(fs::read(&dest).unwrap(), bytes);
        assert!(!part_path(req.dest).exists());
        let seen = seen.lock().unwrap();
        // 每寫完一块（chunk 100）回報一次：100、200、…、1000。
        assert_eq!(seen[0], (Phase::Downloading, 100));
        assert_eq!(seen[1], (Phase::Downloading, 200));
        assert!(seen.iter().any(|(p, n)| *p == Phase::Downloading && *n == bytes.len() as u64));
        assert_eq!(seen.last().unwrap(), &(Phase::Verifying, bytes.len() as u64));
        cleanup(&dir);
    }

    #[test]
    fn resumes_from_an_existing_part() {
        let dir = temp_dir("resume");
        let bytes = data();
        let hash = hex(&bytes);
        let dest = dir.join("model.basalt");
        let req = request(&dest, bytes.len() as u64, &hash);
        fs::write(part_path(req.dest), &bytes[..300]).unwrap();
        let (calls, fetch) = flaky_fetch(0, 0);
        download(&req, &fetch, &no_progress, &no_cancel()).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), bytes);
        let calls = calls.lock().unwrap();
        assert_eq!(calls[0], (300, 399)); // start = part 長度，chunk 100
        cleanup(&dir);
    }

    #[test]
    fn retries_a_short_read() {
        let dir = temp_dir("short-read");
        let bytes = data();
        let hash = hex(&bytes);
        let dest = dir.join("model.basalt");
        let req = request(&dest, bytes.len() as u64, &hash);
        let (calls, fetch) = flaky_fetch(40, 2);
        download(&req, &fetch, &no_progress, &no_cancel()).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), bytes);
        let calls = calls.lock().unwrap();
        // 前 2 次只拿到 40 bytes（有進展，從斷點重來），之後照樣一段一段補到 1000。
        assert_eq!(calls[0], (0, 99));
        assert_eq!(calls[1], (40, 139));
        assert_eq!(calls[2], (80, 179));
        cleanup(&dir);
    }

    #[test]
    fn gives_up_after_five_attempts_without_progress_and_keeps_the_part() {
        let dir = temp_dir("stalled");
        let bytes = data();
        let hash = hex(&bytes);
        let dest = dir.join("model.basalt");
        let req = request(&dest, bytes.len() as u64, &hash);
        fs::write(part_path(req.dest), &bytes[..200]).unwrap();
        let (calls, fetch) = bad_fetch();
        let result = download(&req, &fetch, &no_progress, &no_cancel());
        let message = match result {
            Err(DownloadError::Failed(message)) => message,
            other => panic!("{other:?}"),
        };
        assert!(!message.is_empty());
        assert_eq!(calls.load(Ordering::SeqCst), MAX_STALLS);
        assert_eq!(fs::read(part_path(req.dest)).unwrap(), bytes[..200]);
        assert!(!dest.exists());
        cleanup(&dir);
    }

    #[test]
    fn cancel_keeps_the_part() {
        let dir = temp_dir("cancel");
        let bytes = data();
        let hash = hex(&bytes);
        let dest = dir.join("model.basalt");
        let req = request(&dest, bytes.len() as u64, &hash);
        // 第一段（0..100）一次讀完；進度回報到 100 就把旗標設起來，下一次檢查取消就停。
        let stop = Arc::new(Mutex::new(false));
        let flag = stop.clone();
        let sink = move |phase: Phase, done: u64| {
            if phase == Phase::Downloading && done >= 100 {
                *flag.lock().unwrap() = true;
            }
        };
        let check = stop.clone();
        let cancelled = move || *check.lock().unwrap();
        let result = download(&req, &good_fetch(), &sink, &cancelled);
        assert_eq!(result, Err(DownloadError::Cancelled));
        assert_eq!(fs::read(part_path(req.dest)).unwrap(), bytes[..100]);
        assert!(!dest.exists());

        // 驗證階段也看取消：大小對但雜湊錯的 .part。
        let dir2 = temp_dir("cancel-verify");
        let dest2 = dir2.join("model.basalt");
        let hash2 = "f".repeat(64);
        let req2 = request(&dest2, bytes.len() as u64, &hash2);
        fs::write(part_path(req2.dest), &bytes).unwrap();
        let result = download(&req2, &good_fetch(), &no_progress, &|| true);
        assert_eq!(result, Err(DownloadError::Cancelled));
        assert!(part_path(req2.dest).exists());
        cleanup(&dir);
        cleanup(&dir2);
    }

    #[test]
    fn wrong_hash_deletes_the_part() {
        let dir = temp_dir("wrong-hash");
        let bytes = data();
        let hash = "f".repeat(64);
        let dest = dir.join("model.basalt");
        let req = request(&dest, bytes.len() as u64, &hash);
        let result = download(&req, &good_fetch(), &no_progress, &no_cancel());
        let message = match result {
            Err(DownloadError::Failed(message)) => message,
            other => panic!("{other:?}"),
        };
        assert!(message.contains("SHA-256"));
        assert!(!part_path(req.dest).exists());
        assert!(!dest.exists());
        cleanup(&dir);
    }

    #[test]
    fn oversized_part_starts_over() {
        let dir = temp_dir("oversized");
        let bytes = data();
        let hash = hex(&bytes);
        let dest = dir.join("model.basalt");
        let req = request(&dest, bytes.len() as u64, &hash);
        fs::write(part_path(req.dest), vec![7u8; bytes.len() + 50]).unwrap();
        let (calls, fetch) = flaky_fetch(0, 0);
        download(&req, &fetch, &no_progress, &no_cancel()).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), bytes);
        assert_eq!(calls.lock().unwrap()[0], (0, 99)); // 從 0 重來
        cleanup(&dir);
    }

    #[test]
    fn full_part_is_verified_without_fetching() {
        let dir = temp_dir("no-fetch");
        let bytes = data();
        let hash = hex(&bytes);
        let dest = dir.join("model.basalt");
        let req = request(&dest, bytes.len() as u64, &hash);
        fs::write(part_path(req.dest), &bytes).unwrap();
        let (calls, fetch) = flaky_fetch(0, usize::MAX);
        download(&req, &fetch, &no_progress, &no_cancel()).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), bytes);
        assert!(calls.lock().unwrap().is_empty());
        cleanup(&dir);
    }

    #[test]
    fn extra_bytes_from_the_server_are_dropped() {
        let dir = temp_dir("extra");
        let bytes = data();
        let hash = hex(&bytes);
        let dest = dir.join("model.basalt");
        let req = request(&dest, bytes.len() as u64, &hash);
        // chunk 比檔案大：只要求到 size-1，伺服器真的多給 50 bytes junk，要丢掉。
        let data = data();
        let fetch = move |start: u64, end: u64| -> Result<Box<dyn Read>, String> {
            let mut out = data[start as usize..=end as usize].to_vec();
            out.extend_from_slice(&[9u8; 50]);
            Ok(Box::new(Cursor::new(out)))
        };
        let req = DownloadRequest { chunk: bytes.len() as u64 * 2, ..req };
        download(&req, &fetch, &no_progress, &no_cancel()).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), bytes);
        cleanup(&dir);
    }
}