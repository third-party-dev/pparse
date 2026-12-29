// The extension in a real editor, without a screen and with a profile of its own that is thrown away. EDITOR_APP names the program: the one
// of the application itself (/usr/share/codium/codium), not a wrapper. Not part of `npm test`, since not every machine has an editor.
// The extension is installed as a copy, a file is opened, and then the editor is closed and started again: the views have to come back.
// With a folder in SHOTS, a picture is saved there.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium } from "playwright-core";

const at = (p) => new URL(p, import.meta.url).pathname;
const app = process.env.EDITOR_APP ?? ["/usr/share/codium/codium", "/usr/share/code/code"].find(existsSync);
if (!app) { console.log("SKIPPED: no editor here; EDITOR_APP names one"); process.exit(0); }
const tmp = mkdtempSync(join(tmpdir(), "pparse-view-editor-"));
const extensions = join(tmp, "extensions"), user = join(tmp, "user"), folder = join(tmp, "folder");
mkdirSync(folder);
mkdirSync(join(user, "User"), { recursive: true });
// PACKED names an unpacked VSIX (its folder "extension"): that is tested then, with the program and plugins that are in it.
const packed = process.env.PACKED;
for (const f of ["package.json", "dist", ...(packed ? ["bin"] : [])]) cpSync(packed ? join(packed, f) : at(`../${f}`), join(extensions, "yannt.pparse-view-test", f), { recursive: true });
cpSync(at("driver"), join(extensions, "yannt.pparse-view-test-driver-0.0.1"), { recursive: true });
writeFileSync(join(user, "User", "settings.json"), JSON.stringify({
  ...(!packed && {
    "pparseView.program": at("../../rust/target/release/pparse-view"),
    "pparseView.plugins": ["pparse", "pparse-models"].map((p) => at(`../../../${p}/rust/target/release`)).filter(existsSync),
  }),
  "workbench.startupEditor": "none", "update.mode": "none", "telemetry.telemetryLevel": "off", "extensions.autoUpdate": false, "security.workspace.trust.enabled": false,
}));

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function soon(f, ms = 12000) {
  for (const end = Date.now() + ms; ;) { try { return await f(); } catch (e) { if (Date.now() > end) throw e; await sleep(100); } }
}

/** Start the editor, do something with its window, and end it. */
async function editor(file, f) {
  const port = await new Promise((ok) => { const s = createServer().listen(0, "127.0.0.1", () => { const p = s.address().port; s.close(() => ok(p)); }); });
  // It gets no display, so whatever happens, nothing appears on the screen of whoever runs this.
  const env = { ...process.env, PPARSE_VIEW_DATA: join(tmp, "data"), PPARSE_VIEW_RUN: join(tmp, "run"), PPARSE_VIEW_GRACE: "100", ...(file && { PPARSE_VIEW_FILE: file }) };
  for (const k of Object.keys(env)) if (/^(DISPLAY|WAYLAND_|VSCODE_|ELECTRON_|DBUS_SESSION)/.test(k)) delete env[k];
  const child = spawn(app, ["--user-data-dir", user, "--extensions-dir", extensions, "--skip-welcome", "--skip-release-notes", "--disable-gpu", "--ozone-platform=headless", `--remote-debugging-port=${port}`, folder],
    { env, detached: true, stdio: ["ignore", "pipe", "pipe"] });
  let log = "";
  child.stdout.on("data", (d) => { log += d; });
  child.stderr.on("data", (d) => { log += d; });
  const closed = new Promise((r) => child.on("close", r));
  try {
    const browser = await soon(() => chromium.connectOverCDP(`http://127.0.0.1:${port}`));
    const page = await soon(async () => { const p = browser.contexts().flatMap((c) => c.pages()).find((p) => p.url().includes("workbench")); assert.ok(p, "no window"); return p; });
    page.setDefaultTimeout(5000);
    await page.setViewportSize({ width: 1500, height: 900 });
    const view = (kind) => soon(async () => {
      for (const f of page.frames()) if (await f.evaluate((k) => document.body?.dataset.view === k, kind).catch(() => false)) return f;
      throw new Error(`no view ${kind}`);
    });
    const [tree, bytes, map, details] = await Promise.all(["tree", "bytes", "map", "details"].map(view));
    const row = (n) => tree.locator(".row", { has: tree.locator(`b.name:text-is("${n}")`) }).first();
    await f({ page, tree, bytes, map, details, row });
    // As a person closes it, so that it saves its state.
    await page.keyboard.press("Control+q");
    await Promise.race([closed, sleep(5000)]);
  } catch (e) {
    e.message += `\n${log.slice(-1500)}`;
    throw e;
  } finally {
    // Only what was started here: its own process group.
    try { process.kill(-child.pid, "SIGTERM"); } catch { /* it has ended */ }
    await Promise.race([closed, sleep(2000)]);
  }
}
const atData = async ({ bytes, map }) => {
  await soon(async () => assert.match(await bytes.locator(".title").textContent(), /L2 320 bytes/));
  await soon(async () => assert.equal(await map.locator(".layer").count(), 3));
};
const shot = async (page, name) => { if (process.env.SHOTS) await page.screenshot({ path: join(process.env.SHOTS, `${name}.png`) }); };

async function first(v) {
  const { bytes, row, page } = v;
  await row("stats.npz").locator(".turn").click();
  await row("mean.npy").locator(".turn").click();
  await row("data").click();
  await atData(v);
  await row("data").press("Shift+N").catch(() => page.keyboard.press("Shift+N"));
  await soon(async () => assert.equal(await row("data").locator(".pin").count(), 1));
  await sleep(300);
  await shot(page, "editor");
  // How long the bytes take to follow a click in the tree: from one webview over the extension to the program and back to another.
  const times = [];
  for (let i = 0; i < 20; i++) {
    const [name, want] = i % 2 ? ["data", "L2"] : ["config.json", "L1"];
    const seen = bytes.evaluate((want) => new Promise((ok) => {
      const e = document.querySelector(".title");
      const o = new MutationObserver(() => { if (e.textContent.includes(want)) { o.disconnect(); requestAnimationFrame(() => ok(Date.now())); } });
      o.observe(e, { subtree: true, childList: true, characterData: true });
    }), want);
    await sleep(30);
    const began = await row(name).evaluate((e) => { const t = Date.now(); e.click(); return t; });
    times.push(await seen - began);
  }
  times.sort((a, b) => a - b);
  console.log(`ok    the four views in the editor; from a click in the tree to the bytes: median ${times[10]} ms, worst ${times.at(-1)} ms`);
  await sleep(500);
}
async function second(v) {
  await atData(v);
  await soon(async () => assert.equal(await v.row("data").getAttribute("aria-selected"), "true"));
  await soon(async () => assert.match(await v.details.locator("h2").textContent(), /L2 data/));
  await soon(async () => assert.equal(await v.row("data").locator(".pin").count(), 1));
  await shot(v.page, "editor-again");
  console.log("ok    the views come back after a restart, with the selection");
}
let status = 0;
try {
  await editor(at("../../fixtures/run.tar.gz"), first);
  await editor(null, second);
} catch (e) {
  status = 1;
  console.log(`FAIL  ${e.stack}`);
} finally { rmSync(tmp, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }); }
process.exit(status);
