# basalt-launcher

> **Unofficial.** This project is not affiliated with, endorsed by, or sponsored by the authors of
> Basalt or Strata. "Basalt" is used only to say which program it launches.

[English README](README.md)

給 [Basalt](https://github.com/jesdga95/basalt)（[Strata](https://github.com/Niko1221/Strata) 的分支、只支援 Blackwell 的本機 LLM 伺服器）用的
Windows 桌面啟動器。一鍵啟動／停止 Basalt，不必記環境變數；連線設定、模型下載與版本管理都在同一個視窗裡。

**非官方專案**，與 Basalt、Strata 的作者無關。

![Basalt 分頁：啟動後直接在視窗裡使用 Basalt 的網頁](docs/images/zh-basalt.png)

## 功能

- 一鍵啟動／停止，啟動前先檢查會讓它失敗的問題
- Basalt 的網頁內嵌在視窗裡，API key 自動帶入
- 設定 host、port、API key、Tailscale，改了就自動儲存
- 模型庫：下載、更新、刪除模型，逐模型設定 context 長度與 KV 格式
- 閒置時釋放顯存，把多段對話快取在 RAM
- 通知 Basalt 新版本與作者新上傳的模型；Basalt 可一鍵更新
- 介面支援繁體中文與 English，可縮到系統匣

## 安裝

需要 Windows、能跑 Basalt 的 NVIDIA Blackwell 顯示卡，以及自行下載的 Basalt。

到 [Releases](../../releases/latest) 下載 `Basalt-Launcher_x.y.z_x64-setup.exe` 後執行。

- 只裝給目前的使用者（`%LOCALAPPDATA%\Basalt Launcher`），**不需要系統管理員權限**；會建立開始功能表與桌面捷徑。
- 安裝程式**沒有簽章**，Windows SmartScreen 可能跳出警告，按「其他資訊」→「仍要執行」。
- 需要 WebView2（Windows 11 內建）；沒有的話安裝程式會自己下載。
- 解除安裝只移除程式本身，設定、log 與 API key 檔留在 `%APPDATA%\basalt-launcher`，要清乾淨請自行刪除。
- 靜默安裝：`setup.exe /S`，可加 `/D=安裝路徑`（必須是最後一個參數）。

啟動器本身不會自動更新，要升級時下載新版安裝檔直接覆蓋安裝，設定會保留。

## 使用

![設定分頁：啟動前檢查、模型狀態、Basalt 資料夾與啟動時載入的模型](docs/images/zh-settings.png)

1. 第一次開啟時，啟動器會在常見位置找 Basalt；找不到或找到好幾個時，用「自動尋找」或「瀏覽…」指定。設定檔的選單只列內容是 Basalt 設定的 `.json`。
2. 「誰可以連線」選：只有這台電腦／同一個網路的所有裝置／我的 Tailscale 裝置。要開給區網或 Tailscale，先按「產生新的 key」。
3. 按「啟動」。啟動前檢查會列出擋住的問題（綁非本機位址卻沒有 key、埠被占用、設定檔指到不存在的模型檔…）與警告（VRAM 已被占用等）。
4. 就緒後在 **Basalt** 分頁使用網頁；**Log** 分頁可看目前或上一次執行的 console 輸出。

要讓模型看圖片，打開「模型行為」裡的「讓模型可以看圖片（vision）」（預設關閉）。啟動器會用 `--vision dynamic` 啟動 Basalt，閒置時不占顯存。它套用到設定檔裡的所有模型，沒有視覺編碼器的模型檔在開啟時會載不起來。Basalt 執行中改這個設定，要重新啟動才會生效。

「記憶體與顯存」區塊（兩項填 0 就是不使用，下次啟動 Basalt 時生效）：

- **閒置自動卸載（分鐘）**：這麼久沒有請求就卸載模型、釋放顯存，下一個請求會自動載回。卸載時 RAM 裡的對話快取也會清掉。
- **對話快取（GB）**：用多少 RAM 保留多段對話，多個 agent 或對話輪流用時，長提示不必重讀。

環境變數、額外參數等少用的選項收在「進階」。新安裝預設關閉視窗時縮到系統匣，可在「視窗」區塊改成直接停止並結束。不管啟動器怎麼結束（包括被強制結束），Basalt 與它的子行程都會一起結束。

## 模型管理

![模型庫：已下載模型的版本狀態、更新與刪除，以及還沒下載的模型](docs/images/zh-library.png)

- **下載**：列出作者在 Hugging Face 上、你還沒下載的 `.basalt` 檔。可以取消和續傳，抓完驗 SHA-256，再加進 Basalt 設定檔（改之前會備份）。下載確認視窗會問模型的 context 長度（預設 131,072，寫進設定檔的值不會超過模型檔支援的上限）。模型庫旁的「下載限速（MB/s）」限制模型下載速度（預設 10，0 = 不限速），下載中也能改；Basalt 本身的更新下載不受限。
- **模型表**：Basalt 就緒時，設定分頁最上面的表格列出 Basalt 知道的模型、它們的設定（context、KV、同時請求；沒設的值標「（預設）」）與「設定」按鈕，按它就是模型庫裡同一個選項對話框。
- **版本檢查與更新**：作者可能用同樣的檔名重傳新版。啟動器下載的檔案會記下 SHA-256，重傳時標「有新版」；其他來源的檔案按「檢查版本」計算一次（每 10 GB 約十幾秒到一分鐘）。按「更新」會先下載並驗證成功才換掉舊檔。
- **刪除**：直接刪掉、**不進資源回收筒**，並把設定檔裡那一項移除（先備份）。同一個模型若有多個硬連結路徑（啟動器更新 Basalt 後常見），確認視窗會列出來並一起刪除，才會真的釋放空間。其他資料夾的設定檔不會修改。
- **啟動時載入**：預設照設定檔的第一個模型，也可以指定別的，或選「先不載入」。
- **設定**：逐模型的 context 長度、KV 格式、同時處理請求數。只列出這個模型檔支援的選項；選「不指定」就用 Basalt 的預設值（context 是 8,192）。寫進 Basalt 設定檔（改之前會備份），下次啟動生效。新下載的模型只有下載時選的 context，其他什麼都沒設，下載後記得看一下。context 愈長、同時請求愈多，占用的顯存愈多。

更新和刪除模型前要先停止 Basalt。

## 更新 Basalt

啟動器會在啟動時、每 24 小時，以及按「檢查更新」時檢查有沒有新版 Basalt。

一鍵更新會下載 Windows zip、驗證 SHA-256、解壓到舊資料夾旁邊的**新資料夾**，把模型（硬連結，不佔額外空間）、`.venv`、設定檔和 bin 裡額外的 DLL 搬過去，讓 `.venv` 的套件跟上新版 Basalt（release 附 `requirements.txt` 就用 pip；沒有的話，`uv.lock` 有變就執行 `uv sync`，找不到 uv 則用 pip 裝 `pyproject.toml` 釘好的版本），然後切換過去。Basalt 0.11 在套件和 `uv.lock` 不符時會拒絕啟動，所以這一步不能少。**舊資料夾保留不動**，要退回只需把資料夾設定改回去。

需要在更新後重做的事（例如重打本機 patch），填在「設定」→「進階」→「更新後指令」，`{dir}` 代表新資料夾。開了 effort_end 但新資料夾沒有 patch 時不會切換。

## 網路與安全

- 啟動器只為了更新檢查、新模型通知和模型下載連到 api.github.com、github.com、huggingface.co（含下載轉址的 CDN），**不送出個人資料**。
- **預設只綁 `127.0.0.1`。** 綁到 `0.0.0.0` 或 Tailscale 位址時必須有 API key。
- API key 存在只有目前使用者能讀的檔案裡，啟動 Basalt 時只傳 `--api-key-file <路徑>`，不會出現在設定檔、log 或行程的參數列。
- Basalt 分頁載入的是 Basalt 自己的網頁，無法呼叫啟動器的指令。
- 本專案未經安全審查。把伺服器開給區網或 tailnet 之前，請自行評估風險。

## 從原始碼建置

只支援 Windows，需要 Rust 1.100 以上。

    cargo build --release   # 產出 target\release\basalt-launcher.exe
    cargo test              # 單元測試與整合測試
    node tests/ui_lint.js   # 介面靜態檢查

UI 行為測試 `tests/ui_behavior.js` 需要 jsdom，執行方式見檔案開頭註解。

打包安裝檔：先 `cargo install tauri-cli --version "^2" --locked`，再 `python tools/build_release.py`（會從執行檔裡的路徑抹掉建置者的使用者名稱），產出在 `target\release\bundle\nsis\`。

## 授權

MIT，見 [LICENSE](LICENSE)。所用 Rust 套件的授權文字在 [THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md)（安裝時也會一併放在程式旁邊）；相依套件多為 MIT 或 Apache-2.0，少數為 MPL-2.0。
