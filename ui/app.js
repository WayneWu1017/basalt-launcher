// Basalt Launcher control window logic. Talks to the Rust side through
// window.__TAURI__.core.invoke. All backend text reaches the page only via
// textContent / .value; elements are built with document.createElement.

const byId = (id) => document.getElementById(id);

const state = {
  statusPollPending: false,
  lastStateName: null,      // last polled state name ("Stopped"/"Starting"/"Ready"/"Failed")
  hasStartedThisSession: false, // true after a start in this page session, until next stop
  autoOpenedStatus: false,  // open_status already called for the current start
  toggleBusy: false,
  tailscaleRunningIpv4: null,
  keyPresent: false,
  keyRevealed: false,
  checkTimer: null,
  messageTimer: null,
  configNameTimer: null,
  dirInputTimer: null,
};

function invoke(name, args) {
  return window.__TAURI__.core.invoke(name, args);
}

// Call a command; on rejection show the plain string message in #message (red).
async function call(name, args) {
  try {
    return { ok: true, value: await invoke(name, args) };
  } catch (e) {
    const text = typeof e === "string" ? e : String(e);
    showMessage(text, true);
    return { ok: false, error: text };
  }
}

function showMessage(text, isError) {
  const el = byId("message");
  el.textContent = text;
  el.classList.toggle("error", Boolean(isError));
  if (state.messageTimer !== null) {
    clearTimeout(state.messageTimer);
    state.messageTimer = null;
  }
  if (text !== "" && !isError) {
    state.messageTimer = setTimeout(() => {
      el.textContent = "";
      el.classList.remove("error");
    }, 2000);
  }
}

// ---- state name helpers ----

function stateNameOf(status) {
  if (status && status.state && typeof status.state === "object") return "Failed";
  return status.state;
}

// ---- rendering ----

function renderStatus(status) {
  const name = stateNameOf(status);
  const dot = byId("statusDot");
  const text = byId("statusText");
  const toggle = byId("toggleBtn");
  const openBtn = byId("openStatusBtn");
  const viewUrl = byId("viewUrl");

  dot.className = "dot";
  if (name === "Starting") {
    dot.classList.add("dot-starting");
    text.textContent = "啟動中…";
    toggle.textContent = "停止";
    toggle.classList.add("stop");
    viewUrl.textContent = "";
  } else if (name === "Ready") {
    dot.classList.add("dot-ready");
    text.textContent = "就緒";
    toggle.textContent = "停止";
    toggle.classList.add("stop");
    viewUrl.textContent = status.view_url || "";
  } else if (name === "Failed") {
    dot.classList.add("dot-failed");
    text.textContent = "失敗";
    toggle.textContent = "啟動";
    toggle.classList.remove("stop");
    viewUrl.textContent = "";
  } else {
    dot.classList.add("dot-stopped");
    text.textContent = "已停止";
    toggle.textContent = "啟動";
    toggle.classList.remove("stop");
    viewUrl.textContent = "";
  }
  openBtn.disabled = name !== "Ready";

  // badges
  const effortBadge = byId("effortBadge");
  effortBadge.textContent = status.effort_end_on ? "effort_end：開" : "effort_end：關";
  effortBadge.classList.toggle("on", Boolean(status.effort_end_on));
  const patch = byId("patchBadge");
  if (status.patch_present === true) patch.textContent = "已套用 patch";
  else if (status.patch_present === false) patch.textContent = "未套用 patch";
  else patch.textContent = "找不到 service.py";

  renderFailure(status);
  renderModels(status);
  setSettingsEnabled(name !== "Starting" && name !== "Ready");
}

function renderFailure(status) {
  const panel = byId("failurePanel");
  const failed = stateNameOf(status) === "Failed";
  panel.hidden = !failed;
  if (!failed) return;
  const info = status.state && status.state.Failed ? status.state.Failed : {};
  byId("failureCode").textContent =
    info.exit_code === null || info.exit_code === undefined
      ? "沒有結束碼"
      : "結束碼：" + info.exit_code;
  const lines = Array.isArray(info.last_lines) ? info.last_lines : [];
  byId("failureLines").textContent = lines.join("\n");
}

const MODEL_STATUS_LABELS = {
  loaded: "已載入",
  loading: "載入中",
  unloaded: "未載入",
  failed: "失敗",
};

function renderModels(status) {
  const section = byId("modelsSection");
  const ready = stateNameOf(status) === "Ready";
  section.hidden = !ready;
  const body = byId("modelsBody");
  while (body.firstChild) body.removeChild(body.firstChild);
  if (!ready) return;
  const models = Array.isArray(status.models) ? status.models : [];
  for (const model of models) {
    const tr = document.createElement("tr");
    const tdId = document.createElement("td");
    tdId.textContent = model.id;
    const tdStatus = document.createElement("td");
    const pill = document.createElement("span");
    pill.className = "pill";
    if (model.status === "loaded") pill.classList.add("pill-loaded");
    else if (model.status === "loading") pill.classList.add("pill-loading");
    else if (model.status === "failed") pill.classList.add("pill-failed");
    pill.textContent = MODEL_STATUS_LABELS[model.status] || model.status || "未知";
    tdStatus.appendChild(pill);
    tr.appendChild(tdId);
    tr.appendChild(tdStatus);
    body.appendChild(tr);
  }
}

function renderChecks(findings) {
  const list = byId("checksList");
  while (list.firstChild) list.removeChild(list.firstChild);
  if (!Array.isArray(findings) || findings.length === 0) {
    const li = document.createElement("li");
    li.className = "ok";
    li.textContent = "✔ 沒有問題";
    list.appendChild(li);
    return;
  }
  for (const f of findings) {
    const li = document.createElement("li");
    if (f.severity === "Block") {
      li.className = "block";
      li.textContent = "✖ 擋住：" + f.message;
    } else {
      li.className = "warn";
      li.textContent = "⚠ 警告：" + f.message;
    }
    list.appendChild(li);
  }
}

function setSettingsEnabled(enabled) {
  const inputs = byId("settingsCard").querySelectorAll("input, select, textarea, button");
  for (const el of inputs) el.disabled = !enabled;
  const card = byId("settingsCard");
  card.title = enabled ? "" : "停止後才能修改設定";
  settingsDisabled = !enabled;
  byId("keyRestartNote").hidden = enabled;
}

// ---- settings form ----

function fillSettingsForm(settings) {
  byId("basaltDir").value = settings.basalt_dir;
  byId("configFile").value = settings.config_file;
  byId("port").value = settings.port;
  byId("allowedHosts").value = (settings.allowed_hosts || []).join("\n");
  byId("effortEnd").checked = Boolean(settings.effort_end);
  byId("extraArgs").value = settings.extra_args;
  byId("closeBehavior").value = settings.close_stops_basalt ? "stop" : "tray";
  byId("keyFile").value = settings.key_file;

  // The config select always starts from the saved file; the folder's list
  // replaces it as soon as it arrives.
  rebuildConfigSelect([settings.config_file], settings.config_file);

  const select = byId("hostSelect");
  const custom = byId("hostCustom");
  let matched = false;
  for (const option of select.options) {
    if (option.value === settings.host) {
      matched = true;
      break;
    }
  }
  if (matched) {
    select.value = settings.host;
  } else {
    select.value = "custom";
    custom.value = settings.host;
  }
  custom.hidden = select.value !== "custom";
  updateHostHint();

  const rows = byId("envRows");
  while (rows.firstChild) rows.removeChild(rows.firstChild);
  for (const entry of settings.env || []) addEnvRow(entry.name, entry.value);

  // 進階 is opened automatically when something inside it is in use.
  const hasAdvanced = (settings.env || []).some((e) => e.name !== "" || e.value !== "")
    || (settings.extra_args || "").trim() !== ""
    || (settings.allowed_hosts || []).length > 0;
  byId("advanced").open = hasAdvanced;
}

function gatherSettings() {
  const portNumber = Number(byId("port").value);
  let host = byId("hostSelect").value;
  if (host === "custom") host = byId("hostCustom").value.trim();

  let configFile = byId("configSelect").value;
  if (configFile === "__other__") configFile = byId("configFile").value.trim();

  const allowedHosts = byId("allowedHosts").value
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line !== "");

  const env = [];
  for (const row of byId("envRows").children) {
    const name = row.querySelector(".envName").value.trim();
    const value = row.querySelector(".envValue").value;
    if (name === "" && value === "") continue;
    env.push({ name, value });
  }

  return {
    basalt_dir: byId("basaltDir").value.trim(),
    config_file: configFile,
    host,
    port: Number.isInteger(portNumber) ? portNumber : 0,
    allowed_hosts: allowedHosts,
    env,
    effort_end: byId("effortEnd").checked,
    extra_args: byId("extraArgs").value.trim(),
    close_stops_basalt: byId("closeBehavior").value !== "tray",
    key_file: byId("keyFile").value.trim(),
  };
}

// ---- config file list ----

// Rebuild #configSelect from the file names found in the Basalt folder and
// pick the saved one (or a sensible fallback).
function rebuildConfigSelect(names, saved) {
  const select = byId("configSelect");
  const other = byId("configFile");
  const previous = select.value;
  while (select.firstChild) select.removeChild(select.firstChild);
  for (const name of names) {
    const option = document.createElement("option");
    option.value = name;
    option.textContent = name;
    select.appendChild(option);
  }
  const otherOption = document.createElement("option");
  otherOption.value = "__other__";
  otherOption.textContent = "其他檔案…";
  select.appendChild(otherOption);

  let chosen;
  if (names.includes(saved)) {
    chosen = saved;
  } else if (names.length === 0) {
    chosen = "__other__";
  } else if (previous !== "" && previous !== "__other__" && names.includes(previous)) {
    // Keep the user's current pick when the saved file is gone from the list.
    chosen = previous;
  } else if (names.includes("basalt_config.json")) {
    chosen = "basalt_config.json";
  } else {
    chosen = names[0];
  }
  select.value = chosen;
  other.hidden = chosen !== "__other__";
  if (chosen === "__other__") other.value = saved || "";
}

async function refreshConfigList() {
  const dir = byId("basaltDir").value.trim();
  const saved = byId("configFile").value.trim();
  const res = await call("list_configs", { dir });
  if (!res.ok) return;
  const names = Array.isArray(res.value) ? res.value : [];
  rebuildConfigSelect(names, saved);
}

function scheduleConfigList(immediate) {
  if (state.configNameTimer !== null) {
    clearTimeout(state.configNameTimer);
    state.configNameTimer = null;
  }
  if (immediate) {
    refreshConfigList();
    return;
  }
  state.configNameTimer = setTimeout(() => {
    state.configNameTimer = null;
    refreshConfigList();
  }, 500);
}

// ---- Basalt folder ----

function setDirStatus(text, kind) {
  const el = byId("dirStatus");
  el.textContent = text;
  el.className = "line" + (kind ? " " + kind : "");
}

// Follow the checks list: a missing_basalt finding means the ✖ line.
function renderDirStatus(findings) {
  const dir = byId("basaltDir").value.trim();
  const missing = Array.isArray(findings)
    && findings.some((f) => f && f.code === "missing_basalt");
  if (dir === "") {
    // Nothing chosen yet: say so, rather than blaming a folder that was never picked.
    setDirStatus("還沒選擇資料夾，請按「瀏覽…」或「自動尋找」", "");
  } else if (missing) {
    setDirStatus("✖ 這個資料夾裡沒有 bin\\basalt.exe", "err");
  } else {
    setDirStatus("✔ 找到 bin\\basalt.exe", "ok");
  }
}

function renderDirCandidates(paths) {
  const list = byId("dirCandidates");
  while (list.firstChild) list.removeChild(list.firstChild);
  for (const path of Array.isArray(paths) ? paths : []) {
    const li = document.createElement("li");
    const span = document.createElement("span");
    span.className = "candidatePath";
    span.textContent = path;
    const useBtn = document.createElement("button");
    useBtn.type = "button";
    useBtn.className = "secondary";
    useBtn.textContent = "使用";
    useBtn.addEventListener("click", () => useCandidate(path));
    li.appendChild(span);
    li.appendChild(useBtn);
    list.appendChild(li);
  }
  list.hidden = list.childElementCount === 0;
  setSettingsEnabled(state.lastStateName !== "Starting" && state.lastStateName !== "Ready");
}

function useCandidate(path) {
  byId("basaltDir").value = path;
  renderDirCandidates([]);
  refreshConfigList();
  scheduleChecks();
}

async function detectDir(onDemand) {
  const res = await call("detect_basalt");
  if (!res.ok) return;
  const paths = Array.isArray(res.value) ? res.value : [];
  const current = byId("basaltDir").value.trim();
  if (paths.length === 1) {
    if (current === paths[0]) {
      showMessage("已確認", false);
      return;
    }
    byId("basaltDir").value = paths[0];
    renderDirCandidates([]);
    setDirStatus("", "");
    refreshConfigList();
    if (onDemand) {
      showMessage("已找到", false);
    } else {
      showMessage("已自動找到", false);
    }
    scheduleChecks();
    return;
  }
  if (paths.length === 0) {
    renderDirCandidates([]);
    setDirStatus("找不到 Basalt，請按「瀏覽…」選擇資料夾", "warn");
    return;
  }
  renderDirCandidates(paths);
}

async function browseDir() {
  const res = await call("pick_folder", { start: byId("basaltDir").value.trim() });
  if (!res.ok || res.value === null || res.value === undefined) return;
  byId("basaltDir").value = res.value;
  renderDirCandidates([]);
  setDirStatus("", "");
  refreshConfigList();
  scheduleChecks();
}

// ---- who can connect ----

const HOST_HINTS = {
  "127.0.0.1": "只有這台電腦上的程式連得到，最安全。",
  "0.0.0.0": "區網裡的所有裝置都連得到，必須設定 API key。",
  custom: "請確認這個位址是這台電腦的網卡；不是本機位址時必須設定 API key。",
};

function updateHostHint() {
  const value = byId("hostSelect").value;
  const hint = value !== "" && HOST_HINTS[value] !== undefined
    ? HOST_HINTS[value]
    : "只有你的 Tailscale 網路裡的裝置連得到，必須設定 API key。";
  byId("hostHint").textContent = hint;
}

// ---- auto save state line ----

function showSaveState(error) {
  const el = byId("saveState");
  el.textContent = error || "已自動儲存";
  el.classList.toggle("error", Boolean(error));
}

function addEnvRow(name, value) {
  const row = document.createElement("div");
  row.className = "envRow";
  const nameInput = document.createElement("input");
  nameInput.type = "text";
  nameInput.className = "envName";
  nameInput.placeholder = "名稱";
  nameInput.value = name || "";
  const valueInput = document.createElement("input");
  valueInput.type = "text";
  valueInput.className = "envValue";
  valueInput.placeholder = "值";
  valueInput.value = value || "";
  const removeBtn = document.createElement("button");
  removeBtn.type = "button";
  removeBtn.className = "removeBtn";
  removeBtn.textContent = "✕";
  removeBtn.addEventListener("click", () => {
    if (row.parentNode) row.parentNode.removeChild(row);
    // Refresh the disabled state of the remaining rows and re-check.
    for (const r of byId("envRows").children) applySettingsDisabledState(r);
    scheduleChecks();
  });
  row.appendChild(nameInput);
  row.appendChild(valueInput);
  row.appendChild(removeBtn);
  byId("envRows").appendChild(row);
  applySettingsDisabledState(row);
}

// ---- settings disabled state ----

let settingsDisabled = false;

function applySettingsDisabledState(row) {
  for (const el of row.querySelectorAll("input, button")) el.disabled = settingsDisabled;
}

// ---- Tailscale ----

function renderTailscale(result) {
  const note = byId("tailscaleNote");
  const select = byId("hostSelect");
  // Remove a previously added Tailscale option.
  for (const option of [...select.options]) {
    if (option.dataset.tailscale === "1") select.removeChild(option);
  }
  state.tailscaleRunningIpv4 = null;

  if (result === "NotInstalled") {
    note.textContent = "Tailscale：未安裝";
  } else if (result && result.NotRunning !== undefined) {
    note.textContent = "Tailscale：未執行（" + result.NotRunning + "）";
  } else if (result && result.Running) {
    const { ipv4, dns_name } = result.Running;
    note.textContent = "Tailscale：已連線，" + dns_name;
    const option = document.createElement("option");
    option.value = ipv4;
    option.textContent = "我的 Tailscale 裝置（" + ipv4 + "）";
    option.dataset.tailscale = "1";
    // Insert it before 指定位址…, keep the current selection.
    const current = select.value;
    select.insertBefore(option, select.lastElementChild);
    select.value = current;
    state.tailscaleRunningIpv4 = ipv4;
  }
}

async function detectTailscale() {
  const res = await call("detect_tailscale");
  if (res.ok) renderTailscale(res.value);
}

// ---- key card ----

function renderKeyStatus(keyStatus) {
  state.keyPresent = Boolean(keyStatus && keyStatus.present);
  byId("keyState").textContent = state.keyPresent ? "API key：已設定" : "API key：未設定";
}

function clearKeyInput() {
  const input = byId("keyInput");
  input.value = "";
  input.type = "password";
  state.keyRevealed = false;
  byId("revealKeyBtn").textContent = "顯示";
}

// ---- checks (debounced auto re-run) ----

async function runChecks(saveFirst) {
  if (saveFirst) {
    // A rejected save is reported next to the settings (#saveState), not in the header, and the
    // checks list stays as it was. The port is checked here first so the user gets a plain sentence
    // instead of the backend's type error for a number that does not fit.
    const port = Number(byId("port").value);
    if (byId("port").value.trim() === "" || !Number.isInteger(port) || port < 1 || port > 65535) {
      showSaveState("未儲存：埠要是 1 到 65535 的整數");
      return;
    }
    try {
      await invoke("save_settings", { settings: gatherSettings() });
    } catch (e) {
      showSaveState("未儲存：" + (typeof e === "string" ? e : String(e)));
      return;
    }
    showSaveState("");
  }
  const res = await call("run_checks");
  if (res.ok) {
    renderChecks(res.value);
    renderDirStatus(res.value);
  }
}

// Save-then-check after a settings change: the save error lands in #saveState.
function saveSettingsChanged() {
  runChecks(true).catch((e) => {
    showSaveState(typeof e === "string" ? e : String(e));
  });
}

function scheduleChecks() {
  if (state.checkTimer !== null) clearTimeout(state.checkTimer);
  state.checkTimer = setTimeout(() => {
    state.checkTimer = null;
    saveSettingsChanged();
  }, 700);
}

// ---- polling ----

async function pollStatus() {
  if (state.statusPollPending) return;
  state.statusPollPending = true;
  try {
    const status = await invoke("status");
    const name = stateNameOf(status);
    const previous = state.lastStateName;
    state.lastStateName = name;
    renderStatus(status);

    if (name === "Ready" && state.hasStartedThisSession && !state.autoOpenedStatus) {
      state.autoOpenedStatus = true;
      await invoke("open_status").catch(() => {});
    }
    if ((name === "Stopped" || name === "Failed") && previous !== name) {
      runChecks(false);
    }
  } catch (e) {
    // Transient polling errors are not shown; the next poll retries.
  } finally {
    state.statusPollPending = false;
  }
}

// ---- actions ----

async function toggleStartStop() {
  if (state.toggleBusy) return;
  state.toggleBusy = true;
  byId("toggleBtn").disabled = true;
  try {
    const currentName = state.lastStateName;
    if (currentName === "Starting" || currentName === "Ready") {
      const res = await call("stop");
      if (res.ok) {
        state.hasStartedThisSession = false;
        state.autoOpenedStatus = false;
        await pollStatus();
      }
    } else {
      const saved = await call("save_settings", { settings: gatherSettings() });
      if (saved.ok) {
        const res = await call("start");
        if (res.ok) {
          state.hasStartedThisSession = true;
          state.autoOpenedStatus = false;
        }
      }
    }
  } finally {
    state.toggleBusy = false;
    byId("toggleBtn").disabled = false;
  }
}

async function saveKey() {
  const key = byId("keyInput").value;
  const res = await call("set_key", { key });
  if (res.ok) {
    clearKeyInput();
    showMessage("已儲存 key", false);
    await refreshKeyStatus();
  }
}

async function generateKey() {
  if (state.keyPresent && !window.confirm("這會取代現有的 key，確定嗎？")) return;
  const res = await call("generate_key");
  if (res.ok) {
    clearKeyInput();
    showMessage("已產生新的 key", false);
    await refreshKeyStatus();
  }
}

async function revealKey() {
  if (state.keyRevealed) {
    clearKeyInput();
    return;
  }
  const res = await call("reveal_key");
  if (res.ok && res.value !== null) {
    const input = byId("keyInput");
    input.value = res.value;
    input.type = "text";
    state.keyRevealed = true;
    byId("revealKeyBtn").textContent = "隱藏";
  }
}

async function copyKey() {
  const res = await call("reveal_key");
  if (res.ok && typeof res.value === "string") {
    try {
      await navigator.clipboard.writeText(res.value);
      showMessage("已複製", false);
    } catch (e) {
      showMessage("複製失敗", true);
    }
  }
  clearKeyInput();
}

async function refreshKeyStatus() {
  const res = await call("key_status");
  if (res.ok) renderKeyStatus(res.value);
}

// ---- wiring ----

function wireEvents() {
  byId("toggleBtn").addEventListener("click", toggleStartStop);
  byId("openStatusBtn").addEventListener("click", () => {
    call("open_status");
  });
  byId("addEnvBtn").addEventListener("click", () => {
    addEnvRow("", "");
    scheduleChecks();
  });
  byId("redetectBtn").addEventListener("click", detectTailscale);
  byId("browseDirBtn").addEventListener("click", browseDir);
  byId("detectDirBtn").addEventListener("click", () => detectDir(true));

  byId("hostSelect").addEventListener("change", () => {
    byId("hostCustom").hidden = byId("hostSelect").value !== "custom";
    updateHostHint();
    scheduleChecks();
  });

  byId("configSelect").addEventListener("change", () => {
    byId("configFile").hidden = byId("configSelect").value !== "__other__";
    scheduleChecks();
  });

  // The folder field: typing refreshes the config list after 500 ms and saves
  // after 700 ms; picking a folder or a candidate does both immediately.
  byId("basaltDir").addEventListener("input", () => {
    if (state.dirInputTimer !== null) clearTimeout(state.dirInputTimer);
    scheduleConfigList(false);
    state.dirInputTimer = setTimeout(() => {
      state.dirInputTimer = null;
      scheduleChecks();
    }, 700);
  });

  // Any settings field edit: debounce a save + re-check.
  for (const id of ["configFile", "port", "allowedHosts", "effortEnd", "extraArgs", "closeBehavior", "keyFile", "hostCustom"]) {
    byId(id).addEventListener("change", scheduleChecks);
  }

  byId("saveKeyBtn").addEventListener("click", saveKey);
  byId("generateKeyBtn").addEventListener("click", generateKey);
  byId("revealKeyBtn").addEventListener("click", revealKey);
  byId("copyKeyBtn").addEventListener("click", copyKey);
}

async function init() {
  wireEvents();
  const settingsRes = await call("get_settings");
  if (settingsRes.ok) {
    fillSettingsForm(settingsRes.value);
    const dir = byId("basaltDir").value.trim();
    if (dir === "") {
      await detectDir(false);
    } else {
      await refreshConfigList();
    }
  }
  await detectTailscale();
  await refreshKeyStatus();
  await runChecks(false);
  await pollStatus();
  setInterval(pollStatus, 1000);
}

init();
