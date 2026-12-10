//! 模型檔的硬連結：啟動器更新 Basalt 時 `models` 是用硬連結搬到新資料夾，同一個檔案常有多個名字。
//! 刪除要把同一個檔案（volume serial＋file index 相同）的所有連結一起刪，內容相同的複本不可以刪；
//! 更新時其他連結要改指新檔。列名字用 FindFirstFileNameW／FindNextFileNameW；排除「自己」靠
//! 兩邊 `fs::canonicalize` 比較，所以經由 junction 開的檔案不會把自己算成另一個連結。

use std::ffi::OsString;
use std::fs::{self, File};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{ERROR_HANDLE_EOF, HANDLE};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FindClose, FindFirstFileNameW, FindNextFileNameW, GetFileInformationByHandle,
    GetVolumePathNameW,
};

use crate::i18n::pick;

/// 一次給 FindFirstFileNameW／FindNextFileNameW 的緩衝區字數，最長路徑一次到位。
const LINK_BUF: usize = 32768;

/// 同一個檔案的身分：磁碟 volume serial＋file index（都來自 GetFileInformationByHandle）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FileId {
    pub volume: u32,
    pub index: u64,
}

/// `path` 的 [`FileId`]（GetFileInformationByHandle）；開不了、讀不到回 `None`。
pub fn file_id(path: &Path) -> Option<FileId> {
    let file = File::open(path).ok()?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle() as *mut std::ffi::c_void), &mut info) }.ok()?;
    Some(FileId {
        volume: info.dwVolumeSerialNumber,
        index: ((info.nFileIndexHigh as u64) << 32) | info.nFileIndexLow as u64,
    })
}

/// 同一個檔案的「其他」名字（不含 `path` 自己），完整路徑；每一個都會先確認 [`file_id`] 與
/// `path` 相同才放進來。FindFirstFileNameW 失敗（例如檔案不存在）回 `Err`，沒有別的連結回空。
pub fn other_links(path: &Path) -> Result<Vec<PathBuf>, String> {
    let target = file_id(path).ok_or_else(|| {
        pick(
            &format!("無法讀取檔案資訊：{}", path.display()),
            &format!("Failed to read file information: {}", path.display()),
        )
    })?;
    let self_path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    // 回傳的名字是磁碟內路徑（\dir\file），要接在掛載點後面才是完整路徑。掛載點要用解開
    // junction 之後的路徑去查，否則 junction 指到別的磁碟時會查到錯的那顆。
    let mount = volume_path(&without_verbatim(&self_path))?;
    let mut out = Vec::new();
    for name in find_first_names(path)? {
        // 名字開頭的 \ 要拿掉，否則 join 會把掛載點資料夾整段換掉。
        let joined = mount.join(name.trim_start_matches('\\'));
        // 排除自己：兩邊都 canonicalize 再比（路徑写法不同、或經由 junction，都看成同一個）。
        let candidate = fs::canonicalize(&joined).unwrap_or(joined.clone());
        if candidate == self_path {
            continue;
        }
        // 安全：只收「同一個檔案」的名字，內容相同的複本（不同 file index）不算連結。
        if file_id(&joined) == Some(target) {
            out.push(joined);
        }
    }
    Ok(out)
}

/// 先刪其他連結、最後刪 `path`；回傳刪掉的路徑。任何一個刪不掉就停下回 `Err`（訊息含那個
/// 路徑）；因為 `path` 最後才刪，失敗時它還在，可以再按一次刪除。
pub fn remove_file_and_links(path: &Path) -> Result<Vec<PathBuf>, String> {
    let mut removed = Vec::new();
    for link in other_links(path)? {
        if let Err(e) = fs::remove_file(&link) {
            return Err(pick(
                &format!("無法刪除連結 {}：{e}", link.display()),
                &format!("Failed to delete the link {}: {e}", link.display()),
            ));
        }
        removed.push(link);
    }
    if let Err(e) = fs::remove_file(path) {
        return Err(pick(
            &format!("無法刪除 {}：{e}", path.display()),
            &format!("Failed to delete {}: {e}", path.display()),
        ));
    }
    removed.push(path.to_path_buf());
    Ok(removed)
}

/// 每個 link 換成指向 `new_file` 的硬連結：先 `hard_link(new_file, "<link>.relink")`，再 rename
/// 蓋過 link。任何一個失敗就刪掉該連結的暫存檔、回 `Err`（訊息含那個路徑）；前面換成功的維持
/// 新狀態，重跑一次即可。
pub fn relink(links: &[PathBuf], new_file: &Path) -> Result<(), String> {
    for link in links {
        let temp = {
            let mut s = link.as_os_str().to_os_string();
            s.push(".relink");
            PathBuf::from(s)
        };
        let step = |e: std::io::Error| {
            let _ = fs::remove_file(&temp);
            pick(
                &format!("無法更新連結 {}：{e}", link.display()),
                &format!("Failed to update the link {}: {e}", link.display()),
            )
        };
        fs::hard_link(new_file, &temp).map_err(step)?;
        fs::rename(&temp, link).map_err(step)?;
    }
    Ok(())
}

/// 列 `path` 的所有硬連結名字（FindFirstFileNameW 回傳的磁碟內路徑，`\dir\file` 這種）。
/// FindNextFileNameW 回 ERROR_HANDLE_EOF 表示列完，其他錯誤回 `Err`（不拿列到一半的清單去刪）。
fn find_first_names(path: &Path) -> Result<Vec<String>, String> {
    use windows::core::PWSTR;

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut len = LINK_BUF as u32;
    let mut buf = vec![0u16; LINK_BUF];
    let handle = unsafe { FindFirstFileNameW(PCWSTR(wide.as_ptr()), 0u32, &mut len, PWSTR(buf.as_mut_ptr())) }
        .map_err(|e| list_failed(path, &e))?;
    let mut names = Vec::new();
    loop {
        let name = take_wide(&mut buf, len);
        if !name.is_empty() {
            names.push(name);
        }
        len = LINK_BUF as u32;
        match unsafe { FindNextFileNameW(handle, &mut len, PWSTR(buf.as_mut_ptr())) } {
            Ok(()) => {}
            Err(e) => {
                unsafe {
                    let _ = FindClose(handle);
                }
                if e.code() == ERROR_HANDLE_EOF.to_hresult() {
                    return Ok(names);
                }
                return Err(list_failed(path, &e));
            }
        }
    }
}

/// 去掉 canonicalize 加上的 `\\?\`（只處理磁碟代號開頭的），給 Win32 查掛載點、給使用者看。
fn without_verbatim(path: &Path) -> PathBuf {
    match path.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path.to_path_buf(),
    }
}

/// 失敗訊息：無法列出檔案的其他連結。
fn list_failed(path: &Path, e: &windows::core::Error) -> String {
    pick(
        &format!("無法列出 {} 的其他連結：{e}", path.display()),
        &format!("Failed to list the other links of {}: {e}", path.display()),
    )
}

/// `path` 的掛載點（GetVolumePathNameW，例如 `C:\`），FindFirstFileNameW 的名字要接在它後面。
fn volume_path(path: &Path) -> Result<PathBuf, String> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut buf = vec![0u16; LINK_BUF];
    unsafe { GetVolumePathNameW(PCWSTR(wide.as_ptr()), &mut buf) }
        .map_err(|e| list_failed(path, &e))?;
    Ok(cut_at_nul(&buf).into())
}

/// 緩衝區從第一個 NUL 切到結尾；回傳的字數含結尾 NUL（Win32 的算法），呼叫端下一次呼叫要重設。
fn take_wide(buf: &mut [u16], len: u32) -> String {
    buf[len as usize..].fill(0);
    cut_at_nul(&buf[..len as usize])
}

/// 磁碟內路徑或掛載點字串，切到第一個 NUL 為止。
fn cut_at_nul(wide: &[u16]) -> String {
    let end = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
    OsString::from_wide(&wide[..end]).to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use std::os::windows::process::CommandExt;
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
            "basalt-launcher-links-{name}-{}-{nanos}-{n}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn cleanup(dir: &Path) {
        let _ = fs::remove_dir_all(dir);
    }

    /// 建一個有固定內容的檔。
    fn write_file(path: &Path, bytes: &[u8]) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, bytes).unwrap();
    }

    #[test]
    fn a_single_file_has_no_other_links() {
        let dir = temp_dir("single");
        let a = dir.join("a.basalt");
        write_file(&a, b"only one name");
        assert_eq!(other_links(&a).unwrap(), Vec::<PathBuf>::new());
        assert!(file_id(&a).is_some());
        cleanup(&dir);
    }

    #[test]
    fn other_links_lists_the_rest_not_itself() {
        let dir = temp_dir("list");
        let a = dir.join("a.basalt");
        let b = dir.join("sub").join("b.basalt");
        let c = dir.join("c.basalt");
        write_file(&a, b"same content");
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::hard_link(&a, &b).unwrap();
        // 內容相同的複本：不是硬連結。
        fs::write(&c, b"same content").unwrap();
        let links = other_links(&a).unwrap();
        assert_eq!(links.len(), 1);
        assert_eq!(fs::canonicalize(&links[0]).unwrap(), fs::canonicalize(&b).unwrap());
        cleanup(&dir);
    }

    #[test]
    fn remove_takes_every_link_but_not_a_copy() {
        let dir = temp_dir("remove");
        let a = dir.join("a.basalt");
        let b = dir.join("sub").join("b.basalt");
        let c = dir.join("c.basalt");
        write_file(&a, b"remove me");
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::hard_link(&a, &b).unwrap();
        fs::write(&c, b"remove me").unwrap();
        let removed = remove_file_and_links(&a).unwrap();
        assert_eq!(removed.len(), 2);
        assert!(!a.exists());
        assert!(!b.exists());
        assert!(c.exists());
        cleanup(&dir);
    }

    #[test]
    fn relink_points_old_names_at_the_new_file() {
        let dir = temp_dir("relink");
        let new_file = dir.join("new.basalt");
        let b = dir.join("sub").join("b.basalt");
        write_file(&new_file, b"the new content");
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(&b, b"the old content").unwrap();
        relink(&[b.clone()], &new_file).unwrap();
        assert_eq!(fs::read(&b).unwrap(), b"the new content");
        assert_eq!(file_id(&b), file_id(&new_file));
        assert!(!dir.join("sub").join("b.basalt.relink").exists());
        cleanup(&dir);
    }

    #[test]
    fn a_junction_does_not_make_the_file_its_own_other_link() {
        let dir = temp_dir("junction");
        let real = dir.join("real");
        let link_dir = dir.join("viajunction");
        let a = real.join("a.basalt");
        write_file(&a, b"through a junction");
        fs::create_dir_all(&real).unwrap();
        // 引號交給 Rust 加，自己再包一層 mklink 會看不懂。
        let out = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(&link_dir)
            .arg(&real)
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .output()
            .unwrap();
        assert!(out.status.success(), "mklink /J failed: {}", String::from_utf8_lossy(&out.stderr));
        let through = link_dir.join("a.basalt");
        assert_eq!(other_links(&through).unwrap(), Vec::<PathBuf>::new());
        // 經由 junction 呼叫也找得到真正的另一個名字。
        let b = dir.join("b.basalt");
        fs::hard_link(&a, &b).unwrap();
        let links = other_links(&through).unwrap();
        assert_eq!(links.len(), 1);
        assert_eq!(file_id(&links[0]), file_id(&b));
        assert!(!links[0].to_string_lossy().starts_with(r"\\?\"), "{}", links[0].display());
        // 清掉 junction 本身（不會動到 real 的內容）。
        let _ = std::process::Command::new("cmd")
            .args(["/c", "rmdir"])
            .arg(&link_dir)
            .creation_flags(0x0800_0000)
            .output();
        cleanup(&dir);
    }
}