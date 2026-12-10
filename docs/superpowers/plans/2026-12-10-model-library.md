# 啟動時載入哪個模型＋模型庫（列出、下載）實作計畫

> 執行方式（使用者指定）：每個 Task 用 llm-bridge 委派給本機 Basalt 上的模型，Claude Code 審查與驗收。
> 被委派時：**只做指定的那一個 Task**，照這裡的簽名、名稱、數值。程式註解與既有風格一致。

**Goal：** 在設定分頁選 Basalt 啟動時載入哪個模型；列出還沒下載的模型，按按鈕下載並寫進 Basalt 設定檔。

**Architecture：** 兩個不依賴 Tauri 的模組：`models.rs`（設定檔與清單的純函式）、`download.rs`（可續傳、驗雜湊的下載）。`ipc.rs` 接起來。選非第一個模型時加 `--lazy`，就緒後 `POST /v1/load`，不改使用者的設定檔順序。

## Global Constraints

- 只做 Windows。介面與後端訊息都要有繁體中文與英文（後端用 `crate::i18n::pick(zh, en)`，英文訊息不可含中文）。
- api key 不可出現在設定檔、log、行程參數、網址、錯誤訊息。
- 對外請求只到 `huggingface.co`（及它轉址的 CDN）、`api.github.com`、`github.com`，不帶任何個人資料。
- 下載只由使用者按按鈕開始。
- 改 Basalt 設定檔前先備份；只**新增**一筆 model，其他內容與 key 順序不變。
- 不加新的相依套件（`serde_json` 的 `preserve_order`、`net::ranged_fetcher` 已經加好）。
- 不 `git commit`，不改 `docs/`。

## Review Focus

1. 下載幾十 GB 中途斷線、取消、關程式：`.part` 留著，下次從斷點接，不重抓。
2. 雜湊不符：刪 `.part`，不可以變成正式檔名，也不寫進設定檔。
3. 磁碟空間不夠：開始前就拒絕。
4. 寫進設定檔的新 model 不可以讓 Basalt 啟動不了（只放確定安全的欄位）。
5. UI 傳來的 repo／檔名不可信：只收 `jesdga/` 的 repo 和單純的 `.basalt` 檔名。

---

### Task A：`src/models.rs`（純函式）

**Files:** Create `src/models.rs`；Modify `src/lib.rs`（`pub mod models;`）。

**Produces:**

```rust
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ConfigModel { pub alias: String, pub file: String, #[serde(skip)] pub path: PathBuf, pub size: Option<u64> }
/// 設定檔 models[] 依序。`config_dir` 是設定檔所在資料夾；相對的 model 路徑以它為基準。
/// alias 缺少時用檔名；file 是路徑最後一段（/ 和 \ 都算分隔）；size 是檔案大小，不存在為 None。壞 JSON 回空。
pub fn config_models(config_json: &str, config_dir: &Path) -> Vec<ConfigModel>

#[derive(Debug, PartialEq)]
pub struct StartupPlan { pub lazy: bool, pub load: Option<String> }
pub const LOAD_NOTHING: &str = "(none)";
/// choice ""、或等於第一個 alias、或設定檔沒有這個 alias → {lazy:false, load:None}
/// choice "(none)" → {lazy:true, load:None}；其他 alias → {lazy:true, load:Some(alias)}
pub fn startup_plan(models: &[ConfigModel], choice: &str) -> StartupPlan

/// 結尾 ".basalt"，不含 '/'、'\\'、':'、".."，不以 '.' 開頭。
pub fn is_safe_model_file(name: &str) -> bool

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct RemoteFile { pub repo: String, pub file: String, pub size: u64, pub sha256: String }
/// HF `/api/models/{repo}/tree/main` 的 JSON。只收 type=="file"、is_safe_model_file(path)、
/// 有 lfs.oid（就是 sha256）和 size 的項目。壞 JSON 回 Err。
pub fn parse_remote_tree(repo: &str, json: &str) -> Result<Vec<RemoteFile>, String>

/// 用 news::LIST_URL → news::parse_repos，對每個有 .basalt 檔的 repo 抓 news::tree_url → parse_remote_tree。
/// 清單抓不到：回 (空, [錯誤])。單一 repo 失敗：錯誤記進第二個回傳值，其他照列。
pub fn fetch_library(get: &dyn Fn(&str) -> Result<String, String>) -> (Vec<RemoteFile>, Vec<String>)

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum LocalState { Absent, Partial, Present, Different }
/// `models_dir/file` 大小等於 size → (Present, 0)；存在但大小不同 → (Different, 0)；
/// 否則有 `models_dir/file.part` → (Partial, 它的大小)；都沒有 → (Absent, 0)。
pub fn local_state(models_dir: &Path, file: &str, size: u64) -> (LocalState, u64)

/// 在 models[] 加一筆。已有任何 entry 的檔名等於 `file` → Ok(None)。
/// alias = file 去掉 ".basalt"，撞名就加 "-2"、"-3"…；model = "models/<file>"。
/// 從第一個「檔名在 same_repo_files 裡」的既有 entry 複製 "gpu"、"kv"、"max-context"（有才複製，其他欄位不複製）。
/// 回傳 pretty JSON（2 空格，結尾換行），既有 key 順序保持不變。不是物件或沒有 models 陣列 → Err。
pub fn add_to_config(config_json: &str, file: &str, same_repo_files: &[String]) -> Result<Option<String>, String>

/// 先把原檔複製成 `<檔名>.bak-launcher-<stamp>`，再寫 `<檔名>.tmp` 並 rename 蓋過原檔。
pub fn save_config(path: &Path, new_text: &str, stamp: u64) -> Result<(), String>
```

**Tests**（`#[cfg(test)]` 在同一檔）：`config_models_reads_alias_file_and_size`、`startup_plan_cases`（五種情況）、`unsafe_model_file_names_are_refused`、`remote_tree_keeps_only_basalt_files_with_sha`、`library_keeps_going_when_one_repo_fails`、`local_state_cases`、`add_copies_gpu_settings_from_same_repo`（且不複製 `tail-role-token`）、`add_without_sibling_has_only_alias_and_model`、`add_is_none_when_file_already_listed`、`add_keeps_key_order`、`add_suffixes_a_taken_alias`、`save_config_keeps_a_backup`。

**Verify:** `cargo test --lib models`

### Task B：`src/download.rs`

**Files:** Create `src/download.rs`；Modify `src/lib.rs`（`pub mod download;`）。

**Consumes:** `net::ranged_fetcher(url) -> impl Fn(u64, u64) -> Result<Box<dyn Read>, String>`（已寫好；兩個參數是含頭含尾的 byte 位置）。

**Produces:**

```rust
pub const CHUNK: u64 = 256 * 1024 * 1024;
pub struct DownloadRequest<'a> { pub dest: &'a Path, pub size: u64, pub sha256: &'a str, pub chunk: u64, pub retry_delay: Duration }
#[derive(Debug, PartialEq)] pub enum DownloadError { Cancelled, Failed(String) }
#[derive(Debug, PartialEq, Clone, Copy)] pub enum Phase { Downloading, Verifying }
pub fn part_path(dest: &Path) -> PathBuf          // "<dest>.part"（在原副檔名後面加，不是取代）
pub fn free_bytes(dir: &Path) -> Option<u64>      // GetDiskFreeSpaceExW
pub type Fetch<'a> = dyn Fn(u64, u64) -> Result<Box<dyn Read>, String> + 'a;
pub fn download(req: &DownloadRequest, fetch: &Fetch, progress: &dyn Fn(Phase, u64), cancelled: &dyn Fn() -> bool) -> Result<(), DownloadError>
```

行為：
1. `.part` 比 size 大 → 刪掉重來。
2. 當 `.part` 長度 < size：`fetch(len, min(len + chunk, size) - 1)`，讀 128 KiB 一塊 append，最多只寫要求的長度。每塊寫完呼叫 `progress(Downloading, 目前長度)`，並檢查 `cancelled()` → `Cancelled`（`.part` 保留）。
3. fetch 失敗、讀取失敗、或提早結束：等 `retry_delay` 後從目前長度再要。**連續 5 次完全沒有進展**才回 `Failed`（`.part` 保留）。寫檔失敗（磁碟滿）直接 `Failed`。
4. 抓滿後算 SHA-256（大小寫不拘比對），期間 `progress(Verifying, 已算 bytes)` 並檢查 `cancelled()`。不符 → 刪 `.part`，`Failed`。
5. `fs::rename(part, dest)`（覆蓋舊檔）。失敗 → `Failed`，訊息提到「先停止 Basalt 再試一次」，`.part` 保留。

**Tests**（用假的 fetch，`chunk` 設很小、`retry_delay` 0）：`downloads_in_chunks_and_renames`、`resumes_from_an_existing_part`（第一次 fetch 的 start 等於 part 長度）、`retries_a_short_read`、`gives_up_after_five_attempts_without_progress_and_keeps_the_part`、`cancel_keeps_the_part`、`wrong_hash_deletes_the_part`、`oversized_part_starts_over`、`full_part_is_verified_without_fetching`、`extra_bytes_from_the_server_are_dropped`。

**Verify:** `cargo test --lib download`

### Task C：設定欄位、啟動接線、後端指令

**Files:** Modify `src/settings.rs`、`src/health.rs`、`src/ipc.rs`、`src/main.rs`。

**Consumes:** Task A、B 的全部。

**Produces:**

- `Settings.startup_model: String`（預設 `""`）。
- `health::load_model(base: &str, key: Option<&str>, name: &str) -> Result<(), String>`：`POST {base}/v1/load`，body `{"model": name}`，`Content-Type: application/json`，有 key 帶 `Authorization: Bearer`，不走 proxy，不帶 Origin，整體逾時 30 分鐘。200 → Ok；其他 → Err 含狀態碼與回應裡的 `error.message`。附測試（本機假 server，確認路徑、body、標頭、錯誤訊息不含 key）。
- `ipc::start`：讀設定檔 → `startup_plan`；`plan.lazy` 且 `spec.args` 沒有 `--lazy` 就加上。`plan.load` 有值：開執行緒，每 500 ms 看 `supervisor.state()`，`Starting` 就繼續等，`Ready` 就 `load_model`，其他狀態就結束。`AppState` 用一個 `AtomicU64` 世代號，`start` 和 `stop` 都加一；執行緒呼叫 `load_model` 前、寫錯誤前都確認世代沒變。失敗訊息存 `AppState.load_error`（`start` 時清空）。
- `Status` 多一個 `load_error: Option<String>`。
- 指令（都用 `blocking`，設定用 `st.load_settings()`，設定檔路徑 `basalt_dir/config_file`，模型資料夾 = 設定檔資料夾下的 `models`）：
  - `config_models() -> Vec<ConfigModel>`（讀不到設定檔回空）
  - `model_library() -> Library { files: Vec<LibraryFile>, free_bytes: Option<u64>, errors: Vec<String> }`；`LibraryFile { repo, file, size: u64, state: LocalState, part_bytes: u64, in_config: bool }`。`get` 傳 `net::get_text`。
  - `start_download(repo: String, file: String)`：已有下載或更新在跑 → Err。`repo` 必須是 `jesdga/` 開頭且只含英數、`-`、`_`、`.`、一個 `/`；`file` 必須 `is_safe_model_file`。重新抓該 repo 的 tree 取 size/sha256（不信任前端）。檔案不是 Present 才下載：先檢查 `free_bytes >= size - part_bytes + 1 GiB`（不夠 → Err，訊息含需要與剩餘的 GB），`url = https://huggingface.co/{repo}/resolve/main/{file}`，用 `download::download`（`chunk: CHUNK`、`retry_delay: 5s`、`fetch: &net::ranged_fetcher(&url)`）在背景執行緒跑。下載成功或本來就 Present：重新讀設定檔 → `add_to_config`（`same_repo_files` = 該 repo 的檔名）→ 有改才 `save_config`（stamp = unix 秒）。
  - `download_status() -> DownloadProgress { state: "idle"|"downloading"|"verifying"|"done"|"failed"|"cancelled", file: String, done: u64, total: u64, message: String }`
  - `cancel_download()`
- `start_update`：下載中 → Err。
- `main.rs` 註冊五個新指令。

**Verify:** `cargo build && cargo test`

### Task D：介面

**Files:** Modify `ui/index.html`、`ui/app.js`、`ui/app.css`、`ui/i18n.js`、`tests/ui_behavior.js`、`tests/ui_lint.js`。

**Consumes:** Task C 的指令與欄位（JS 端名稱：`config_models`、`model_library`、`start_download` `{repo, file}`、`download_status`、`cancel_download`、`status().load_error`、`settings.startup_model`；`state` 值是小寫 `absent|partial|present|different`）。

**做法：**
- `#settingsCard` 裡、「設定檔」那一列下面加一列「啟動時載入」：`select#startupModel`。選項：`""`＝「照設定檔（第一個：{alias}）」、每個 alias、`(none)`＝「先不載入（有請求才載）」。存的值不在清單裡就多一個「{alias}（設定檔裡沒有）」。選了要存檔（和其他欄位一樣走 `scheduleChecks`）。`config_models` 在 init、換資料夾、換設定檔、下載結束後重抓。設定檔相關的存檔要先完成才重抓。
- `#settingsCard` **後面**（不受啟動中鎖定影響）加 `section#librarySection`「模型庫」：`button#libraryRefreshBtn`；`p#libraryNote`（剩餘空間或錯誤）；`div#downloadBox`（平常 hidden）內有 `span#downloadText`、`progress#downloadBar`、`button#downloadCancelBtn`；`h3` 已下載 + `ul#localModels`（`config_models` 裡 size 不是 null 的，顯示 alias 和大小）；`h3` 還沒下載 + `div#remoteModels`。
- `#remoteModels`：`model_library` 裡「不是（present 且 in_config）」的檔案，依 repo 分組，每組一個 `<details data-repo>`，summary 是 repo 名（去掉 `jesdga/`）和數量。有任何檔案 `in_config` 的 repo 排前面並預設展開；其他收合。重畫時保留使用者展開／收合的狀態。
- 每列：檔名去掉 `.basalt`、大小（GiB 一位小數，寫 `GB`）、`state.news` 裡是新 repo 或新檔就加「新」標記、一個按鈕：absent「下載」、partial「續傳」、different「重新下載」、present 且不在設定檔「加入設定檔」。按鈕 class `libraryBtn`。
- 下載類按鈕先 `askConfirm`（標題含檔名；內文含大小、剩餘空間、「下載完會寫進 {config}，改之前先備份」）。「加入設定檔」不用確認。
- 呼叫 `start_download` 後每 500 ms 輪詢 `download_status`：下載中顯示檔名、百分比、已下載/總量 GB；`verifying` 顯示「驗證中」和百分比。期間所有 `.libraryBtn` disabled。`done`／`failed`／`cancelled` 停止輪詢、隱藏 `downloadBox`、顯示訊息、重抓清單和 `config_models`。頁面載入時若 `download_status` 是進行中，接著輪詢。
- `load_error` 變成新的非空值時 `showMessage(…, true)` 一次。
- 所有字串走 `t()`，zh-TW 和 en 都要有。只用 `textContent`／`createElement`。
- `model_library` 在 init 最後背景抓一次，不擋其他事。

**Tests**（`tests/ui_behavior.js`，stage 9；`node tests/ui_behavior.js 9` 要全過）：
- `the startup model list comes from the config and is saved`
- `the library lists what is not downloaded, grouped, with sizes`
- `a download asks first, shows progress and refreshes when done`
- `cancel is sent and buttons come back`
- `adding a local file needs no confirmation`
- `the library stays usable while Basalt runs`
- `a load error from status is shown once`

`tests/ui_lint.js` 的指令清單和 REQUIRED ids 一併更新。

**Verify:** `node tests/ui_lint.js && node tests/ui_behavior.js 9`
