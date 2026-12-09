# Task 1 實驗記錄（2026-12-09）

環境：Basalt v0.7.1（`D:\basalt\basalt-v0.7.1-windows-x64`）、Tauri 2.13、rustc 1.100.1、Tailscale 在 `Running`（`100.101.102.103`）。
實驗用的埠是 `18080`，key 是暫時檔，全部用 `--lazy`，沒有送任何聊天請求，沒載入模型。

## S1 沒有 Tauri CLI 能不能建

- 做法：最小的 Tauri 2 專案（`tauri-build` + 一個載入 `ui/index.html` 的視窗），`cargo build`。
- 觀察：成功，1 分 30 秒，產生 `target\debug\basalt-launcher.exe`（約 13 MB）。
- 結論：**不需要 Tauri CLI**，建置指令就是 `cargo build`／`cargo build --release`。`tauri.conf.json` 的 `bundle.active` 設 `false`。

## S3 `/health` 與 `/v1/models` 的真實回應

- 啟動：`bin\basalt.exe serve --config <設定檔> --lazy --port 18080 --api-key-file <檔>`，key 檔結尾是 CRLF。
- `/health` 不帶 key：`200`，內容在 `tests/fixtures/health.json`：`"api_key": true`、`"loaded": false`、`"loading": false`、`"model": "qwen4"`。
- `/v1/models` 不帶 key：`401`，`{"error": {"type": "authentication_error", ...}}`；帶 `Authorization: Bearer <key>`：`200`，內容在 `tests/fixtures/models.json`，每個項目有 `id` 與 `status.value`（懶載入時全是 `unloaded`）。
- key 檔有結尾 CRLF 也能正確比對。
- 結論：就緒只看 `/health` 回 `200`，**不看 `loaded`**（懶載入時永遠是 `false`）。要顯示 key 是否開啟可讀 `/health` 的 `api_key`。

### 附帶發現：設定檔引用不存在的模型檔，Basalt 啟動即退出

使用者目前的 `basalt_config.json` 裡有 `flash-next-xxs`，指向 `models/Qwen3.8-FN-UD-IQ3_XXS.basalt`，那個檔不存在。直接啟動會得到：

    [server] error: model 'flash-next-xxs': file not found: D:\basalt\basalt-v0.7.1-windows-x64\models\Qwen3.8-FN-UD-IQ3_XXS.basalt (the "model" key in basalt_config.json)

退出碼不是 0，就算加 `--lazy` 也一樣。實驗用的是拿掉那一項的暫時副本（已刪除），**沒有改使用者的設定檔**。
結論：加啟動前檢查 `missing_model_file`（Task 7），並確認 Task 9 在 `Starting` 期間退出時把最後幾行輸出顯示出來。

## S2 啟動前把 key 塞進 `sessionStorage`（關卡）

- 做法：Tauri 視窗載入 `http://127.0.0.1:18080/`，`initialization_script` 在頁面載入前執行 `sessionStorage.setItem("basalt.key", ...)`；4 秒後回報 `#log-status` 的文字與頁面內容。
- 不注入（對照）：`#log-status` = `API key required`，頁面內容是 `Locked … API KEY … Connect`。
- 注入：`#log-status` = `Live`，頁面內容有 `Slots`、`Hardware`、`Logs`、`QUEUE`。
- 結論：**成功**。spec §4.6 的做法可行，不用重寫。（回報用的是 `location.href` 導向本機監聽埠，因為不確定頁面的 CSP 是否擋 `Image`。）

## S4 Host 與 Origin 檢查

全部都帶 key（除非另外註明），對象是真實 Basalt。

| 綁定 | 請求 | 結果 |
| --- | --- | --- |
| `0.0.0.0`＋key | 用 `127.0.0.1`、區網 `192.168.1.50`、Tailscale `100.101.102.103` 連 `/health`、`/v1/models` | 全部 `200` |
| `0.0.0.0`＋key | `Host: example.test`、`Host: <MagicDNS 全名>`，打 `/`、`/api-monitor`、`/health`、`/v1/models`、`/api/state/stream` | 全部 `200` |
| `0.0.0.0`＋key | 帶 `Origin: http://evil.test`／`http://100.101.102.103:18080` | `200` |
| `0.0.0.0`＋key | `/api/state/stream` 不帶 key | `401` |
| `127.0.0.1`＋key | `Host: example.test`、MagicDNS、`Origin: http://evil.test` | 全部 `200` |
| `127.0.0.1`，**沒有 key** | `Host: 127.0.0.1` | `200` |
| `127.0.0.1`，**沒有 key** | `Host: example.test`、`Host: <MagicDNS 全名>` | `403` |
| `127.0.0.1`，**沒有 key** | `Origin: http://evil.test`，打 `/v1/models` | `200` |

原始碼（`serve/security.py`）的說明與實測一致：Host 與 Origin 檢查是「沒有 key」時的保護。

結論：
- 只要有 key，Basalt 不做 Host／Origin 檢查，所以 Tailscale 的 IP 與 MagicDNS 全名都能連，**不需要 `allowed_hosts`**。spec §4.7 已改：不自動填入 MagicDNS 全名。
- 啟動器對非本機位址一律要求 key，所以 `allowed_hosts` 實際上只有「沒 key 的本機位址、用自訂名稱連」才有用，保留成選填欄位。
- 沒有 key、Host 不符時回 `403`，這是未知項 5 的答案。

## S5／S6 位址不存在、埠被占用時的錯誤訊息

- `--host 192.0.2.1`（不是本機位址），埠 `18080` 與一個確定空閒的 `18081` 各試一次：兩次都是

      [server] error: port 18081 is in use (--port N)

  退出碼 `2`。
- 埠真的被另一個 Basalt 占用：同樣的訊息，同樣是退出碼 `2`。
- 結論：**Basalt 對任何綁定失敗都只說 `port N is in use`**，無法靠訊息區分「埠被占用」和「位址不屬於這台電腦」。啟動器的啟動前檢查要自己用 `TcpListener::bind((host, port))` 試一次（`portcheck::can_bind`，Task 6／7），才能給出對的原因。「電腦剛開機、Tailscale 還沒就緒」這種情況也會落在這一類：Tailscale 位址綁不上。

## S7 真實 basalt.exe 的行程樹，以及強制結束啟動器之後（Task 9，2026-12-09）

- 做法：用 `Supervisor` 啟動真實的 `basalt.exe serve --lazy --port 18080`（設定檔是拿掉不存在的模型的暫時副本），就緒後列出行程，再用 `std::process::abort()` 把啟動器硬砍（不跑任何收尾程式）。
- 執行中：`basalt.exe` → `python.exe`，而在 18080 接聽的是**另一個**行程（PID 與前兩者都不同），所以子行程不只一層。就緒約 1.6 秒（`--lazy`，沒載入模型）。
- 啟動器被硬砍後 3 秒：這些行程全部消失，18080 沒人接聽。
- 按「停止」（`Supervisor::stop`）：同樣乾淨。
- 結論：Job Object（`KILL_ON_JOB_CLOSE`）足以涵蓋 Basalt 的整棵行程樹，spec 未知項 3 解決。

測試替身（`fake_basalt`）的變異檢查，證明整合測試不是空轉：
- 拿掉 `KILL_ON_JOB_CLOSE` → `killing_the_launcher_kills_basalt_and_its_child` 失敗（`fake_basalt` 與它的孫行程在啟動器被砍後仍活著）。
- 不把行程放進 Job → `stop_kills_the_grandchild` 失敗。
- 順帶發現：行程不在 Job 裡時，`stop()` 原本會永遠卡住（無條件 `wait()`）；現在最多等 3 秒，之後改為直接結束子行程。

## 已知限制

- 從 `spawn` 到 `AssignProcessToJobObject` 之間有極短的空窗，這段時間內子行程自己啟動的行程不會被放進 Job。`basalt.exe` 要很久之後才會啟動它的引擎，所以實務上不會碰到；若要完全消除，需要用 `CREATE_SUSPENDED` 建立行程並在放進 Job 之後才恢復執行，標準函式庫做不到。
