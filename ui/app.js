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
  lastFindings: [],    // last check results, so a language change can redraw them
  lastTailscale: undefined,  // last detect_tailscale result, so a language change can redraw its line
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

// Shorthand for the dictionary (ui/i18n.js). All user-visible text goes through it.
const t = (key, params) => window.I18N.t(key, params);

// ---- state name helpers ----

function stateNameOf(status) {
  if (status && status.state && typeof status.state === "object") return "Failed";
  return status.state;
}

// ---- rendering ----

// The last status that was rendered, so a language change can redraw it without a new poll.
let lastStatus = null;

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
    text.textContent = t("status.starting");
    toggle.textContent = t("btn.stop");
    toggle.classList.add("stop");
    viewUrl.textContent = "";
  } else if (name === "Ready") {
    dot.classList.add("dot-ready");
    text.textContent = t("status.ready");
    toggle.textContent = t("btn.stop");
    toggle.classList.add("stop");
    viewUrl.textContent = status.view_url || "";
  } else if (name === "Failed") {
    dot.classList.add("dot-failed");
    text.textContent = t("status.failed");
    toggle.textContent = t("btn.start");
    toggle.classList.remove("stop");
    viewUrl.textContent = "";
  } else {
    dot.classList.add("dot-stopped");
    text.textContent = t("status.stopped");
    toggle.textContent = t("btn.start");
    toggle.classList.remove("stop");
    viewUrl.textContent = "";
  }
  openBtn.disabled = name !== "Ready";

  // badges
  const effortBadge = byId("effortBadge");
  effortBadge.textContent = status.effort_end_on ? t("badge.effortOn") : t("badge.effortOff");
  effortBadge.classList.toggle("on", Boolean(status.effort_end_on));
  const patch = byId("patchBadge");
  if (status.patch_present === true) patch.textContent = t("badge.patchApplied");
  else if (status.patch_present === false) patch.textContent = t("badge.patchMissing");
  else patch.textContent = t("badge.patchUnknown");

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
      ? t("failure.noExitCode")
      : t("failure.exitCode", { code: info.exit_code });
  const lines = Array.isArray(info.last_lines) ? info.last_lines : [];
  byId("failureLines").textContent = lines.join("\n");
}

// Model statuses come from the backend; anything it sends besides these four shows as Unknown.
function modelStatusText(status) {
  if (status === "loaded") return t("modelStatus.loaded");
  if (status === "loading") return t("modelStatus.loading");
  if (status === "unloaded") return t("modelStatus.unloaded");
  if (status === "failed") return t("modelStatus.failed");
  return t("modelStatus.unknown");
}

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
    pill.textContent = modelStatusText(model.status);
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
    li.textContent = t("checks.ok");
    list.appendChild(li);
    return;
  }
  for (const f of findings) {
    const li = document.createElement("li");
    if (f.severity === "Block") {
      li.className = "block";
      li.textContent = t("checks.blockPrefix") + f.message;
    } else {
      li.className = "warn";
      li.textContent = t("checks.warnPrefix") + f.message;
    }
    list.appendChild(li);
  }
}

// The window-level controls only affect the launcher window itself, so they stay usable while
// Starting/Ready and are applied immediately; everything else waits for a stop.
const ALWAYS_ENABLED = ["languageSelect", "minimizeToTray", "closeBehavior"];

function setSettingsEnabled(enabled) {
  const inputs = byId("settingsCard").querySelectorAll("input, select, textarea, button");
  for (const el of inputs) el.disabled = !enabled;
  for (const id of ALWAYS_ENABLED) byId(id).disabled = false;
  const card = byId("settingsCard");
  card.title = enabled ? "" : t("msg.settingsDisabledTitle");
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
  byId("minimizeToTray").checked = Boolean(settings.minimize_to_tray);
  byId("languageSelect").value = settings.language || "auto";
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
    minimize_to_tray: byId("minimizeToTray").checked,
    language: byId("languageSelect").value,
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
  otherOption.textContent = t("config.otherOption");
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
    setDirStatus(t("dirStatus.empty"), "");
  } else if (missing) {
    setDirStatus(t("dirStatus.missing"), "err");
  } else {
    setDirStatus(t("dirStatus.found"), "ok");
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
    useBtn.textContent = t("btn.use");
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
      showMessage(t("msg.confirmed"), false);
      return;
    }
    byId("basaltDir").value = paths[0];
    renderDirCandidates([]);
    setDirStatus("", "");
    refreshConfigList();
    if (onDemand) {
      showMessage(t("msg.found"), false);
    } else {
      showMessage(t("msg.autoFound"), false);
    }
    scheduleChecks();
    return;
  }
  if (paths.length === 0) {
    renderDirCandidates([]);
    setDirStatus(t("dirStatus.notFound"), "warn");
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

function hostHintKey(value) {
  if (value === "127.0.0.1") return "hint.host.local";
  if (value === "0.0.0.0") return "hint.host.lan";
  if (value === "custom") return "hint.host.custom";
  // A Tailscale address.
  return "hint.host.tailscale";
}

function updateHostHint() {
  byId("hostHint").textContent = t(hostHintKey(byId("hostSelect").value));
}

// ---- auto save state line ----

function showSaveState(error) {
  const el = byId("saveState");
  el.textContent = error || t("msg.saved");
  el.classList.toggle("error", Boolean(error));
}

function addEnvRow(name, value) {
  const row = document.createElement("div");
  row.className = "envRow";
  const nameInput = document.createElement("input");
  nameInput.type = "text";
  nameInput.className = "envName";
  nameInput.placeholder = t("env.namePlaceholder");
  nameInput.value = name || "";
  const valueInput = document.createElement("input");
  valueInput.type = "text";
  valueInput.className = "envValue";
  valueInput.placeholder = t("env.valuePlaceholder");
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
  state.lastTailscale = result;
  const current = select.value;   // taken before the old Tailscale option is removed
  // Remove a previously added Tailscale option.
  for (const option of [...select.options]) {
    if (option.dataset.tailscale === "1") select.removeChild(option);
  }
  state.tailscaleRunningIpv4 = null;

  if (result === "NotInstalled") {
    note.textContent = t("tailscale.notInstalled");
  } else if (result && result.NotRunning !== undefined) {
    note.textContent = t("tailscale.notRunning", { status: result.NotRunning });
  } else if (result && result.Running) {
    const { ipv4, dns_name } = result.Running;
    note.textContent = t("tailscale.running", { name: dns_name });
    const option = document.createElement("option");
    option.value = ipv4;
    option.textContent = t("host.tailscale", { ipv4 });
    option.dataset.tailscale = "1";
    // Insert it before the custom-address option, keep the current selection.
    select.insertBefore(option, select.lastElementChild);
    const custom = byId("hostCustom");
    if (current === "custom" && custom.value.trim() === ipv4) {
      // The saved host is this Tailscale address: it was shown as "custom" only because Tailscale had
      // not been detected yet when the form was filled.
      select.value = ipv4;
      custom.hidden = true;
      custom.value = "";
      updateHostHint();
    } else {
      select.value = current;
    }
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
  byId("keyState").textContent = state.keyPresent ? t("keyState.set") : t("keyState.unset");
}

function clearKeyInput() {
  const input = byId("keyInput");
  input.value = "";
  input.type = "password";
  state.keyRevealed = false;
  byId("revealKeyBtn").textContent = t("btn.show");
}

// ---- checks (debounced auto re-run) ----

async function runChecks(saveFirst) {
  if (saveFirst) {
    // A rejected save is reported next to the settings (#saveState), not in the header, and the
    // checks list stays as it was. The port is checked here first so the user gets a plain sentence
    // instead of the backend's type error for a number that does not fit.
    const port = Number(byId("port").value);
    if (byId("port").value.trim() === "" || !Number.isInteger(port) || port < 1 || port > 65535) {
      showSaveState(t("msg.badPort"));
      return;
    }
    try {
      await invoke("save_settings", { settings: gatherSettings() });
    } catch (e) {
      showSaveState(t("msg.notSaved", { reason: typeof e === "string" ? e : String(e) }));
      return;
    }
    showSaveState("");
  }
  const res = await call("run_checks");
  if (res.ok) {
    state.lastFindings = Array.isArray(res.value) ? res.value : [];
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
    lastStatus = status;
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
    showMessage(t("msg.savedKey"), false);
    await refreshKeyStatus();
  }
}

async function generateKey() {
  if (state.keyPresent && !window.confirm(t("confirm.generateKey"))) return;
  const res = await call("generate_key");
  if (res.ok) {
    clearKeyInput();
    showMessage(t("msg.generatedKey"), false);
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
    byId("revealKeyBtn").textContent = t("btn.hide");
  }
}

async function copyKey() {
  const res = await call("reveal_key");
  if (res.ok && typeof res.value === "string") {
    try {
      await navigator.clipboard.writeText(res.value);
      showMessage(t("msg.copied"), false);
    } catch (e) {
      showMessage(t("msg.copyFailed"), true);
    }
  }
  clearKeyInput();
}

async function refreshKeyStatus() {
  const res = await call("key_status");
  if (res.ok) renderKeyStatus(res.value);
}

// ---- language ----

// After a language change: redraw every data-derived line from the last known data (nothing is
// refetched except the checks, whose backend texts change language). Values the user typed are
// left alone; only labels and option texts are rebuilt.
async function applyLanguage() {
  if (lastStatus) renderStatus(lastStatus);
  runChecks(false);
  if (state.lastFindings) renderDirStatus(state.lastFindings);
  updateHostHint();
  const select = byId("hostSelect");
  for (const option of select.options) {
    if (option.value === "127.0.0.1") option.textContent = t("host.local");
    else if (option.value === "0.0.0.0") option.textContent = t("host.lan");
    else if (option.value === "custom") option.textContent = t("host.custom");
    else if (option.dataset.tailscale === "1") option.textContent = t("host.tailscale", { ipv4: option.value });
  }
  rebuildConfigSelect(
    [...byId("configSelect").options].map((o) => o.value).filter((v) => v !== "__other__"),
    byId("configFile").value.trim());
  if (state.lastTailscale !== undefined) renderTailscale(state.lastTailscale);
  renderKeyStatus({ present: state.keyPresent });
  // Texts that JS sets and that a static data-i18n pass would otherwise reset or leave behind.
  byId("revealKeyBtn").textContent = t(state.keyRevealed ? "btn.hide" : "btn.show");
  for (const btn of byId("dirCandidates").querySelectorAll("button")) btn.textContent = t("btn.use");
  if (!byId("saveState").classList.contains("error")) showSaveState("");
  for (const row of byId("envRows").children) {
    row.querySelector(".envName").placeholder = t("env.namePlaceholder");
    row.querySelector(".envValue").placeholder = t("env.valuePlaceholder");
  }
}

async function changeLanguage() {
  // The language select is saved right away (no debounce); save_settings applies it on the
  // backend, so ask which language to draw in and redraw everything drawn from data.
  try {
    await invoke("save_settings", { settings: gatherSettings() });
    showSaveState("");
  } catch (e) {
    showSaveState(t("msg.notSaved", { reason: typeof e === "string" ? e : String(e) }));
    return;
  }
  const res = await invoke("ui_language").catch(() => null);
  window.I18N.setLang(typeof res === "string" ? res : "zh-TW");
  await applyLanguage();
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
    const picked = byId("configSelect").value;
    if (picked !== "__other__") byId("configFile").value = picked;
    byId("configFile").hidden = picked !== "__other__";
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
  for (const id of ["configFile", "port", "allowedHosts", "effortEnd", "extraArgs", "closeBehavior", "minimizeToTray", "keyFile", "hostCustom"]) {
    byId(id).addEventListener("change", scheduleChecks);
  }
  // The language is saved and applied at once, then everything drawn from data is redrawn.
  byId("languageSelect").addEventListener("change", changeLanguage);

  byId("saveKeyBtn").addEventListener("click", saveKey);
  byId("generateKeyBtn").addEventListener("click", generateKey);
  byId("revealKeyBtn").addEventListener("click", revealKey);
  byId("copyKeyBtn").addEventListener("click", copyKey);
}

async function init() {
  wireEvents();
  // The backend resolves "auto" against Windows' display language; ask before drawing anything.
  const lang = await invoke("ui_language").catch(() => null);
  window.I18N.setLang(typeof lang === "string" ? lang : "zh-TW");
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
