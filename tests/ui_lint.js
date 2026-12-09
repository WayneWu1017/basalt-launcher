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

// The commands the Rust side provides (src/ipc.rs). Keep in sync with it.
const COMMANDS = new Set([
  "get_settings", "save_settings", "key_status", "generate_key", "set_key", "reveal_key",
  "run_checks", "detect_tailscale", "start", "stop", "status", "open_status",
  "detect_basalt", "pick_folder", "list_configs",
]);
for (const m of js.matchAll(/invoke\(\s*['"]([^'"]+)['"]/g)) {
  if (!COMMANDS.has(m[1])) errors.push("app.js calls an unknown command: " + m[1]);
}

// Every element the script looks up must exist in index.html, and the required ones must exist at all.
const ids = new Set([...html.matchAll(/\sid="([^"]+)"/g)].map((m) => m[1]));
for (const m of js.matchAll(/(?:getElementById|byId)\(\s*['"]([^'"]+)['"]/g)) {
  if (!ids.has(m[1])) errors.push("app.js looks up an id that index.html does not have: " + m[1]);
}
const REQUIRED = [
  "statusDot", "statusText", "toggleBtn", "openStatusBtn", "viewUrl", "effortBadge", "patchBadge", "message",
  "checksList", "failurePanel", "failureCode", "failureLines", "modelsSection", "modelsBody",
  "basaltDir", "browseDirBtn", "detectDirBtn", "dirStatus", "dirCandidates", "configFile", "configSelect",
  "hostSelect", "hostCustom", "hostHint", "port", "portList", "allowedHosts", "envRows", "addEnvBtn",
  "effortEnd", "extraArgs", "closeBehavior", "keyFile", "advanced", "saveState", "keyRestartNote",
  "redetectBtn", "tailscaleNote",
  "keyState", "keyInput", "generateKeyBtn", "saveKeyBtn", "revealKeyBtn", "copyKeyBtn",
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
if (!/<link[^>]*href="app\.css"/.test(html)) errors.push('index.html must load <link href="app.css">');
if (!/charset/i.test(html)) errors.push("index.html needs a charset declaration");
if (/https?:\/\//.test(js) || /https?:\/\//.test(css)) errors.push("the UI must not reference remote URLs");
if (!/__TAURI__/.test(js)) errors.push("app.js must use window.__TAURI__.core.invoke");

if (errors.length) {
  console.error(errors.map((e) => "FAIL: " + e).join("\n"));
  process.exit(1);
}
console.log("ui lint ok: " + ids.size + " ids, " + js.split("\n").length + " lines of js");
