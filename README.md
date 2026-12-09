# basalt-launcher

> **Unofficial.** This project is not affiliated with, endorsed by, or sponsored by the authors of
> Basalt or Strata. "Basalt" is used only to say which program it launches.

[English README](README.en.md)

給 [Basalt](https://github.com/jesdga95/basalt)（[Strata](https://github.com/Niko1221/Strata) 的分支、只支援 Blackwell 的本機 LLM 伺服器）用的
Windows 桌面啟動器：一點就啟動／停止 Basalt，不必記環境變數，並能設定 host、port、api key、Tailscale。
**非官方專案**，與 Basalt、Strata 的作者無關。

## 使用

1. 安裝（見下一節），或自己 `cargo build --release` 後直接執行 `target\release\basalt-launcher.exe`。
2. 第一次開啟時，啟動器會自己在常見位置（啟動器旁邊、使用者資料夾、各個固定磁碟的頂層與 `basalt*` 資料夾）找 Basalt；
   找不到或找到好幾個時，用「自動尋找」或「瀏覽…」（系統的選資料夾視窗）指定。設定檔是下拉選單，只列內容是 Basalt 設定的 `.json`。
   「誰可以連線」也是選單：只有這台電腦／同網路的所有裝置／我的 Tailscale 裝置。要開給區網或 Tailscale 就先按「產生新的 key」。
   所有設定改了就自動儲存，沒有儲存按鈕；環境變數、額外參數等少用的選項收在「進階」。
   「視窗」區塊可以選介面**語言**（預設跟 Windows 的顯示語言：中文系統用繁體中文，其他用英文；也可手動選 English／繁體中文，立刻生效）、
   **最小化時收到系統匣**，以及**關閉視窗時**要停止 Basalt 並結束，還是縮到系統匣繼續執行。
   同時只會有一個啟動器：藏在系統匣時再按一次捷徑，只會把原來的視窗叫出來。
3. 按「啟動」。啟動前檢查會列出擋住的問題（沒有 key 卻綁非本機位址、埠被占用、綁不上位址、設定檔指到不存在的模型檔…）與警告（VRAM 已被占用、Basalt 沒有 effort_end patch…）。
4. 就緒後會自動開出 Basalt 的網頁視窗，key 已經帶進去，不必再輸入。
5. 關閉控制視窗會停止 Basalt 並結束啟動器；若取消勾選「關閉視窗時一併停止 Basalt」，則縮到系統匣繼續跑，從系統匣選單結束。
   不管怎麼結束（包括被強制結束），`basalt.exe` 與它的子行程都會一起消失（Windows Job Object）。

這是 0.1 版。在開發用的那台電腦上對真實的 Basalt 測過；另一台電腦、tailnet 連線等項目還沒測，見
[`docs/verification.md`](docs/verification.md)。

設計與實作計畫在 [`docs/superpowers/`](docs/superpowers/)，開工前做的實驗與實測結果在
[`docs/spikes.md`](docs/spikes.md)（例如：Basalt 對任何綁定失敗都只說 `port N is in use`；有 api key 時
Basalt 不做 Host／Origin 檢查）。

## 安裝

執行 `Basalt Launcher_0.1.0_x64-setup.exe`（約 2.3 MiB，安裝程式介面是繁體中文）：

- 只裝給目前的使用者（`%LOCALAPPDATA%\Basalt Launcher`），**不需要系統管理員權限**；會建立開始功能表與桌面捷徑。
- 沒有簽章，Windows SmartScreen 可能跳出「無法辨識的應用程式」，按「其他資訊」→「仍要執行」。
- 需要 WebView2（Windows 11 內建）；沒有的話安裝程式會自己下載。
- 解除安裝只移除程式本身，**設定與 log 留在 `%APPDATA%\basalt-launcher`**（裡面沒有 API key 的內容以外的機密；key 檔也在那裡，要清乾淨請自己刪）。
- 靜默安裝：`setup.exe /S`，可加 `/D=安裝路徑`（必須是最後一個參數）。

自己打包：`cargo install tauri-cli --version "^2" --locked`（一次就好），然後 `python tools/build_release.py`（等於 `cargo tauri build`，但會把建置者的使用者名稱從路徑裡抹掉，並檢查執行檔），安裝程式在
`target\release\bundle\nsis\`。Tauri 會自己下載 NSIS。測試用的假伺服器與探針在 `test-helpers` 功能旗標後面，不會進到安裝程式裡。

## 安全

- **預設只綁 `127.0.0.1`。** 綁到 `0.0.0.0` 或 Tailscale 位址時，啟動器要求有 api key，否則擋下。
- api key 存在檔案裡，只給目前使用者讀取，啟動時只傳 `--api-key-file <路徑>`，不會出現在設定檔、log
  或子行程的參數列。
- 這是個人工具，不是經過安全審查的產品。把伺服器開給區網或 tailnet 之前，請自己確認風險。

## 建置與測試

只支援 Windows。需要 Rust（開發時用 1.100）。

    cargo test              # 單元測試與整合測試；整合測試會啟動並強制結束假的 basalt 行程
    node tests/ui_lint.js   # 介面的靜態檢查
    cargo build --release

不需要 Tauri CLI。執行環境需要 WebView2（Windows 11 已內建）。

## 授權

MIT，見 [LICENSE](LICENSE)。編進程式的所有 Rust 套件的授權文字在 [THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md)
（安裝程式也會把它裝在程式旁邊；`python tools/gen_licenses.py` 可重新產生）。

相依套件大多是 MIT 或 Apache-2.0；其中四個（`cssparser`、`selectors`、`dtoa-short`、`option-ext`）是
MPL-2.0。**如果你要散布編譯好的 exe**，需要附上相依套件的授權文字（例如用 `cargo about` 產生）。

## 製作過程

純函式模組（設定、key 檔、命令組合、偵測、啟動前檢查、健康檢查、位址函式）與控制視窗的 HTML／CSS／JavaScript 由本機模型
`qwen4-35b-a3b-gsq-rco-iq3_s` 經 [llm-bridge](https://github.com/WayneWu1017/llm-bridge) 寫出，
每一項都由人工審查、重跑測試並用變異測試確認測試不是空轉；行程監管、Tauri 接線與實驗由 Claude 撰寫。實機驗證（真實 Basalt、WebView2 截圖、網路位址）找到並修掉一個狀態視窗留著舊位址的問題，見驗證紀錄。
