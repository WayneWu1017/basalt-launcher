// Behaviour tests for ui/: loads the real page in jsdom with a fake backend, then clicks, types and sends
// messages. Run: node tests/ui_behavior.js [7|8]  (7 = one window and log tab, 8 = also update/news banners).
// Needs jsdom, which is not a project dependency: install it anywhere and point NODE_PATH at its
// node_modules, for example  npm i --prefix %TEMP%\jsdom jsdom@26  then  set NODE_PATH=%TEMP%\jsdom\node_modules
const fs = require("fs");
const path = require("path");
const { JSDOM } = require("jsdom");

const stage = Number(process.argv[2] || 8);
const ui = path.join(__dirname, "..", "ui");
const read = (f) => fs.readFileSync(path.join(ui, f), "utf8");
const VIEW = "http://127.0.0.1:18080/";
const ORIGIN = "http://127.0.0.1:18080";
const DAY = 24 * 60 * 60 * 1000;

const baseSettings = () => ({
  basalt_dir: "D:\\basalt\\old", config_file: "basalt_config.json", host: "127.0.0.1", port: 18080,
  allowed_hosts: [], env: [], effort_end: false, extra_args: "", close_stops_basalt: false,
  minimize_to_tray: false, language: "en", key_file: "k.txt", after_update: "python patch.py {dir}",
});
const noNews = () => ({ new_repos: [], files: [] });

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
    status: () => ({ state: backend.run === "Failed" ? { Failed: { exit_code: 1, last_lines: ["boom"] } } : backend.run, models: [], effort_end_on: false, patch_present: null, view_url: VIEW }),
    start: () => { backend.run = "Starting"; },
    stop: () => { backend.run = "Stopped"; },
    read_log: ({ previous }) => backend.log[previous],
    check_updates: () => structuredClone(backend.info),
    start_update: () => {},
    update_status: () => (backend.progress.length > 1 ? backend.progress.shift() : backend.progress[0]),
    dismiss_news: () => {},
    open_link: () => {},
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
  w.confirm = () => true;

  w.eval(read("i18n.js"));
  w.eval(read("app.js"));
  await flush();
  const $ = (id) => w.document.getElementById(id);
  const click = async (id) => { $(id).click(); await flush(); };
  const setRun = async (name) => { backend.run = name; await advance(1000); };
  const count = (name) => calls.filter((c) => c.name === name).length;
  const intervals = () => [...timers.values()].map((t) => t.every).filter(Boolean);
  return { w, $, click, setRun, advance, backend, calls, count, intervals };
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

test(7, "ready embeds Basalt once and switches to it only on the change", async () => {
  const { w, $, click, setRun } = await boot();
  ok($("basaltFrame").hidden && !$("basaltFrame").getAttribute("src"), "no frame while stopped");
  await setRun("Ready");
  only($, "tabBasalt");
  eq($("basaltFrame").getAttribute("src"), VIEW, "frame src");
  ok(!$("basaltFrame").hidden, "frame shown");
  ok($("framePlaceholder").hidden, "placeholder hidden");
  eq($("basaltFrame").getAttribute("allow"), "clipboard-read; clipboard-write", "clipboard allowed");
  let writes = 0;
  new w.MutationObserver((m) => { writes += m.length; }).observe($("basaltFrame"), { attributes: true, attributeFilter: ["src"] });
  await click("tabBtnSettings");
  await setRun("Ready");
  only($, "tabSettings");
  eq(writes, 0, "src must not be assigned again (that would reload the page)");
});

test(7, "stopping removes the page; failing goes to the settings tab", async () => {
  const { $, click, setRun } = await boot();
  await setRun("Ready");
  await setRun("Stopped");
  ok($("basaltFrame").hidden && !$("basaltFrame").getAttribute("src"), "frame removed");
  await click("tabBtnBasalt");
  ok(shown($("framePlaceholder")) && $("framePlaceholder").textContent.trim() !== "", "placeholder text");
  await setRun("Failed");
  only($, "tabSettings");
  ok(shown($("failurePanel")), "failure panel visible");
});

test(7, "the key goes only to the embedded Basalt page", async () => {
  const { w, $, setRun, count } = await boot();
  await setRun("Ready");
  const frameWindow = $("basaltFrame").contentWindow;
  const posted = [];
  frameWindow.postMessage = (data, origin) => posted.push([data, origin]);
  const ask = async (origin, source, type = "basalt-launcher:need-key") => {
    w.dispatchEvent(new w.MessageEvent("message", { data: { type }, origin, source }));
    await flush();
  };
  await ask("http://evil.test", frameWindow);
  await ask(ORIGIN, w);
  await ask(ORIGIN, frameWindow, "something-else");
  eq(count("reveal_key"), 0, "no key lookup for a wrong origin, source or type");
  await ask(ORIGIN, frameWindow);
  eq(posted, [[{ type: "basalt-launcher:key", key: "secret-key" }, ORIGIN]], "key posted to the exact origin");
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
  await advance(1000);
  $("languageSelect").dispatchEvent(new w.Event("change"));
  await advance(1000);
  ok(!shown($("updateBanner")), "banner stays gone");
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
  await advance(3000);
  ok($("basaltDir").disabled, "still locked after several status polls");
});

test(8, "a failed update shows why and can be retried", async () => {
  const { $, click, advance, backend, count } = await boot({ info: newer() });
  backend.progress = [{ state: "failed", step: "", percent: null, message: "hash mismatch" }];
  await click("updateBtn");
  await advance(1000);
  ok($("message").textContent.includes("hash mismatch") && $("message").classList.contains("error"), "error shown");
  ok(shown($("updateBanner")) && !$("updateBtn").disabled, "can retry");
  await click("updateBtn");
  eq(count("start_update"), 2, "retried");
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
