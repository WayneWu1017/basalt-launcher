// Dictionary for the control window (zh-TW / en) and a tiny apply helper. Loaded before app.js;
// nothing here touches the DOM at load time (the lint runs it in a stub sandbox with a window and
// no document), and no markup is ever built: only textContent / title / placeholder / aria-label
// are set from the dictionary.

window.I18N = (function () {
  const dict = {
    "zh-TW": {
      // window / header
      "app.title": "Basalt 啟動器",
      "status.stopped": "已停止",
      "status.starting": "啟動中…",
      "status.ready": "就緒",
      "status.failed": "失敗",
      "btn.start": "啟動",
      "btn.stop": "停止",
      "btn.checkUpdate": "檢查更新",

      // update / news banners
      "btn.update": "更新",
      "btn.cancel": "取消",
      "btn.releaseNotes": "更新說明",
      "update.available": "有新版 {latest}（目前 {current}）",
      "update.running": "更新中…{step}{percent}",
      "update.done": "更新完成",
      "update.restartHint": "，重新啟動後生效",
      "step.download": "下載",
      "step.verify": "驗證",
      "step.extract": "解壓",
      "step.carry": "帶入設定",
      "step.requirements": "安裝套件",
      "step.hook": "更新後指令",
      "news.title": "有新模型",
      "news.repoNew": "新模型：{name}",
      "news.fileNew": "新檔案：{repo}／{file}",
      "news.fileUpdated": "重新上傳：{repo}／{file}",
      "btn.look": "看看",
      "btn.dismiss": "知道了",
      "msg.upToDate": "已是最新版（{current}）",
      "msg.versionUnknown": "讀不到目前的 Basalt 版本，無法判斷有沒有新版。請確認 Basalt 資料夾。",
      "confirm.update": "更新到 {latest}？",
      "confirm.updateText": "新版會放在新的資料夾，模型檔用硬連結帶過去，舊資料夾保留不動。更新完下次啟動 Basalt 才會用新版。",

      // tabs
      "tab.basalt": "Basalt",
      "tab.settings": "設定",
      "tab.log": "Log",

      // embedded Basalt page
      "placeholder.notStarted": "尚未啟動，按上方「啟動」後 Basalt 頁面會出現在這裡。",
      "placeholder.starting": "啟動中…Basalt 頁面會在啟動完成後出現。",
      "placeholder.failed": "啟動失敗，原因見「設定」分頁。",

      // badges
      "badge.effortOn": "effort_end：開",
      "badge.effortOff": "effort_end：關",
      "badge.patchApplied": "已套用 patch",
      "badge.patchMissing": "未套用 patch",
      "badge.patchUnknown": "找不到 service 檔案",

      // section titles
      "section.checks": "啟動前檢查",
      "section.failure": "Basalt 啟動失敗",
      "section.models": "模型",
      "section.location": "位置",
      "section.connection": "連線",
      "section.modelBehaviour": "模型行為",
      "section.memory": "記憶體與顯存",
      "section.window": "視窗",
      "section.advanced": "進階",

      // checks list
      "checks.ok": "✔ 沒有問題",
      "checks.blockPrefix": "✖ 擋住：",
      "checks.warnPrefix": "⚠ 警告：",

      // failure panel
      "failure.noExitCode": "沒有結束碼",
      "failure.exitCode": "結束碼：{code}",

      // models table
      "models.header.name": "模型",
      "models.header.status": "狀態",
      "models.header.settings": "設定",
      "models.settings.context": "context {value}",
      "models.settings.kv": "KV {value}",
      "models.settings.running": "同時請求 {value}",
      "modelStatus.loaded": "已載入",
      "modelStatus.loading": "載入中",
      "modelStatus.unloaded": "未載入",
      "modelStatus.failed": "失敗",
      "modelStatus.unknown": "未知",

      // location
      "row.basaltDir": "Basalt 資料夾",
      "btn.browse": "瀏覽…",
      "btn.detect": "自動尋找",
      "btn.use": "使用",
      "dirStatus.empty": "還沒選擇資料夾，請按「瀏覽…」或「自動尋找」",
      "dirStatus.missing": "✖ 這個資料夾裡沒有 bin\\basalt.exe",
      "dirStatus.found": "✔ 找到 bin\\basalt.exe",
      "dirStatus.notFound": "找不到 Basalt，請按「瀏覽…」選擇資料夾",
      "row.configFile": "設定檔",
      "config.otherOption": "其他檔案…",
      "hint.configFile": "Basalt 資料夾裡的設定檔；只列出內容是 Basalt 設定的 .json",
      "row.startupModel": "啟動時載入",
      "hint.startupModel": "預設載入設定檔的第一個模型。選別的會在 Basalt 就緒後載入；「先不載入」則等第一個請求。",
      "startup.follow": "照設定檔（第一個：{alias}）",
      "startup.none": "先不載入（有請求才載）",
      "startup.missing": "{alias}（設定檔裡沒有）",

      // connection
      "row.host": "誰可以連線",
      "host.local": "只有這台電腦（127.0.0.1）",
      "host.lan": "同一個網路裡的所有裝置（0.0.0.0）",
      "host.custom": "指定位址…",
      "host.tailscale": "我的 Tailscale 裝置（{ipv4}）",
      "hint.host.local": "只有這台電腦上的程式連得到，最安全。",
      "hint.host.lan": "區網裡的所有裝置都連得到，必須設定 API key。",
      "hint.host.custom": "請確認這個位址是這台電腦的網卡；不是本機位址時必須設定 API key。",
      "hint.host.tailscale": "只有你的 Tailscale 網路裡的裝置連得到，必須設定 API key。",
      "row.port": "埠",
      "hint.port": "Basalt 預設是 8080",
      "row.tailscale": "Tailscale",
      "btn.redetect": "重新偵測",
      "tailscale.notInstalled": "Tailscale：未安裝",
      "tailscale.notRunning": "Tailscale：未執行（{status}）",
      "tailscale.running": "Tailscale：已連線，{name}",
      "row.apiKey": "API key",
      "btn.saveKey": "儲存 key",
      "btn.generateKey": "產生新的 key",
      "btn.show": "顯示",
      "btn.hide": "隱藏",
      "btn.copy": "複製",
      "keyState.set": "API key：已設定",
      "keyState.unset": "API key：未設定",
      "keyInput.placeholder": "貼上既有的 key",
      "hint.keyRestart": "新的 key 要重新啟動後才會生效",

      // model behaviour
      "effortEnd.text": "把「推理強度」的指示句放在提示的最後面（effort_end）",
      "hint.effortEnd": "需要有套用 patch 的 Basalt，是否已套用見上方標籤。",
      "vision.text": "讓模型可以看圖片（vision）",
      "hint.vision": "平常不占顯存，讀圖時才暫借。套用到設定檔裡的所有模型。",
      "hint.visionRestart": "重新啟動 Basalt 後才會生效",

      // memory
      "row.idleUnload": "閒置自動卸載（分鐘）",
      "hint.idleUnload": "閒置這麼久就卸載模型、釋放顯存，下一個請求會自動載回。0 = 不卸載。卸載時 RAM 裡的對話快取也會清掉。",
      "row.convCache": "對話快取（GB）",
      "hint.convCache": "保留多段對話在 RAM，輪流使用時不必重讀長提示。0 = Basalt 預設。",

      // window
      "row.closeBehavior": "關閉視窗時",
      "closeBehavior.stop": "停止 Basalt 並結束啟動器",
      "closeBehavior.tray": "縮到系統匣，Basalt 繼續執行",
      "row.minimizeToTray": "最小化時",
      "minimizeToTray.text": "最小化時收到系統匣",
      "hint.minimizeToTray": "最小化後視窗會藏到系統匣，點系統匣圖示可以再叫出來。",
      "row.language": "語言",
      "language.auto": "自動（跟隨 Windows）",
      "language.zhTw": "繁體中文",
      "language.en": "English",

      // log
      "log.previous.text": "看上一次啟動的",
      "log.empty": "還沒有輸出",

      // advanced
      "row.env": "環境變數",
      "btn.add": "新增",
      "env.namePlaceholder": "名稱",
      "env.valuePlaceholder": "值",
      "row.extraArgs": "額外參數",
      "hint.extraArgs": "用 shell 規則切詞：Windows 路徑請寫成雙反斜線（C:\\x\\y）或改用 /，含空白的值要加引號。",
      "row.afterUpdate": "更新後指令",
      "hint.afterUpdate": "每次更新完成後執行一次；{dir} 代表新版資料夾的路徑。",
      "row.allowedHosts": "允許的 Host 名稱",
      "hint.allowedHosts": "只有在沒設 API key 時才有作用；有 key 時 Basalt 不檢查 Host。",
      "row.keyFile": "API key 檔案",

      // messages / states
      "msg.saved": "已自動儲存",
      "msg.notSaved": "未儲存：{reason}",
      "msg.badPort": "未儲存：埠要是 1 到 65535 的整數",
      "msg.badMemory": "未儲存：分鐘要填 0 到 1440 的整數，GB 要填 0 到 1024 的整數",
      "msg.savedKey": "已儲存 key",
      "msg.generatedKey": "已產生新的 key",
      "msg.copied": "已複製",
      "msg.copyFailed": "複製失敗",
      "msg.found": "已找到",
      "msg.autoFound": "已自動找到",
      "msg.confirmed": "已確認",
      "msg.settingsDisabledTitle": "停止後才能修改設定",
      "confirm.generateKeyTitle": "產生新的 key？",
      "confirm.generateKey": "這會取代現有的 key，確定嗎？",

      // model library
      "section.library": "模型庫",
      "btn.refresh": "重新整理",
      "btn.cancelDownload": "取消下載",
      "library.downloaded": "已下載",
      "library.notDownloaded": "還沒下載",
      "library.empty": "沒有",
      "library.new": "新",
      "library.filesCount": "{n} 個檔案",
      "library.free": "磁碟剩餘 {free} GB",
      "library.errors": "清單不完整：{errors}",
      "btn.download": "下載",
      "btn.downloadResume": "續傳",
      "btn.downloadAgain": "重新下載",
      "btn.addToConfig": "加入設定檔",
      "btn.delete": "刪除",
      "btn.updateModel": "更新",
      "btn.checkVersions": "檢查版本",
      "library.current": "最新",
      "library.outdated": "有新版",
      "library.stopFirst": "要先停止 Basalt 才能刪除或更新",
      "msg.stopFirst": "請先停止 Basalt，再刪除或更新模型",
      "msg.deleted": "已刪除 {file}，空出 {size}",
      "confirm.deleteTitle": "刪除 {file}？",
      "confirm.deleteText": "大小 {size}。刪除後不能復原，確定嗎？",
      "confirm.deleteLinks": "這些路徑和它是同一個檔案，會一起刪除：\n{links}\n那些資料夾的設定檔之後還是會列這個模型，但檔案已經不在。",
      "confirm.updateModelTitle": "更新 {file}？",
      "confirm.updateModelText": "大小 {size}。新版會先下載並驗證成功，才會取代舊檔；設定檔裡的設定會保留，其他 Basalt 資料夾裡和它是同一個檔案的硬連結也會改指新版。",
      "confirm.downloadTitle": "下載 {file}？",
      "confirm.downloadText": "大小 {size} GB，磁碟剩餘 {free} GB。下載完會寫進 {config}，改之前先備份。",
      "confirm.downloadTextNoSpace": "大小 {size} GB。下載完會寫進 {config}，改之前先備份。",
      "dl.downloading": "正在下載 {file}：{percent}%（{done}／{total} GB）",
      "dl.verifying": "驗證中 {file}：{percent}%（{done}／{total} GB）",
      "dl.checking": "檢查中 {file}：{percent}%",
      "msg.downloadDone": "{file} 下載完成，已加入設定檔",
      "msg.downloadFailed": "下載失敗：{message}",
      "msg.downloadCancelled": "已取消下載",
      "msg.checkDone": "版本檢查完成",
      "msg.checkFailed": "檢查失敗：{message}",
      "msg.checkCancelled": "已取消版本檢查",
      // per-model options
      "btn.options": "設定",
      "btn.save": "儲存",
      "row.downloadLimit": "下載限速（MB/s）",
      "hint.downloadLimit": "模型下載的速度上限，下載中也能改。0 = 不限速。",
      "confirm.context": "context 長度",
      "msg.badDownloadLimit": "未儲存：限速要填 0 到 {max} 的整數",
      "msg.downloadLimitSaved": "下載限速已設為 {mbps} MB/s",
      "opt.title": "{alias} 的模型設定",
      "opt.context": "context 長度",
      "opt.kv": "KV 格式",
      "opt.running": "同時處理請求",
      "opt.unset": "不指定（{value}）",
      "opt.defaultMark": "（預設）",
      "opt.overridden": "「額外參數」裡的 {flags} 會蓋過這裡的值。",
      "msg.optionsSaved": "已寫入設定檔",
    },
    en: {
      // window / header
      "app.title": "Basalt Launcher",
      "status.stopped": "Stopped",
      "status.starting": "Starting…",
      "status.ready": "Ready",
      "status.failed": "Failed",
      "btn.start": "Start",
      "btn.stop": "Stop",
      "btn.checkUpdate": "Check for updates",

      // update / news banners
      "btn.update": "Update",
      "btn.cancel": "Cancel",
      "btn.releaseNotes": "Release notes",
      "update.available": "New version {latest} (current {current})",
      "update.running": "Updating… {step}{percent}",
      "update.done": "Update finished",
      "update.restartHint": "; it takes effect after a restart",
      "step.download": "downloading",
      "step.verify": "verifying",
      "step.extract": "extracting",
      "step.carry": "carrying over files",
      "step.requirements": "installing packages",
      "step.hook": "after-update command",
      "news.title": "New models available",
      "news.repoNew": "New model: {name}",
      "news.fileNew": "New file: {repo} / {file}",
      "news.fileUpdated": "Re-uploaded: {repo} / {file}",
      "btn.look": "Look",
      "btn.dismiss": "Dismiss",
      "msg.upToDate": "Up to date ({current})",
      "msg.versionUnknown": "Cannot read the current Basalt version, so there is no telling whether a newer one exists. Check the Basalt folder.",
      "confirm.update": "Update to {latest}?",
      "confirm.updateText": "The new version goes into a new folder, models are hard linked, and the old folder is left as it is. Basalt uses the new version from its next start.",

      // tabs
      "tab.basalt": "Basalt",
      "tab.settings": "Settings",
      "tab.log": "Log",

      // embedded Basalt page
      "placeholder.notStarted": "Not started yet. Press “Start” above and the Basalt page will appear here.",
      "placeholder.starting": "Starting… the Basalt page appears once it is ready.",
      "placeholder.failed": "Start failed; see the “Settings” tab for the reason.",

      // badges
      "badge.effortOn": "effort_end: on",
      "badge.effortOff": "effort_end: off",
      "badge.patchApplied": "Patch applied",
      "badge.patchMissing": "Patch not applied",
      "badge.patchUnknown": "service file not found",

      // section titles
      "section.checks": "Pre-flight checks",
      "section.failure": "Basalt failed to start",
      "section.models": "Models",
      "section.location": "Location",
      "section.connection": "Connection",
      "section.modelBehaviour": "Model behaviour",
      "section.memory": "Memory and VRAM",
      "section.window": "Window",
      "section.advanced": "Advanced",

      // checks list
      "checks.ok": "✔ No problems",
      "checks.blockPrefix": "✖ Blocked: ",
      "checks.warnPrefix": "⚠ Warning: ",

      // failure panel
      "failure.noExitCode": "No exit code",
      "failure.exitCode": "Exit code: {code}",

      // models table
      "models.header.name": "Model",
      "models.header.status": "Status",
      "models.header.settings": "Settings",
      "models.settings.context": "context {value}",
      "models.settings.kv": "KV {value}",
      "models.settings.running": "requests at once {value}",
      "modelStatus.loaded": "Loaded",
      "modelStatus.loading": "Loading",
      "modelStatus.unloaded": "Not loaded",
      "modelStatus.failed": "Failed",
      "modelStatus.unknown": "Unknown",

      // location
      "row.basaltDir": "Basalt folder",
      "btn.browse": "Browse…",
      "btn.detect": "Detect",
      "btn.use": "Use",
      "dirStatus.empty": "No folder picked yet. Use “Browse…” or “Detect”.",
      "dirStatus.missing": "✖ No bin\\basalt.exe in this folder",
      "dirStatus.found": "✔ Found bin\\basalt.exe",
      "dirStatus.notFound": "Basalt not found. Use “Browse…” to pick a folder.",
      "row.configFile": "Config file",
      "config.otherOption": "Other file…",
      "hint.configFile": "A config file in the Basalt folder; only .json files whose content is Basalt settings are listed.",
      "row.startupModel": "Load on startup",
      "hint.startupModel": "By default the first model in the config is loaded. Another one is loaded once Basalt is ready; \"load nothing\" waits for the first request.",
      "startup.follow": "Follow the config (first: {alias})",
      "startup.none": "Load nothing (on the first request)",
      "startup.missing": "{alias} (not in the config)",

      // connection
      "row.host": "Who can connect",
      "host.local": "This computer only (127.0.0.1)",
      "host.lan": "All devices on this network (0.0.0.0)",
      "host.custom": "Custom address…",
      "host.tailscale": "My Tailscale device ({ipv4})",
      "hint.host.local": "Only programs on this computer can connect; the safest option.",
      "hint.host.lan": "Every device on the network can connect; an API key is required.",
      "hint.host.custom": "Make sure this address belongs to this computer; a non-local address requires an API key.",
      "hint.host.tailscale": "Only devices on your Tailscale network can connect; an API key is required.",
      "row.port": "Port",
      "hint.port": "Basalt defaults to 8080",
      "row.tailscale": "Tailscale",
      "btn.redetect": "Detect again",
      "tailscale.notInstalled": "Tailscale: not installed",
      "tailscale.notRunning": "Tailscale: not running ({status})",
      "tailscale.running": "Tailscale: connected, {name}",
      "row.apiKey": "API key",
      "btn.saveKey": "Save key",
      "btn.generateKey": "Generate new key",
      "btn.show": "Show",
      "btn.hide": "Hide",
      "btn.copy": "Copy",
      "keyState.set": "API key: set",
      "keyState.unset": "API key: not set",
      "keyInput.placeholder": "Paste an existing key",
      "hint.keyRestart": "A new key takes effect after restarting.",

      // model behaviour
      "effortEnd.text": "Put the “reasoning effort” sentence at the end of the prompt (effort_end)",
      "hint.effortEnd": "Needs a Basalt with the patch applied; see the badge above.",
      "vision.text": "Let models read images (vision)",
      "hint.vision": "Takes no VRAM at rest and borrows some only while reading an image. Applies to every model in the config.",
      "hint.visionRestart": "Takes effect after restarting Basalt.",

      // memory
      "row.idleUnload": "Idle unload (minutes)",
      "hint.idleUnload": "Unload the model after this long idle to free VRAM; the next request loads it again. 0 = never. Unloading also drops the conversations cached in RAM.",
      "row.convCache": "Conversation cache (GB)",
      "hint.convCache": "Keep several conversations in RAM so long prompts are not read again. 0 = Basalt's default.",

      // window
      "row.closeBehavior": "When the window is closed",
      "closeBehavior.stop": "Stop Basalt and quit the launcher",
      "closeBehavior.tray": "Hide in the tray and keep Basalt running",
      "row.minimizeToTray": "When minimised",
      "minimizeToTray.text": "Hide in the tray when minimised",
      "hint.minimizeToTray": "The window goes to the tray; click the tray icon to bring it back.",
      "row.language": "Language",
      "language.auto": "Automatic (follow Windows)",
      "language.zhTw": "繁體中文",
      "language.en": "English",

      // log
      "log.previous.text": "Show the previous run",
      "log.empty": "No output yet",

      // advanced
      "row.env": "Environment variables",
      "btn.add": "Add",
      "env.namePlaceholder": "Name",
      "env.valuePlaceholder": "Value",
      "row.extraArgs": "Extra arguments",
      "hint.extraArgs": "Split by shell rules: write Windows paths with double backslashes (C:\\x\\y) or use /, and quote values that contain spaces.",
      "row.afterUpdate": "After-update command",
      "hint.afterUpdate": "Run once after every update; {dir} is the path of the new folder.",
      "row.allowedHosts": "Allowed Host names",
      "hint.allowedHosts": "Only matters when no API key is set; with a key Basalt does not check Host.",
      "row.keyFile": "API key file",

      // messages / states
      "msg.saved": "Saved automatically",
      "msg.notSaved": "Not saved: {reason}",
      "msg.badPort": "Not saved: the port must be a whole number from 1 to 65535",
      "msg.badMemory": "Not saved: minutes must be a whole number from 0 to 1440, GB from 0 to 1024",
      "msg.savedKey": "Key saved",
      "msg.generatedKey": "New key generated",
      "msg.copied": "Copied",
      "msg.copyFailed": "Copy failed",
      "msg.found": "Found",
      "msg.autoFound": "Found automatically",
      "msg.confirmed": "Confirmed",
      "msg.settingsDisabledTitle": "Settings can only be changed while stopped",
      "confirm.generateKeyTitle": "Generate a new key?",
      "confirm.generateKey": "This replaces the existing key. Are you sure?",

      // model library
      "section.library": "Model library",
      "btn.refresh": "Refresh",
      "btn.cancelDownload": "Cancel download",
      "library.downloaded": "Downloaded",
      "library.notDownloaded": "Not downloaded yet",
      "library.empty": "None",
      "library.new": "New",
      "library.filesCount": "{n} file(s)",
      "library.free": "{free} GB free on disk",
      "library.errors": "The list is incomplete: {errors}",
      "btn.download": "Download",
      "btn.downloadResume": "Resume",
      "btn.downloadAgain": "Download again",
      "btn.addToConfig": "Add to config",
      "btn.delete": "Delete",
      "btn.updateModel": "Update",
      "btn.checkVersions": "Check versions",
      "library.current": "Current",
      "library.outdated": "New version",
      "library.stopFirst": "Stop Basalt first before deleting or updating",
      "msg.stopFirst": "Stop Basalt first, then delete or update the model",
      "msg.deleted": "Deleted {file}, freed {size}",
      "confirm.deleteTitle": "Delete {file}?",
      "confirm.deleteText": "Size {size}. This cannot be undone. Are you sure?",
      "confirm.deleteLinks": "These paths are the same file and are deleted too:\n{links}\nThe config files in those folders will still list the model, but the file is gone.",
      "confirm.updateModelTitle": "Update {file}?",
      "confirm.updateModelText": "Size {size}. The new version is downloaded and verified first, and only then replaces the old one. The settings in the config are kept, and hard links of the same file in other Basalt folders also get the new file.",
      "confirm.downloadTitle": "Download {file}?",
      "confirm.downloadText": "Size {size} GB, {free} GB free on disk. When it finishes it is written into {config}; a backup is made first.",
      "confirm.downloadTextNoSpace": "Size {size} GB. When it finishes it is written into {config}; a backup is made first.",
      "dl.downloading": "Downloading {file}: {percent}% ({done} / {total} GB)",
      "dl.verifying": "Verifying {file}: {percent}% ({done} / {total} GB)",
      "dl.checking": "Checking {file}: {percent}%",
      "msg.downloadDone": "{file} downloaded and added to the config",
      "msg.downloadFailed": "Download failed: {message}",
      "msg.downloadCancelled": "Download cancelled",
      "msg.checkDone": "Version check finished",
      "msg.checkFailed": "Check failed: {message}",
      "msg.checkCancelled": "Version check cancelled",
      // per-model options
      "btn.options": "Options",
      "btn.save": "Save",
      "row.downloadLimit": "Download speed limit (MB/s)",
      "hint.downloadLimit": "The speed limit for model downloads; it can be changed while a download runs. 0 = no limit.",
      "confirm.context": "Context length",
      "msg.badDownloadLimit": "Not sent: the limit must be a whole number from 0 to {max}",
      "msg.downloadLimitSaved": "Download speed limit set to {mbps} MB/s",
      "opt.title": "Options for {alias}",
      "opt.context": "Context length",
      "opt.kv": "KV format",
      "opt.running": "Requests at once",
      "opt.unset": "Not set ({value})",
      "opt.defaultMark": " (default)",
      "opt.overridden": "{flags} in the extra arguments overrides these values.",
      "msg.optionsSaved": "Saved to the config file",
    },
  };

  let lang = "zh-TW";

  // Replace every {name} placeholder in text from params; missing params leave the text alone.
  function fill(text, params) {
    if (!params) return text;
    return text.replace(/\{(\w+)\}/g, (whole, name) =>
      params[name] !== undefined ? String(params[name]) : whole);
  }

  function t(key, params) {
    const table = dict[lang] || dict["zh-TW"];
    let text = table[key];
    if (text === undefined) text = dict["zh-TW"][key];
    if (text === undefined) text = key;
    return fill(text, params);
  }

  // Apply the dictionary to elements marked with data-i18n / data-i18n-title /
  // data-i18n-placeholder / data-i18n-aria, plus <html lang> and document.title.
  function apply(root) {
    const doc = root && root.querySelectorAll ? root : document;
    for (const el of doc.querySelectorAll("[data-i18n]")) {
      el.textContent = t(el.getAttribute("data-i18n"));
    }
    for (const el of doc.querySelectorAll("[data-i18n-title]")) {
      el.setAttribute("title", t(el.getAttribute("data-i18n-title")));
    }
    for (const el of doc.querySelectorAll("[data-i18n-placeholder]")) {
      el.setAttribute("placeholder", t(el.getAttribute("data-i18n-placeholder")));
    }
    for (const el of doc.querySelectorAll("[data-i18n-aria]")) {
      el.setAttribute("aria-label", t(el.getAttribute("data-i18n-aria")));
    }
    if (typeof document !== "undefined" && document.documentElement) {
      document.documentElement.lang = lang === "en" ? "en" : "zh-Hant-TW";
      document.title = t("app.title");
    }
  }

  function setLang(l) {
    if (l !== "zh-TW" && l !== "en") return;
    lang = l;
    if (typeof document !== "undefined" && document) apply();
  }

  return { dict, t, apply, setLang, get lang() { return lang; } };
})();