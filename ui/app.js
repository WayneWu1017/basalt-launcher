// Basalt Launcher control window logic. Talks to the Rust side through
// window.__TAURI__.core.invoke. All backend text reaches the page only via
// textContent / .value; elements are built with document.createElement.

const byId = (id) => document.getElementById(id);

const state = {
  statusPollPending: false,
  lastStateName: null,      // last polled state name ("Stopped"/"Starting"/"Ready"/"Failed")
  hasStartedThisSession: false, // true after a start in this page session, until next stop
  toggleBusy: false,
  activeTab: "Settings",    // "Basalt"/"Settings"/"Log"; the page starts on the settings tab
  tailscaleRunningIpv4: null,
  keyPresent: false,
  keyRevealed: false,
  checkTimer: null,
  updateCheckTimer: null,   // the daily update/new-model check
  messageTimer: null,
  configNameTimer: null,
  dirInputTimer: null,
  logTimer: null,           // while the log tab is open, refreshes the tail every second
  logPrevious: false,       // show the log of the previous run instead of this one
  logReadPending: false,
  viewUrl: "",              // address of the running Basalt page, "" while there is none
  viewSent: "",             // what basalt_view was last told, so the same is not sent twice
  viewBusy: false,          // a basalt_view call is on its way
  lastFindings: [],    // last check results, so a language change can redraw them
  lastTailscale: undefined,  // last detect_tailscale result, so a language change can redraw its line
  updating: false,      // an update is running: the form and the update buttons stay locked
  news: null,           // last check_updates news, so a language change can redraw the rows
  downloadLimitMbs: 10, // the download speed limit in MB/s (0 = no limit), from the settings
  lastInfo: null,       // last check_updates result, for the same reason
  checkTimer: null,     // setInterval handle of the 24-hour check
  library: null,        // last model_library result, for the download question and a language change
  modelsKey: "",        // what #modelsBody was last drawn from; an unchanged poll keeps the rows
  startupModel: "",     // saved choice; the select is only filled once the config has been read
  configModels: null,   // last config_models result, null until the first one
  lastLoadError: "",    // last status().load_error shown, so the same one is shown once
};

function invoke(name, args) {
  return window.__TAURI__.core.invoke(name, args);
}

// Call a command; on rejection show the plain string message in #message (red). Unless
// options.silent is set, which keeps automatic background work from nagging the user.
async function call(name, args, options) {
  try {
    return { ok: true, value: await invoke(name, args) };
  } catch (e) {
    const text = typeof e === "string" ? e : String(e);
    if (!options || !options.silent) showMessage(text, true);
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

  // The tab follows the state only when it changes into Ready/Failed; repeated polls of the same
  // state must not take the tab away from the user.
  const previousName = state.lastStateName;
  state.lastStateName = name;
  if (name === "Ready" && previousName !== "Ready") {
    showTab("Basalt");
  } else if (name === "Failed" && previousName !== "Failed") {
    showTab("Settings");
  }
  renderView(status);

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
  // The delete buttons follow the state: Basalt running locks them, a stop unlocks them again.
  if (name !== previousName) setLibraryButtonsEnabled();
  // A load error (a model that could not be loaded after start) is shown once per value.
  const loadError = status && typeof status.load_error === "string" ? status.load_error : "";
  if (loadError !== "" && loadError !== state.lastLoadError) {
    state.lastLoadError = loadError;
    showMessage(loadError, true);
  } else if (loadError === "") {
    state.lastLoadError = "";
  }
  renderVisionNote();
  renderMemoryNote();
}

// ---- the Basalt page ----

// The Basalt page is a child webview that Rust lays over #basaltBox. Nothing in this page can cover
// it, so it is hidden whenever something else must be seen there.
function renderView(status) {
  const name = stateNameOf(status);
  state.viewUrl = name === "Ready" ? status.view_url || "" : "";
  const placeholder = byId("framePlaceholder");
  placeholder.hidden = state.viewUrl !== "";
  if (!placeholder.hidden) {
    placeholder.textContent = t(
      name === "Starting" ? "placeholder.starting"
        : name === "Failed" ? "placeholder.failed"
          : "placeholder.notStarted");
  }
  syncView();
}

// Where the page goes, in physical pixels; null while there is no page.
function viewPlace() {
  if (state.viewUrl === "") return null;
  const box = byId("basaltBox").getBoundingClientRect();
  const scale = window.devicePixelRatio || 1;
  const x = Math.round(box.left * scale);
  const y = Math.round(box.top * scale);
  const width = Math.round(box.right * scale) - x;
  const height = Math.round(box.bottom * scale) - y;
  const visible = state.activeTab === "Basalt" && !document.querySelector("dialog[open]") && width > 0 && height > 0;
  return { x, y, width, height, visible };
}

// One call at a time, so two never create the webview at once; the running one sends whatever is
// newest when it returns. A failed call is sent again by the next status poll.
async function syncView() {
  if (state.viewBusy) return;
  state.viewBusy = true;
  for (;;) {
    const view = viewPlace();
    const wanted = JSON.stringify([state.viewUrl, view]);
    if (wanted === state.viewSent) break;
    const res = await call("basalt_view", { view });
    state.viewSent = res.ok ? wanted : "";
    if (!res.ok) break;
  }
  state.viewBusy = false;
}

// ---- tabs ----

const TABS = [
  ["Basalt", "tabBtnBasalt", "tabBasalt"],
  ["Settings", "tabBtnSettings", "tabSettings"],
  ["Log", "tabBtnLog", "tabLog"],
];

// Exactly one tab is visible. Opening the log tab starts reading its tail; leaving it stops.
function showTab(name) {
  document.body.classList.toggle("onBasalt", name === "Basalt");
  document.body.classList.toggle("onLog", name === "Log");
  state.activeTab = name;
  for (const [key, btnId, paneId] of TABS) {
    const active = key === name;
    const btn = byId(btnId);
    btn.classList.toggle("active", active);
    btn.setAttribute("aria-selected", active ? "true" : "false");
    byId(paneId).hidden = !active;
  }
  if (name === "Log") {
    startLog();
  } else {
    stopLog();
  }
  syncView();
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
  if (!ready) {
    state.modelsKey = "";
    while (body.firstChild) body.removeChild(body.firstChild);
    return;
  }
  const models = Array.isArray(status.models) ? status.models : [];
  // The status poll runs every second: rebuild the rows only when what they would show changed,
  // so an Options button keeps the focus it has.
  const config = state.configModels || [];
  // The texts the rows are drawn with are part of the key, so a language change redraws them.
  const key = JSON.stringify([t("btn.options"), models.map((m) => [m.id, m.status]),
    config.map((m) => [m.index, m.file, m.alias, m.max_context, m.kv, m.kv_default, m.max_running, m.max_running_supported])]);
  if (key === state.modelsKey) return;
  state.modelsKey = key;
  while (body.firstChild) body.removeChild(body.firstChild);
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
    // The settings column: the same entry as in #localModels, matched by alias. "—" when the
    // running model has no config entry; then there is no Options button either.
    const entry = config.find((m) => m.alias === model.id);
    const tdSettings = document.createElement("td");
    const tdOptions = document.createElement("td");
    tdOptions.className = "modelsOptionsColumn";
    if (entry) {
      tdSettings.textContent = settingsText(entry);
      const optionsBtn = document.createElement("button");
      optionsBtn.type = "button";
      optionsBtn.className = "secondary modelsOptionsBtn";
      optionsBtn.textContent = t("btn.options");
      optionsBtn.addEventListener("click", () => openModelOptions(entry));
      tdOptions.appendChild(optionsBtn);
    } else {
      tdSettings.textContent = "—";
    }
    tr.appendChild(tdSettings);
    tr.appendChild(tdOptions);
    body.appendChild(tr);
  }
}

// "context 131,072 · KV fp16 · 同時請求 1" for one config entry: a value that is not set shows
// Basalt's default with opt.defaultMark; an unknown KV is not said; requests at once only when the
// architecture supports them.
function settingsText(model) {
  const mark = t("opt.defaultMark");
  const context = typeof model.max_context === "number"
    ? model.max_context.toLocaleString("en-US")
    : DEFAULT_CONTEXT.toLocaleString("en-US") + mark;
  let text = t("models.settings.context", { value: context });
  if (model.kv !== null && model.kv !== undefined) {
    text += " · " + t("models.settings.kv", { value: model.kv });
  } else if (model.kv_default !== null && model.kv_default !== undefined) {
    text += " · " + t("models.settings.kv", { value: model.kv_default + mark });
  }
  if (model.max_running_supported) {
    const running = typeof model.max_running === "number"
      ? String(model.max_running)
      : String(DEFAULT_RUNNING) + mark;
    text += " · " + t("models.settings.running", { value: running });
  }
  return text;
}

// The restart note under the vision switch: shown only while Basalt runs and the switch differs
// from the value Basalt was started with; otherwise hidden.
function renderVisionNote() {
  byId("visionRestartNote").hidden = !(basaltRunning() && lastStatus
    && byId("vision").checked !== Boolean(lastStatus.vision_on));
}

// The restart note under the memory inputs: shown only while Basalt runs and one of the two numbers
// (empty counts as 0) differs from the value Basalt was started with; otherwise hidden.
function renderMemoryNote() {
  const numberOr = (id, fallback) => {
    const raw = byId(id).value.trim();
    if (raw === "") return fallback;
    const n = Number(raw);
    return Number.isFinite(n) ? n : fallback;
  };
  const started = (key) => (lastStatus && typeof lastStatus[key] === "number" ? lastStatus[key] : 0);
  byId("memoryRestartNote").hidden = !(basaltRunning() && lastStatus
    && (numberOr("idleUnload", 0) !== started("idle_unload_min")
      || numberOr("convCache", 0) !== started("conversation_cache_gib")));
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
// Starting/Ready and are applied immediately. The vision switch belongs to them too: it stays
// usable while Basalt runs, is saved at once, and only its effect waits for the next start.
const ALWAYS_ENABLED = ["languageSelect", "minimizeToTray", "closeBehavior", "vision", "idleUnload", "convCache"];

function setSettingsEnabled(enabled) {
  // While an update runs the form stays locked no matter what the status poll says.
  enabled = enabled && !state.updating;
  const inputs = byId("settingsCard").querySelectorAll("input, select, textarea, button");
  for (const el of inputs) el.disabled = !enabled;
  for (const id of ALWAYS_ENABLED) byId(id).disabled = false;
  const card = byId("settingsCard");
  card.title = enabled ? "" : t("msg.settingsDisabledTitle");
  settingsDisabled = !enabled;
  byId("keyRestartNote").hidden = enabled;
  // #librarySection sits after the card on purpose: it stays usable while Basalt runs, so the
  // library buttons are not locked here; only download polling locks them (setLibraryButtonsEnabled).
}

// ---- settings form ----

function fillSettingsForm(settings) {
  byId("basaltDir").value = settings.basalt_dir;
  byId("configFile").value = settings.config_file;
  byId("port").value = settings.port;
  byId("allowedHosts").value = (settings.allowed_hosts || []).join("\n");
  byId("effortEnd").checked = Boolean(settings.effort_end);
  byId("vision").checked = Boolean(settings.vision);
  byId("idleUnload").value = settings.idle_unload_min || 0;
  byId("convCache").value = settings.conversation_cache_gib || 0;
  byId("extraArgs").value = settings.extra_args;
  byId("afterUpdate").value = settings.after_update || "";
  byId("closeBehavior").value = settings.close_stops_basalt ? "stop" : "tray";
  byId("minimizeToTray").checked = Boolean(settings.minimize_to_tray);
  byId("languageSelect").value = settings.language || "auto";
  byId("keyFile").value = settings.key_file;
  applyDownloadLimit(settings.download_limit_mbs);

  // The config select always starts from the saved file; the folder's list
  // replaces it as soon as it arrives.
  rebuildConfigSelect([settings.config_file], settings.config_file);
  state.startupModel = settings.startup_model || "";
  renderStartupOptions();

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
    || (settings.after_update || "").trim() !== ""
    || (settings.allowed_hosts || []).length > 0;
  byId("advanced").open = hasAdvanced;
}

function gatherSettings() {
  const portNumber = Number(byId("port").value);
  // The two memory numbers: empty sends 0; a negative, non-integer or too large value is clamped to
  // 100000 so save_settings refuses it instead of the page guessing a value.
  const memoryOr = (id, max) => {
    const raw = byId(id).value.trim();
    if (raw === "") return 0;
    const n = Number(raw);
    return Number.isInteger(n) && n >= 0 && n <= max ? n : 100000;
  };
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
    vision: byId("vision").checked,
    idle_unload_min: memoryOr("idleUnload", 1440),
    conversation_cache_gib: memoryOr("convCache", 1024),
    extra_args: byId("extraArgs").value.trim(),
    after_update: byId("afterUpdate").value.trim(),
    close_stops_basalt: byId("closeBehavior").value !== "tray",
    minimize_to_tray: byId("minimizeToTray").checked,
    language: byId("languageSelect").value,
    key_file: byId("keyFile").value.trim(),
    startup_model: state.startupModel,
    download_limit_mbs: state.downloadLimitMbs,
  };
}

// ---- the download speed limit ----

// The limit in the form (MB/s, 0 = no limit): filled from the settings, sent with set_download_limit
// on change, and carried by gatherSettings so a start or a language change cannot reset it.
const DOWNLOAD_LIMIT_MAX = 10000;

function downloadLimitOr(value, fallback) {
  const n = Number(value);
  return Number.isInteger(n) && n >= 0 && n <= DOWNLOAD_LIMIT_MAX ? n : fallback;
}

function applyDownloadLimit(value) {
  state.downloadLimitMbs = downloadLimitOr(value, 10);
  byId("downloadLimit").value = state.downloadLimitMbs;
}

async function changeDownloadLimit() {
  const raw = byId("downloadLimit").value.trim();
  const n = Number(raw);
  if (raw === "" || !Number.isInteger(n) || n < 0 || n > DOWNLOAD_LIMIT_MAX) {
    // Not sent: the field goes back to the last value that was.
    byId("downloadLimit").value = state.downloadLimitMbs;
    showMessage(t("msg.badDownloadLimit", { max: DOWNLOAD_LIMIT_MAX }), true);
    return;
  }
  const res = await call("set_download_limit", { mbps: n });
  if (!res.ok) {
    byId("downloadLimit").value = state.downloadLimitMbs;
    return;
  }
  state.downloadLimitMbs = n;
  showMessage(t("msg.downloadLimitSaved", { mbps: n }), false);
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
    // Same plain-sentence check for the two memory numbers: empty is fine (0).
    for (const [id, max] of [["idleUnload", 1440], ["convCache", 1024]]) {
      const raw = byId(id).value.trim();
      if (raw === "") continue;
      const n = Number(raw);
      if (!Number.isInteger(n) || n < 0 || n > max) {
        showSaveState(t("msg.badMemory"));
        return;
      }
    }
    try {
      await invoke("save_settings", { settings: gatherSettings() });
    } catch (e) {
      showSaveState(t("msg.notSaved", { reason: typeof e === "string" ? e : String(e) }));
      return;
    }
    showSaveState("");
    await refreshConfigModels();
    // While Basalt runs the checks would report Basalt's own port as in use: save and stop.
    if (basaltRunning()) return;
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

// ---- update and new-model notices ----

// Locks the settings form and the two update buttons while an update runs. The form lock goes
// through setSettingsEnabled, which keeps it locked when the status poll redraws it.
function setUpdating(updating) {
  state.updating = updating;
  byId("updateBtn").disabled = updating;
  byId("checkUpdateBtn").disabled = updating;
  setSettingsEnabled(state.lastStateName !== "Starting" && state.lastStateName !== "Ready");
}

const MODEL_PAGE_BASE = "https://huggingface.co/";

// One news row: a text line plus a "look" button that opens the repo page on Hugging Face.
function addNewsRow(text, repo) {
  const li = document.createElement("li");
  const span = document.createElement("span");
  span.textContent = text;
  const lookBtn = document.createElement("button");
  lookBtn.type = "button";
  lookBtn.className = "secondary";
  lookBtn.textContent = t("btn.look");
  lookBtn.addEventListener("click", () => { call("open_link", { url: MODEL_PAGE_BASE + repo }); });
  li.appendChild(span);
  li.appendChild(lookBtn);
  byId("newsList").appendChild(li);
}

function renderNews(news) {
  state.news = news;
  if (state.library) renderLibrary(state.library);
  const banner = byId("newsBanner");
  const list = byId("newsList");
  while (list.firstChild) list.removeChild(list.firstChild);
  const repos = news && Array.isArray(news.new_repos) ? news.new_repos : [];
  const files = news && Array.isArray(news.files) ? news.files : [];
  if (repos.length === 0 && files.length === 0) {
    banner.hidden = true;
    return;
  }
  for (const repo of repos) addNewsRow(t("news.repoNew", { name: repo }), repo);
  for (const file of files) {
    const key = file.updated ? "news.fileUpdated" : "news.fileNew";
    addNewsRow(t(key, { repo: file.repo, file: file.file }), file.repo);
  }
  banner.hidden = false;
}

function renderUpdateBanner(info) {
  state.lastInfo = info;
  const banner = byId("updateBanner");
  const text = byId("updateText");
  if (info && info.newer) {
    text.textContent = t("update.available", { latest: info.latest, current: info.current || "" });
    banner.hidden = false;
  } else {
    banner.hidden = true;
  }
}

// One check_updates. Errors are only shown when the user asked for the check (manual); the
// automatic check stays silent and keeps what is on screen.
async function doCheckUpdates(manual) {
  const res = await call("check_updates", {}, { silent: !manual });
  if (!res.ok) return;
  const info = res.value;
  if (manual) {
    const errors = info && Array.isArray(info.errors) ? info.errors : [];
    if (errors.length > 0) {
      showMessage(errors.join("; "), true);
    } else if (!info.current) {
      showMessage(t("msg.versionUnknown"), true);
    } else if (!info.newer) {
      showMessage(t("msg.upToDate", { current: info.current }), false);
    }
  }
  renderUpdateBanner(info);
  renderNews(info && info.news);
}

function startUpdateChecks() {
  // Fire and forget: the check must not hold up the rest of init().
  doCheckUpdates(false);
  if (state.updateCheckTimer !== null) clearInterval(state.updateCheckTimer);
  state.updateCheckTimer = setInterval(() => doCheckUpdates(false), 24 * 60 * 60 * 1000);
}

const UPDATE_STEPS = ["download", "verify", "extract", "carry", "requirements", "hook"];
const STEP_KEYS = ["step.download", "step.verify", "step.extract", "step.carry", "step.requirements", "step.hook"];

function updateProgressText(progress) {
  const index = UPDATE_STEPS.indexOf(progress.step);
  const step = index === -1 ? "" : t(STEP_KEYS[index]);
  const percent = typeof progress.percent === "number" ? " " + progress.percent + "%" : "";
  byId("updateText").textContent = t("update.running", { step: step, percent: percent });
}

async function onUpdateDone() {
  // The backend switched basalt_dir: refill the form from the saved settings, otherwise the next
  // autosave would write the old folder back.
  setUpdating(false);
  if (state.lastInfo) state.lastInfo = { ...state.lastInfo, newer: false };
  const res = await call("get_settings");
  if (res.ok) fillSettingsForm(res.value);
  refreshConfigList();
  runChecks(false);
  byId("updateBanner").hidden = true;
  let text = t("update.done");
  if (state.lastStateName === "Ready" || state.lastStateName === "Starting") text += t("update.restartHint");
  showMessage(text, false);
}

// Polls update_status every 500 ms while the backend reports "running".
function startUpdatePolling() {
  let pending = false;
  const poll = async () => {
    if (pending) return;
    pending = true;
    try {
      const progress = await invoke("update_status");
      if (progress.state === "running") {
        updateProgressText(progress);
      } else if (progress.state === "done") {
        clearInterval(timer);
        await onUpdateDone();
      } else if (progress.state === "failed") {
        clearInterval(timer);
        setUpdating(false);
        showMessage(typeof progress.message === "string" ? progress.message : "", true);
      }
    } catch (e) {
      // Transient polling errors are not shown; the next tick retries.
    } finally {
      pending = false;
    }
  };
  const timer = setInterval(poll, 500);
  poll();
}

// Our own modal instead of window.confirm. Esc and "cancel" both resolve to false. The context
// row is shown only for a new download (context is given); the other questions hide it.
function askConfirm({ title, text, ok, context }) {
  const dialog = byId("confirmDialog");
  if (dialog.open) return Promise.resolve(false);
  byId("confirmTitle").textContent = title;
  byId("confirmText").textContent = text;
  byId("confirmOk").textContent = ok;
  const row = byId("confirmContextRow");
  row.hidden = !context;
  if (context) {
    const select = byId("confirmContext");
    while (select.firstChild) select.removeChild(select.firstChild);
    for (const value of CONTEXT_CHOICES) {
      const option = document.createElement("option");
      option.value = String(value);
      option.textContent = value.toLocaleString("en-US");
      select.appendChild(option);
    }
    select.value = String(DOWNLOAD_CONTEXT);
  }
  dialog.returnValue = ""; // Esc leaves it unchanged, so an old "ok" must not survive
  return new Promise((resolve) => {
    dialog.addEventListener("close", () => resolve(dialog.returnValue === "ok"), { once: true });
    dialog.showModal();
    byId("confirmCancel").focus();
  });
}

async function startUpdate() {
  if (state.updating) return;
  const latest = state.lastInfo && state.lastInfo.latest ? state.lastInfo.latest : "";
  const yes = await askConfirm({ title: t("confirm.update", { latest }), text: t("confirm.updateText"), ok: t("btn.update") });
  if (!yes || state.updating) return;
  const res = await call("start_update");
  if (!res.ok) return;
  setUpdating(true);
  startUpdatePolling();
}

// After a language change the JS-drawn banner texts are redrawn from the last data.
function renderUpdateNotices() {
  if (state.lastInfo) renderUpdateBanner(state.lastInfo);
  if (state.news) renderNews(state.news);
}

// ---- the startup model select and the model library ----

const GB = 1024 * 1024 * 1024;

// The context a new download asks for (a power of two, 131072 is preselected).
const DOWNLOAD_CONTEXT = 131072;

// GiB with one decimal, labelled "GB" like the rest of the app.
function gbText(bytes) {
  return (Number(bytes) / GB).toFixed(1) + " GB";
}

// The path of the config file as Basalt sees it: <basalt_dir>\<config_file>.
function configPathText() {
  const dir = byId("basaltDir").value.trim();
  const file = byId("configFile").value.trim();
  if (dir === "") return file;
  if (file === "") return dir;
  return dir + "\\" + file;
}

function renderStartupOptions() {
  const select = byId("startupModel");
  const saved = state.startupModel;
  while (select.firstChild) select.removeChild(select.firstChild);
  const models = state.configModels || [];
  const first = models.length > 0 ? models[0].alias : "";
  const follow = document.createElement("option");
  follow.value = "";
  follow.textContent = t("startup.follow", { alias: first });
  select.appendChild(follow);
  for (const model of models) {
    const option = document.createElement("option");
    option.value = model.alias;
    option.textContent = model.alias;
    select.appendChild(option);
  }
  const none = document.createElement("option");
  none.value = "(none)";
  none.textContent = t("startup.none");
  select.appendChild(none);
  // A saved value that is not in the list still shows up, so the user sees what is saved.
  if (saved !== "" && saved !== "(none)" && !models.some((m) => m.alias === saved)) {
    const extra = document.createElement("option");
    extra.value = saved;
    extra.textContent = state.configModels === null ? saved : t("startup.missing", { alias: saved });
    select.appendChild(extra);
  }
  select.value = saved;
}

// Re-read config_models. Called from init, after the folder / config file change (once the save
// that goes with them has finished), and after a download.
async function refreshConfigModels() {
  const res = await call("config_models", {}, { silent: true });
  if (!res.ok) return;
  state.configModels = Array.isArray(res.value) ? res.value : [];
  renderStartupOptions();
  renderLocalModels();
  // The models table at the top shows the same settings; redraw it now.
  if (lastStatus) renderModels(lastStatus);
}

// Whether Basalt is running right now (starting counts as running).
function basaltRunning() {
  return state.lastStateName === "Starting" || state.lastStateName === "Ready";
}

// Every row of #localModels: the alias, its size, the version mark of the library's same-named
// file and a delete button (plus an update button when a new version is out).
function renderLocalModels() {
  const list = byId("localModels");
  while (list.firstChild) list.removeChild(list.firstChild);
  const models = (state.configModels || []).filter((m) => typeof m.size === "number");
  if (models.length === 0) {
    const li = document.createElement("li");
    li.className = "libraryEmpty";
    li.textContent = t("library.empty");
    list.appendChild(li);
    return;
  }
  const libraryFiles = state.library && Array.isArray(state.library.files) ? state.library.files : [];
  for (const model of models) {
    const li = document.createElement("li");
    const name = document.createElement("span");
    name.className = "libraryName";
    name.textContent = model.alias;
    const size = document.createElement("span");
    size.className = "librarySize mono";
    size.textContent = gbText(model.size);
    li.appendChild(name);
    li.appendChild(size);
    // The effective options: context length and KV format; a null value is the default and is
    // marked as such. Nothing is said about the KV when the model's architecture is unknown.
    const options = document.createElement("span");
    options.className = "libraryOptions";
    const mark = t("opt.defaultMark");
    const context = typeof model.max_context === "number"
      ? model.max_context.toLocaleString("en-US")
      : (8192).toLocaleString("en-US") + mark;
    let text = "context " + context;
    if (model.kv !== null && model.kv !== undefined) text += " \u00b7 KV " + model.kv;
    else if (model.kv_default !== null && model.kv_default !== undefined) text += " \u00b7 KV " + model.kv_default + mark;
    options.textContent = text;
    li.appendChild(options);
    // The version comes from the library's file with the same name; "unknown" (or no match, or
    // no library yet) shows nothing.
    const libFile = libraryFiles.find((f) => f.file === model.file);
    if (libFile && libFile.version === "current") {
      const mark = document.createElement("span");
      mark.className = "libraryVersion";
      mark.textContent = t("library.current");
      li.appendChild(mark);
    } else if (libFile && libFile.version === "outdated") {
      const mark = document.createElement("span");
      mark.className = "libraryNew";
      mark.textContent = t("library.outdated");
      li.appendChild(mark);
      const updateBtn = document.createElement("button");
      updateBtn.type = "button";
      updateBtn.className = "secondary libraryBtn updateBtn";
      updateBtn.textContent = t("btn.updateModel");
      updateBtn.addEventListener("click", () => askUpdate(libFile));
      li.appendChild(updateBtn);
    }
    // The options button stays usable while Basalt runs (it is no deleteBtn/updateBtn).
    const optionsBtn = document.createElement("button");
    optionsBtn.type = "button";
    optionsBtn.className = "secondary libraryBtn optionsBtn";
    optionsBtn.textContent = t("btn.options");
    optionsBtn.addEventListener("click", () => openModelOptions(model));
    li.appendChild(optionsBtn);
    li.appendChild(makeDeleteBtn(model.file));
    list.appendChild(li);
  }
  setLibraryButtonsEnabled();
}

// One row of a repo: the file name without ".basalt", its size, a "new" mark for a repo or file
// that the news has not listed before, and one button.
function addLibraryRow(container, repo, file, isNew) {
  const row = document.createElement("div");
  row.className = "libraryRow";
  const name = document.createElement("span");
  name.className = "libraryName mono";
  name.textContent = file.file.replace(/\.basalt$/, "");
  row.appendChild(name);
  if (isNew) {
    const mark = document.createElement("span");
    mark.className = "libraryNew";
    mark.textContent = t("library.new");
    row.appendChild(mark);
  }
  let buttonLabel = null;
  let needsConfirm = false;
  if (file.state === "absent" || file.state === "partial" || file.state === "different") {
    buttonLabel = file.state === "partial" ? "btn.downloadResume"
      : file.state === "different" ? "btn.downloadAgain" : "btn.download";
    needsConfirm = true;
  } else if (file.state === "present" && !file.in_config) {
    buttonLabel = "btn.addToConfig";
  }
  if (buttonLabel !== null) {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "secondary libraryBtn libraryOwnBtn";
    btn.textContent = t(buttonLabel);
    if (needsConfirm) {
      btn.addEventListener("click", () => askDownload(repo, file));
    } else {
      btn.addEventListener("click", () => startDownload(repo, file));
    }
    row.appendChild(btn);
  }
  // A file that is on disk but not in the config can be deleted as well.
  if (file.state === "present" && !file.in_config) {
    row.appendChild(makeDeleteBtn(file.file));
  }
  const size = document.createElement("span");
  size.className = "librarySize mono";
  size.textContent = gbText(file.size);
  row.appendChild(size);
  container.appendChild(row);
}

// Files that are already in the config and complete are not "not downloaded yet".
function needsDownload(file) {
  return !(file.state === "present" && file.in_config);
}

function renderLibrary(library) {
  state.library = library;
  const note = byId("libraryNote");
  const errors = library && Array.isArray(library.errors) ? library.errors : [];
  const parts = [];
  if (library && typeof library.free_bytes === "number") parts.push(t("library.free", { free: (library.free_bytes / GB).toFixed(1) }));
  if (errors.length > 0) parts.push(t("library.errors", { errors: errors.join("; ") }));
  note.textContent = parts.join(" · ");
  renderLocalModels();

  const news = state.news;
  const seenRepos = news && Array.isArray(news.new_repos) ? new Set(news.new_repos) : new Set();
  const seenFiles = news && Array.isArray(news.files) ? new Set(news.files.map((f) => f.repo + "/" + f.file)) : new Set();
  // Group by repo in the order the files arrive (the backend sorts them); repos with anything in
  // the config come first and start open.
  const groups = new Map();
  const files = library && Array.isArray(library.files) ? library.files : [];
  for (const file of files) {
    if (!needsDownload(file)) continue;
    if (!groups.has(file.repo)) groups.set(file.repo, []);
    groups.get(file.repo).push(file);
  }
  // "In use" looks at every file of the repo, the downloaded ones included.
  const used = new Set(files.filter((f) => f.in_config).map((f) => f.repo));
  const repos = [...groups.keys()].sort((a, b) => (used.has(a) ? 0 : 1) - (used.has(b) ? 0 : 1));

  const container = byId("remoteModels");
  // Keep the user's open/closed state from the last render; new repos open when the repo has
  // anything in the config, closed otherwise.
  const openBefore = new Map([...container.querySelectorAll("details")].map((d) => [d.dataset.repo, d.open]));
  while (container.firstChild) container.removeChild(container.firstChild);
  if (repos.length === 0) {
    const p = document.createElement("p");
    p.className = "libraryEmpty";
    p.textContent = t("library.empty");
    container.appendChild(p);
  }
  for (const repo of repos) {
    const group = groups.get(repo);
    const details = document.createElement("details");
    details.className = "libraryRepo";
    details.dataset.repo = repo;
    details.open = openBefore.has(repo) ? openBefore.get(repo) : used.has(repo);
    const summary = document.createElement("summary");
    summary.textContent = repo.replace(/^jesdga\//, "") + " — " + t("library.filesCount", { n: group.length });
    details.appendChild(summary);
    const body = document.createElement("div");
    body.className = "libraryRepoBody";
    for (const file of group) {
      const isNew = seenRepos.has(repo) || seenFiles.has(repo + "/" + file.file);
      addLibraryRow(body, repo, file, isNew);
    }
    details.appendChild(body);
    container.appendChild(details);
  }
  setLibraryButtonsEnabled();
}

async function refreshLibrary() {
  const res = await call("model_library");
  if (!res.ok) return;
  const value = res.value || {};
  renderLibrary({
    files: Array.isArray(value.files) ? value.files : [],
    free_bytes: typeof value.free_bytes === "number" ? value.free_bytes : null,
    errors: Array.isArray(value.errors) ? value.errors : [],
  });
}

// ---- per-model options ----

const CONTEXT_CHOICES = [8192, 16384, 32768, 65536, 131072, 262144, 524288, 1048576];
const RUNNING_CHOICES = [1, 2, 4, 8];
const DEFAULT_CONTEXT = 8192;
const DEFAULT_RUNNING = 1;

// Unique, ascending, as strings ready for the option value.
function uniqueSorted(values) {
  return [...new Set(values)].sort((a, b) => a - b).map(String);
}

// One <select>: the first entry is always the "not set" one (value ""), the rest are the given
// values (strings). The own value is selected, or "" when it is not in the list.
// `unset` is the label of the inherited/default value; `number` is true for the counts, which are
// drawn with thousands separators.
function fillOptSelect(select, values, own, unset, number) {
  while (select.firstChild) select.removeChild(select.firstChild);
  const unsetOption = document.createElement("option");
  unsetOption.value = "";
  unsetOption.textContent = t("opt.unset", { value: unset });
  select.appendChild(unsetOption);
  for (const value of values) {
    const option = document.createElement("option");
    option.value = String(value);
    option.textContent = number ? Number(value).toLocaleString("en-US") : String(value);
    select.appendChild(option);
  }
  select.value = values.map(String).includes(String(own)) ? String(own) : "";
}

// The options of one downloaded model: model_options fills the dialog, and "save" writes the
// picks back with set_model_options. A hidden row keeps its own value; "" means not set.
async function openModelOptions(model) {
  const res = await call("model_options", { index: model.index, file: model.file });
  if (!res.ok) return;
  const info = res.value || {};
  const own = info.own || {};
  const inherited = info.inherited || {};
  const contextLength = typeof info.context_length === "number" ? info.context_length : null;
  const kvChoices = Array.isArray(info.kv_choices) ? info.kv_choices : [];
  const runningSupported = Boolean(info.max_running_supported);
  const overridden = Array.isArray(info.overridden) ? info.overridden : [];

  const dialog = byId("modelDialog");
  if (dialog.open) return;
  byId("optTitle").textContent = t("opt.title", { alias: model.alias });

  // Context: the power-of-two steps up to the model's length, its exact length and its own value.
  const contextRow = byId("optContextRow");
  contextRow.hidden = contextLength === null;
  if (contextLength !== null) {
    const values = CONTEXT_CHOICES.filter((v) => v <= contextLength);
    if (!values.includes(contextLength)) values.push(contextLength);
    if (typeof own.max_context === "number") values.push(own.max_context);
    const select = byId("optContext");
    fillOptSelect(select, uniqueSorted(values), own.max_context,
      (inherited.max_context ?? DEFAULT_CONTEXT).toLocaleString("en-US"), true);
  }

  // KV: what the model's architecture offers, plus the own value when it is not among them.
  const kvRow = byId("optKvRow");
  kvRow.hidden = kvChoices.length === 0;
  if (kvChoices.length > 0) {
    const values = [...kvChoices];
    if (typeof own.kv === "string" && own.kv !== "" && !values.includes(own.kv)) values.push(own.kv);
    const select = byId("optKv");
    const kvDefault = inherited.kv !== null && inherited.kv !== undefined ? inherited.kv : kvChoices[0];
    fillOptSelect(select, values, own.kv, kvDefault, false);
  }

  // Requests at once, only for architectures that support it.
  const runningRow = byId("optRunningRow");
  runningRow.hidden = !runningSupported;
  if (runningSupported) {
    const values = [...RUNNING_CHOICES];
    if (typeof own.max_running === "number") values.push(own.max_running);
    const select = byId("optRunning");
    const runningDefault = inherited.max_running !== null && inherited.max_running !== undefined
      ? String(inherited.max_running) : String(DEFAULT_RUNNING);
    fillOptSelect(select, uniqueSorted(values), own.max_running, runningDefault, false);
  }

  const override = byId("optOverride");
  override.hidden = overridden.length === 0;
  override.textContent = t("opt.overridden", { flags: overridden.join(" ") });
  byId("optRestartNote").hidden = !basaltRunning();

  dialog.returnValue = ""; // Esc leaves it unchanged, so an old "save" must not survive
  const saved = await new Promise((resolve) => {
    dialog.addEventListener("close", () => resolve(dialog.returnValue === "save"), { once: true });
    dialog.showModal();
    byId("optCancel").focus();
  });
  if (!saved) return;

  // A hidden row keeps its own value as it is; a visible one sends null for "" (not set).
  const pick = (id, ownValue, numeric) => {
    const row = byId(id + "Row");
    if (row.hidden) return ownValue === undefined ? null : ownValue;
    const value = byId(id).value;
    if (value === "") return null;
    return numeric ? Number(value) : value;
  };
  const options = {
    max_context: pick("optContext", own.max_context, true),
    kv: pick("optKv", own.kv, false),
    max_running: pick("optRunning", own.max_running, true),
  };
  const written = await call("set_model_options", { index: model.index, file: model.file, options });
  if (!written.ok) return;
  showMessage(t("msg.optionsSaved"), false);
  await refreshConfigModels();
}

// ---- downloads ----

let libraryPolling = false;
let downloadTimer = null;
let downloadPollPending = false;
let downloadFile = "";
let downloadIsCheck = false;  // the current poll run is a version check (state "checking"), not a download

// All library buttons follow one flag: locked while a download or a check runs. They stay usable
// while Basalt runs, except the delete and update buttons: Basalt uses the model files, so those
// wait for a stop.
function setLibraryButtonsEnabled() {
  const locked = libraryPolling;
  const running = basaltRunning();
  for (const btn of byId("librarySection").querySelectorAll(".libraryBtn")) {
    const waitStop = btn.classList.contains("deleteBtn") || btn.classList.contains("updateBtn");
    btn.disabled = locked || (waitStop && running);
    if (waitStop) {
      btn.title = running ? t("library.stopFirst") : "";
    }
  }
  byId("libraryRefreshBtn").disabled = locked;
  byId("libraryCheckBtn").disabled = locked;
}

// The delete button of one downloaded file: asks first (askDelete), then deletes and refreshes.
function makeDeleteBtn(file) {
  const btn = document.createElement("button");
  btn.type = "button";
  btn.className = "secondary libraryBtn deleteBtn";
  btn.textContent = t("btn.delete");
  btn.addEventListener("click", () => askDelete(file));
  return btn;
}

// Ask before deleting: the file's size, and when it is a hard link, every other path of the same
// file (they are deleted too). Then delete_model and a re-read of both lists.
async function askDelete(file) {
  if (libraryPolling || state.updating) return;
  const res = await call("delete_info", { file });
  if (!res.ok) return;
  const info = res.value || {};
  if (info.running) {
    showMessage(t("msg.stopFirst"), true);
    return;
  }
  let text = t("confirm.deleteText", { size: gbText(info.size) });
  const otherLinks = Array.isArray(info.other_links) ? info.other_links : [];
  if (otherLinks.length > 0) {
    text += "\n" + t("confirm.deleteLinks", { links: otherLinks.join("\n") });
  }
  const yes = await askConfirm({ title: t("confirm.deleteTitle", { file }), text, ok: t("btn.delete") });
  if (!yes) return;
  const del = await call("delete_model", { file });
  if (!del.ok) return;
  // The backend cleared its own startup_model; if it was this file, forget it here too, otherwise
  // the next autosave would write the old name back.
  const startup = state.configModels || [];
  if (startup.some((m) => m.file === file && m.alias === state.startupModel)) {
    state.startupModel = "";
    renderStartupOptions();
  }
  showMessage(t("msg.deleted", { file, size: gbText(del.value.freed) }), false);
  await refreshConfigModels();
  await refreshLibrary();
}

function downloadPercent(status) {
  const total = typeof status.total === "number" ? status.total : 0;
  const done = typeof status.done === "number" ? status.done : 0;
  return total > 0 ? Math.min(100, Math.floor((done / total) * 100)) : 0;
}

function renderDownloadStatus(status) {
  const state_ = typeof status.state === "string" ? status.state : "";
  const file = typeof status.file === "string" ? status.file : "";
  downloadFile = file;
  // A "checking" status means the run is a version check, even if the check was started elsewhere.
  if (state_ === "checking") downloadIsCheck = true;
  const total = typeof status.total === "number" ? status.total : 0;
  const done = typeof status.done === "number" ? status.done : 0;
  const percent = downloadPercent(status);
  const box = byId("downloadBox");
  box.hidden = false;
  if (state_ === "verifying") {
    byId("downloadText").textContent = t("dl.verifying", { file, percent, done: (done / GB).toFixed(1), total: (total / GB).toFixed(1) });
  } else if (state_ === "checking") {
    byId("downloadText").textContent = t("dl.checking", { file, percent });
  } else {
    byId("downloadText").textContent = t("dl.downloading", { file, percent, done: (done / GB).toFixed(1), total: (total / GB).toFixed(1) });
  }
  byId("downloadBar").value = percent;
}

// Polls download_status every 500 ms until the backend leaves "downloading"/"verifying"/"checking".
// The final message and the refreshes happen once; transient poll errors are not shown.
// `isCheck` is said by the caller: a check with nothing to hash is over before the first poll, so it
// cannot be told from the status alone.
function startDownloadPolling(isCheck = false) {
  libraryPolling = true;
  downloadIsCheck = isCheck;
  setLibraryButtonsEnabled();
  byId("downloadBox").hidden = false;
  if (downloadTimer !== null) clearInterval(downloadTimer);
  let finished = false;
  const poll = async () => {
    if (downloadPollPending) return;
    downloadPollPending = true;
    try {
      const status = await invoke("download_status");
      const state_ = status && typeof status.state === "string" ? status.state : "idle";
      if (state_ === "downloading" || state_ === "verifying" || state_ === "checking") {
        renderDownloadStatus(status);
      } else if (!finished) {
        finished = true;
        clearInterval(timer);
        downloadTimer = null;
        libraryPolling = false;
        const wasCheck = downloadIsCheck;
        downloadIsCheck = false;
        setLibraryButtonsEnabled();
        byId("downloadBox").hidden = true;
        if (state_ === "done") {
          showMessage(wasCheck ? t("msg.checkDone") : t("msg.downloadDone", { file: status.file || downloadFile }), false);
        } else if (state_ === "failed") {
          showMessage(wasCheck ? t("msg.checkFailed", { message: status.message || "" })
            : t("msg.downloadFailed", { message: status.message || "" }), true);
        } else if (state_ === "cancelled") {
          showMessage(wasCheck ? t("msg.checkCancelled") : t("msg.downloadCancelled"), false);
        }
        // The lists (and the config they were read from) change with the download; a version
        // check changes the versions the library reports.
        await refreshConfigModels();
        await refreshLibrary();
      }
    } catch (e) {
      // Transient polling errors are not shown; the next tick retries.
    } finally {
      downloadPollPending = false;
    }
  };
  const timer = setInterval(poll, 500);
  poll();
}

// Ask before downloading; the question names the file, its size, the free space and the config
// file that gets written. Then start_download and poll.
async function askDownload(repo, file) {
  if (libraryPolling || state.updating) return;
  const size = (file.size / GB).toFixed(1);
  const config = configPathText();
  const params = { file: file.file, size, config };
  let text;
  if (typeof (state.library || {}).free_bytes === "number") {
    text = t("confirm.downloadText", { ...params, free: (state.library.free_bytes / GB).toFixed(1) });
  } else {
    text = t("confirm.downloadTextNoSpace", params);
  }
  const yes = await askConfirm({ title: t("confirm.downloadTitle", params), text, ok: t("btn.download"), context: true });
  if (!yes) return;
  const context = Number(byId("confirmContext").value);
  startDownload(repo, file, Number.isInteger(context) && context > 0 ? context : DOWNLOAD_CONTEXT);
}

// `maxContext` is the context the download question picked; it is written into the config entry
// (capped at the model's own context length by the backend).
async function startDownload(repo, file, maxContext) {
  if (libraryPolling) return;
  const res = await call("start_download", { repo, file: file.file, maxContext: maxContext === undefined ? null : maxContext });
  if (!res.ok) return;
  startDownloadPolling();
}

// Ask before updating an outdated model: the new version is downloaded and verified first, and
// only then replaces the old one. Same guard as askDownload.
async function askUpdate(libraryFile) {
  if (libraryPolling || state.updating) return;
  const yes = await askConfirm({
    title: t("confirm.updateModelTitle", { file: libraryFile.file }),
    text: t("confirm.updateModelText", { size: gbText(libraryFile.size) }),
    ok: t("btn.updateModel"),
  });
  if (!yes || libraryPolling || state.updating) return;
  startDownload(libraryFile.repo, libraryFile);
}

// The "check versions" button: hashes the downloaded model files in the background so the library
// can say which ones are outdated. The same polling as downloads shows the progress.
async function checkVersions() {
  if (libraryPolling) return;
  if (state.library === null) await refreshLibrary();
  const res = await call("check_versions");
  if (res.ok) startDownloadPolling(true);
}

// The backend keeps the .part; the polling that is already running sees "cancelled".
async function cancelDownload() {
  await call("cancel_download");
}

// ---- polling ----

async function pollStatus() {
  if (state.statusPollPending) return;
  state.statusPollPending = true;
  try {
    const status = await invoke("status");
    const previous = state.lastStateName;
    lastStatus = status;
    renderStatus(status);
    if ((stateNameOf(status) === "Stopped" || stateNameOf(status) === "Failed") && previous !== stateNameOf(status)) {
      runChecks(false);
    }
  } catch (e) {
    // Transient polling errors are not shown; the next poll retries.
  } finally {
    state.statusPollPending = false;
  }
}

// ---- log tab ----

// While the log tab is open the tail is refreshed every second. Reading is silent: the file may
// be missing and the next tick tries again.
async function readLog() {
  if (state.logReadPending) return;
  state.logReadPending = true;
  try {
    const text = await invoke("read_log", { previous: state.logPrevious });
    const view = byId("logView");
    const content = typeof text === "string" && text !== "" ? text : t("log.empty");
    // Follow the tail only when the user was already at the bottom.
    const atBottom = view.scrollHeight - view.scrollTop - view.clientHeight < 40;
    view.textContent = content;
    if (atBottom) view.scrollTop = view.scrollHeight;
  } catch (e) {
    // A transient read failure is not shown; the next tick retries.
  } finally {
    state.logReadPending = false;
  }
}

function startLog() {
  if (state.logTimer !== null) clearInterval(state.logTimer);
  readLog();
  state.logTimer = setInterval(readLog, 1000);
}

function stopLog() {
  if (state.logTimer !== null) {
    clearInterval(state.logTimer);
    state.logTimer = null;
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
        await pollStatus();
      }
    } else {
      const saved = await call("save_settings", { settings: gatherSettings() });
      if (saved.ok) {
        const res = await call("start");
        if (res.ok) {
          state.hasStartedThisSession = true;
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
  if (state.keyPresent) {
    const yes = await askConfirm({ title: t("confirm.generateKeyTitle"), text: t("confirm.generateKey"), ok: t("btn.generateKey") });
    if (!yes) return;
  }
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
  renderStartupOptions();
  if (state.configModels !== null) renderLocalModels();
  if (lastStatus) renderModels(lastStatus);
  if (state.lastTailscale !== undefined) renderTailscale(state.lastTailscale);
  renderUpdateNotices();
  renderKeyStatus({ present: state.keyPresent });
  if (state.library) renderLibrary(state.library);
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
  byId("tabBtnBasalt").addEventListener("click", () => showTab("Basalt"));
  byId("tabBtnSettings").addEventListener("click", () => showTab("Settings"));
  byId("tabBtnLog").addEventListener("click", () => showTab("Log"));
  byId("logPrevious").addEventListener("change", () => {
    state.logPrevious = byId("logPrevious").checked;
    readLog();
  });
  // The Basalt page is not part of this document: tell Rust whenever its box or what is over it changes.
  window.addEventListener("resize", syncView);
  new window.ResizeObserver(syncView).observe(byId("basaltBox"));
  for (const dialog of document.querySelectorAll("dialog")) {
    new MutationObserver(syncView).observe(dialog, { attributes: true, attributeFilter: ["open"] });
  }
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

  // The startup model is a settings field like the others: it is saved through the debounce.
  byId("startupModel").addEventListener("change", () => {
    state.startupModel = byId("startupModel").value;
    scheduleChecks();
  });

  // The model library stays usable while Basalt runs.
  byId("libraryRefreshBtn").addEventListener("click", refreshLibrary);
  byId("libraryCheckBtn").addEventListener("click", checkVersions);
  byId("downloadCancelBtn").addEventListener("click", cancelDownload);
  byId("downloadLimit").addEventListener("change", changeDownloadLimit);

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
  for (const id of ["configFile", "port", "allowedHosts", "effortEnd", "extraArgs", "afterUpdate", "closeBehavior", "minimizeToTray", "keyFile", "hostCustom"]) {
    byId(id).addEventListener("change", scheduleChecks);
  }
  // The language is saved and applied at once, then everything drawn from data is redrawn.
  byId("languageSelect").addEventListener("change", changeLanguage);

  // The vision switch: saved through the debounce, and the restart note follows right away.
  byId("vision").addEventListener("change", () => {
    renderVisionNote();
    scheduleChecks();
  });

  // The memory numbers: saved through the debounce, and the restart note follows right away.
  for (const id of ["idleUnload", "convCache"]) {
    byId(id).addEventListener("change", () => {
      renderMemoryNote();
      scheduleChecks();
    });
  }

  byId("saveKeyBtn").addEventListener("click", saveKey);
  byId("generateKeyBtn").addEventListener("click", generateKey);
  byId("revealKeyBtn").addEventListener("click", revealKey);
  byId("copyKeyBtn").addEventListener("click", copyKey);

  byId("checkUpdateBtn").addEventListener("click", () => doCheckUpdates(true));
  byId("updateBtn").addEventListener("click", startUpdate);
  byId("updateNotesBtn").addEventListener("click", () => {
    if (state.lastInfo && state.lastInfo.page) call("open_link", { url: state.lastInfo.page });
  });
  byId("newsDismissBtn").addEventListener("click", () => {
    call("dismiss_news");
    byId("newsBanner").hidden = true;
  });
}

async function init() {
  wireEvents();
  showTab("Settings");
  // The backend resolves "auto" against Windows' display language; ask before drawing anything.
  const lang = await invoke("ui_language").catch(() => null);
  window.I18N.setLang(typeof lang === "string" ? lang : "zh-TW");
  const settingsRes = await call("get_settings");
  if (settingsRes.ok) {
    fillSettingsForm(settingsRes.value);
    refreshConfigModels();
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
  startUpdateChecks();
  // The model library is fetched in the background last: a slow network must not hold up init.
  refreshLibrary();
  // A page reload during a download or a version check: the backend still says
  // "downloading"/"verifying"/"checking", so keep polling it.
  try {
    const download = await invoke("download_status");
    if (download && (download.state === "downloading" || download.state === "verifying" || download.state === "checking")) {
      startDownloadPolling();
    }
  } catch (e) {
    // No status (yet): nothing to continue.
  }
  // A page reload during an update: the backend still says "running", so keep polling it.
  try {
    const progress = await invoke("update_status");
    if (progress && progress.state === "running") {
      setUpdating(true);
      startUpdatePolling();
    }
  } catch (e) {
    // No status (yet): nothing to continue.
  }
}

init();
