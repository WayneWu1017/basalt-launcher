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
4. 就緒後 Basalt 的網頁會出現在第一個分頁（Basalt），key 已經自動帶進去，不必再輸入。第二個分頁是設定，第三個分頁是 Basalt 的 console 輸出（也可以看上一次執行時的 log）。
5. 新安裝預設是關閉視窗時縮到系統匣，從系統匣選單結束時也會停止 Basalt。「視窗」區塊的設定仍然可以改成關閉視窗時直接結束。既有的設定會保留原本的選擇。
   不管怎麼結束（包括被強制結束），`basalt.exe` 與它的子行程都會一起消失（Windows Job Object）。

這是 0.1 版。在開發用的那台電腦上對真實的 Basalt 測過；另一台電腦、tailnet 連線等項目還沒測，見
[`docs/verification.md`](docs/verification.md)。

設計與實作計畫在 [`docs/superpowers/`](docs/superpowers/)，開工前做的實驗與實測結果在
[`docs/spikes.md`](docs/spikes.md)（例如：Basalt 對任何綁定失敗都只說 `port N is in use`；有 api key 時
Basalt 不做 Host／Origin 檢查）。

## 更新

啟動器會在啟動時、每 24 小時、以及按「檢查更新」按鈕時檢查 GitHub 有沒有更新的 Basalt 版本；有新版時會顯示通知。

一鍵更新會下載 Windows zip、驗證 SHA-256、解壓到舊資料夾旁邊的**新資料夾**，把使用者檔案搬過去（模型檔案用 hard link、`.venv`、設定檔、bin 裡額外的 DLL），如果 requirements.txt 有變就跑 pip install，跑完可選的更新後指令（`{dir}` 是新資料夾的路徑），然後切換過去。**舊資料夾完全不動**，所以可以把資料夾設定改回舊的。如果開了 effort_end 但新資料夾裡沒有 patch，就不會切換。

「更新後指令」在「設定」→「進階」裡（例如重打本機 patch）。更新完的新版要**下次啟動 Basalt** 才會用到。

## 新模型通知

啟動器會檢查作者有沒有在 Hugging Face 上新傳模型 repo，以及你的設定檔用到的 repo 裡有沒有新增或重傳的 `.basalt` 檔案。第一次檢查只記錄現在已有的內容；之後如果有新的，會顯示通知。**不會下載任何東西**。

## 啟動時載入的模型

設定分頁的「啟動時載入」預設是照設定檔（第一個）。選別的模型時，啟動器用 `--lazy` 啟動，就緒後請 Basalt 載入它；也可以選「先不載入」。設定檔的順序不會被改。

## 模型庫

設定分頁下方列出作者在 Hugging Face 上、你還沒下載的 `.basalt` 檔。按「下載」才會抓：可以取消和續傳，抓完驗 SHA-256，再在 Basalt 設定檔的 `models[]` 加一筆（改之前先備份成 `*.bak-launcher-*`），下次啟動 Basalt 生效。

### 版本檢查與更新

作者可能用同樣的檔名重傳新版。啟動器下載的檔案會記下 SHA-256，作者一重傳就標「有新版」；其他來源的檔案按「檢查版本」算一次（每 10 GB 約十幾秒到一分鐘），結果記在啟動器的 `hashes.json`，檔案沒變就不用再算。按「更新」會先把新版下載並驗證成功才換掉舊檔，設定檔裡那一項的內容不變。

### 刪除模型

「刪除」是直接刪掉、**不進資源回收筒**，並把設定檔裡那一項移除（先備份）。啟動器更新 Basalt 時，`models` 是用硬連結搬到新資料夾，所以同一個模型常常有好幾個路徑：刪除會把它們一起刪掉（確認視窗會列出來），更新則讓它們都改指新版。其他資料夾的設定檔不會被修改。

刪除和更新都要先停止 Basalt。

## 網路連線

啟動器會連到 api.github.com、github.com 和 huggingface.co（下載時含它轉址的 CDN）來做更新檢查、新模型通知和模型下載。**不會送出任何個人資料**。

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

UI 行為測試（tests/ui_behavior.js）需要 jsdom，但它不是專案相依套件；怎麼跑請看檔案開頭的註解。

不需要 Tauri CLI。執行環境需要 WebView2（Windows 11 已內建）。

## 授權

MIT，見 [LICENSE](LICENSE)。編進程式的所有 Rust 套件的授權文字在 [THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md)
（安裝程式也會把它裝在程式旁邊；`python tools/gen_licenses.py` 可重新產生）。

相依套件大多是 MIT 或 Apache-2.0；其中四個（`cssparser`、`selectors`、`dtoa-short`、`option-ext`）是
MPL-2.0。**如果你要散布編譯好的 exe**，需要附上相依套件的授權文字（例如用 `cargo about` 產生）。

## 製作過程

純函式模組（設定、key 檔、命令組合、偵測、啟動前檢查、健康檢查、位址函式）與主視窗的 HTML／CSS／JavaScript 由本機模型
`qwen4-35b-a3b-gsq-rco-iq3_s` 經 [llm-bridge](https://github.com/WayneWu1017/llm-bridge) 寫出，
每一項都由人工審查、重跑測試並用變異測試確認測試不是空轉；行程監管、Tauri 接線與實驗由 Claude 撰寫。實機驗證（真實 Basalt、WebView2 截圖、網路位址）找到並修掉一個狀態視窗留著舊位址的問題，見驗證紀錄。
單一視窗、log、更新與新模型通知這一輪，大部分由本機模型 `Qwen4-35B-A3B-NVFP4`（跑在 Basalt 上）寫出，Claude 寫任務、審查、補修並做實機驗證。
