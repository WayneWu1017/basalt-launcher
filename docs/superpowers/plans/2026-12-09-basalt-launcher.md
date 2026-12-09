# Basalt 啟動器 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 一個 Windows 桌面應用程式，一點就啟動／停止 Basalt，嵌入 Basalt 自己的網頁看狀態，並能設定 host、port、api key、Tailscale、環境變數。

**Architecture:** 一個 Rust crate：`src/lib.rs` 放全部可測試的邏輯（設定、key 檔、命令組合、偵測、啟動前檢查、健康檢查、行程監管），`src/main.rs` 是薄的 Tauri 2 外殼（控制視窗＋狀態視窗＋系統匣），`ui/` 是純 HTML/JS，沒有打包工具。行程用 Windows Job Object 包住。

**Tech Stack:** Rust 1.100、Tauri 2.x（WebView2）、`windows` crate（Job Object）、`serde`／`serde_json`、`ureq`（同步 HTTP）、`base64`、`getrandom`、`shell-words`。版本一律取目前相容的最新版，鎖在 `Cargo.lock`。

**Spec:** `docs/superpowers/specs/2026-12-09-basalt-launcher-design.md`（已核准 2026-12-09）。

## Global Constraints

- 只做 Windows；產出單一可攜 exe，不做安裝程式（spec §2）。
- 設定檔：`%APPDATA%\basalt-launcher\settings.json`；**絕不含 api key**。key 存在 `key_file`（預設 `%APPDATA%\basalt-launcher\api-key.txt`），權限只給目前使用者，啟動時只用 `--api-key-file <路徑>` 傳（spec §4.3）。
- key 不得出現在：設定檔、啟動器與 Basalt 的 log、子行程參數列、畫面（除非按「顯示」）（spec §2 反目標）。
- 預設值：`config_file = "basalt_config.json"`、`host = "127.0.0.1"`、`port = 8080`、`close_stops_basalt = true`、`effort_end = false`（spec §4.3）。
- 啟動前檢查規則（spec §4.4，加上 Task 1 實驗後的兩條）：非本機位址且沒有 key → 擋；埠被占用 → 擋；綁不上 `host:port`（位址不屬於這台電腦）→ 擋；設定檔引用的模型檔不存在 → 擋；`basalt.exe` 或設定檔不存在 → 擋；Tailscale 位址但 Tailscale 沒在 `Running` → 擋；已用 VRAM 超過 `2048` MiB → 只警告；勾 `effort_end` 但沒有 patch → 只警告。
- 本機位址只有 `127.0.0.1`、`localhost`、`::1`。
- 子行程用 Job Object `KILL_ON_JOB_CLOSE`；關閉啟動器必須一併結束 `basalt.exe` 與它的子行程（spec §4.2）。
- 不改使用者的 `basalt_config.json`；不重做 Basalt 網頁已有的功能；不改 llm-bridge（spec §2）。
- 每個 commit 訊息結尾加 `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>`。

## Review Focus

1. 手改過的 `settings.json`：多了 `api_key` 之類的欄位、缺欄位、有未知欄位 → 載入不失敗、存檔時不寫回 key（Task 2）。
2. `key_file` 內容有結尾換行或 CRLF、是空檔、檔案不存在 → 讀到的 key 去掉空白；空與缺都當作「沒有 key」（Task 3）。
3. 路徑含空白或中文（`basalt_dir`、`key_file`）、`extra_args` 含引號、環境變數名稱為空或含 `=` → 命令不經 shell 字串組合，不合法的輸入被拒絕而不是被改寫（Task 4）。
4. Tailscale：找不到指令、`BackendState` 為 `NeedsLogin`／`Stopped`、輸出不是合法 JSON → 都當作「不能用」，不會讓啟動器當掉（Task 5、7）。
5. 啟動過程：行程在 `Starting` 期間就結束、一直沒就緒（逾時）、`Starting` 期間按停止、重複按啟動 → 狀態正確，且不留下行程（Task 9）。
6. 埠為 `0`、`65536`、非數字 → 設定驗證拒絕（Task 2）；埠被別的程式占用 → 顯示占用者；綁不上的位址 → 說「這個位址不屬於這台電腦」，而不是 Basalt 那句誤導的 `port N is in use`（Task 6、7）。

---

### Task 1: 專案骨架與五個小實驗

**Files:**
- Create: `Cargo.toml`、`build.rs`、`tauri.conf.json`、`capabilities/default.json`、`icons/icon.ico`（任何合法的 `.ico`）、`src/main.rs`、`src/lib.rs`、`ui/index.html`（只有標題）、`.gitignore`（`/target`）、`docs/spikes.md`
- Create: `tests/fixtures/health.json`、`tests/fixtures/models.json`（實驗 3 抓到的真實回應）

**Interfaces:**
- Produces: 能 `cargo build` 的空殼，`default-run = "basalt-launcher"`；`docs/spikes.md` 記錄下面每個實驗的**實際觀察**，後面的任務依它定案。

- [ ] **Step 1:** 在 `D:\projects\basalt-launcher` 執行 `git init`，建 `.gitignore`，commit 現有的 spec 與這份 plan。
- [ ] **Step 2: 實驗 S1（沒有 Tauri CLI 能不能建）。** 寫最小的 Tauri 2 專案（`tauri-build` + 一個載入 `ui/index.html` 的視窗），執行 `cargo build`。Expected：退出碼 `0` 且產生 `target\debug\basalt-launcher.exe`。若失敗是因為需要 CLI，改 `cargo install tauri-cli --version "^2"` 並在 `docs/spikes.md` 記下之後的建置指令。
- [ ] **Step 3: 實驗 S3（真實的 `/health` 與 `/v1/models`）。** 用 `--lazy`、`--port 18080`、一個暫時的 key 檔啟動真實 Basalt（`D:\basalt\basalt-v0.7.1-windows-x64\bin\basalt.exe serve --config basalt_config.json --lazy --port 18080 --api-key-file <暫時檔>`；**不要送任何聊天請求，免得載入模型**）。把 `curl http://127.0.0.1:18080/health` 與帶 `Authorization: Bearer` 的 `/v1/models` 回應原文存成兩個 fixture；同時記錄 `/health` 未帶 key 是否仍回 `200`。
- [ ] **Step 4: 實驗 S2（`sessionStorage` 預先塞 key，spec §4.6）。** 讓空殼開一個指向 `http://127.0.0.1:18080/` 的視窗，`initialization_script` 在載入前寫入 `sessionStorage["basalt.key"]`；3 秒後由注入的腳本把 `document.querySelector("#log-status").textContent` 以 `new Image().src="http://127.0.0.1:<實驗用埠>/r?v=…"` 回報給實驗程式內的一個 `TcpListener`。Expected：不是 `API key required`。**若失敗，停止並回報使用者，因為 spec §4.6 必須重寫。**
- [ ] **Step 5: 實驗 S4（Host 與 Origin 檢查）。** 用 `--host 0.0.0.0 --api-key-file <檔>` 啟動，各用 `curl` 記錄回應碼：`Host: 127.0.0.1:18080`、`Host: <區網IP>:18080`、`Host: <Tailscale IP>:18080`、`Host: <MagicDNS 全名>`、`Host: example.test`，以及帶 `Origin: http://<Tailscale IP>:18080` 去呼叫 `/api/state/stream`（帶 key）。
- [ ] **Step 6: 實驗 S5（位址不存在時的錯誤訊息）。** 用 `--host 192.0.2.1`（不是本機的位址）啟動，記下退出碼與最後幾行輸出，作為 Task 9 辨認「綁定失敗」的依據。
- [ ] **Step 7:** 停掉所有實驗用的 Basalt（`taskkill //IM basalt.exe //F`）。把結果寫進 `docs/spikes.md`（每個實驗：指令、觀察、結論），commit。

### Task 2: 設定（`src/settings.rs`）

**Files:**
- Create: `src/settings.rs`；Modify: `src/lib.rs`（`pub mod settings;`）

**Interfaces:**
- Produces:
  - `pub struct EnvVar { pub name: String, pub value: String }`
  - `pub struct Settings { pub basalt_dir: String, pub config_file: String, pub host: String, pub port: u16, pub allowed_hosts: Vec<String>, pub env: Vec<EnvVar>, pub effort_end: bool, pub extra_args: String, pub close_stops_basalt: bool, pub key_file: String }`，`#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]` 加 `#[serde(default)]`，`Default` 用 Global Constraints 的預設值；`basalt_dir` 預設空字串。
  - `pub fn settings_dir() -> PathBuf`（`%APPDATA%\basalt-launcher`）、`pub fn load(path: &Path) -> Result<Settings, String>`（檔案不存在回預設）、`pub fn save(path: &Path, s: &Settings) -> Result<(), String>`（自動建目錄）、`pub fn validate(s: &Settings) -> Vec<String>`（回傳欄位問題，空＝通過）。

- [ ] **Step 1: 寫失敗的測試**（放 `src/settings.rs` 的 `#[cfg(test)]`，用暫存目錄）：`defaults_match_the_spec`；`save_then_load_round_trips`；`load_missing_file_gives_defaults`；`load_ignores_unknown_fields_and_old_files`（檔案只有 `{"port": 9000, "api_key": "SECRET"}` → `port == 9000`，其餘預設）；`saved_file_never_contains_a_key`（存檔後讀原文，不含 `api_key`，且手改檔案裡的 `SECRET` 不會被寫回）；`validate_rejects_port_zero_and_empty_host`（`port = 0` 與 `host = ""` 各回一則訊息）；`validate_rejects_bad_allowed_hosts`（含 `http://`、含空白、含連接埠的項目被拒）。埠是 `u16`，所以 `65536` 與非數字由 JSON 解析失敗處理：加 `load_rejects_port_65536`（回 `Err`，且訊息提到 `port`）。
- [ ] **Step 2:** 執行 `cargo test --lib settings`。Expected：編譯失敗或 FAIL（`Settings` 未定義）。
- [ ] **Step 3: 實作** 上述型別與函式。`serde_json::to_string_pretty` 存檔；`load` 的錯誤訊息要含檔案路徑。
- [ ] **Step 4:** 執行 `cargo test --lib settings`。Expected：全部 PASS。
- [ ] **Step 5: Commit** `feat: settings load/save/validate`

### Task 3: 金鑰檔（`src/keyfile.rs`）

**Files:**
- Create: `src/keyfile.rs`；Modify: `src/lib.rs`

**Interfaces:**
- Produces:
  - `pub fn generate_key() -> String`（`32` 位元組隨機，base64url 無填補，長度 `43`）
  - `pub fn write_key(path: &Path, key: &str) -> io::Result<()>`（建目錄、寫入、再用 `icacls <檔> /inheritance:r /grant:r <使用者>:F` 限制權限）
  - `pub fn read_key(path: &Path) -> io::Result<Option<String>>`（去掉前後空白與換行；缺檔或空內容回 `None`）

- [ ] **Step 1: 寫失敗的測試：** `generated_keys_are_43_url_safe_chars_and_differ`；`write_then_read_round_trips`；`read_trims_crlf_and_trailing_newline`（檔案內容 `abc\r\n`→`Some("abc")`）；`read_missing_or_empty_is_none`；`written_file_is_private`（對寫好的檔執行 `icacls <檔>`，輸出不含 `Everyone`、`BUILTIN\Users`、`Authenticated Users`，且含目前使用者名稱）；`write_into_a_path_with_spaces_and_unicode_works`（目錄名 `my keys 測試`）。
- [ ] **Step 2:** `cargo test --lib keyfile`。Expected：FAIL。
- [ ] **Step 3: 實作。** `getrandom` 取隨機位元組；`icacls` 失敗要回 `Err`（不能默默留下人人可讀的檔案）；使用者名稱取 `USERNAME` 環境變數。
- [ ] **Step 4:** `cargo test --lib keyfile`。Expected：全部 PASS。
- [ ] **Step 5: Commit** `feat: api key file with user-only ACL`

### Task 4: 命令組合（`src/command.rs`）

**Files:**
- Create: `src/command.rs`；Modify: `src/lib.rs`

**Interfaces:**
- Consumes: `Settings`（Task 2）
- Produces:
  - `pub struct LaunchSpec { pub program: PathBuf, pub args: Vec<OsString>, pub env: Vec<(String, String)>, pub cwd: PathBuf }`
  - `pub fn build(s: &Settings, has_key: bool) -> Result<LaunchSpec, String>`

規則：`program = <basalt_dir>\bin\basalt.exe`，`cwd = basalt_dir`；參數順序：`serve --config <basalt_dir\config_file> --host <host> --port <port>`，接著每個 `allowed_hosts` 一組 `--allowed-host <名稱>`，`has_key` 為真才加 `--api-key-file <key_file>`，最後是 `shell_words::split(extra_args)` 的結果；環境變數是 `s.env`，`effort_end` 為真時加 `("BASALT_EFFORT_END","1")`。

- [ ] **Step 1: 寫失敗的測試：** `default_settings_give_the_documented_command`（`basalt_dir = "D:\\basalt"` → 參數精確等於 `serve --config D:\basalt\basalt_config.json --host 127.0.0.1 --port 8080`）；`key_is_passed_only_as_a_file_path`（`has_key` 為真時參數含 `--api-key-file` 與路徑，且任何參數都不等於 key 內容；用一個寫在 `Settings` 之外的假 key 字串斷言它不在任何參數或環境變數裡）；`no_key_flag_without_a_key`；`allowed_hosts_each_get_their_own_flag`；`effort_end_adds_the_env_var`；`effort_end_conflicts_with_a_manual_env_entry`（`env` 表裡已有 `BASALT_EFFORT_END` 且勾選 → `Err`，訊息說明改用勾選）；`env_names_must_be_valid`（空名稱、含 `=`、含空白 → `Err`）；`extra_args_respect_quotes`（`--foo "a b"` → 兩個參數 `--foo`、`a b`）；`unbalanced_extra_args_are_an_error`；`paths_with_spaces_and_unicode_stay_single_arguments`（`basalt_dir = "D:\\我的 basalt"`）；`empty_basalt_dir_is_an_error`。
- [ ] **Step 2:** `cargo test --lib command`。Expected：FAIL。
- [ ] **Step 3: 實作 `build`。** 不經 shell，不拼接字串。
- [ ] **Step 4:** `cargo test --lib command`。Expected：全部 PASS。
- [ ] **Step 5: Commit** `feat: build the basalt launch command`

### Task 5: 環境偵測：patch 與 Tailscale

**Files:**
- Create: `src/patch.rs`、`src/tailscale.rs`；Modify: `src/lib.rs`

**Interfaces:**
- Produces:
  - `patch::detect(basalt_dir: &Path) -> Option<bool>`（`<dir>\serve\service.py` 不存在回 `None`；內容含 `BASALT_EFFORT_END` 回 `Some(true)`，否則 `Some(false)`）
  - `tailscale::TailscaleInfo { pub ipv4: String, pub dns_name: String }`（`dns_name` 不含結尾的點）
  - `tailscale::TailscaleState`：`NotInstalled`、`NotRunning(String)`（內含 `BackendState`）、`Running(TailscaleInfo)`，`#[derive(Serialize, Clone, Debug, PartialEq)]`
  - `tailscale::parse_status(json: &str) -> TailscaleState`（輸入不合法的 JSON 回 `NotRunning("unreadable")`）
  - `tailscale::detect() -> TailscaleState`（先試 PATH 上的 `tailscale`，再試 `C:\Program Files\Tailscale\tailscale.exe`；都不能執行回 `NotInstalled`）

- [ ] **Step 1: 寫失敗的測試：** `patch`：`detects_a_patched_service_py`、`detects_an_original_service_py`（用 `D:\basalt\...\service.py.orig-before-effortend` 同款內容的小片段：含 `self.effort_end = False`）、`missing_file_is_none`。`tailscale`（fixture 取自 `tailscale status --json` 的結構，只含 `BackendState` 與 `Self.DNSName`、`Self.TailscaleIPs`）：`running_status_gives_ip_and_name`（`TailscaleIPs: ["100.101.102.103","fd7a:…"]`、`DNSName: "host.tail1234.ts.net."` → `ipv4 = "100.101.102.103"`、`dns_name = "host.tail1234.ts.net"`）；`needs_login_is_not_running`；`stopped_is_not_running`；`running_without_an_ipv4_is_not_running`；`garbage_is_not_running`。
- [ ] **Step 2:** `cargo test --lib patch` 與 `cargo test --lib tailscale`。Expected：FAIL。
- [ ] **Step 3: 實作。** `detect()` 用 `std::process::Command`，不彈出主控台視窗（`CREATE_NO_WINDOW`）。
- [ ] **Step 4:** 同上兩個指令。Expected：PASS。再執行一次 `cargo test --lib tailscale::tests::live_detect_does_not_panic`（一個只呼叫 `detect()` 並確認不 panic 的測試，在這台有 Tailscale 的機器上應該回 `Running`，但測試只要求不 panic）。
- [ ] **Step 5: Commit** `feat: detect the effort_end patch and Tailscale`

### Task 6: 資源探測：埠與 VRAM

**Files:**
- Create: `src/portcheck.rs`、`src/vram.rs`；Modify: `src/lib.rs`

**Interfaces:**
- Produces:
  - `portcheck::PortOwner { pub pid: u32, pub name: String }`
  - `portcheck::parse_netstat_for(output: &str, host: &str, port: u16) -> Option<u32>`（找接聽中、本地位址埠正好是 `port`、且位址會和 `host` 衝突的那一列，回 PID；`:80` 不能比對到 `:8080`。**同一個埠常有好幾個接聽者綁不同位址**（實測：Tailscale 綁 `100.x:47831`、別的程式綁 `127.0.0.1:47831`），所以要看位址：任一邊是 `0.0.0.0`／`::` 就衝突，否則位址要相同；不要比對 `LISTENING` 這個字，非英文版 Windows 會翻譯它，改看外部位址的埠是 `0`）
  - `portcheck::parse_netstat(output: &str, port: u16) -> Option<u32>`（不管位址，第一個接聽者）
  - `portcheck::parse_tasklist_csv(output: &str, pid: u32) -> Option<String>`
  - `portcheck::find_owner(host: &str, port: u16) -> Option<PortOwner>`（執行 `netstat -ano`（不加 `-p TCP`，那樣會漏掉 IPv6 接聽）與 `tasklist /FI "PID eq N" /FO CSV /NH`）
  - `portcheck::can_bind(host: &str, port: u16) -> Result<(), String>`（真的用 `TcpListener::bind((host, port))` 試一次再放掉；`Err` 內放系統的錯誤文字。原因：Basalt 對任何綁定失敗都只印 `port N is in use`，不能靠它判斷）
  - `vram::parse_used_mib(csv: &str) -> Option<u64>`（`nvidia-smi --query-gpu=memory.used --format=csv,noheader,nounits` 的輸出，多張卡加總）
  - `vram::used_mib() -> Option<u64>`（找不到 `nvidia-smi` 回 `None`）

- [ ] **Step 1: 寫失敗的測試：** `parse_netstat_finds_the_listener`（用兩三列真實格式的 netstat 文字，含 `0.0.0.0:8080`、`[::]:8080`、`127.0.0.1:80` 與一列 `ESTABLISHED`）；`the_owner_is_the_listener_on_the_address_we_would_bind`（同一埠三個接聽者，`127.0.0.1` 與 `100.x` 各得各的 PID，區網位址得 `None`）；`a_translated_state_word_does_not_hide_the_listener`（狀態欄是中文也要找得到）；`an_ipv6_only_listener_is_found`；`port_80_does_not_match_8080`；`parse_netstat_returns_none_when_free`；`parse_tasklist_reads_the_image_name`（`"basalt.exe","1234","Console","1","2,345 K"` → `basalt.exe`）；`parse_tasklist_handles_no_match`（`INFO: No tasks are running...` → `None`）；`vram_parses_one_and_many_gpus`（`875` → `875`；`875\n100` → `975`）；`vram_garbage_is_none`；`can_bind_succeeds_on_a_free_loopback_port`（先綁埠 `0` 取得空閒埠、放掉，再 `can_bind("127.0.0.1", 該埠)`）；`can_bind_fails_when_the_port_is_taken`（測試內持有一個監聽中的 `TcpListener`）；`can_bind_fails_for_an_address_not_on_this_pc`（`192.0.2.1`，這個位址保留給文件範例，不會是本機位址）。
- [ ] **Step 2:** `cargo test --lib portcheck` 與 `cargo test --lib vram`。Expected：FAIL。
- [ ] **Step 3: 實作。** 外部指令同樣用 `CREATE_NO_WINDOW`。
- [ ] **Step 4:** 同上。Expected：PASS。
- [ ] **Step 5: Commit** `feat: port owner and VRAM probes`

### Task 7: 啟動前檢查（`src/checks.rs`）

**Files:**
- Create: `src/checks.rs`；Modify: `src/lib.rs`

**Interfaces:**
- Consumes: `Settings`、`tailscale::TailscaleState`、`portcheck::PortOwner`、`portcheck::can_bind`、`patch::detect`、`vram::used_mib`、`keyfile::read_key`
- Produces:
  - `pub enum Severity { Block, Warn }`（`Serialize`）
  - `pub struct Finding { pub severity: Severity, pub code: &'static str, pub message: String }`（`Serialize`）
  - `pub struct Facts { pub basalt_exe_exists: bool, pub config_exists: bool, pub key_present: bool, pub port_owner: Option<PortOwner>, pub vram_used_mib: Option<u64>, pub tailscale: TailscaleState, pub patch_present: Option<bool>, pub bind_error: Option<String>, pub missing_models: Vec<String> }`
  - `pub fn missing_model_files(basalt_dir: &Path, config_file: &str) -> Vec<String>`（讀 `<basalt_dir>/<config_file>` 的 `models[]`，每個 `model` 路徑（相對的以 `basalt_dir` 為基準）不存在就回一行 `<alias>: <路徑>`；設定檔讀不到或不是預期格式回空，不替 Basalt 猜）
  - `pub fn is_loopback(host: &str) -> bool`
  - `pub fn is_tailscale_address(host: &str) -> bool`（`host` 解析成 IPv4 且落在 `100.64.0.0/10`，Tailscale 使用的範圍）
  - `pub fn evaluate(s: &Settings, f: &Facts) -> Vec<Finding>`（純函式）
  - `pub fn gather_facts(s: &Settings) -> Facts`（呼叫各探測函式）
  - `pub fn has_block(findings: &[Finding]) -> bool`

`code` 值固定為：`no_key_exposed`、`port_in_use`、`cannot_bind`、`missing_basalt`、`missing_config`、`missing_model_file`、`tailscale_down`、`vram_busy`、`no_patch`。

- [ ] **Step 1: 寫失敗的測試**（每條規則一個，另加組合）：`loopback_hosts`（`127.0.0.1`、`localhost`、`::1` 為真；`0.0.0.0`、`100.1.2.3`、`::` 為假）；`exposed_host_without_key_blocks`（`host = "0.0.0.0"`、`key_present = false` → 含 `no_key_exposed` 且為 `Block`）；`exposed_host_with_key_is_fine`；`loopback_without_key_is_fine`；`port_in_use_blocks_and_names_the_owner`（訊息含行程名稱與 PID）；`unbindable_address_blocks`（`bind_error = Some(..)`、無 `port_owner` → `cannot_bind`，訊息含 `host`；有 `port_owner` 時只出 `port_in_use`，不重複報）；`missing_model_file_blocks_and_names_it`（`missing_models = ["flash-next-xxs: models/x.basalt"]` → `missing_model_file`，訊息含 `flash-next-xxs`）；`missing_model_files_reads_the_config`（暫存目錄：一個存在、一個不存在、一個絕對路徑不存在 → 只回後兩個；設定檔缺或不是 JSON → 空）；`missing_exe_and_config_block`；`cgnat_range_boundaries`（`100.64.0.0` 與 `100.127.255.255` 是 Tailscale 位址；`100.63.255.255`、`100.128.0.0`、`10.0.0.1`、`example.test` 不是）；`tailscale_host_but_down_blocks`（`is_tailscale_address(host)` 為真，且 `tailscale` 為 `NotRunning`／`NotInstalled` → `tailscale_down`）；`tailscale_host_while_running_is_fine`；`vram_over_2048_warns_but_does_not_block`；`vram_exactly_2048_is_fine`；`unknown_vram_is_silent`；`effort_end_without_patch_warns`；`effort_end_with_patch_is_fine`；`all_clear_gives_no_findings`；`has_block_only_for_block`。
- [ ] **Step 2:** `cargo test --lib checks`。Expected：FAIL。
- [ ] **Step 3: 實作 `evaluate` 與 `gather_facts`。** `gather_facts` 的 `key_present` 用 `keyfile::read_key(&s.key_file)`；`port_owner` 只在 `portcheck::find_owner(&s.host, s.port)` 回 `Some` 時為 `Some`；`bind_error` 只在沒有 `port_owner` 且 `portcheck::can_bind(&s.host, s.port)` 回 `Err` 時為 `Some`；`missing_models` 用 `missing_model_files`。
- [ ] **Step 4:** `cargo test --lib checks`。Expected：全部 PASS。
- [ ] **Step 5: Commit** `feat: preflight checks`

### Task 8: 健康檢查與模型清單（`src/health.rs`）

**Files:**
- Create: `src/health.rs`；Modify: `src/lib.rs`、`Cargo.toml`（`ureq`）

**Interfaces:**
- Produces:
  - `pub struct ModelStatus { pub id: String, pub status: String }`（`Serialize`）
  - `pub fn parse_models(json: &str) -> Result<Vec<ModelStatus>, String>`（`id` 取每個項目的 `id`，`status` 取 `status.value`，沒有就 `"unknown"`）
  - `pub fn is_ready(base: &str) -> bool`（`GET {base}/health` 在 2 秒內回 `200`；`base` 形如 `http://127.0.0.1:8080`。**只看 `200`，不看 `loaded`**：實測懶載入時 `/health` 是 `200` 且 `"loaded": false`，不帶 key 也是 `200`）
  - `pub fn fetch_models(base: &str, key: Option<&str>) -> Result<Vec<ModelStatus>, String>`（有 key 時帶 `Authorization: Bearer`）

- [ ] **Step 1: 寫失敗的測試：** `parse_models_reads_the_real_fixture`（用 Task 1 存的 `tests/fixtures/models.json`，斷言實際的 `id` 與 `status`）；`parse_models_missing_status_is_unknown`；`parse_models_rejects_garbage`；`is_ready_true_on_200`、`is_ready_false_on_503`、`is_ready_false_when_nothing_listens`（測試內用 `std::net::TcpListener` 起一個只回固定狀態行的小伺服器）；`fetch_models_sends_the_bearer_key`（小伺服器記下收到的 `Authorization` 標頭並斷言）；`fetch_models_without_key_sends_no_authorization`。
- [ ] **Step 2:** `cargo test --lib health`。Expected：FAIL。
- [ ] **Step 3: 實作。** 逾時一律 2 秒；錯誤訊息不得含 key。
- [ ] **Step 4:** `cargo test --lib health`。Expected：PASS。
- [ ] **Step 5: Commit** `feat: health and model status client`

### Task 9: 行程監管（`src/process.rs`、測試用的假 Basalt）

**Files:**
- Create: `src/process.rs`、`src/bin/fake_basalt.rs`、`src/bin/supervisor_probe.rs`、`tests/supervisor.rs`；Modify: `src/lib.rs`、`Cargo.toml`（`windows` crate：Job Object、`Win32_Foundation`、`Win32_System_Threading`）

**Interfaces:**
- Consumes: `command::LaunchSpec`（Task 4）、`health::is_ready`（Task 8）
- Produces:
  - `pub enum RunState { Stopped, Starting, Ready, Failed { exit_code: Option<i32>, last_lines: Vec<String> } }`（`Serialize`）
  - `pub struct Supervisor`；`Supervisor::new(log_dir: PathBuf) -> Self`
  - `Supervisor::start(&self, spec: LaunchSpec, base_url: String, ready_timeout: Duration) -> Result<(), String>`（已在 `Starting`／`Ready` 時回 `Err`）
  - `Supervisor::stop(&self)`（任何狀態都可呼叫；結束整棵行程樹後狀態為 `Stopped`）
  - `Supervisor::state(&self) -> RunState`
  - `fake_basalt`：接受 `serve --config … --host … --port … [--allowed-host …] [--api-key-file …]`，在該埠回 `/health`（`200`）與 `/v1/models`（`tests/fixtures/models.json`）；環境變數 `FAKE_MODE`：`ok`、`exit_immediately`（印兩行後以碼 `3` 結束）、`never_ready`（不回 `/health`）、`grandchild`（另起一個自己的睡眠子行程，把 PID 寫進 `FAKE_CHILD_PID_FILE`）。
  - `supervisor_probe`：用 `Supervisor` 啟動 `fake_basalt` 後無限睡眠（供測試強制結束它）。

行為：用 Job Object（`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`）包住子行程，`spawn` 後立即 `AssignProcessToJobObject`；stdout 與 stderr 合併進一個最多 `20` 行的環形緩衝；同時寫到 `<log_dir>\basalt.log`（啟動時先把舊的改名成 `basalt.prev.log`，覆蓋更舊的）；背景執行緒每 `500` 毫秒檢查一次：行程已結束 → `Failed`（含結束碼與最後 `20` 行）；`is_ready` 為真 → `Ready`；超過 `ready_timeout` 仍未就緒 → 結束行程樹並 `Failed`（最後一行說明逾時）。

- [ ] **Step 1: 寫失敗的整合測試**（`tests/supervisor.rs`，用 `env!("CARGO_BIN_EXE_fake_basalt")`、每個測試各自的暫存目錄與隨機埠）：`ok_becomes_ready_and_stop_kills_it`；`exit_immediately_becomes_failed_with_code_and_last_lines`（`exit_code == Some(3)`、`last_lines` 含那兩行）；`never_ready_times_out_to_failed_and_leaves_no_process`；`stop_while_starting_ends_in_stopped`（`never_ready` 模式，在 `Starting` 時呼叫 `stop`）；`start_twice_is_an_error`；`stop_kills_the_grandchild`（`grandchild` 模式，讀 `FAKE_CHILD_PID_FILE` 的 PID，`stop` 後該 PID 不存在）；`killing_the_launcher_kills_basalt_and_its_child`（用 `CARGO_BIN_EXE_supervisor_probe` 啟動，等 `/health` 回 `200` 與 PID 檔出現，再 `taskkill /F` 掉 probe，數秒內 `fake_basalt` 與孫行程的 PID 都不存在）；`works_when_the_directory_has_spaces_and_unicode`（`fake_basalt` 複製到 `D:\…\my 測試 dir\bin\basalt.exe`）；`log_is_rotated_and_never_contains_the_key`（key 內容為 `SECRET-123`，只透過 `--api-key-file` 的檔案傳；斷言兩份 log 都不含 `SECRET-123`，且第二次啟動後有 `basalt.prev.log`）。
- [ ] **Step 2:** `cargo test --test supervisor`。Expected：編譯失敗（`Supervisor` 未定義）。
- [ ] **Step 3: 實作** `fake_basalt`、`supervisor_probe`、`process.rs`。Job 控制代碼放在 `Supervisor` 內，`Drop` 時關閉；`stop` 用 `TerminateJobObject` 後等待行程結束。
- [ ] **Step 4:** `cargo test --test supervisor`。Expected：全部 PASS。再 `cargo test`（整個專案）Expected：全部 PASS。
- [ ] **Step 5:** 用實驗 S5 記下的錯誤訊息，加一個函式 `process::looks_like_bind_failure(lines: &[String]) -> bool` 與對應測試 `recognises_the_recorded_bind_error`（fixture 取自 `docs/spikes.md` 的真實輸出）。
- [ ] **Step 6: Commit** `feat: supervise basalt with a job object`

### Task 10: Tauri 外殼與控制介面

**Files:**
- Create: `src/app.rs`（純函式，在函式庫裡）、`src/ipc.rs`（Tauri 指令，只在 bin 裡，`mod ipc;`）、`ui/index.html`、`ui/app.js`、`ui/app.css`；Modify: `src/main.rs`、`src/lib.rs`、`tauri.conf.json`（`app.withGlobalTauri: true`）、`capabilities/default.json`（`windows` 只列 `control`：載入遠端網址的狀態視窗不得有 IPC）、`Cargo.toml`（`tauri` 加 `tray-icon`）

**拆法：** `app.rs` 與 `ui/*` 交給本機模型；`ipc.rs`／`main.rs`／設定檔由我寫（Tauri 2 的 API 它不熟，編譯過了也不代表行為對）。UI 顯示的所有來自 Basalt 的文字（模型名稱、輸出行）一律用 `textContent`，不得用 `innerHTML`。

**Interfaces:**
- Consumes: 前面所有模組。
- Produces（`src/app.rs`，皆為純函式，可單元測試）：
  - `pub fn view_url(s: &Settings) -> String`（`0.0.0.0` 與 `::` 換成 `127.0.0.1`；IPv6 位址加方括號；格式 `http://<host>:<port>/`）
  - `pub fn key_init_script(key: &str) -> String`（回傳 `try{sessionStorage.setItem("basalt.key",<JSON 字串>)}catch(e){}`，字串用 `serde_json::to_string` 跳脫）
  - `pub fn base_url(s: &Settings) -> String`（同 `view_url` 的位址規則，但沒有結尾的 `/`，給 `health` 用）
- Tauri 指令（名稱固定，前端以此呼叫）：`get_settings`、`save_settings(settings)`、`key_status`（`{present}`）、`generate_key`（產生並寫入 `key_file`）、`set_key(key)`、`reveal_key`、`run_checks`（回 `Vec<Finding>`）、`detect_tailscale`、`start`（先 `run_checks`，有 `Block` 就回 `Err`）、`stop`、`status`（回 `{ state: RunState, models: Vec<ModelStatus>, effort_end_on: bool, patch_present: Option<bool>, view_url: String }`）、`open_status`。

視窗與行為（spec §4.1、§4.6、§4.7）：控制視窗標籤 `control`（載入 `ui/index.html`）；狀態視窗標籤 `status`，在 `Ready` 後由 `open_status` 建立，載入 `view_url`，建立時帶 `initialization_script(key_init_script(key))`（沒有 key 就不注入）；系統匣有「顯示」「結束」；關閉控制視窗時，`close_stops_basalt` 為真 → `stop` 後結束，否則隱藏到系統匣。控制視窗顯示：狀態燈與文字、啟動／停止、所有設定欄位（`host` 下拉含「Tailscale 位址」且只在偵測為 `Running` 時出現，選了之後 `host` 填入 `ipv4`；**不**動 `allowed_hosts`，有 key 時 Basalt 不做 Host 檢查，見 `docs/spikes.md` S4）、key 區（遮蔽、產生、顯示、複製）、檢查結果清單（`Block` 與 `Warn` 用不同樣式）、模型清單與狀態、常駐的「effort_end：開／關」與 patch 偵測結果、失敗時最後 `20` 行。

- [ ] **Step 1: 寫失敗的測試**（`src/app.rs` 的 `#[cfg(test)]`）：`view_url_cases`（`127.0.0.1`→`http://127.0.0.1:8080/`；`0.0.0.0`→`http://127.0.0.1:8080/`；`::`→`http://127.0.0.1:8080/`；`100.101.102.103`、`port = 9000`→`http://100.101.102.103:9000/`；`::1`→`http://[::1]:8080/`）；`base_url_has_no_trailing_slash`；`init_script_escapes_the_key`（`a"b\c` → 精確等於 `try{sessionStorage.setItem("basalt.key","a\"b\\c")}catch(e){}`）；`init_script_cannot_break_out_of_the_string`（含 `</script>` 與換行的 key 產出的字串中，原文不以未跳脫的引號出現）。
- [ ] **Step 2:** `cargo test --lib app`。Expected：FAIL。
- [ ] **Step 3: 實作** `app.rs` 的三個純函式與其餘 Tauri 指令、`main.rs`、`ui/*`。UI 只用原生 HTML/JS（`window.__TAURI__.core.invoke`），輪詢 `status` 每秒一次；key 欄位預設 `type=password`。
- [ ] **Step 4:** `cargo test`（整個專案）。Expected：全部 PASS；`cargo build` 成功。
- [ ] **Step 5: 煙霧測試。** 用 WebView2 的遠端除錯埠（環境變數 `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222`）加 Chrome DevTools Protocol 對視窗截圖、讀頁面文字、點按鈕，這樣執行者看得到視窗。執行 `target\debug\basalt-launcher.exe`，把 `basalt_dir` 設成 `D:\basalt\basalt-v0.7.1-windows-x64`、`port` 設 `18080`、`--lazy` 放進 `extra_args`，按啟動：Expected：狀態變成 `就緒`、狀態視窗開啟並顯示 Basalt 頁面、設了 key 時不跳出輸入 key 的提示；關閉控制視窗後 `tasklist | findstr basalt` 沒有任何 `basalt.exe`。行程是否消失、`/health` 是否回 `200` 由執行者自己查；視窗外觀執行者看不到，要請使用者看，不要自己宣稱「看起來正常」。
- [ ] **Step 6: Commit** `feat: tauri shell, control window and status window`

### Task 11: 發行建置與手動驗證

**Files:**
- Create: `README.md`、`docs/verification.md`

- [ ] **Step 1:** 執行 `cargo build --release`。Expected：成功；記下 `target\release\basalt-launcher.exe` 的大小。把它複製到別的資料夾執行，確認它只靠 WebView2 就能跑（沒有其他 DLL 依賴）。
- [ ] **Step 2:** 寫 `README.md`：這是什麼、怎麼建置、設定檔與 key 檔放哪、各欄位的意思（照 spec §4.3）、`effort_end` 與 Tailscale 的說明、已知限制（只有 Windows、關閉＝停止 Basalt）。
- [ ] **Step 3: 逐項執行 spec §5 的手動驗證**，每項寫進 `docs/verification.md`（做了什麼、看到什麼、通過或不通過；做不到的明說做不到）：(1) 預設設定能啟動、載入模型、關閉後無殘留 `basalt.exe`；(2) `host: 0.0.0.0` 加 key，從本機用區網 IP 帶 key 成功、不帶 key 回 `401`；(3) 選 Tailscale 位址並設 key，從本機用 `100.x` 位址與 MagicDNS 全名各連一次，以及開網頁也正常；(4) 勾選 `effort_end`，用 `hi` 的請求在 `low` 回 `83` prompt tokens，沒勾選時記下實際量到的數字；(5) 狀態視窗不必輸入 key 就能看到 Logs 分頁。需要**另一台電腦**才能做的部分（spec §5 第 2、3 項的跨機連線）標為「待使用者驗證」並寫出要執行的指令，不要寫成通過。
- [ ] **Step 4:** 全部測試最後再跑一次：`cargo test`。Expected：全部 PASS。
- [ ] **Step 5: Commit** `docs: readme and manual verification record`
