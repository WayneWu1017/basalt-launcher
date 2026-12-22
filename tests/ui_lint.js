// Static checks for ui/. Run with: node tests/ui_lint.js
// The UI cannot be unit-tested like the Rust code, so this catches the mistakes that are cheap to catch:
// a syntax error, a DOM API that turns data from Basalt into markup, a missing element id, a Tauri
// command that does not exist, and inline scripts or handlers that a strict CSP would block.
const fs = require("fs");
const vm = require("vm");
const path = require("path");

const dir = path.join(__dirname, "..", "ui");
const js = fs.readFileSync(path.join(dir, "app.js"), "utf8");
const html = fs.readFileSync(path.join(dir, "index.html"), "utf8");
const css = fs.readFileSync(path.join(dir, "app.css"), "utf8");
const i18nJs = fs.readFileSync(path.join(dir, "i18n.js"), "utf8");
const errors = [];

try {
  new vm.Script(js, { filename: "ui/app.js" });
} catch (e) {
  errors.push("syntax error in app.js: " + e.message);
}

// Anything that parses a string as HTML or code. Text from Basalt (model names, output lines) must
// only ever reach the page through textContent / value.
const forbidden = /innerHTML|outerHTML|insertAdjacentHTML|document\s*\.\s*write|\beval\s*\(|new\s+Function|setTimeout\s*\(\s*['"`]/;
if (forbidden.test(js)) errors.push("app.js uses a forbidden API (innerHTML/outerHTML/insertAdjacentHTML/document.write/eval/new Function)");

// ---- i18n.js ----

try {
  new vm.Script(i18nJs, { filename: "ui/i18n.js" });
} catch (e) {
  errors.push("syntax error in i18n.js: " + e.message);
}
if (/innerHTML|outerHTML|insertAdjacentHTML/.test(i18nJs)) {
  errors.push("i18n.js must not use innerHTML/outerHTML/insertAdjacentHTML");
}

// Load i18n.js in a stub sandbox: a window object and no document. It must define window.I18N
// without touching the DOM at load time, and its helpers must behave.
let I18N = null;
try {
  const sandbox = { window: {} };
  vm.runInNewContext(i18nJs, sandbox, { filename: "ui/i18n.js" });
  I18N = sandbox.window.I18N;
} catch (e) {
  errors.push("i18n.js failed to load in a stub sandbox (window only, no document): " + e.message);
}

if (I18N) {
  const zh = I18N.dict["zh-TW"];
  const en = I18N.dict.en;
  if (!zh || !en) {
    errors.push("i18n dict must have zh-TW and en");
  } else {
    const zhSet = new Set(Object.keys(zh));
    for (const k of Object.keys(en)) {
      if (!zhSet.has(k)) errors.push("i18n: key in en but not in zh-TW: " + k);
    }
    const enSet = new Set(Object.keys(en));
    for (const k of Object.keys(zh)) {
      if (!enSet.has(k)) errors.push("i18n: key in zh-TW but not in en: " + k);
    }
    // No CJK character (or CJK-style punctuation) may appear in any English text. The language
    // option "language.zhTw" is the Chinese name of the language and is the same in both.
    const cjk = /[\u3000-\u303f\u4e00-\u9fff\uff00-\uffef]/;
    for (const k of Object.keys(en)) {
      if (k !== "language.zhTw" && cjk.test(en[k])) {
        errors.push("i18n: English text contains a CJK character: " + k + " = " + en[k]);
      }
    }
  }
  // t() falls back to the key itself for an unknown key, and replaces {name} from params.
  if (typeof I18N.t === "function" && I18N.t("definitely.no.such.key") !== "definitely.no.such.key") {
    errors.push("i18n: t() must fall back to the key itself for an unknown key");
  }
  if (typeof I18N.setLang === "function") {
    I18N.setLang("en");
    if (typeof I18N.t === "function" && I18N.t("app.title") !== "Basalt Launcher") {
      errors.push('i18n: t("app.title") in en must be "Basalt Launcher"');
    }
    I18N.setLang("zh-TW");
    if (typeof I18N.t === "function" && I18N.t("app.title") !== "Basalt 啟動器") {
      errors.push('i18n: t("app.title") in zh-TW must be "Basalt 啟動器"');
    }
    // A {name} placeholder is replaced from params; an unknown placeholder stays alone.
    let placeholderTested = false;
    for (const table of ["zh-TW", "en"]) {
      I18N.setLang(table);
      const tbl = I18N.dict[table] || {};
      const key = Object.keys(tbl).find((k) => /\{(\w+)\}/.test(tbl[k]));
      if (key) {
        const pname = /\{(\w+)\}/.exec(tbl[key])[1];
        const got = I18N.t(key, { [pname]: "Z" });
        if (got.indexOf("Z") === -1 || got.indexOf("{" + pname + "}") !== -1) {
          errors.push("i18n: t() must replace {" + pname + "} from params in key " + key);
        }
        placeholderTested = true;
      }
    }
    if (!placeholderTested) errors.push("i18n: the dictionaries must contain at least one {placeholder} text");
    // setLang ignores anything but the two codes.
    const langBefore = I18N.lang;
    I18N.setLang("de");
    if (I18N.lang !== langBefore) errors.push("i18n: setLang must ignore codes other than zh-TW and en");
    I18N.setLang("en");
    if (I18N.lang !== "en") errors.push('i18n: setLang("en") must set lang to "en"');
    I18N.setLang("zh-TW");
  }
}

// ---- keys used by the page and the script ----

// Every key referenced in index.html (data-i18n / -title / -placeholder / -aria) and every
// t("key") / I18N.t("key") literal in app.js must exist in both dictionaries.
const htmlKeys = [...html.matchAll(/data-i18n(?:-title|-placeholder|-aria)?="([^"]+)"/g)].map((m) => m[1]);
const jsKeys = [...js.matchAll(/(?:^|[^.\w])I18N\.t\(\s*"([^"]+)"|(?<![.\w])t\(\s*"([^"]+)"/g)]
  .map((m) => (m[1] !== undefined ? m[1] : m[2]));
if (I18N) {
  const zhSet = new Set(Object.keys(I18N.dict["zh-TW"] || {}));
  const enSet = new Set(Object.keys(I18N.dict.en || {}));
  for (const key of htmlKeys) {
    if (!zhSet.has(key)) errors.push("index.html uses an i18n key missing from zh-TW: " + key);
    if (!enSet.has(key)) errors.push("index.html uses an i18n key missing from en: " + key);
  }
  for (const key of jsKeys) {
    if (!zhSet.has(key)) errors.push("app.js uses an i18n key missing from zh-TW: " + key);
    if (!enSet.has(key)) errors.push("app.js uses an i18n key missing from en: " + key);
  }
}
if (htmlKeys.length === 0) errors.push("index.html has no data-i18n attributes");
if (jsKeys.length === 0) errors.push("app.js does not call I18N.t / t with any key");

// No hard-coded user-visible Chinese may remain in app.js (comments excepted): strip // line
// comments and /* */ blocks before testing.
const jsNoComments = js.replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:])\/\/[^\n]*/g, "$1");
if (/[\u3000-\u303f\u4e00-\u9fff\uff00-\uffef]/.test(jsNoComments)) {
  errors.push("app.js has a CJK character outside comments");
}

// The commands the Rust side provides (src/ipc.rs). Keep in sync with it.
const COMMANDS = new Set([
  "get_settings", "save_settings", "key_status", "generate_key", "set_key", "reveal_key",
  "run_checks", "detect_tailscale", "start", "stop", "status",
  "detect_basalt", "pick_folder", "list_configs", "ui_language",
  "read_log", "check_updates", "start_update", "update_status", "dismiss_news", "open_link",
  "config_models", "model_library", "start_download", "download_status", "cancel_download", "set_download_limit",
  "delete_info", "delete_model", "check_versions", "model_options", "set_model_options", "basalt_view",
]);
for (const m of js.matchAll(/invoke\(\s*['"]([^'"]+)['"]/g)) {
  if (!COMMANDS.has(m[1])) errors.push("app.js calls an unknown command: " + m[1]);
}
if (!/invoke\(\s*['"]ui_language['"]/.test(js)) {
  errors.push("app.js must call the ui_language command");
}

// Every element the script looks up must exist in index.html, and the required ones must exist at all.
const ids = new Set([...html.matchAll(/\sid="([^"]+)"/g)].map((m) => m[1]));
for (const m of js.matchAll(/(?:getElementById|byId)\(\s*['"]([^'"]+)['"]/g)) {
  if (!ids.has(m[1])) errors.push("app.js looks up an id that index.html does not have: " + m[1]);
}
const REQUIRED = [
  "statusDot", "statusText", "toggleBtn", "viewUrl", "effortBadge", "patchBadge", "message",
  "tabBtnBasalt", "tabBtnSettings", "tabBtnLog", "tabBasalt", "tabSettings", "tabLog",
  "basaltBox", "framePlaceholder", "logView", "logPrevious", "afterUpdate",
  "checksList", "failurePanel", "failureCode", "failureLines", "modelsSection", "modelsBody",
  "basaltDir", "browseDirBtn", "detectDirBtn", "dirStatus", "dirCandidates", "configFile", "configSelect",
  "hostSelect", "hostCustom", "hostHint", "port", "portList", "allowedHosts", "envRows", "addEnvBtn",
  "effortEnd", "extraArgs", "closeBehavior", "languageSelect", "minimizeToTray",
  "keyFile", "advanced", "saveState", "keyRestartNote",
  "redetectBtn", "tailscaleNote",
  "keyState", "keyInput", "generateKeyBtn", "saveKeyBtn", "revealKeyBtn", "copyKeyBtn",
  "checkUpdateBtn", "updateBanner", "updateText", "updateBtn", "updateNotesBtn",
  "newsBanner", "newsList", "newsDismissBtn",
  "startupModel", "librarySection", "libraryRefreshBtn", "libraryCheckBtn", "libraryNote", "downloadBox",
  "downloadText", "downloadBar", "downloadCancelBtn", "localModels", "remoteModels",
  "confirmContextRow", "confirmContext", "downloadLimit",
];
for (const id of REQUIRED) if (!ids.has(id)) errors.push("index.html is missing the required element id: " + id);
const seen = new Set();
for (const m of html.matchAll(/\sid="([^"]+)"/g)) {
  if (seen.has(m[1])) errors.push("duplicate id in index.html: " + m[1]);
  seen.add(m[1]);
}

// A strict CSP (no inline script) must keep working.
if (/<script(?![^>]*\ssrc=)[^>]*>/i.test(html)) errors.push("index.html has an inline <script>");
if (/\son[a-z]+\s*=/i.test(html)) errors.push("index.html has an inline event handler attribute");
if (!/<script[^>]*\ssrc="app\.js"/.test(html)) errors.push('index.html must load <script src="app.js">');
if (!/<script[^>]*\ssrc="i18n\.js"/.test(html)) errors.push('index.html must load <script src="i18n.js">');
{
  // i18n.js must be loaded before app.js, so I18N exists when app.js runs.
  const i18nPos = html.search(/<script[^>]*\ssrc="i18n\.js"/);
  const appPos = html.search(/<script[^>]*\ssrc="app\.js"/);
  if (i18nPos === -1 || appPos === -1 || i18nPos > appPos) {
    errors.push("index.html must load i18n.js before app.js");
  }
}
if (!/<link[^>]*href="app\.css"/.test(html)) errors.push('index.html must load <link href="app.css">');
if (!/charset/i.test(html)) errors.push("index.html needs a charset declaration");
// Remote URLs: only allowed in app.js, only the Hugging Face prefix used to build the model
// links. Everywhere else nothing remote.
{
  const remote = /https?:\/\/[^"'\s]+/g;
  const jsRemotes = (js.match(remote) || []).filter((u) => u !== "https://huggingface.co/");
  if (jsRemotes.length > 0) errors.push("app.js must not reference remote URLs other than the Hugging Face prefix: " + jsRemotes.join(", "));
  if (/https?:\/\//.test(css) || /https?:\/\//.test(i18nJs)) errors.push("the UI must not reference remote URLs");
}
if (!/__TAURI__/.test(js)) errors.push("app.js must use window.__TAURI__.core.invoke");

if (errors.length) {
  console.error(errors.map((e) => "FAIL: " + e).join("\n"));
  process.exit(1);
}
console.log("ui lint ok: " + ids.size + " ids, " + js.split("\n").length + " lines of js");
