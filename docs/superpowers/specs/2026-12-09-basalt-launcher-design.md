# Basalt 啟動器（basalt-launcher）設計

日期：2026-12-09
狀態：已核准（2026-12-09）

## 1. 為什麼做

使用者在 Windows 上用 Basalt 跑本地模型，現在只能開終端機打 `bin\basalt.exe serve --config basalt_config.json`。三個痛點（使用者原話：「啟動麻煩、容易忘記帶環境變數、想不開終端機就看狀態，這些都是」）：

1. 啟動要記指令。
2. 環境變數容易漏。實例：本機的 `effort_end` patch 必須帶 `BASALT_EFFORT_END=1` 才有效，漏了不會報錯，只是結果悄悄變差（見 llm-bridge 的 `docs/reports/model-comparison/2026-12-08-isolating-version-engine-quant.md` §2.7）。
3. 想不開終端機就看運行狀況。

另外使用者要能方便調 `host`、`port`、`api key`：8080 常被別的程式占用；`host` 會切到 `0.0.0.0`；要設 api key 讓自己的其他電腦也能用。Basalt 的 `api-key` 只能從命令列給，不能寫進設定檔，所以每次都要記得帶。

## 2. 目標 / 非目標 / 反目標

**目標**
- 開一個應用程式就能啟動、停止 Basalt，並看到它的狀態。
- 視窗裡嵌入 Basalt 自己的網頁（模型選單、速度、專家分佈、硬體、log 都已經在那頁裡）。
- 設定表單：Basalt 資料夾、設定檔、`host`、`port`、api key、允許的 Host 名稱、環境變數、額外參數。
- 環境變數有「記住」的機制，`effort_end` patch 是一個勾選項，並且能偵測 Basalt 資料夾裡有沒有這個 patch。
- 啟動前檢查：埠被占用、`0.0.0.0` 沒設 key、GPU 已被別的程式占用。
- 關掉應用程式時 `basalt.exe` 與它的子行程一起結束。

**非目標**
- 不重做 Basalt 網頁已有的功能（換模型選單、圖表、log）。換模型就用那頁的選單。
- 不編輯 `basalt_config.json` 裡的模型清單。
- 不下載、轉換模型，不管 Strata，不自動更新 Basalt。
- 只做 Windows。只出可攜的單一 exe，不做安裝程式。
- 不改 llm-bridge。

**反目標**
- 留下孤兒 `basalt.exe` 占著 GPU。
- api key 出現在設定檔、log、行程列表或畫面（除非使用者按「顯示」）。
- 在沒有 api key 的情況下對網路開放。
- 默默改動使用者的 `basalt_config.json`。

## 3. 考慮過的做法

| | 做法 | 取捨 |
| --- | --- | --- |
| A（選這個） | Tauri 2（Rust）+ WebView2 | 單一 exe；行程管理可用 Windows Job Object；與 llm-bridge 同一個工具鏈。建置較重 |
| B | Python（pywebview）用 Basalt 的虛擬環境 | 最快；多一個 Python 相依，打包麻煩，行程管理較不穩 |
| C | PowerShell 腳本 + Edge `--app=` | 幾乎不用寫；沒有設定表單，也不是真的內嵌 |

使用者選 A。

## 4. 設計

### 4.1 視窗（我的決定）

兩個視窗，不用 iframe：

- **控制視窗**（本機 HTML）：狀態燈、啟動／停止、設定表單、啟動前檢查結果、啟動失敗時最後 `20` 行輸出。
- **狀態視窗**：直接載入 Basalt 的 `http://<位址>:<port>/`，就緒後才開，可單獨關閉。

理由：控制介面和 Basalt 的頁面是不同來源，放進同一個視窗要靠 iframe，而塞 api key 要在 Basalt 那個來源裡執行，兩個視窗最單純。

關閉控制視窗 = 結束應用程式 = 停止 Basalt（我的決定：最不會留下占 GPU 的行程）。系統匣圖示有「顯示／結束」。「關閉時留在背景繼續跑」做成設定項，預設關。

### 4.2 行程

- 組出命令：`<Basalt 資料夾>\bin\basalt.exe serve --config <設定檔> --host <H> --port <P> [--allowed-host <名稱>]… [--api-key-file <檔>] <額外參數>`，環境變數另外加進子行程。
- 用 Windows Job Object（`KILL_ON_JOB_CLOSE`）包住，啟動器結束或當掉時整棵行程樹一起結束。
- 狀態：`停止` → `啟動中` → `就緒`（`GET /health` 回 `200`）或 `失敗`（行程結束，顯示結束碼與最後 `20` 行 stdout/stderr）。就緒後以 `/v1/models` 顯示每個模型的 `status.value`（`loaded`／`loading`／`unloaded`／`failed`）。
- 啟動器自己的 log 與 Basalt 的輸出存在 `%APPDATA%\basalt-launcher\`，只保留最近一次啟動與前一次。Basalt 頁面有自己的 Logs 分頁，啟動器不重複做。

### 4.3 設定

存在 `%APPDATA%\basalt-launcher\settings.json`，**不含 api key**：

| 欄位 | 預設 | 說明 |
| --- | --- | --- |
| `basalt_dir` | 空（必填） | 要有 `bin\basalt.exe` 與 `serve\` |
| `config_file` | `basalt_config.json` | 相對於 `basalt_dir` |
| `host` | `127.0.0.1` | 下拉：`127.0.0.1`／`0.0.0.0`／**Tailscale 位址**（偵測到才出現，見 4.7）／自填 |
| `port` | `8080` | 「檢查」按鈕：看是否被占用，被占用就顯示是哪個行程 |
| `allowed_hosts` | 空 | 只放 **DNS 名稱**。只有在**沒有 key**（所以只能綁本機位址）時才有作用；有 key 時 Basalt 完全不做 Host／Origin 檢查（S4 實測，見 `docs/spikes.md`），所以不自動填入任何名稱 |
| `env` | 空 | 名稱／值表格 |
| `effort_end` | 關 | 勾選＝加 `BASALT_EFFORT_END=1`；見 4.5 |
| `extra_args` | 空 | 原樣附加 |
| `close_stops_basalt` | 開 | |
| `key_file` | `%APPDATA%\basalt-launcher\api-key.txt` | 路徑；內容是 key |

**api key**：表單裡遮蔽顯示，有「產生」（`32` 位元組隨機，base64url）、「顯示」、「複製」。存成 `key_file`，並用 `icacls` 把權限限制為目前使用者；啟動時用 `--api-key-file` 傳，所以不進行程列表。

### 4.4 啟動前檢查

| 條件 | 行為 |
| --- | --- |
| `host` 不是 `127.0.0.1`／`localhost`／`::1` 且沒有 key | **擋住不能啟動**，說明原因（Basalt 文件：`0.0.0.0` 不可沒有 api key） |
| `port` 已被占用 | 擋住，顯示占用的行程名稱與 PID |
| `basalt.exe` 或設定檔不存在 | 擋住 |
| `nvidia-smi` 回報已用 VRAM 超過 `2 GiB` | 只警告，不擋（我的決定：可能是 Strata 開著；門檻是我訂的，之後可調） |
| 選了 Tailscale 位址但 Tailscale 沒在執行 | 擋住，說明原因；提供「改用 `0.0.0.0`」與「重新偵測」兩個按鈕 |

### 4.5 `effort_end` patch 偵測

讀 `<basalt_dir>\serve\service.py`，有 `BASALT_EFFORT_END` 字樣才算有 patch。
- 沒有 patch 但勾選：警告「這份 Basalt 沒有 patch，勾選無效」，不擋。
- 有 patch 但沒勾選：控制視窗常駐顯示「effort_end：關」，讓使用者一眼看到。
- 狀態列永遠顯示實際使用的引擎設定（`effort_end` 開／關），報告可以抄。

### 4.6 內嵌的 Basalt 頁面與 api key

Basalt 的主頁（`/`）把 key 放在 `sessionStorage["basalt.key"]`，並用 `/health` 的 `api_key` 欄位決定是否顯示輸入欄。狀態視窗用 Tauri 的 `initialization_script` 在頁面載入前執行 `sessionStorage.setItem("basalt.key", <key>)`，使用者不必再輸入。檢視用的位址：`host` 是 `0.0.0.0` 時用 `127.0.0.1`，否則用 `host`。

### 4.7 Tailscale（我的決定）

Tailscale 給每台裝置一個 `100.x.y.z` 位址與 MagicDNS 名稱。啟動器偵測方式：執行 `tailscale ip -4` 與 `tailscale status --json`（`BackendState` 是 `Running`、`Self.DNSName`、`Self.TailscaleIPs`）；找不到 `tailscale` 指令就不顯示這個選項。

- **綁定位址選「Tailscale 位址」＝只綁在那個 `100.x` 位址上**，區網與其他網路卡連不到；要同時開放區網就選 `0.0.0.0`。
- **仍然要求 api key。** `100.x` 不是本機位址，4.4 的規則照舊（我的決定：tailnet 裡可能有別人的裝置或共享的節點，key 是第二道鎖）。
- **Host 檢查**（S4 實測修正）：Host 與 Origin 檢查是「沒有 key」時的保護，有 key 就不擋。因為這裡一定有 key，用 `100.x`、MagicDNS 全名連線都**不需要**設 `allowed_hosts`，啟動器也不自動填。擋的只剩 key（沒帶回 `401`）。
- 檢視用位址：綁在 Tailscale 位址時，狀態視窗也要用那個位址，因為 `127.0.0.1` 連不上。
- 不做：`tailscale serve`／`funnel`（HTTPS 反向代理）、替使用者設定 Tailscale 或它的 ACL。

## 5. 驗證

單元測試：
- 命令組合：各種 `host`／`port`／key／allowed-host／env／extra_args 的組合，確認 key 不出現在參數列（只有檔案路徑）。
- 啟動前檢查：上表每一列各一個測試。
- 設定檔：存取來回一致；檔案裡沒有 key。
- patch 偵測：有／沒有那個字樣。

整合測試（不需要 GPU）：用一個假的伺服器腳本（有 `/health`、`/v1/models`，另起一個子行程）代替 Basalt：
- 啟動後狀態變成 `就緒`；子行程存在。
- 強制結束啟動器後，假伺服器與它的子行程都不在了（Job Object）。
- 假伺服器啟動就結束：顯示 `失敗` 與最後輸出。

手動，對真實的 Basalt：
1. 預設設定能啟動、載入模型、狀態視窗顯示正常、關閉後 `basalt.exe` 全部消失。
2. `host: 0.0.0.0` 加 key：從本機用區網 IP 帶 key 呼叫 `/v1/models` 成功，不帶 key 回 `401`；使用者在另一台電腦再試一次。
3. Tailscale：`host` 選 Tailscale 位址並設 key，從 tailnet 裡的另一台電腦用 Tailscale 的 IP 與 MagicDNS 全名各連一次（帶 key 成功、不帶回 `401`）；從區網的 IP 連不上（只綁在 Tailscale 位址上）；開啟網頁（不只是 API）也正常。
4. 勾選 `effort_end`：用單字 `hi` 的請求在 `low` 等級回 `83` prompt tokens；沒勾選時應該明顯較少（等級句子留在最前面，由 Strata 比 Basalt 固定多 `42` tokens 推算約 `41`，**這個數字沒有實測**，測試時以實際量到的為準）。
5. 狀態視窗不必輸入 key 就能看到 log 分頁。

## 6. 實作時要先確認的未知（先做小實驗，不確定就回頭改設計）

> 2026-12-09 已全部做完（除第 3 項留到行程監管的整合測試），逐項結果在 `docs/spikes.md`。要點：1 成功；2 `/health` 不帶 key 也回 `200`，懶載入時 `loaded:false`，所以「就緒」只看 `200`；4 不需要 Tauri CLI；5、6 有 key 時不擋，沒 key 時 Host 不符回 `403`；7 Basalt 對**任何**綁定失敗都只說 `port N is in use`，不能靠訊息判斷，啟動器要自己先試著綁一次（`portcheck::can_bind`）。另外：設定檔引用的 `.basalt` 檔不存在時 Basalt 啟動即退出，所以加了啟動前檢查 `missing_model_file`。

1. `initialization_script` 能不能在載入遠端頁面前寫進 `sessionStorage`。
2. `/health` 的 JSON 內容與就緒時機。
3. Basalt 的 `serve` 是否會產生脫離的子行程（Job Object 應該夠，但要實測）。
4. 沒有 Tauri CLI 能否直接 `cargo build` 出 exe；不行就 `cargo install tauri-cli`。
5. 用 DNS 名稱（不在 `allowed_hosts` 裡）連線被 Host 檢查擋住時，回應長什麼樣，才能在畫面上給出有用的提示。
6. 從別台電腦開 Basalt 網頁（不是只呼叫 API）時，Basalt 的 `Origin` 檢查會不會擋；Basalt 的原始碼說 Origin 檢查「不信任任何 IP」，所以用 IP 開網頁可能出問題，要實測。
7. 只綁在 Tailscale 位址時，電腦剛開機、Tailscale 還沒就緒就啟動的情況：綁定會失敗，要確認錯誤訊息能被啟動器辨認。

## 7. 以後可能做（目前不做）

- 多組設定檔（例如「本機」「區網」）一鍵切換。
- 「複製 llm-bridge 設定指令」按鈕（`llm-bridge config --server basalt --base-url … --api-key …`），讓別台電腦的 llm-bridge 一行設好。
- 在控制視窗直接顯示每個模型的狀態與一鍵載入（現在用 Basalt 頁面的選單）。
- 啟動時偵測並提醒 Strata 是否開著。

## 8. 留給實作者決定

介面外觀、圖示、專案內部模組切分、設定檔的欄位細節（只要不含 key）。
