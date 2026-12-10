# 單一視窗、log、更新與新模型通知 實作計畫

> 執行方式（使用者指定）：每個 Task 用 llm-bridge 委派給本機 Basalt 上的模型，Claude Code 審查與驗收。
> 被委派時：**只做指定的那一個 Task**，照這裡的簽名、名稱、數值。程式註解與既有風格一致。

**Goal：** 一個視窗用到底（Basalt 畫面、設定、log），有新版可一鍵更新，有新模型會通知，按叉叉收系統匣。

**Architecture：** 控制視窗用 iframe 嵌 Basalt 網頁（實驗過：key 塞得進去，iframe 摸不到 Tauri 指令）。更新與通知是兩個不依賴 Tauri 的 Rust 模組（`update.rs`、`news.rs`），網路由 `net.rs`（已寫好）提供。

**Tech Stack：** Tauri 2、Rust、`ureq`（native-tls）、`sha2`、`shell-words`、Windows 內建 `tar.exe`；前端純 HTML/CSS/JS，無框架。

## 決定（使用者已同意的方向，細節是 Claude 的決定）

| 項目 | 做法 | 沒選的 |
| --- | --- | --- |
| 單一視窗 | iframe；穩定 API，版面用 CSS | Tauri 多 webview（要開 `unstable`）；整窗導去 Basalt 頁面（控制列會不見） |
| 更新 | 下載到旁邊的新資料夾、驗 SHA-256、帶過使用者檔案、跑「更新後指令」、切換；舊資料夾不動 | 原地覆蓋（洗掉 patch，不能退回） |
| 新模型 | 作者新增系列＋你在用的系列新增或重傳 `.basalt`；只通知 | 自動下載（單檔 70 GB 以上） |
| 檢查時機 | 開啟時、之後每 24 小時、手動按鈕 | 只在開啟時（收系統匣後可能好幾天不重開） |

## Global Constraints

- 只做 Windows。介面與後端訊息都要有繁體中文與英文（後端用 `crate::i18n::pick(zh, en)`，英文訊息不可含中文）。
- api key 不可出現在設定檔、log、行程參數、網址；只能 `postMessage` 給 Basalt 自己的來源。
- 絕不刪除或改寫使用者原本的 Basalt 資料夾。
- 對外請求只到 `api.github.com`、`github.com`、`huggingface.co`，不帶任何個人資料。
- 不加新的相依套件（`net.rs`、`ureq`、`sha2` 已經加好）。
- 不 `git commit`，不改 `docs/`。

## Review Focus

1. 更新做到一半失敗（斷網、雜湊不符、patch 打不上）：舊資料夾與設定原封不動，新資料夾清掉，可以重試。
2. 目的資料夾已經存在：拒絕，不覆蓋也不刪。
3. 開啟時沒網路或被限流：不跳錯誤；手動按檢查才顯示。
4. 第一次檢查新模型：不可以把所有模型都當成「新的」。
5. 內嵌頁面以外的來源向外層要 key：不給。

---

### Task 1：設定欄位與內嵌頁面的 key 腳本

**Files:** Modify `src/settings.rs`、`src/app.rs`；Create `ui/frame.js`。

**Produces:** `Settings.after_update: String`（預設空字串）；`Settings::default().close_stops_basalt == false`；`app::frame_key_script() -> &'static str`。

- `after_update` 是更新後要執行的指令，加在 `Settings`，`#[serde(default)]` 已涵蓋舊檔案。
- `close_stops_basalt` 預設改 `false`（按叉叉收系統匣）。既有測試若假設 `true`，改測試。
- `ui/frame.js` 內容照下面逐字寫（安全相關，不要改邏輯）：

```js
// Injected into every frame of the control window. It does nothing in the top page. Inside the embedded
// Basalt page it asks the launcher for the API key and, when the stored one differs, stores it and reloads.
(function () {
  if (window === window.top) return;
  const PARENT = "http://tauri.localhost";
  window.addEventListener("message", (event) => {
    if (event.source !== window.parent || event.origin !== PARENT) return;
    const data = event.data;
    if (!data || data.type !== "basalt-launcher:key" || typeof data.key !== "string") return;
    if (sessionStorage.getItem("basalt.key") === data.key) return;
    sessionStorage.setItem("basalt.key", data.key);
    location.reload();
  });
  window.parent.postMessage({ type: "basalt-launcher:need-key" }, PARENT);
})();
```

- `app.rs`：`pub fn frame_key_script() -> &'static str { include_str!("../ui/frame.js") }`。保留 `key_init_script`。
- 測試：`new_settings_hide_to_tray_on_close`（`close_stops_basalt == false`、`after_update == ""`）；`old_settings_file_keeps_its_close_choice`（讀 `{"close_stops_basalt": true}` 仍是 `true`）；`frame_script_only_talks_to_the_launcher_origin`（腳本含 `http://tauri.localhost`，不含 `"*"`）。

驗證：`cargo test --lib`

### Task 2：讀 log 尾巴

**Files:** Create `src/logtail.rs`；Modify `src/lib.rs`（加 `pub mod logtail;`）。

**Produces:** `pub fn read_tail(path: &Path, max_bytes: u64) -> String`

- 檔案不存在或讀不了：回 `""`。
- 檔案大於 `max_bytes`：只讀最後 `max_bytes` bytes，並丟掉開頭那一行不完整的部分。剛好從行首開始切時，那一行要保留。
- 非 UTF-8 用 `String::from_utf8_lossy`；`\r\n` 轉成 `\n`；一行裡若有單獨的 `\r`（進度列），只留最後一個 `\r` 之後的內容。
- 只讀需要的部分（用 `Seek`），不要整個檔案讀進來。

測試：`missing_file_is_empty`、`short_file_is_returned_whole`、`long_file_keeps_only_whole_lines_from_the_end`、`cut_on_a_line_boundary_keeps_that_line`、`carriage_return_keeps_last_segment`、`invalid_utf8_does_not_panic`。

驗證：`cargo test --lib logtail`

### Task 3：新模型偵測

**Files:** Create `src/news.rs`；Modify `src/lib.rs`。

**Produces:**

```rust
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)] #[serde(default)]
pub struct Snapshot { pub repos: BTreeSet<String>, pub files: BTreeMap<String, BTreeMap<String, String>> } // repo -> 檔名 -> 內容 id
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct FileNews { pub repo: String, pub file: String, pub updated: bool } // updated=false 表示新檔
#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct News { pub new_repos: Vec<String>, pub files: Vec<FileNews> }
impl News { pub fn is_empty(&self) -> bool }
#[derive(Clone, Debug, PartialEq)]
pub struct Repo { pub id: String, pub files: Vec<String> } // files 只收 .basalt

pub const LIST_URL: &str = "https://huggingface.co/api/models?author=jesdga&full=true&limit=200";
pub fn tree_url(repo: &str) -> String   // https://huggingface.co/api/models/{repo}/tree/main
pub fn parse_repos(json: &str) -> Result<Vec<Repo>, String>        // 陣列；每項 id、siblings[].rfilename
pub fn parse_tree(json: &str) -> Result<BTreeMap<String, String>, String> // type=="file" 且結尾 .basalt；值取 lfs.oid，沒有就 oid
pub fn config_model_files(config_json: &str) -> Vec<String>        // models[].model 的檔名部分（/ 與 \ 都算分隔）；壞 JSON 回空
pub fn used_repos(repos: &[Repo], model_files: &[String]) -> Vec<String> // files 與 model_files 有交集的 repo id
pub fn diff(seen: &Snapshot, now: &Snapshot) -> News
pub fn check(config_json: &str, seen_path: &Path, get: &dyn Fn(&str) -> Result<String, String>) -> Result<(News, Snapshot), String>
pub fn mark_seen(seen_path: &Path, now: &Snapshot) -> Result<(), String>
```

行為：
- `diff`：`now.repos` 有而 `seen.repos` 沒有 → `new_repos`。`now.files` 的某 repo **在 `seen.files` 裡也有**時：新檔名 → `updated=false`，同檔名 id 不同 → `updated=true`。`seen.files` 沒有那個 repo → 不報。
- `check`：抓 `LIST_URL` → `parse_repos` → `used_repos` → 對每個 used repo 抓 `tree_url` → 組成 `now`。`seen_path` 不存在或內容壞掉：把 `now` 存進去當基準，回空 `News`。否則 `news = diff(seen, now)`；若有 used repo 不在 `seen.files`（剛開始用），把它的檔案加進 seen 檔（其他部分不變），這樣下次才比得出差異。回 `(news, now)`。任何抓取或解析失敗回 `Err`，seen 檔不動。
- `mark_seen`：讀舊 seen（沒有就空的），`repos` 取聯集，`files` 用 `now` 的 repo 覆蓋同名項目、其餘保留，寫回（必要時建資料夾）。

測試（`get` 用閉包回假 JSON，檔案放 `std::env::temp_dir()` 下的獨立資料夾）：`parses_repos_and_tree`、`model_files_come_from_the_config`、`first_check_is_a_silent_baseline`、`new_repo_new_file_and_reupload_are_reported`、`mark_seen_silences_them`、`newly_used_repo_is_not_reported`、`failed_fetch_leaves_the_seen_file_alone`、`english_errors_have_no_cjk`（照 `src/health.rs` 的寫法用 `i18n::with_lang` 與 `i18n::has_cjk`）。

驗證：`cargo test --lib news`

### Task 4：更新的零件

**Files:** Create `src/update.rs`；Modify `src/lib.rs`。

**Produces:**

```rust
pub const LATEST_URL: &str = "https://api.github.com/repos/jesdga95/basalt/releases/latest";
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Release { pub tag: String, pub asset_name: String, pub url: String, pub size: u64, pub sha256: String, pub page: String }
pub fn parse_release(json: &str) -> Result<Release, String>
pub fn parse_version(text: &str) -> Option<(u32, u32, u32)>   // "v0.7.1"、"0.7.1"、"v0.7.1\r\n"；其他回 None
pub fn is_newer(latest: &str, current: &str) -> bool          // 任一解析不了回 false
pub fn current_version(dir: &Path) -> Option<String>          // 執行 dir\bin\basalt.exe --version（CREATE_NO_WINDOW 0x0800_0000），輸出 trim 後能 parse_version 就回傳
pub fn sha256_file(path: &Path) -> Result<String, String>     // 小寫 hex，分塊讀
pub fn carry_over(old: &Path, new: &Path) -> Result<(), String>
pub fn requirements_changed(old: &Path, new: &Path) -> bool   // 兩邊 requirements.txt 內容不同（忽略 \r\n 與 \n 差異）
pub fn pip_install(new: &Path) -> Result<(), String>          // new\.venv\Scripts\python.exe -m pip install -r requirements.txt，cwd=new
pub fn run_hook(command_line: &str, new_dir: &Path) -> Result<(), String>
```

行為：
- `parse_release`：用 `tag_name`、`html_url`、`assets[]`。要 `name == "basalt-{tag}-windows-x64.zip"` 的那個，取 `browser_download_url`、`size`、`digest`（格式 `sha256:<64 hex>`）。找不到或沒有 digest → `Err`。
- `carry_over`（絕不覆蓋 `new` 已有的檔案，也絕不改 `old`）：
  1. `old` 最上層的每個項目，`new` 沒有的整個複製過去（例如 `.venv`、`basalt_config.json`、`*.bak`）。
  2. `models`、`data` 兩個資料夾即使 `new` 有，也要遞迴補上缺的檔案。
  3. `bin` 裡 `new` 沒有的 `*.dll` 補過去（使用者自己放的 CUDA DLL）。
  4. `models` 底下的檔案用 `std::fs::hard_link`（失敗才複製），其他用複製。略過任何 `__pycache__`。
- `run_hook`：空白字串 → `Ok`。用 `shell_words::split` 切詞，**切完之後**把每個詞裡的 `{dir}` 換成 `new_dir`（這樣路徑的反斜線不會被吃掉）。第一個詞是程式；cwd=`new_dir`、不開主控台視窗。結束碼非 0 → `Err`，訊息含輸出（stdout+stderr）最後 20 行。
- 錯誤訊息中英都要。

測試（用暫存資料夾；`run_hook` 用 `cmd /c exit 3` 與 `cmd /c echo` 之類驗證）：`parses_the_windows_asset`、`release_without_digest_is_an_error`、`version_compare`（`v0.7.2` 比 `v0.7.1` 新、`v0.10.0` 比 `v0.9.9` 新、相同不算新）、`sha256_of_abc`（`ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad`）、`carry_over_brings_user_files_and_never_overwrites`、`carry_over_hard_links_models`、`carry_over_leaves_stale_serve_files_behind`、`hook_replaces_dir_after_splitting`、`failing_hook_is_an_error`、`requirements_compare_ignores_line_endings`。

驗證：`cargo test --lib update`

### Task 5：更新流程

**Files:** Modify `src/update.rs`。**Consumes:** Task 4、`crate::patch::detect`。

**Produces:**

```rust
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step { Download, Verify, Extract, CarryOver, Requirements, Hook }
pub struct InstallRequest<'a> { pub old_dir: &'a Path, pub release: &'a Release, pub after_update: &'a str, pub need_effort_end: bool }
pub fn new_dir_for(old_dir: &Path, release: &Release) -> Result<PathBuf, String> // old_dir 的上一層 / asset_name 去掉 ".zip"；old_dir 結尾有沒有反斜線結果一樣
pub fn install(req: &InstallRequest, fetch: &dyn Fn(&str, &Path) -> Result<(), String>, step: &dyn Fn(Step)) -> Result<PathBuf, String>
```

順序：
1. `new_dir_for`；已存在 → `Err`，什麼都不做。
2. 工作資料夾 `<上一層>\.basalt-update-tmp`（存在就先清掉）。`fetch(url, 工作資料夾\asset_name)`。
3. `sha256_file` 與 `release.sha256` 比（不分大小寫），不符 → `Err`。
4. 解壓：`%SystemRoot%\System32\tar.exe -xf <zip> -C <工作資料夾>`（一定用完整路徑，PATH 上可能有別的 tar），不開主控台視窗。解出來要有 `<asset_name 去掉 .zip>\bin\basalt.exe`，再 `rename` 成新資料夾。
5. `carry_over`。
6. 新資料夾有 `.venv\Scripts\python.exe` 且 `requirements_changed` → `pip_install`。
7. `run_hook(after_update, new_dir)`。
8. `need_effort_end` 且 `patch::detect(new_dir) != Some(true)` → `Err`（訊息說明新版沒有 effort_end patch，沒有切換；請在「更新後指令」設定重打 patch）。
- 第 4 步改名之後的任何失敗都要刪掉新資料夾；工作資料夾不論成敗都刪掉。`old_dir` 永遠不動。

測試：用 `tar.exe -a -cf test.zip <資料夾名>`（cwd 設在暫存資料夾）做出假的 release zip，`fetch` 就是複製檔案，`sha256` 用 `sha256_file` 算。`install_creates_the_new_folder_and_keeps_the_old`、`wrong_hash_leaves_nothing_behind`、`existing_destination_is_refused_and_untouched`、`failing_hook_removes_the_new_folder_but_not_the_models`、`missing_patch_after_update_is_an_error`、`hook_that_patches_satisfies_effort_end`。

驗證：`cargo test --lib update`

### Task 6：後端指令

**Files:** Modify `src/ipc.rs`、`src/main.rs`。**Consumes:** `app::frame_key_script`、`logtail::read_tail`、`news::*`、`update::*`、`net::{get_text, download}`。

**Produces（Tauri 指令，名稱與欄位是跟 `ui/app.js` 的約定）：**

```rust
read_log(previous: bool) -> String          // settings_dir 下 basalt.log 或 basalt.prev.log，最後 200 * 1024 bytes
check_updates() -> UpdateInfo { current: Option<String>, latest: Option<String>, newer: bool, page: String, news: news::News, errors: Vec<String> }
start_update() -> ()
update_status() -> UpdateProgress { state: String /* idle|running|done|failed */, step: String /* download|verify|extract|carry|requirements|hook|"" */, percent: Option<u8>, message: String }
dismiss_news() -> ()
open_link(url: String) -> ()
```

- 刪掉 `open_status` 指令、`close_status_window` 與第二個視窗。
- 控制視窗：`.initialization_script_for_all_frames(frame_key_script())`、`.disable_drag_drop_handler()`（讓內嵌頁面能拖放檔案）、`inner_size(1200.0, 900.0)`。
- `check_updates`：兩件事各自失敗各自記到 `errors`，不整個回 `Err`。`current` 用 `update::current_version`；`page` 是 release 的 `page`，抓不到就 `https://github.com/jesdga95/basalt/releases`。模型部分讀 `<basalt_dir>\<config_file>`，seen 檔是 `settings_dir()\news.json`，`get` 傳 `net::get_text`；把回來的 `Snapshot` 記在 `AppState` 給 `dismiss_news` 用 `mark_seen`。沒設 `basalt_dir` 就兩者都略過。
- `start_update`：已在 `running` → `Err`。重新抓 `LATEST_URL`（不信任前端傳來的東西）；不比目前新 → `Err`。開背景執行緒跑 `update::install`，`need_effort_end = settings.effort_end`，下載百分比用 `net::download` 的 progress 更新。成功後**重新讀設定**、只改 `basalt_dir`、存檔，`state="done"`、`message`=新資料夾路徑；失敗 `state="failed"`、`message`=錯誤。
- `open_link`：只接受 `https://github.com/jesdga95/basalt/` 或 `https://huggingface.co/` 開頭，用 `explorer.exe <url>` 開；其他回 `Err`。

驗證：`cargo build && cargo test`

### Task 7：單一視窗與 log 分頁（前端）

**Files:** Modify `ui/index.html`、`ui/app.js`、`ui/app.css`、`ui/i18n.js`、`tests/ui_lint.js`。**Consumes:** Task 6 的 `read_log`。

版面：上方沿用目前的標題列（狀態燈、網址、啟動／停止、effort 標籤、訊息）；下面一排分頁按鈕；分頁內容佔滿剩下的高度。移除 `#openStatusBtn` 與所有 `open_status`。

| 元素 id | 是什麼 | 行為 |
| --- | --- | --- |
| `tabBtnBasalt`、`tabBtnSettings`、`tabBtnLog` | 分頁按鈕 | `click` → 顯示對應分頁，按鈕加 class `active`、`aria-selected="true"` |
| `tabBasalt`、`tabSettings`、`tabLog` | 分頁容器 | 一次只有一個沒有 `hidden` |
| `basaltFrame` | `<iframe allow="clipboard-read; clipboard-write">` | `Ready` 時 `src` = `status.view_url`（只在不同時才設）；其他狀態移除 `src` 屬性並 `hidden` |
| `framePlaceholder` | 說明文字 | 沒顯示 iframe 時顯示（依狀態：尚未啟動／啟動中／啟動失敗） |
| `logView` | `<pre>` | `tabLog` 開著時每 1000 ms `invoke("read_log", {previous})`，用 `textContent`；原本已捲到底才自動捲到底；空的顯示 i18n 的「還沒有輸出」 |
| `logPrevious` | checkbox「看上一次啟動的」 | `change` → 立刻重讀，`previous` = 是否勾選 |
| `afterUpdate` | 進階區的文字框「更新後指令」 | 收進 `gatherSettings().after_update`、`fillSettingsForm` 填回、`change` → `scheduleChecks`；提示文字說明 `{dir}` 代表新版資料夾 |

- 起始分頁是設定。狀態**變成** `Ready` 時切到 Basalt 分頁；變成 `Failed` 時切到設定分頁（失敗面板在那裡）。同一狀態的重複輪詢不可以切走使用者選的分頁。
- 檢查清單、失敗面板、模型表放在設定分頁裡。
- key 交握（安全相關）：`window.addEventListener("message", …)`，只有在 `event.source === basaltFrame.contentWindow` **且** `event.origin === new URL(view_url).origin` **且** `event.data.type === "basalt-launcher:need-key"` 時，`invoke("reveal_key")`，有字串才 `basaltFrame.contentWindow.postMessage({ type: "basalt-launcher:key", key }, event.origin)`。不可用 `"*"`。
- `closeBehavior` 的選項順序改成「縮到系統匣」在前。
- 新文字都進 `ui/i18n.js` 的 `zh-TW` 與 `en`；切換語言時 JS 設定的文字也要重畫。
- 沿用現有配色與字型。不用 `innerHTML`。

驗證：Claude 提供的行為測試指令（在委派訊息裡）。

### Task 8：更新與新模型通知（前端）

**Files:** 同 Task 7。**Consumes:** Task 6 的 `check_updates`、`start_update`、`update_status`、`dismiss_news`、`open_link`。

| 元素 id | 行為 |
| --- | --- |
| `checkUpdateBtn`（標題列） | `click` → 手動檢查：有 `errors` 就紅字顯示；沒有任何新東西顯示「已是最新版（{current}）」 |
| `updateBanner`、`updateText` | `newer` 為真才顯示：「有新版 {latest}（目前 {current}）」 |
| `updateBtn` | `click` → `window.confirm` 後 `start_update`，每 500 ms `update_status` 直到不是 `running`；`updateText` 顯示步驟與百分比 |
| `updateNotesBtn` | `open_link` 開 `page` |
| `newsBanner`、`newsList` | `news` 非空才顯示；每個新 repo 一行、每個新增或重傳的檔一行；每行有「看看」按鈕 `open_link` 到 `https://huggingface.co/{repo}` |
| `newsDismissBtn` | `dismiss_news` 後把 banner 藏起來 |

- 啟動後 `init()` 做完呼叫一次自動檢查（不 `await` 它擋住其他事），之後 `setInterval` 每 `24 * 60 * 60 * 1000` ms 一次。自動檢查**不顯示任何錯誤**。
- 更新進行中：設定表單與 `updateBtn`、`checkUpdateBtn` 停用。
- 更新 `done`：重新 `get_settings` 並 `fillSettingsForm`（否則下一次自動儲存會把舊資料夾寫回去）、`refreshConfigList`、`runChecks(false)`；訊息「更新完成」，Basalt 執行中則加「重新啟動後生效」；藏起 `updateBanner`。`failed`：紅字顯示 `message`，保留 banner 可重試。
- 開啟時若 `update_status` 是 `running`（例如重新載入頁面），接著輪詢。

驗證：Claude 提供的行為測試指令。
