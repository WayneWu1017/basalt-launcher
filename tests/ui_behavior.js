// Behaviour tests for ui/: loads the real page in jsdom with a fake backend, then clicks, types and sends
// messages. Run: node tests/ui_behavior.js [7|8|9|10|11|12|13|14]  (7 = one window and log tab, 8 = also update/news banners,
// 9 = also the startup model and the model library, 10 = also deleting a model,
// 11 = also version marks, updating a model and checking versions,
// 12 = also the vision switch, 13 = also the idle-unload and conversation-cache numbers,
// 14 = also the per-model options of a downloaded model,
// Needs jsdom, which is not a project dependency: install it anywhere and point NODE_PATH at its
// node_modules, for example  npm i --prefix %TEMP%\jsdom jsdom@26  then  set NODE_PATH=%TEMP%\jsdom\node_modules
const fs = require("fs");
const path = require("path");
const { JSDOM } = require("jsdom");

const stage = Number(process.argv[2] || 15);
const ui = path.join(__dirname, "..", "ui");
const read = (f) => fs.readFileSync(path.join(ui, f), "utf8");
const VIEW = "http://127.0.0.1:18080/";
const DAY = 24 * 60 * 60 * 1000;

const baseSettings = () => ({
  basalt_dir: "D:\\basalt\\old", config_file: "basalt_config.json", host: "127.0.0.1", port: 18080,
  allowed_hosts: [], env: [], effort_end: false, vision: false, idle_unload_min: 0, conversation_cache_gib: 0,
  extra_args: "", close_stops_basalt: false,
  minimize_to_tray: false, language: "en", key_file: "k.txt", after_update: "python patch.py {dir}",
  startup_model: "", download_limit_mbs: 10,
});
const noNews = () => ({ new_repos: [], files: [] });
const GB = 1024 * 1024 * 1024;

const flush = async () => { for (let i = 0; i < 8; i++) await new Promise((r) => setImmediate(r)); };

async function boot(overrides = {}) {
  const dom = new JSDOM(read("index.html").replace(/<script[^>]*><\/script>/g, ""), {
    url: "http://tauri.localhost/", runScripts: "outside-only", pretendToBeVisual: true,
  });
  const w = dom.window;
  const calls = [];
  const backend = {
    settings: baseSettings(),
    run: "Stopped",
    log: { false: "line one\nline two", true: "old line" },
    info: { current: "v0.7.1", latest: "v0.7.1", newer: false, page: "https://github.com/jesdga95/basalt/releases", news: noNews(), errors: [] },
    progress: [{ state: "idle", step: "", percent: null, message: "" }],
    loadError: null,
    visionOn: false,
    idleOn: 0,
    cacheOn: 0,
    configModels: [
      { index: 0, alias: "qwen", file: "qwen.basalt", size: 3 * GB, max_context: null, kv: null, max_running: null, max_running_supported: true, kv_default: "fp16" },
      { index: 1, alias: "llama", file: "llama.basalt", size: null, max_context: null, kv: null, max_running: null, max_running_supported: false, kv_default: null },
    ],
    // What model_options reports; the tests that need other fields set backend.modelOptions.
    modelOptions: () => ({
      own: { max_context: null, kv: null, max_running: null },
      inherited: { max_context: null, kv: null, max_running: null },
      context_length: 262144,
      kv_choices: ["fp16", "int8", "nvfp4"],
      max_running_supported: true,
      overridden: [],
    }),
    library: {
      files: [
        { repo: "jesdga/Qwen", file: "q8.basalt", size: 5 * GB, state: "absent", part_bytes: 0, in_config: false },
        { repo: "jesdga/Qwen", file: "q4.basalt", size: 2 * GB, state: "partial", part_bytes: 1 * GB, in_config: false },
        // The only file of Zed in the config is already downloaded: Zed still counts as in use.
        { repo: "jesdga/Zed", file: "have.basalt", size: 1 * GB, state: "present", part_bytes: 0, in_config: true },
        { repo: "jesdga/Zed", file: "z.basalt", size: 1 * GB, state: "absent", part_bytes: 0, in_config: false },
        { repo: "jesdga/Other", file: "x.basalt", size: 1 * GB, state: "present", part_bytes: 0, in_config: false },
      ],
      free_bytes: 50 * GB,
      errors: [],
    },
    downloadStates: [{ state: "idle", file: "", done: 0, total: 0, message: "" }],
    // What delete_info reports; the tests that need Basalt "running" also set backend.run.
    deleteInfo: { size: 3 * GB, other_links: ["D:\\basalt\\v0\\models\\qwen.basalt"], running: false },
    ...overrides,
  };
  const handlers = {
    ui_language: () => "en",
    get_settings: () => structuredClone(backend.settings),
    save_settings: ({ settings }) => { backend.settings = structuredClone(settings); },
    key_status: () => ({ present: true }),
    reveal_key: () => "secret-key",
    run_checks: () => [],
    detect_tailscale: () => "NotInstalled",
    detect_basalt: () => [],
    list_configs: () => ["basalt_config.json"],
    status: () => ({ state: backend.run === "Failed" ? { Failed: { exit_code: 1, last_lines: ["boom"] } } : backend.run, models: backend.statusModels || [], effort_end_on: false, vision_on: backend.visionOn, idle_unload_min: backend.idleOn, conversation_cache_gib: backend.cacheOn, patch_present: null, view_url: VIEW, load_error: backend.loadError }),
    start: () => { backend.run = "Starting"; },
    stop: () => { backend.run = "Stopped"; },
    read_log: ({ previous }) => backend.log[previous],
    check_updates: () => structuredClone(backend.info),
    start_update: () => {},
    update_status: () => (backend.progress.length > 1 ? backend.progress.shift() : backend.progress[0]),
    dismiss_news: () => {},
    open_link: () => {},
    config_models: () => structuredClone(backend.configModels),
    model_library: () => structuredClone(backend.library),
    start_download: ({ repo, file, maxContext }) => { backend.lastDownload = { repo, file, maxContext }; backend.downloadStates = [{ state: "downloading", file, done: 0, total: 5 * GB, message: "" }]; },
    set_download_limit: ({ mbps }) => { backend.limitCalls = backend.limitCalls || []; backend.limitCalls.push(mbps); backend.settings.download_limit_mbs = mbps; },
    download_status: () => (backend.downloadStates.length > 1 ? backend.downloadStates.shift() : backend.downloadStates[0]),
    cancel_download: () => { backend.downloadStates = [{ state: "cancelled", file: "q8.basalt", done: 1 * GB, total: 5 * GB, message: "" }]; },
    check_versions: () => { backend.downloadStates = backend.checkResult
      ? structuredClone(backend.checkResult)
      : [{ state: "checking", file: "qwen.basalt", done: 0, total: 3 * GB, message: "" }]; },
    delete_info: () => structuredClone(backend.deleteInfo),
    model_options: () => structuredClone(backend.modelOptions()),
    set_model_options: ({ index, file, options }) => { backend.savedOptions = { index, file, options }; },
    basalt_view: () => (backend.viewAnswer ? backend.viewAnswer() : undefined),
    delete_model: ({ file }) => {
      const gone = backend.configModels.filter((m) => m.file === file);
      backend.configModels = backend.configModels.filter((m) => m.file !== file);
      const size = gone.reduce((sum, m) => sum + (typeof m.size === "number" ? m.size : 0), 0);
      return { freed: size > 0 ? size : 3 * GB };
    },
  };
  w.__TAURI__ = { core: { invoke: async (name, args) => {
    calls.push({ name, args });
    if (!handlers[name]) throw "unknown command " + name;
    return handlers[name](args || {});
  } } };

  // Fake timers, so the test decides when polls and debounces happen.
  let now = 0, nextId = 1;
  const timers = new Map();
  w.setTimeout = (fn, ms = 0) => { const id = nextId++; timers.set(id, { fn, at: now + ms }); return id; };
  w.setInterval = (fn, ms) => { const id = nextId++; timers.set(id, { fn, at: now + ms, every: ms }); return id; };
  w.clearTimeout = w.clearInterval = (id) => { timers.delete(id); };
  const advance = async (ms) => {
    const end = now + ms;
    for (;;) {
      let pick = null;
      for (const [id, t] of timers) if (t.at <= end && (!pick || t.at < pick[1].at)) pick = [id, t];
      if (!pick) break;
      const [id, t] = pick;
      now = t.at;
      if (t.every) t.at += t.every; else timers.delete(id);
      t.fn();
      await flush();
    }
    now = end;
    await flush();
  };
  // jsdom has no modal dialogs: just enough of showModal/close for the confirm box.
  Object.assign(w.HTMLDialogElement.prototype, {
    showModal() { this.open = true; },
    close(value) {
      if (!this.open) return;
      if (value !== undefined) this.returnValue = value;
      this.open = false;
      this.dispatchEvent(new w.Event("close"));
    },
  });
  w.document.addEventListener("click", (e) => {
    const button = e.target.closest("dialog button");
    if (button) { e.preventDefault(); button.closest("dialog").close(button.value); }
  });
  w.confirm = () => { throw new Error("window.confirm must not be used"); };
  // jsdom lays nothing out: the box for the Basalt page gets a size, none while its tab is hidden.
  backend.box = { left: 0, top: 138.5, width: 1200, height: 761.5 };
  Object.defineProperty(w, "devicePixelRatio", { value: 1, writable: true });
  const box = w.document.querySelector(".frameBox");
  box.getBoundingClientRect = () => {
    const b = box.closest("[hidden]") ? { left: 0, top: 0, width: 0, height: 0 } : backend.box;
    return { ...b, right: b.left + b.width, bottom: b.top + b.height };
  };
  const resizeObservers = [];
  w.ResizeObserver = class { constructor(fn) { resizeObservers.push(fn); } observe() {} };

  w.eval(read("i18n.js"));
  w.eval(read("app.js"));
  await flush();
  const $ = (id) => w.document.getElementById(id);
  const click = async (id) => { $(id).click(); await flush(); };
  const setRun = async (name) => { backend.run = name; await advance(1000); };
  // Click a JS-built element (the library rows have no ids) and wait for the calls it makes.
  const clickBtn = async (el) => { el.click(); await flush(); };
  const count = (name) => calls.filter((c) => c.name === name).length;
  const intervals = () => [...timers.values()].map((t) => t.every).filter(Boolean);
  const views = () => calls.filter((c) => c.name === "basalt_view").map((c) => c.args.view);
  const boxResized = async () => { resizeObservers.forEach((fn) => fn([])); await flush(); };
  return { w, $, click, clickBtn, setRun, advance, backend, calls, count, intervals, views, boxResized };
}

const tests = [];
const test = (forStage, name, fn) => tests.push({ forStage, name, fn });
function ok(cond, what) { if (!cond) throw new Error(what); }
const eq = (a, b, what) => ok(JSON.stringify(a) === JSON.stringify(b), `${what}: got ${JSON.stringify(a)}, want ${JSON.stringify(b)}`);
const shown = (el) => !el.hidden && !el.closest("[hidden]");
const only = ($, id) => eq(["tabBasalt", "tabSettings", "tabLog"].filter((t) => !$(t).hidden), [id], "the one visible tab");

// ---- stage 7: one window ----

test(7, "starts on the settings tab, without the old second-window button", async () => {
  const { $, calls } = await boot();
  only($, "tabSettings");
  ok(!$("openStatusBtn"), "openStatusBtn must be gone");
  ok(!calls.some((c) => c.name === "open_status"), "open_status must not be called");
});

test(7, "tab buttons switch tabs and mark the active one", async () => {
  const { $, click } = await boot();
  await click("tabBtnLog");
  only($, "tabLog");
  ok($("tabBtnLog").classList.contains("active"), "active class");
  eq($("tabBtnLog").getAttribute("aria-selected"), "true", "aria-selected");
  ok(!$("tabBtnSettings").classList.contains("active"), "old tab no longer active");
});

test(7, "the log tab shows the log, follows it, and can show the previous run", async () => {
  const { $, click, advance, backend, calls, count } = await boot();
  await advance(3000);
  eq(count("read_log"), 0, "no log reads while the tab is closed");
  await click("tabBtnLog");
  await advance(1000);
  eq($("logView").textContent, "line one\nline two", "log text");
  backend.log.false = "line three";
  await advance(1000);
  eq($("logView").textContent, "line three", "log follows");
  $("logPrevious").click();
  await flush();
  eq(calls.filter((c) => c.name === "read_log").pop().args, { previous: true }, "read_log args");
  eq($("logView").textContent, "old line", "previous log");
  backend.log.true = "";
  await advance(1000);
  ok($("logView").textContent.length > 0, "an empty log shows a placeholder text");
  await click("tabBtnSettings");
  const before = count("read_log");
  await advance(3000);
  eq(count("read_log"), before, "reading stops after leaving the tab");
});

// The Basalt page is a native child webview that Rust lays over .frameBox; the page only says where.
const SHOWN = { x: 0, y: 139, width: 1200, height: 761, visible: true };
const last = (list) => list[list.length - 1];

test(7, "ready places Basalt over its box once and switches to it only on the change", async () => {
  const { $, click, setRun, views } = await boot();
  ok(views().every((v) => v === null), "no view while stopped: " + JSON.stringify(views()));
  await setRun("Ready");
  only($, "tabBasalt");
  eq(last(views()), SHOWN, "placed over the box");
  ok($("framePlaceholder").hidden, "placeholder hidden");
  const sent = views().length;
  await setRun("Ready");
  await setRun("Ready");
  eq(views().length, sent, "nothing is sent while nothing changes");
  await click("tabBtnSettings");
  await setRun("Ready");
  only($, "tabSettings");
  eq(views().length, sent + 1, "one call to hide it");
  eq(last(views()).visible, false, "hidden on another tab");
  await click("tabBtnBasalt");
  eq(last(views()), SHOWN, "back with the tab");
});

test(7, "stopping closes the Basalt view; failing goes to the settings tab", async () => {
  const { $, click, setRun, views } = await boot();
  await setRun("Ready");
  await setRun("Stopped");
  eq(last(views()), null, "view closed");
  await click("tabBtnBasalt");
  ok(shown($("framePlaceholder")) && $("framePlaceholder").textContent.trim() !== "", "placeholder text");
  eq(last(views()), null, "opening the tab does not bring it back");
  await setRun("Failed");
  only($, "tabSettings");
  ok(shown($("failurePanel")), "failure panel visible");
});

test(7, "the view follows the box, in physical pixels", async () => {
  const { w, setRun, views, backend, boxResized } = await boot();
  await setRun("Ready");
  backend.box = { left: 0, top: 200, width: 800, height: 400 };
  await boxResized();
  eq(last(views()), { x: 0, y: 200, width: 800, height: 400, visible: true }, "after the box changed");
  w.devicePixelRatio = 1.5;
  w.dispatchEvent(new w.Event("resize"));
  await flush();
  eq(last(views()), { x: 0, y: 300, width: 1200, height: 600, visible: true }, "scaled display");
});

test(7, "an open dialog hides the view, which nothing in the page can cover", async () => {
  const { $, setRun, views } = await boot();
  await setRun("Ready");
  $("confirmDialog").showModal();
  await flush();
  eq(last(views()).visible, false, "hidden under the dialog");
  $("confirmDialog").close("cancel");
  await flush();
  eq(last(views()), SHOWN, "back after the dialog");
});

test(7, "view calls go one at a time and a failed one is retried", async () => {
  const { $, setRun, advance, backend, views, boxResized } = await boot();
  let release;
  backend.viewAnswer = () => new Promise((resolve) => { release = resolve; });
  const before = views().length;
  await setRun("Ready");
  backend.box = { left: 0, top: 200, width: 800, height: 400 };
  await boxResized();
  eq(views().length, before + 1, "the second call waits for the first");
  backend.viewAnswer = () => Promise.reject("no webview");
  release();
  await flush();
  ok(views().length >= before + 2, "then the newer place is sent");
  ok($("message").textContent.includes("no webview") && $("message").classList.contains("error"), "the failure shows");
  backend.viewAnswer = null;
  await advance(1000);
  eq(last(views()), { x: 0, y: 200, width: 800, height: 400, visible: true }, "retried by the next poll");
});

test(7, "the after-update command is loaded and saved", async () => {
  const { w, $, advance, backend } = await boot();
  eq($("afterUpdate").value, "python patch.py {dir}", "filled from settings");
  $("afterUpdate").value = "cmd /c echo {dir}";
  $("afterUpdate").dispatchEvent(new w.Event("change"));
  await advance(1000);
  eq(backend.settings.after_update, "cmd /c echo {dir}", "saved");
});

// ---- stage 8: update and new-model notices ----

const newer = () => ({ current: "v0.7.1", latest: "v0.7.2", newer: true, page: "https://github.com/jesdga95/basalt/releases/tag/v0.7.2", news: noNews(), errors: [] });

test(8, "checks once at start and again every 24 hours, silently on errors", async () => {
  const { $, advance, backend, count, intervals } = await boot({ info: { ...newer(), newer: false, latest: null, errors: ["offline"] } });
  eq(count("check_updates"), 1, "one check at start");
  ok(!$("message").textContent.includes("offline"), "no error shown for the automatic check");
  ok(!shown($("updateBanner")) && !shown($("newsBanner")), "no banners");
  ok(intervals().includes(DAY), "a 24 hour interval");
  backend.info = newer();
  await advance(DAY);
  eq(count("check_updates"), 2, "checked again");
  ok(shown($("updateBanner")), "banner after the daily check");
});

test(8, "editing a setting does not cancel the daily check", async () => {
  const { w, $, advance, count } = await boot();
  $("port").dispatchEvent(new w.Event("change"));
  await advance(1000);
  await advance(DAY);
  eq(count("check_updates"), 2, "the daily check still runs");
});

test(8, "after an update a language change does not bring the old banner back", async () => {
  const { w, $, click, advance, backend } = await boot({ info: newer() });
  backend.progress = [{ state: "done", step: "", percent: null, message: "D:\\basalt\\new" }];
  await click("updateBtn");
  await click("confirmOk");
  await advance(1000);
  $("languageSelect").dispatchEvent(new w.Event("change"));
  await advance(1000);
  ok(!shown($("updateBanner")), "banner stays gone");
});

test(8, "the manual check does not say up to date when the current version is unreadable", async () => {
  const { $, click, backend } = await boot();
  backend.info = { ...backend.info, current: null };
  await click("checkUpdateBtn");
  ok(/讀不到目前的 Basalt 版本|Cannot read the current Basalt version/.test($("message").textContent), "says why: " + $("message").textContent);
  ok($("message").classList.contains("error"), "as an error");
});

test(8, "the manual check reports errors and up-to-date", async () => {
  const { $, click, backend } = await boot();
  await click("checkUpdateBtn");
  ok($("message").textContent.includes("v0.7.1"), "up to date message names the version: " + $("message").textContent);
  backend.info = { ...backend.info, errors: ["offline"] };
  await click("checkUpdateBtn");
  ok($("message").textContent.includes("offline"), "error shown");
  ok($("message").classList.contains("error"), "as an error");
});

test(8, "a newer release shows a banner with both versions and a link to the notes", async () => {
  const { $, click, calls } = await boot({ info: newer() });
  ok(shown($("updateBanner")), "banner");
  ok($("updateText").textContent.includes("v0.7.2") && $("updateText").textContent.includes("v0.7.1"), "versions: " + $("updateText").textContent);
  await click("updateNotesBtn");
  eq(calls.filter((c) => c.name === "open_link").pop().args, { url: newer().page }, "notes link");
});

test(8, "new models are listed, linked and dismissable", async () => {
  const info = { ...newer(), newer: false, news: { new_repos: ["jesdga/New-Model"], files: [{ repo: "jesdga/Qwen", file: "q8.basalt", updated: false }, { repo: "jesdga/Qwen", file: "q4.basalt", updated: true }] } };
  const { $, click, calls, count } = await boot({ info });
  ok(shown($("newsBanner")), "news banner");
  const rows = [...$("newsList").children];
  eq(rows.length, 3, "one row each");
  const text = $("newsList").textContent;
  ok(text.includes("New-Model") && text.includes("q8.basalt") && text.includes("q4.basalt"), "names: " + text);
  rows[0].querySelector("button").click();
  await flush();
  eq(calls.filter((c) => c.name === "open_link").pop().args, { url: "https://huggingface.co/jesdga/New-Model" }, "repo link");
  await click("newsDismissBtn");
  eq(count("dismiss_news"), 1, "dismissed");
  ok(!shown($("newsBanner")), "hidden");
});

test(8, "one click update: locks the form, shows progress, then takes the new folder", async () => {
  const { $, click, advance, backend, count } = await boot({ info: newer() });
  backend.progress = [
    { state: "running", step: "download", percent: 40, message: "" },
    { state: "running", step: "download", percent: 40, message: "" },
    { state: "done", step: "", percent: null, message: "D:\\basalt\\new" },
  ];
  await click("updateBtn");
  await click("confirmOk");
  eq(count("start_update"), 1, "started");
  await advance(500);
  ok($("updateText").textContent.includes("40"), "percent shown: " + $("updateText").textContent);
  ok($("basaltDir").disabled && $("updateBtn").disabled && $("checkUpdateBtn").disabled, "locked while updating");
  await advance(1000);
  ok(!$("basaltDir").disabled, "a status poll must not leave the form locked after the update");
  backend.settings.basalt_dir = "D:\\basalt\\new";
  await advance(2000);
  ok(!shown($("updateBanner")), "banner gone");
  ok(!$("checkUpdateBtn").disabled, "unlocked");
});

test(8, "after an update the form holds the new folder, so autosave cannot undo it", async () => {
  const { w, $, click, advance, backend } = await boot({ info: newer() });
  backend.progress = [{ state: "done", step: "", percent: null, message: "D:\\basalt\\new" }];
  backend.settings.basalt_dir = "D:\\basalt\\new";
  await click("updateBtn");
  await click("confirmOk");
  await advance(1000);
  eq($("basaltDir").value, "D:\\basalt\\new", "form refilled");
  $("port").dispatchEvent(new w.Event("change"));
  await advance(1000);
  eq(backend.settings.basalt_dir, "D:\\basalt\\new", "still the new folder after autosave");
});

test(8, "the status poll does not unlock the form during an update", async () => {
  const { $, click, advance, backend } = await boot({ info: newer() });
  backend.progress = [{ state: "running", step: "extract", percent: null, message: "" }];
  await click("updateBtn");
  await click("confirmOk");
  await advance(3000);
  ok($("basaltDir").disabled, "still locked after several status polls");
});

test(8, "a failed update shows why and can be retried", async () => {
  const { $, click, advance, backend, count } = await boot({ info: newer() });
  backend.progress = [{ state: "failed", step: "", percent: null, message: "hash mismatch" }];
  await click("updateBtn");
  await click("confirmOk");
  await advance(1000);
  ok($("message").textContent.includes("hash mismatch") && $("message").classList.contains("error"), "error shown");
  ok(shown($("updateBanner")) && !$("updateBtn").disabled, "can retry");
  await click("updateBtn");
  await click("confirmOk");
  eq(count("start_update"), 2, "retried");
});

test(8, "the update asks in our own dialog and starts only on ok", async () => {
  const { $, click, count } = await boot({ info: newer() });
  await click("updateBtn");
  ok($("confirmDialog").open, "dialog open");
  ok($("confirmTitle").textContent.includes("v0.7.2"), "title names the version: " + $("confirmTitle").textContent);
  eq(count("start_update"), 0, "nothing before the answer");
  await click("confirmCancel");
  ok(!$("confirmDialog").open, "closed");
  eq(count("start_update"), 0, "cancel");
  await click("updateBtn");
  await click("confirmOk");
  eq(count("start_update"), 1, "ok");
});

test(8, "closing the dialog with Esc after an earlier ok does not update", async () => {
  const { $, click, advance, backend, count } = await boot({ info: newer() });
  backend.progress = [{ state: "failed", step: "", percent: null, message: "x" }];
  await click("updateBtn");
  await click("confirmOk");
  await advance(1000);
  await click("updateBtn");
  $("confirmDialog").close(); // what Esc does: no new return value
  await flush();
  eq(count("start_update"), 1, "only the first one");
});

// ---- stage 9: the startup model and the model library ----

const libraryButtonsIn = ($, repo) => [...$("remoteModels").querySelector(`details[data-repo="${repo}"]`).querySelectorAll("button")];

test(9, "the startup model list comes from the config and is saved", async () => {
  const { w, $, advance, backend } = await boot();
  const values = [...$("startupModel").options].map((o) => o.value);
  eq(values, ["", "qwen", "llama", "(none)"], "options");
  ok($("startupModel").options[0].textContent.includes("qwen"), "the follow option names the first alias");
  $("startupModel").value = "llama";
  $("startupModel").dispatchEvent(new w.Event("change"));
  await advance(1000);
  eq(backend.settings.startup_model, "llama", "saved");
  // A saved value that is not in the list still shows up.
  const second = await boot({ settings: { ...baseSettings(), startup_model: "ghost" } });
  const ghost = [...second.$("startupModel").options].find((o) => o.value === "ghost");
  ok(ghost && ghost.textContent.includes("(not in the config)"), "a saved value outside the list: " + (ghost && ghost.textContent));
});

test(9, "the library lists what is not downloaded, grouped, with sizes", async () => {
  const { $ } = await boot();
  const repos = [...$("remoteModels").querySelectorAll("details")];
  eq(repos.map((d) => d.dataset.repo), ["jesdga/Zed", "jesdga/Qwen", "jesdga/Other"], "grouped by repo, the one in the config first");
  ok(repos[0].open && !repos[1].open && !repos[2].open, "only the repo with something in the config is open");
  const text = $("remoteModels").textContent;
  ok(text.includes("Zed") && text.includes("1 file"), "summary names the repo and the count: " + text);
  ok(text.includes("q8") && text.includes("5.0 GB") && text.includes("Resume"), "file name without .basalt, size, resume button: " + text);
  ok(!text.includes("x.basalt") || !text.includes("Download"), "a present file not in the config shows, a full one in it does not");
  const local = [...$("localModels").children];
  eq(local.length, 1, "only models with a size are listed as downloaded");
  ok(local[0].textContent.includes("qwen") && local[0].textContent.includes("3.0 GB"), "alias and size: " + local[0].textContent);
  ok($("libraryNote").textContent.includes("50.0 GB"), "free space: " + $("libraryNote").textContent);
  ok($("downloadBox").hidden, "no download box at rest");
});

test(9, "a download asks first, shows progress and refreshes when done", async () => {
  const { $, click, advance, backend, calls, count } = await boot();
  const buttons = libraryButtonsIn($, "jesdga/Qwen");
  buttons[0].click();
  await flush();
  ok($("confirmDialog").open, "dialog open");
  ok($("confirmTitle").textContent.includes("q8.basalt"), "title names the file: " + $("confirmTitle").textContent);
  ok($("confirmText").textContent.includes("5.0 GB") && $("confirmText").textContent.includes("50.0 GB") && $("confirmText").textContent.includes("basalt_config.json"),
    "body has size, free space and the config: " + $("confirmText").textContent);
  eq(count("start_download"), 0, "nothing before the answer");
  await click("confirmCancel");
  eq(count("start_download"), 0, "cancel");
  buttons[0].click();
  await flush();
  await click("confirmOk");
  eq(count("start_download"), 1, "started");
  eq(calls.filter((c) => c.name === "start_download")[0].args, { repo: "jesdga/Qwen", file: "q8.basalt", maxContext: 131072 }, "arguments");
  const before = count("model_library");
  backend.downloadStates = [{ state: "done", file: "q8.basalt", done: 5 * GB, total: 5 * GB, message: "" }];
  await advance(500);
  ok($("downloadBox").hidden, "box hidden when done");
  eq(count("model_library"), before + 1, "list refreshed");
  ok($("message").textContent.includes("q8.basalt"), "says so: " + $("message").textContent);
});

test(9, "cancel is sent and buttons come back", async () => {
  const { $, click, advance, backend, count } = await boot();
  const buttons = libraryButtonsIn($, "jesdga/Qwen");
  buttons[0].click();
  await flush();
  await click("confirmOk");
  backend.downloadStates = [{ state: "downloading", file: "q8.basalt", done: 2.5 * GB, total: 5 * GB, message: "" }];
  await advance(500);
  ok(!$("downloadBox").hidden && $("downloadText").textContent.includes("50%"), "progress shown: " + $("downloadText").textContent);
  ok(libraryButtonsIn($, "jesdga/Qwen").every((b) => b.disabled), "locked while downloading");
  $("downloadCancelBtn").click();
  await flush();
  eq(count("cancel_download"), 1, "cancel sent");
  await advance(500);
  ok($("downloadBox").hidden, "box hidden after cancel");
  ok(libraryButtonsIn($, "jesdga/Qwen").every((b) => !b.disabled), "buttons come back");
});

test(9, "adding a local file needs no confirmation", async () => {
  const { $, click, count } = await boot();
  const add = libraryButtonsIn($, "jesdga/Other")[0];
  eq(add.textContent, "Add to config", "the button");
  add.click();
  await flush();
  ok(!$("confirmDialog").open, "no confirmation");
  eq(count("start_download"), 1, "started right away");
});

test(9, "the library stays usable while Basalt runs", async () => {
  const { $, setRun, click } = await boot();
  await setRun("Ready");
  ok(!shown($("librarySection")), "only on the settings tab");
  await click("tabBtnSettings");
  ok(shown($("librarySection")), "the section is there");
  ok(!$("libraryRefreshBtn").disabled, "refresh stays usable");
  ok(libraryButtonsIn($, "jesdga/Qwen").every((b) => !b.disabled), "library buttons stay usable");
  ok($("basaltDir").disabled, "the settings form is locked");
});

test(9, "a saved startup model survives opening the page and saving something else", async () => {
  const { w, $, advance, backend } = await boot({ settings: { ...baseSettings(), startup_model: "llama" } });
  eq($("startupModel").value, "llama", "shown");
  $("port").value = "18081";
  $("port").dispatchEvent(new w.Event("change"));
  await advance(1000);
  eq(backend.settings.startup_model, "llama", "still saved");
});

test(9, "a load error from status is shown once", async () => {
  const { $, advance, backend } = await boot();
  ok(!$("message").textContent.includes("load"), "nothing at start");
  backend.loadError = "model load failed";
  await advance(1000);
  ok($("message").textContent.includes("model load failed") && $("message").classList.contains("error"), "shown as an error");
  await advance(3000);
  ok($("message").textContent.includes("model load failed"), "still there, and not re-shown over other messages");
});

// ---- stage 10: deleting a model ----

// The first row of #localModels and its delete button.
const localDeleteBtn = ($, index = 0) => $("localModels").children[index].querySelector("button.deleteBtn");
const deleteBtnsIn = ($) => [...$("librarySection").querySelectorAll("button.deleteBtn")];

test(10, "deleting asks first; cancel deletes nothing, ok deletes the file and the row goes", async () => {
  const { $, click, advance, backend, calls, count } = await boot();
  const btn = localDeleteBtn($);
  eq(btn.textContent, "Delete", "the button");
  btn.click();
  await flush();
  ok($("confirmDialog").open, "dialog open");
  ok($("confirmTitle").textContent.includes("qwen.basalt"), "title names the file: " + $("confirmTitle").textContent);
  ok($("confirmText").textContent.includes("3.0 GB"), "body has the size: " + $("confirmText").textContent);
  ok($("confirmText").textContent.includes("D:\\basalt\\v0\\models\\qwen.basalt"), "body lists the other link: " + $("confirmText").textContent);
  eq(calls.filter((c) => c.name === "delete_info")[0].args, { file: "qwen.basalt" }, "delete_info arguments");
  eq(count("delete_model"), 0, "nothing before the answer");
  await click("confirmCancel");
  eq(count("delete_model"), 0, "cancel deletes nothing");
  eq($("localModels").children.length, 1, "the row stays");
  btn.click();
  await flush();
  await click("confirmOk");
  eq(count("delete_model"), 1, "deleted");
  eq(calls.filter((c) => c.name === "delete_model")[0].args, { file: "qwen.basalt" }, "delete_model arguments");
  await advance(1000);
  ok($("message").textContent.includes("qwen.basalt"), "says so: " + $("message").textContent);
  eq(count("config_models"), count("model_library"), "both lists were refreshed");
  eq($("localModels").querySelectorAll("li").length, 1, "the row is gone");
  ok($("localModels").textContent.includes("None"), "the empty text is there");
  eq(backend.configModels.map((m) => m.file), ["llama.basalt"], "the fake config lost the entry");
});

test(10, "deleting the startup model keeps the saved startup model empty", async () => {
  const { w, $, click, advance, backend } = await boot({ settings: { ...baseSettings(), startup_model: "qwen" } });
  eq($("startupModel").value, "qwen", "shown");
  localDeleteBtn($).click();
  await flush();
  await click("confirmOk");
  await advance(1000);
  eq($("startupModel").value, "", "the select follows the empty choice");
  $("port").dispatchEvent(new w.Event("change"));
  await advance(1000);
  eq(backend.settings.startup_model, "", "the old name is not written back");
});

test(10, "a present file that is not in the config can be deleted too", async () => {
  const { $, click, calls, count } = await boot();
  const row = $("remoteModels").querySelector('details[data-repo="jesdga/Other"]').querySelector(".libraryRow");
  const add = row.querySelector("button.libraryOwnBtn");
  const del = row.querySelector("button.deleteBtn");
  eq(add.textContent, "Add to config", "the add button is still there");
  eq(del.textContent, "Delete", "and a delete button next to it");
  del.click();
  await flush();
  await click("confirmOk");
  eq(count("delete_model"), 1, "deleted");
  eq(calls.filter((c) => c.name === "delete_model")[0].args, { file: "x.basalt" }, "arguments");
});

test(10, "the delete buttons are disabled while Basalt runs and come back when it stops", async () => {
  const { $, setRun } = await boot();
  ok(deleteBtnsIn($).every((b) => !b.disabled), "usable while stopped");
  ok(deleteBtnsIn($).every((b) => b.title === ""), "no title while stopped");
  await setRun("Ready");
  ok(deleteBtnsIn($).length > 0, "there are delete buttons");
  ok(deleteBtnsIn($).every((b) => b.disabled), "locked while Basalt runs");
  ok(deleteBtnsIn($).every((b) => b.title !== ""), "the title says why: " + deleteBtnsIn($)[0].title);
  ok(!$("libraryRefreshBtn").disabled, "refresh stays usable");
  await setRun("Stopped");
  ok(deleteBtnsIn($).every((b) => !b.disabled), "usable again");
});

test(10, "a running Basalt stops the delete before the dialog", async () => {
  const { $, setRun, advance, backend, count } = await boot();
  backend.deleteInfo = { ...backend.deleteInfo, running: true };
  localDeleteBtn($).click();
  await flush();
  ok($("message").textContent !== "" && $("message").classList.contains("error"), "an error message: " + $("message").textContent);
  ok(!$("confirmDialog").open, "no dialog");
  eq(count("delete_model"), 0, "nothing deleted");
  await setRun("Ready");
  await advance(1000);
  ok(deleteBtnsIn($).every((b) => b.disabled), "the button is disabled anyway");
});

// ---- stage 11: versions, updating a model, checking versions ----

const localUpdateBtn = ($, index = 0) => $("localModels").children[index].querySelector("button.updateBtn");
const updateBtnsIn = ($) => [...$("localModels").querySelectorAll("button.updateBtn")];
// A library that knows the downloaded qwen.basalt, with the given version.
const bootWithVersion = (version) => boot({ library: {
  files: [{ repo: "jesdga/Qwen", file: "qwen.basalt", size: 3 * GB, state: "present", part_bytes: 0, in_config: true, version }],
  free_bytes: 50 * GB,
  errors: [],
} });

test(11, "an outdated model shows the mark and the update button, which asks first", async () => {
  const { $, click, advance, calls, count } = await bootWithVersion("outdated");
  const row = $("localModels").children[0];
  ok(row.querySelector("span.libraryNew") && row.querySelector("span.libraryNew").textContent === "New version",
    "the outdated mark: " + row.textContent);
  const btn = localUpdateBtn($);
  ok(btn, "there is an update button");
  eq(btn.textContent, "Update", "the button");
  btn.click();
  await flush();
  ok($("confirmDialog").open, "dialog open");
  ok($("confirmTitle").textContent.includes("qwen.basalt"), "title names the file: " + $("confirmTitle").textContent);
  ok($("confirmText").textContent.includes("3.0 GB"), "body has the size: " + $("confirmText").textContent);
  eq(count("start_download"), 0, "nothing before the answer");
  await click("confirmCancel");
  eq(count("start_download"), 0, "cancel downloads nothing");
  btn.click();
  await flush();
  await click("confirmOk");
  eq(count("start_download"), 1, "started");
  eq(calls.filter((c) => c.name === "start_download")[0].args, { repo: "jesdga/Qwen", file: "qwen.basalt", maxContext: null }, "arguments");
  await advance(500);
  ok(!$("downloadBox").hidden, "the progress box shows while the new version downloads");
});

test(11, "a current model shows the current mark and no update button", async () => {
  const { $ } = await bootWithVersion("current");
  const row = $("localModels").children[0];
  ok(row.querySelector("span.libraryVersion") && row.querySelector("span.libraryVersion").textContent === "Current",
    "the current mark: " + row.textContent);
  ok(!row.querySelector("button.updateBtn"), "no update button");
  ok(row.querySelector("button.deleteBtn"), "the delete button is still there");
});

test(11, "the update buttons are disabled while Basalt is Ready", async () => {
  const { $, setRun } = await bootWithVersion("outdated");
  ok(updateBtnsIn($).length === 1, "there is an update button");
  ok(!updateBtnsIn($)[0].disabled, "usable while stopped");
  ok(updateBtnsIn($)[0].title === "", "no title while stopped");
  await setRun("Ready");
  ok(updateBtnsIn($).every((b) => b.disabled), "locked while Basalt runs");
  ok(updateBtnsIn($).every((b) => b.title !== ""), "the title says why: " + updateBtnsIn($)[0].title);
  await setRun("Stopped");
  ok(updateBtnsIn($).every((b) => !b.disabled), "usable again");
});

test(11, "checking versions polls the status, refreshes when done and says so", async () => {
  const { $, click, advance, backend, count } = await boot();
  const before = count("model_library");
  await click("libraryCheckBtn");
  eq(count("check_versions"), 1, "check_versions called");
  ok(!$("downloadBox").hidden && $("downloadText").textContent.includes("Checking qwen.basalt") && $("downloadText").textContent.includes("0%"),
    "the checking text with the percent: " + $("downloadText").textContent);
  ok($("libraryRefreshBtn").disabled && $("libraryCheckBtn").disabled, "both buttons locked while checking");
  backend.downloadStates = [{ state: "done", file: "qwen.basalt", done: 3 * GB, total: 3 * GB, message: "" }];
  await advance(500);
  ok($("downloadBox").hidden, "box hidden when done");
  eq(count("model_library"), before + 1, "the library was refreshed");
  ok($("message").textContent === "Version check finished", "the check message: " + $("message").textContent);
  ok(!$("libraryRefreshBtn").disabled && !$("libraryCheckBtn").disabled, "buttons come back");
});

test(11, "a check with nothing to hash still says it was a check", async () => {
  // check_versions finishes before the first poll: no "checking" status is ever seen.
  const { $, click, advance } = await boot({ checkResult: [{ state: "done", file: "", done: 0, total: 0, message: "" }] });
  await click("libraryCheckBtn");
  await advance(500);
  eq($("message").textContent, "Version check finished", "not the download message");
});

// ---- stage 12: the vision switch ----

test(12, "the vision switch is loaded and saved", async () => {
  const { w, $, advance, backend } = await boot({ settings: { ...baseSettings(), vision: true } });
  ok($("vision").checked, "filled from settings");
  $("vision").checked = false;
  $("vision").dispatchEvent(new w.Event("change"));
  await advance(1000);
  eq(backend.settings.vision, false, "saved");
});

test(12, "the vision switch stays usable while Basalt runs and says a restart is needed", async () => {
  const { $, setRun, click } = await boot();
  await setRun("Ready");
  await click("tabBtnSettings"); // shown() checks hidden ancestors
  ok(!$("vision").disabled, "the switch stays usable while Basalt runs");
  ok(!shown($("visionRestartNote")), "no note while the switch matches the running Basalt");
  await click("vision");
  ok(shown($("visionRestartNote")), "the note shows when the switch differs");
  await click("vision");
  ok(!shown($("visionRestartNote")), "the note hides again");
});

test(12, "saving while Basalt runs does not rerun the checks", async () => {
  const { $, setRun, click, advance, backend, count } = await boot();
  await setRun("Ready");
  const before = count("run_checks");
  $("vision").click();
  await advance(1000);
  eq(count("run_checks"), before, "no run_checks while Basalt runs");
  eq(backend.settings.vision, true, "still saved");
});

test(12, "no restart note while stopped", async () => {
  const { $, click, advance } = await boot();
  $("vision").click();
  await advance(1000);
  eq($("visionRestartNote").hidden, true, "no note while Basalt is stopped");
});

// ---- stage 13: the idle-unload and conversation-cache numbers ----

test(13, "the memory numbers are loaded and saved as numbers", async () => {
  const { w, $, advance, backend } = await boot({ settings: { ...baseSettings(), idle_unload_min: 15, conversation_cache_gib: 4 } });
  eq($("idleUnload").value, "15", "idle unload filled from settings");
  eq($("convCache").value, "4", "conversation cache filled from settings");
  $("idleUnload").value = "30";
  $("idleUnload").dispatchEvent(new w.Event("change"));
  $("convCache").value = "8";
  $("convCache").dispatchEvent(new w.Event("change"));
  await advance(1000);
  eq(backend.settings.idle_unload_min, 30, "saved as a number");
  eq(backend.settings.conversation_cache_gib, 8, "saved as a number");
});

test(13, "both numbers stay usable while Basalt runs and say a restart is needed", async () => {
  const { w, $, setRun, click } = await boot();
  await setRun("Ready");
  await click("tabBtnSettings"); // shown() checks hidden ancestors
  ok(!$("idleUnload").disabled && !$("convCache").disabled, "both stay usable while Basalt runs");
  ok(!shown($("memoryRestartNote")), "no note while both numbers match the running Basalt");
  $("idleUnload").value = "7";
  $("idleUnload").dispatchEvent(new w.Event("change"));
  ok(shown($("memoryRestartNote")), "the note shows when the idle number differs");
  $("convCache").value = "3";
  $("convCache").dispatchEvent(new w.Event("change"));
  $("idleUnload").value = "0";
  $("idleUnload").dispatchEvent(new w.Event("change"));
  ok(shown($("memoryRestartNote")), "the note stays while the cache number differs");
  $("convCache").value = "0";
  $("convCache").dispatchEvent(new w.Event("change"));
  ok(!shown($("memoryRestartNote")), "the note hides again");
});

test(13, "a negative idle unload shows the message and is not saved", async () => {
  const { w, $, advance, backend } = await boot();
  $("idleUnload").value = "-1";
  $("idleUnload").dispatchEvent(new w.Event("change"));
  await advance(1000);
  ok($("saveState").textContent.includes("whole number from 0 to 1440"), "the badMemory message: " + $("saveState").textContent);
  ok($("saveState").classList.contains("error"), "as an error");
  eq(backend.settings.idle_unload_min, 0, "not saved");
});

// ---- stage 14: per-model options ----

const localOptionsBtn = ($, index = 0) => $("localModels").children[index].querySelector("button.optionsBtn");
// Click a row button (the rows are JS-built and have no id) and wait for the calls it makes.
const clickBtn = async (btn) => { btn.click(); await flush(); };
// The <option> values of one select in the order they are drawn.
const optValues = ($, id) => [...$(id).options].map((o) => o.value);
// The label of a value option (not the "not set" one), as drawn.
const optLabel = ($, id, value) => [...$(id).options].find((o) => o.value === value).textContent;

const bootOptions = (modelOptions) => boot({ modelOptions: () => modelOptions });

test(14, "a downloaded row shows its options with the default marks and an Options button", async () => {
  const { $, setRun, clickBtn, count } = await boot();
  const row = $("localModels").children[0];
  const span = row.querySelector("span.libraryOptions");
  ok(span, "the options span is there");
  eq(span.textContent, "context 8,192 (default) \u00b7 KV fp16 (default)", "context default and KV default");
  const btn = localOptionsBtn($);
  ok(btn, "there is an options button");
  eq(btn.textContent, "Options", "the button");
  // It sits before the delete button and is no delete/update button.
  const buttons = [...row.querySelectorAll("button")];
  eq(buttons.map((b) => b.className), ["secondary libraryBtn optionsBtn", "secondary libraryBtn deleteBtn"], "options before delete");
  ok(!btn.classList.contains("deleteBtn") && !btn.classList.contains("updateBtn"), "not a delete/update button");
  await setRun("Ready");
  ok(!btn.disabled, "the options button stays usable while Basalt is Ready");
  ok(localOptionsBtn($).disabled === false, "same after the state redraw");
  await clickBtn(localOptionsBtn($));
  eq(count("model_options"), 1, "model_options called");
});

test(14, "the dialog lists the choices up to the limit and saves the picks", async () => {
  const { $, clickBtn, click, count, backend } = await boot();
  await clickBtn(localOptionsBtn($));
  ok($("modelDialog").open, "dialog open");
  eq($("optTitle").textContent, "Options for qwen", "title");
  eq(optValues($, "optContext"), ["", "8192", "16384", "32768", "65536", "131072", "262144"], "context values up to the limit");
  eq($("optContext").options[0].textContent, "Not set (8,192)", "the unset entry names the default");
  eq(optLabel($, "optContext", "8192"), "8,192", "a value is formatted");
  eq(optLabel($, "optContext", "262144"), "262,144", "a bigger value is formatted");
  eq(optValues($, "optKv"), ["", "fp16", "int8", "nvfp4"], "the model's kv formats");
  eq($("optKv").options[0].textContent, "Not set (fp16)", "the unset entry names the default");
  eq(optValues($, "optRunning"), ["", "1", "2", "4", "8"], "running values");
  eq($("optRunning").options[0].textContent, "Not set (1)", "running unset entry");
  eq($("optContext").value, "", "nothing is set");
  eq($("optKv").value, "", "nothing is set");
  ok(!$("optContextRow").hidden && !$("optKvRow").hidden && !$("optRunningRow").hidden, "all rows shown");
  ok(!shown($("optOverride")), "no override note");
  ok(!shown($("optRestartNote")), "no restart note while stopped");
  eq(count("set_model_options"), 0, "nothing before the answer");
  $("optContext").value = "262144";
  $("optKv").value = "int8";
  await click("optSave");
  eq(count("set_model_options"), 1, "saved");
  eq(backend.savedOptions, { index: 0, file: "qwen.basalt", options: { max_context: 262144, kv: "int8", max_running: null } }, "arguments");
  ok($("message").textContent === "Saved to the config file", "the message: " + $("message").textContent);
  eq(count("config_models"), 2, "the config models were refreshed");
  ok(!$("modelDialog").open, "closed");
});

test(14, "cancel saves nothing", async () => {
  const { $, clickBtn, click, count, backend } = await boot();
  await clickBtn(localOptionsBtn($));
  $("optContext").value = "16384";
  await click("optCancel");
  ok(!$("modelDialog").open, "closed");
  eq(count("set_model_options"), 0, "nothing sent");
  ok(backend.savedOptions === undefined, "the fake backend did not save");
});

test(14, "unsupported fields are hidden and their own values go back unchanged", async () => {
  const { $, clickBtn, click, count, backend } = await bootOptions({
    own: { max_context: 65536, kv: "q4_0", max_running: 3 },
    inherited: { max_context: 32768, kv: "fp8", max_running: 2 },
    context_length: 131072,
    kv_choices: [],
    max_running_supported: false,
    overridden: [],
  });
  await clickBtn(localOptionsBtn($));
  ok(!shown($("optKvRow")) && !shown($("optRunningRow")), "kv and running rows hidden");
  ok(!$("optContextRow").hidden, "context row shown");
  eq(optValues($, "optContext"), ["", "8192", "16384", "32768", "65536", "131072"], "context values including the own one");
  eq($("optContext").value, "65536", "the own value is selected");
  eq($("optContext").options[0].textContent, "Not set (32,768)", "the unset entry names the inherited one");
  await click("optSave");
  eq(count("set_model_options"), 1, "saved");
  eq(backend.savedOptions, { index: 0, file: "qwen.basalt", options: { max_context: 65536, kv: "q4_0", max_running: 3 } },
    "the hidden rows keep their own values");
});

test(14, "the override warning names the flags", async () => {
  const { $, clickBtn } = await bootOptions({
    own: { max_context: null, kv: null, max_running: null },
    inherited: { max_context: null, kv: null, max_running: null },
    context_length: 262144,
    kv_choices: ["fp16", "int8", "nvfp4"],
    max_running_supported: true,
    overridden: ["--kv", "--max-context"],
  });
  await clickBtn(localOptionsBtn($));
  ok(shown($("optOverride")), "the warning shows");
  eq($("optOverride").textContent, "--kv --max-context in the extra arguments overrides these values.", "the warning text");
});

// The rows of #modelsBody, as drawn.
const modelRows = ($) => [...$("modelsBody").children];
const modelsOptionsBtns = ($) => [...$("modelsBody").querySelectorAll("button.modelsOptionsBtn")];

// A status whose models list is the given ids, each unloaded.
const modelsStatus = (ids) => (ids || ["qwen", "llama"]).map((id) => ({ id, status: "unloaded" }));
const bootModels = (ids) => boot({ statusModels: modelsStatus(ids) });

test(15, "the download question asks for the context, 131072 preselected; the others hide it", async () => {
  const { $, click, count, backend } = await boot();
  const buttons = libraryButtonsIn($, "jesdga/Qwen");
  buttons[0].click();
  await flush();
  ok($("confirmDialog").open, "dialog open");
  ok(shown($("confirmContextRow")), "the context row shows for a new download");
  eq(optValues($, "confirmContext"), ["8192", "16384", "32768", "65536", "131072", "262144", "524288", "1048576"], "the choices");
  eq($("confirmContext").value, "131072", "preselected");
  eq($("confirmContext").options[4].textContent, "131,072", "labels are formatted");
  eq(count("start_download"), 0, "nothing before the answer");
  await click("confirmCancel");
  buttons[0].click();
  await flush();
  $("confirmContext").value = "32768";
  await click("confirmOk");
  eq(count("start_download"), 1, "started");
  eq(backend.lastDownload, { repo: "jesdga/Qwen", file: "q8.basalt", maxContext: 32768 }, "the picked context is sent");
  // Updating a model: the same dialog, no context row.
  const withVersion = await bootWithVersion("outdated");
  localUpdateBtn(withVersion.$).click();
  await flush();
  ok(shown(withVersion.$("confirmDialog")), "update dialog open");
  ok(!shown(withVersion.$("confirmContextRow")), "the context row is hidden when updating");
  // Deleting: hidden too.
  const del = await boot();
  localDeleteBtn(del.$).click();
  await flush();
  ok(!shown(del.$("confirmContextRow")), "the context row is hidden when deleting");
});

test(15, "the speed limit is filled from the settings, saved on change and carried by every save", async () => {
  const { w, $, click, advance, backend, count } = await boot({ settings: { ...baseSettings(), download_limit_mbs: 25 } });
  eq($("downloadLimit").value, "25", "filled from settings");
  $("downloadLimit").value = "0";
  $("downloadLimit").dispatchEvent(new w.Event("change"));
  await flush();
  eq(count("set_download_limit"), 1, "sent at once");
  eq(backend.limitCalls, [0], "0 = no limit");
  eq(backend.settings.download_limit_mbs, 0, "saved by the command");
  ok($("message").textContent.includes("0 MB/s"), "says so: " + $("message").textContent);
  // A start saves the form: the limit must survive.
  await click("toggleBtn");
  await flush();
  eq(count("save_settings"), 1, "saved before starting");
  eq(backend.settings.download_limit_mbs, 0, "the limit is carried by gatherSettings");
  // A language change saves too.
  $("languageSelect").dispatchEvent(new w.Event("change"));
  await flush();
  eq(backend.settings.download_limit_mbs, 0, "still carried after the language change");
  // Not a whole number, negative or too big: shown, not sent, the field goes back.
  for (const bad of ["-1", "1.5", "10001", "abc"]) {
    $("downloadLimit").value = bad;
    $("downloadLimit").dispatchEvent(new w.Event("change"));
    await flush();
    eq(count("set_download_limit"), 1, `${bad} is not sent`);
    eq($("downloadLimit").value, "0", `${bad} goes back`);
    ok($("message").textContent.includes("whole number from 0 to 10000"), `${bad}: ` + $("message").textContent);
    ok($("message").classList.contains("error"), `${bad} as an error`);
  }
  // The upper bound is accepted.
  $("downloadLimit").value = "10000";
  $("downloadLimit").dispatchEvent(new w.Event("change"));
  await flush();
  eq(backend.limitCalls, [0, 10000], "10000 is sent");
});

test(15, "the speed limit stays usable while Basalt runs and while a download runs", async () => {
  const { $, click, setRun, advance, backend } = await boot();
  await setRun("Ready");
  await click("tabBtnSettings");
  ok(shown($("downloadLimit")), "visible on the settings tab");
  ok(!$("downloadLimit").disabled, "usable while Basalt runs");
  backend.downloadStates = [{ state: "downloading", file: "q8.basalt", done: 0, total: 5 * GB, message: "" }];
  await advance(500);
  ok(!$("downloadLimit").disabled, "usable while a download runs");
  eq($("downloadLimit").value, "10", "shows the saved limit");
});

test(15, "the models table shows the settings of each entry and an Options button", async () => {
  const { $, setRun, clickBtn, count, calls } = await bootModels();
  await setRun("Ready");
  const rows = modelRows($);
  eq(rows.length, 2, "two rows");
  eq(rows[0].querySelectorAll("td").length, 4, "four columns");
  // qwen: nothing set, the defaults are marked; KV default from the architecture; requests at once supported.
  eq(rows[0].querySelectorAll("td")[2].textContent, "context 8,192 (default) · KV fp16 (default) · requests at once 1 (default)", "the settings text");
  // llama: the architecture is unknown, so no KV and nothing about requests.
  eq(rows[1].querySelectorAll("td")[2].textContent, "context 8,192 (default)", "unknown architecture");
  const buttons = modelsOptionsBtns($);
  eq(buttons.length, 2, "one Options button per row");
  eq(buttons.map((b) => b.textContent), ["Options", "Options"], "the button");
  await clickBtn(buttons[0]);
  eq(count("model_options"), 1, "opens the options of qwen");
  eq(calls.filter((c) => c.name === "model_options")[0].args, { index: 0, file: "qwen.basalt" }, "arguments");
  ok($("modelDialog").open, "the dialog is open");
});

test(15, "a model with no config entry shows a dash and no button; set values replace the marks", async () => {
  const config = [
    { index: 0, alias: "qwen", file: "qwen.basalt", size: 3 * GB, max_context: 131072, kv: "int8", max_running: 4, max_running_supported: true, kv_default: "fp16" },
    { index: 1, alias: "llama", file: "llama.basalt", size: null, max_context: null, kv: null, max_running: null, max_running_supported: false, kv_default: null },
  ];
  const { $, setRun } = await boot({ configModels: config, statusModels: modelsStatus(["qwen", "llama", "ghost"]) });
  await setRun("Ready");
  const rows = modelRows($);
  eq(rows.length, 3, "three rows");
  eq(rows[0].querySelectorAll("td")[2].textContent, "context 131,072 · KV int8 · requests at once 4", "the values as set");
  eq(rows[2].querySelectorAll("td")[2].textContent, "—", "no entry");
  ok(!rows[2].querySelector("button"), "no button without an entry");
  eq(modelsOptionsBtns($).length, 2, "two buttons");
});

test(15, "the frequent poll does not rebuild the rows; saving the options updates them at once", async () => {
  const { $, setRun, click, clickBtn, advance, backend, count } = await bootModels();
  await setRun("Ready");
  const before = modelRows($);
  await advance(3000);
  eq(modelRows($), before, "the same nodes after three polls of the same state");
  const btn = modelsOptionsBtns($)[0];
  await clickBtn(btn);
  $("optContext").value = "262144";
  // What the backend returns once the options are written.
  backend.configModels[0].max_context = 262144;
  await click("optSave");
  eq(count("config_models"), 2, "the config was re-read");
  eq(modelRows($)[0].querySelectorAll("td")[2].textContent, "context 262,144 · KV fp16 (default) · requests at once 1 (default)", "updated right away");
  // The same data again: nothing is rebuilt.
  const after = modelRows($);
  await advance(3000);
  eq(modelRows($), after, "still the same nodes");
});

test(15, "a status change redraws the models table", async () => {
  const { $, setRun, advance, backend } = await bootModels();
  await setRun("Ready");
  const pill = () => modelRows($)[0].querySelector(".pill").textContent;
  const before = pill();
  backend.statusModels = [{ id: "qwen", status: "loaded" }, { id: "llama", status: "unloaded" }];
  await advance(1000);
  ok(pill() !== before && pill() === "Loaded", "the pill follows the status: " + pill());
  const nodes = modelRows($);
  await advance(1000);
  eq(modelRows($), nodes, "and then stays");
});

(async () => {
  let failed = 0, ran = 0;
  for (const t of tests) {
    if (t.forStage > stage) continue;
    ran++;
    try {
      await t.fn();
    } catch (e) {
      failed++;
      console.log(`FAIL [${t.forStage}] ${t.name}: ${e.message || e}`);
    }
  }
  console.log(`ui behaviour: ${ran - failed} passed, ${failed} failed`);
  process.exit(failed ? 1 : 0);
})();
