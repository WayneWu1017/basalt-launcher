# 刪除模型＋版本檢查與更新 實作計畫

> 執行方式（使用者指定）：每個 Task 用 llm-bridge 委派給本機 Basalt 上的模型，Claude Code 審查與驗收。
> 被委派時：**只做指定的那一個 Task**，照這裡的簽名、名稱、數值。程式註解與既有風格一致。

**Goal：** 在啟動器裡刪除模型（真的空出空間），並發現「作者重傳同名檔案」、一鍵更新。

**使用者已決定：** 不留舊檔。模型檔常有硬連結（啟動器更新 Basalt 時 `models` 就是用硬連結搬到新資料夾）：
刪除要把同一個檔案的所有連結一起刪；更新要讓其他連結改指新檔。直接刪除，不進資源回收筒。

## Global Constraints

- 只做 Windows。介面與後端訊息都要有繁體中文與英文（`crate::i18n::pick(zh, en)`，英文訊息不可含中文）。
- 不加新的相依套件（`windows` 的 `Win32_Foundation`、`Win32_Storage_FileSystem` 已開）。
- api key 不可出現在設定檔、log、行程參數、網址、錯誤訊息。
- 不 `git commit`，不改 `docs/`。
- 測試只在自己建的暫存資料夾裡動檔案。

## Review Focus

1. 只刪跟目標「同一個檔案」（volume serial＋file index 相同）的路徑；內容相同的複本不可以刪。
2. 中途刪不掉（被開著）：目標本身最後刪，所以還能再按一次。
3. 更新時下載失敗或雜湊不符：舊檔原封不動。
4. Basalt 在跑時不可以刪、不可以換掉既有的檔案。
5. 經由 junction 開的 models 資料夾：不可以把自己算成「另一個連結」。

---

### Task E：`src/links.rs`（硬連結）

**Files:** Create `src/links.rs`；Modify `src/lib.rs`（`pub mod links;`）。

**Produces:**

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FileId { pub volume: u32, pub index: u64 }
/// GetFileInformationByHandle；開不了回 None。
pub fn file_id(path: &Path) -> Option<FileId>
/// 同一個檔案的「其他」名字（不含 path 自己），完整路徑；每一個都要 file_id 與 path 相同。
pub fn other_links(path: &Path) -> Result<Vec<PathBuf>, String>
/// 先刪其他連結、最後刪 path；回傳刪掉的路徑。任何一個刪不掉就停下回 Err（訊息含那個路徑），path 還在。
pub fn remove_file_and_links(path: &Path) -> Result<Vec<PathBuf>, String>
/// 每個 link 換成指向 new_file 的硬連結：hard_link(new_file, "<link>.relink") 再 rename 蓋過 link；
/// 失敗刪掉暫存檔、回 Err（訊息含那個路徑）。
pub fn relink(links: &[PathBuf], new_file: &Path) -> Result<(), String>
```

列名字用 `windows::Win32::Storage::FileSystem::{FindFirstFileNameW, FindNextFileNameW, FindClose, GetVolumePathNameW}`
（`FindFirstFileNameW(path, 0, &mut len, PWSTR)`；`len` 是緩衝區字數，緩衝區給 32768 一次到位，每次呼叫前重設）。
回傳的名字是磁碟內路徑（`\dir\file`），接在 `GetVolumePathNameW` 的掛載點後面。
排除自己：比較兩邊的 `fs::canonicalize`。

**Tests**（在 `links.rs`）：

- `a_single_file_has_no_other_links`
- `other_links_lists_the_rest_not_itself`：a、sub/b 是硬連結，c 是內容相同的複本 → `other_links(a)` 只有 b。
- `remove_takes_every_link_but_not_a_copy`：刪 a → a、b 不在，c 還在，回傳兩個路徑。
- `relink_points_old_names_at_the_new_file`：relink([b], new) 後 b 內容是新的、`file_id(b) == file_id(new)`、沒有 `.relink` 殘檔。
- `a_junction_does_not_make_the_file_its_own_other_link`：用 `cmd /c mklink /J` 建 junction，經 junction 呼叫 `other_links`，沒有別的硬連結 → 空。

### Task F：雜湊記錄＋設定檔移除

**Files:** Create `src/hashes.rs`；Modify `src/download.rs`、`src/models.rs`、`src/lib.rs`。

**Consumes:** `links::file_id`。

**Produces:**

```rust
// hashes.rs —— JSON 檔，key "volume:index"，value {size, mtime, sha256}
pub fn cached(cache_file: &Path, file: &Path) -> Option<String>   // size 與 mtime 都相同才算
pub fn record(cache_file: &Path, file: &Path, sha256: &str) -> Result<(), String>
// download.rs —— 原本的 verify 改名公開，行為不變
pub fn file_sha256(path: &Path, progress: &dyn Fn(u64), cancelled: &dyn Fn() -> bool) -> Result<String, DownloadError>
// models.rs
#[derive(Serialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Version { Current, Outdated, Unknown }
pub fn version_of(cached: Option<&str>, remote_sha: &str) -> Version   // 大小寫不拘
/// 移除所有檔名等於 file 的 entry；回 (新的 JSON, 被移除的 alias)。沒有就 Ok(None)。格式與 add_to_config 相同。
pub fn remove_from_config(config_json: &str, file: &str) -> Result<Option<(String, Vec<String>)>, String>
```

**Tests:** `hash_cache_roundtrip`、`hash_cache_forgets_a_changed_file`、`hash_cache_follows_a_hard_link`、
`version_of_cases`、`remove_takes_matching_entries_and_keeps_order`、`remove_is_none_when_not_listed`。

### Task G：後端指令（`src/ipc.rs`、`src/main.rs`）

- `LibraryFile` 加 `version: models::Version`：Present → `version_of(hashes::cached(..))`；Different → Outdated；其他 Unknown。
- 雜湊記錄檔：`settings::settings_dir().join("hashes.json")`。
- Basalt「在跑」＝ supervisor 是 Starting／Ready，或 `health::fetch_models` 有回應（外部啟動的）。
- `delete_info(file) -> {size: u64, other_links: Vec<String>, running: bool}`
- `delete_model(file) -> {freed: u64}`：檔名要過 `is_safe_model_file`；在跑、或下載／檢查／更新進行中就拒絕；
  路徑取設定檔裡該檔名 entry 的 path，沒有就 `models/<file>`；`remove_file_and_links`，順手刪 `<path>.part`；
  設定檔 `remove_from_config`＋`save_config`；`startup_model` 若是被移除的 alias 就改回 `""` 存檔。
  整個過程持有 `download_progress` 的 lock。
- `check_versions()`：開執行緒，替 models 資料夾裡所有沒有記錄的 `.basalt` 算 `file_sha256` 並 `record`；
  進度沿用 `DownloadProgress`，state `"checking"`（file／done／total 是目前那個檔），結束 `done`／`cancelled`／`failed`。
- `start_download`：目標檔已存在且（大小不同，或記錄的雜湊與遠端不同）→ 這是更新：Basalt 在跑就拒絕；
  下載前先記下 `other_links(dest)`，下載成功後 `relink`。每次下載成功都 `hashes::record`。
  `"checking"` 也算進行中（`start_update`、`start_download` 要擋）。

### Task H：介面（`ui/`、`tests/ui_behavior.js` stage 10、`tests/ui_lint.js`）

- 已下載的檔案（`#localModels` 各列、遠端清單裡 present 但未加入設定的列）有「刪除」：
  `delete_info` → `askConfirm`（檔名、大小；有其他連結就列出路徑並說明會一起刪、那些資料夾的設定檔仍會列它）→ `delete_model` → 重讀清單。
- `#localModels` 用 library 的同名檔案顯示版本：`current` →「最新」、`outdated` →「有新版」＋「更新」鈕（確認後 `start_download`）。
- 重新整理旁加「檢查版本」→ `check_versions` → 輪詢 `download_status`（`checking` 顯示「檢查中 檔名 %」，可取消）→ 重讀模型庫。
- Basalt 在跑時「刪除」「更新」停用，並用 `title` 說明要先停止。
