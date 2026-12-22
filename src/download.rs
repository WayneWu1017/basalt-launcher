//! 可續傳、驗 SHA-256 的模型下載：先寫 `<dest>.part`，抓滿驗完才改名成正式檔名。
//! 斷線、取消、關程式都留著 `.part`，下次從斷點接；雜湊不符就刪掉，不會變成正式檔名。
//! 網路由呼叫端傳進來的 [`Fetch`] 負責（[`crate::net::ranged_fetcher`]）。

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use crate::i18n::pick;

/// 一次要求的位元組數（含頭含尾）。
pub const CHUNK: u64 = 256 * 1024 * 1024;
/// 讀、寫一塊的大小。
const BUF: usize = 128 * 1024;
/// 連續幾次完全沒有進展就放棄（`.part` 留著）。
const MAX_STALLS: usize = 5;
/// 限速時一次最多睡多久；再長就無法在約 0.2 秒內回應取消。
const WAIT_STEP: Duration = Duration::from_millis(50);

/// 一次下載要的東西。`dest` 是最終檔名，`.part` 由 [`part_path`] 算出來。`limit` 回目前
/// 的上限（bytes／秒，0 = 不限速），寫入迴圈每次讀它；限速改變就重新起算，停頓之後不累積額度。
/// 驗 SHA-256 不限速。
pub struct DownloadRequest<'a> {
    pub dest: &'a Path,
    pub size: u64,
    pub sha256: &'a str,
    pub chunk: u64,
    pub retry_delay: Duration,
    pub limit: &'a dyn Fn() -> u64,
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
/// 寫入速度受 `req.limit` 限制（見 [`DownloadRequest`]）；驗 SHA-256 不限速。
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
            write_range(req, start, &mut *reader, &mut buffer, progress, cancelled)?;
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
/// `req.limit()` 是目前的限速（bytes／秒，0 = 不限）：每次讀之前先向 [`Pacer`] 要額度，沒有就
/// 小睡一下再問（期間檢查取消），所以只讀得下的量才讀，不會多讀再丟掉。
fn write_range(
    req: &DownloadRequest,
    start: u64,
    reader: &mut dyn Read,
    buffer: &mut [u8],
    progress: &dyn Fn(Phase, u64),
    cancelled: &dyn Fn() -> bool,
) -> Result<(), DownloadError> {
    let part = part_path(req.dest);
    let want = req.chunk.min(req.size - start);
    let mut file = OpenOptions::new().append(true).create(true).open(&part).map_err(|e| {
        DownloadError::Failed(format!(
            "{}{}: {e}",
            pick("無法寫入 ", "Failed to write "),
            part.display()
        ))
    })?;
    let mut written = 0u64;
    let mut pacer = Pacer::new();
    while written < want {
        let mut take = ((want - written) as usize).min(buffer.len());
        let limit = (req.limit)();
        if limit > 0 {
            // 一次至少讀 0.1 秒的量，免得限速時每次只讀幾個 byte。
            let need = (take as u64).min((limit / 10).max(1));
            let wait = pacer.wait_for(limit, need, Instant::now());
            if !wait.is_zero() {
                if cancelled() {
                    return Err(DownloadError::Cancelled);
                }
                std::thread::sleep(wait.min(WAIT_STEP));
                continue;
            }
            take = need as usize;
        }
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
                if limit > 0 {
                    pacer.used(n as u64);
                }
                progress(Phase::Downloading, start + written);
                if cancelled() {
                    return Err(DownloadError::Cancelled);
                }
            }
        }
    }
    Ok(())
}

/// 限速的額度（token bucket）：每秒補 `limit` bytes，最多存 0.25 秒的量，所以網路停頓後不會爆衝。
/// 限速改變就從 0 重新起算。
struct Pacer {
    limit: u64,
    allowance: f64,
    last: Instant,
}

impl Pacer {
    fn new() -> Self {
        Pacer { limit: 0, allowance: 0.0, last: Instant::now() }
    }

    /// 還要等多久才有 `need` bytes 的額度（現在就有回 0）。`limit` 不可為 0。
    fn wait_for(&mut self, limit: u64, need: u64, now: Instant) -> Duration {
        if limit != self.limit {
            self.limit = limit;
            self.allowance = 0.0;
            self.last = now;
        }
        let cap = (limit as f64 / 4.0).max(need as f64);
        let earned = now.saturating_duration_since(self.last).as_secs_f64() * limit as f64;
        self.allowance = (self.allowance + earned).min(cap);
        self.last = now;
        let missing = need as f64 - self.allowance;
        if missing <= 0.0 {
            Duration::ZERO
        } else {
            Duration::from_secs_f64(missing / limit as f64)
        }
    }

    fn used(&mut self, bytes: u64) {
        self.allowance -= bytes as f64;
    }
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
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Instant, SystemTime, UNIX_EPOCH};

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

    /// `dest` 由呼叫端傳完整路徑，借用的生命週期和 request 一致。`limit` 不限速（0）。
    fn request<'a>(dest: &'a Path, size: u64, hash: &'a str) -> DownloadRequest<'a> {
        DownloadRequest {
            dest,
            size,
            sha256: hash,
            chunk: 100,
            retry_delay: Duration::ZERO,
            limit: &|| 0,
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

    /// 額度照時間補、存量有上限（停頓後不爆衝）、限速改變就重新起算。時間用參數給，不用真的等。
    #[test]
    fn pacer_fills_caps_and_resets() {
        let mut pacer = Pacer::new();
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        assert_eq!(pacer.wait_for(1000, 100, t0), Duration::from_millis(100));
        assert_eq!(pacer.wait_for(1000, 100, ms(100)), Duration::ZERO);
        pacer.used(100);
        assert!(!pacer.wait_for(1000, 100, ms(100)).is_zero());
        // 停了 60 秒也只存 0.25 秒的量（250 bytes）：用掉兩次 100 之後第三次要等。
        for _ in 0..2 {
            assert_eq!(pacer.wait_for(1000, 100, ms(60_000)), Duration::ZERO);
            pacer.used(100);
        }
        assert!(!pacer.wait_for(1000, 100, ms(60_000)).is_zero());
        // 改了限速：存量歸零。
        assert_eq!(pacer.wait_for(2000, 100, ms(60_000)), Duration::from_millis(50));
    }

    fn limited<'a>(dest: &'a Path, hash: &'a str, limit: &'a dyn Fn() -> u64) -> DownloadRequest<'a> {
        DownloadRequest { limit, ..request(dest, data().len() as u64, hash) }
    }

    #[test]
    fn limits_the_speed_across_chunks() {
        let dir = temp_dir("limit");
        let bytes = data();
        let hash = hex(&bytes);
        let dest = dir.join("model.basalt");
        // 1000 bytes、每秒 2000、chunk 100：約 0.5 秒。
        let limit = || 2000;
        let start = Instant::now();
        download(&limited(&dest, &hash, &limit), &good_fetch(), &no_progress, &no_cancel()).unwrap();
        let elapsed = start.elapsed();
        assert_eq!(fs::read(&dest).unwrap(), bytes);
        assert!(elapsed >= Duration::from_millis(450), "{elapsed:?}");
        cleanup(&dir);
    }

    #[test]
    fn the_limit_can_be_lifted_while_running() {
        let dir = temp_dir("limit-change");
        let bytes = data();
        let hash = hex(&bytes);
        let dest = dir.join("model.basalt");
        // 每秒 200 bytes 的話要 5 秒；寫到 100 就改成不限速。
        let value = AtomicU64::new(200);
        let limit = || value.load(Ordering::SeqCst);
        let lift = |phase: Phase, done: u64| {
            if phase == Phase::Downloading && done >= 100 {
                value.store(0, Ordering::SeqCst);
            }
        };
        let start = Instant::now();
        download(&limited(&dest, &hash, &limit), &good_fetch(), &lift, &no_cancel()).unwrap();
        assert!(start.elapsed() < Duration::from_secs(3), "{:?}", start.elapsed());
        assert_eq!(fs::read(&dest).unwrap(), bytes);
        cleanup(&dir);
    }

    #[test]
    fn a_very_slow_limit_still_responds_to_cancel() {
        let dir = temp_dir("limit-cancel");
        let bytes = data();
        let hash = hex(&bytes);
        let dest = dir.join("model.basalt");
        // 每秒 1 byte：一直在等；200 ms 後取消。
        let limit = || 1;
        let start = Instant::now();
        let cancelled = || start.elapsed() >= Duration::from_millis(200);
        let result = download(&limited(&dest, &hash, &limit), &good_fetch(), &no_progress, &cancelled);
        assert_eq!(result, Err(DownloadError::Cancelled));
        assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
        assert!(part_path(&dest).exists());
        cleanup(&dir);
    }

    #[test]
    fn verifying_is_not_limited() {
        let dir = temp_dir("limit-verify");
        let bytes = data();
        let dest = dir.join("model.basalt");
        // 每秒 1 byte、档案已完整：fetch 不會被呼叫，驗證也不限速，几毫秒就結束。
        fs::write(part_path(&dest), &bytes).unwrap();
        let limit = Arc::new(AtomicU64::new(1));
        let seen = limit.clone();
        let limit_fn = move || seen.load(Ordering::SeqCst);
        let (calls, fetch) = flaky_fetch(0, usize::MAX);
        let req = DownloadRequest {
            dest: &dest,
            size: bytes.len() as u64,
            sha256: &hex(&bytes),
            chunk: 100,
            retry_delay: Duration::ZERO,
            limit: &limit_fn,
        };
        let start = Instant::now();
        download(&req, &fetch, &no_progress, &no_cancel()).unwrap();
        assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
        assert!(calls.lock().unwrap().is_empty());
        assert_eq!(fs::read(&dest).unwrap(), bytes);
        cleanup(&dir);
    }
}