# basalt-launcher

> **Unofficial.** This project is not affiliated with, endorsed by, or sponsored by the authors of
> Basalt or Strata. "Basalt" is used only to say which program it launches.
> **Work in progress:** the Rust library behind it is finished and tested, the window and UI are not
> built yet. See [Status](#status).

給 [Basalt](https://github.com/jesdga95/basalt)（[Strata](https://github.com/Niko1221/Strata) 的分支、只支援 Blackwell 的本機 LLM 伺服器）用的
Windows 桌面啟動器：一點就啟動／停止 Basalt，不必記環境變數，並能設定 host、port、api key、Tailscale。
**非官方專案**，與 Basalt、Strata 的作者無關。

## 狀態

| 部分 | 狀態 |
| --- | --- |
| 設定檔、api key 檔（只有目前使用者能讀）、命令組合 | 完成，有測試 |
| 偵測：effort_end patch、Tailscale、埠被誰占用、VRAM | 完成，有測試 |
| 啟動前檢查（非本機位址沒有 key、埠被占用、綁不上位址、模型檔不存在…） | 完成，有測試 |
| 健康檢查與模型狀態 | 完成，有測試 |
| 行程監管：Windows Job Object，關掉或強制結束啟動器時 `basalt.exe` 與它的子行程一併結束 | 完成，有整合測試 |
| **Tauri 視窗與介面（控制視窗、內嵌 Basalt 網頁、系統匣）** | **還沒做**，現在 `cargo run` 只會開一個空白視窗 |
| 發行用的單一 exe 與使用說明 | 還沒做 |

設計與實作計畫在 [`docs/superpowers/`](docs/superpowers/)，開工前做的實驗與實測結果在
[`docs/spikes.md`](docs/spikes.md)（例如：Basalt 對任何綁定失敗都只說 `port N is in use`；有 api key 時
Basalt 不做 Host／Origin 檢查）。

## 安全

- **預設只綁 `127.0.0.1`。** 綁到 `0.0.0.0` 或 Tailscale 位址時，啟動器要求有 api key，否則擋下。
- api key 存在檔案裡，只給目前使用者讀取，啟動時只傳 `--api-key-file <路徑>`，不會出現在設定檔、log
  或子行程的參數列。
- 這是個人工具，不是經過安全審查的產品。把伺服器開給區網或 tailnet 之前，請自己確認風險。

## 建置與測試

只支援 Windows。需要 Rust（開發時用 1.100）。

    cargo test          # 單元測試與整合測試；整合測試會啟動並強制結束假的 basalt 行程
    cargo build

不需要 Tauri CLI。執行環境需要 WebView2（Windows 11 已內建）。

## 授權

MIT，見 [LICENSE](LICENSE)。

相依套件大多是 MIT 或 Apache-2.0；其中四個（`cssparser`、`selectors`、`dtoa-short`、`option-ext`）是
MPL-2.0。**如果你要散布編譯好的 exe**，需要附上相依套件的授權文字（例如用 `cargo about` 產生）。

## 製作過程

純函式模組（設定、key 檔、命令組合、偵測、啟動前檢查、健康檢查）由本機模型
`qwen4-35b-a3b-gsq-rco-iq3_s` 經 [llm-bridge](https://github.com/WayneWu1017/llm-bridge) 寫出，
每一項都由人工審查、重跑測試並用變異測試確認測試不是空轉；行程監管與實驗由 Claude 撰寫。
