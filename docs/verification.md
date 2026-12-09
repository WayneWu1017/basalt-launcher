# 驗證紀錄

對應設計文件 §5。2026-12-09，在開發用的那一台電腦上（Windows 11、RTX 50 系列、Tailscale 已連線）用發行版 exe 對真實的
Basalt v0.7.1（`--lazy`，三個模型）測的。**沒有在另一台電腦上測過**：標「待驗證」的項目請自己做一次。

## 自動測試

    cargo test    # 單元測試（含 app 位址函式）加 supervisor 整合測試
    node tests/ui_lint.js    # 介面的靜態檢查：語法、禁用 innerHTML、元素 id、指令名稱

介面本身（`ui/`）沒有單元測試，靠上面的靜態檢查加下面的實機操作。

## 手動項目

| # | 項目 | 結果 |
| --- | --- | --- |
| 1 | 預設設定啟動，關閉視窗後 `basalt.exe` 全部消失 | 通過。按「啟動」2 秒內變 `就緒`；按「停止」、關閉控制視窗、直接強制結束啟動器三種方式之後，`basalt.exe` 都是 0 個，埠 18080 已釋放。 |
| 1b | `close_stops_basalt` 關閉時，關視窗只是縮到系統匣 | 通過。視窗隱藏、啟動器與 Basalt 繼續跑；之後強制結束啟動器，Basalt 仍一併結束。 |
| 2 | `host: 0.0.0.0` 加 key | 本機通過：用 `127.0.0.1`、區網 IP、Tailscale IP、Tailscale 全名，帶 key 都是 `200`，不帶都是 `401`。**另一台電腦：待驗證。** |
| 3 | Tailscale 位址加 key | 本機通過：監聽位址是 `100.x.y.z:18080`；Tailscale IP 與 MagicDNS 全名帶 key `200`、不帶 `401`；`127.0.0.1` 與區網 IP 連不上；網頁（`/`）回 `200`。**從 tailnet 另一台電腦連：待驗證。** |
| 4 | `effort_end`：`hi` 在 `low` 等級回 83 prompt tokens | **待驗證**。這台電腦的 VRAM 被別的程式占了約 14 GiB，沒辦法再載入模型。直接用 `BASALT_EFFORT_END=1` 跑時量過是 83（見 llm-bridge 的 12-08 報告）；啟動器只是把同一個環境變數帶進去，勾選後介面的徽章會顯示 `effort_end：開`。 |
| 5 | 狀態視窗不必輸入 key | 通過。狀態視窗開啟後 `sessionStorage["basalt.key"]` 已有 key，頁面直接顯示儀表板（有 Logs 分頁），沒有要求輸入。 |

## 實測中找到、已修掉的問題

- **狀態視窗在停止後留著舊位址。** 第一次啟動時開的狀態視窗在「停止」後沒有關，改設定（例如把 host 換成 Tailscale 位址）再啟動時，
  `open_status` 只是把舊視窗叫出來，網址與 key 都是上一輪的，連不上。現在 `start` 與 `stop` 都會先銷毀狀態視窗，下次開啟一律用目前設定重建。
  這是 Tauri 接線層（`src/ipc.rs`）的行為，沒有自動測試；回歸要靠上表第 3 項再走一次「換 host 後重新啟動」。

## 安全面的實測

- 狀態視窗載入的是 Basalt 的網頁（遠端內容），它的 `window.__TAURI__` 物件存在（`withGlobalTauri`），但呼叫 `reveal_key`、`stop`、
  `get_settings` 都被擋下（`not allowed. Plugin not found`）：`capabilities/default.json` 只授權 `control` 視窗。
- 介面所有來自 Basalt 的文字都用 `textContent` 寫入；`tests/ui_lint.js` 禁止 `innerHTML` 等 API。
- key 檔的權限：`icacls` 顯示只有目前使用者有權限（`(F)`），沒有繼承。

## 已知限制

- 啟動時偵測到 VRAM 已被占用超過 2 GiB 只是警告，不擋。Basalt 載入模型時才會真的失敗。
- 子行程建立與加入 Job Object 之間有極短的空窗（見 `docs/spikes.md`）；這段時間強制結束啟動器，子行程可能不會被一併結束。
- 目前沒有在另一台電腦、另一個使用者帳號、非中文系統上測過。
