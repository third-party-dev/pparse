// The views as people use them: four pages in Chrome on one session, as four webviews in VS Code are. Run by `npm test` after the builds.
// With a folder in SHOTS, pictures are saved there.
import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { existsSync, readFileSync, writeFileSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { gzipSync } from "node:zlib";
import { build } from "esbuild";
import { chromium } from "playwright-core";

const at = (p) => new URL(p, import.meta.url).pathname;
const tmp = mkdtempSync(join(tmpdir(), "pparse-view-test-"));
await build({ entryPoints: [at("../../extension/src/process.ts")], outfile: join(tmp, "process.mjs"), bundle: true, format: "esm", platform: "node", logLevel: "warning" });
const { SessionProcess } = await import(join(tmp, "process.mjs"));
const program = process.env.PPARSE_VIEW ?? at("../../rust/target/release/pparse-view");
const plugins = ["pparse", "pparse-models"].map((p) => at(`../../../${p}/rust/target/release`)).filter(existsSync);
const chrome = process.env.CHROME ?? ["/usr/bin/google-chrome", "/usr/bin/chromium", "/usr/bin/chromium-browser"].find(existsSync);
const browser = await chromium.launch({
  executablePath: chrome,
  // Each view has a window of its own and all are seen at once, as in VS Code. Without this Chrome slows down all but one.
  args: ["--disable-backgrounding-occluded-windows", "--disable-renderer-backgrounding", "--disable-background-timer-throttling"],
});
const running = [];
const SIZES = { tree: [420, 560], bytes: [760, 560], map: [900, 130], details: [360, 560] };

async function start(file, kinds = ["tree", "bytes", "map", "details"], options = {}) {
  let process = new SessionProcess(program, plugins, file);
  const contexts = [];
  const views = {}, faults = [];
  const states = options.states ?? {};
  for (const kind of kinds) {
    const context = await browser.newContext();
    context.setDefaultTimeout(3000);
    contexts.push(context);
    const page = await context.newPage();
    const [width, height] = options.sizes?.[kind] ?? SIZES[kind];
    await page.setViewportSize({ width, height });
    page.on("pageerror", (e) => faults.push(`${kind}: ${e.message}`));
    const deliver = (m) => page.evaluate(({ m, b }) => {
      const bytes = b === null ? undefined : Uint8Array.from(atob(b), (c) => c.charCodeAt(0));
      window.postMessage({ ...m, bytes }, "*");
    }, { m: { ...m, bytes: undefined }, b: m.bytes ? Buffer.from(m.bytes).toString("base64") : null }).catch(() => {});
    process.add({ id: kind, post: deliver });
    await page.exposeFunction("toShell", (m) => process.ask(kind, m));
    await page.exposeFunction("keepState", (s) => { states[kind] = s; });
    await page.setContent(`<!DOCTYPE html><html><body data-view="${kind}" data-id="${kind}"${options.dark ? ' class="dark"' : ""}></body></html>`);
    if (options.dark) await page.addStyleTag({ content: ":root{--vscode-editor-background:#1e1e1e;--vscode-editor-foreground:#ddd;--vscode-descriptionForeground:#aaa;--vscode-panel-border:#444;--vscode-errorForeground:#f48771}" });
    await page.addStyleTag({ path: at("../src/style.css") });
    await page.evaluate((s) => { let state = s; window.pparseHost = { post: (m) => window.toShell(m), getState: () => state, setState: (x) => { state = x; window.keepState(x); } }; }, states[kind] ?? null);
    await page.addScriptTag({ path: at("../../extension/dist/web/view.js") });
    views[kind] = page;
  }
  const all = { ...views, states, faults, get process() { return process; }, async end() { process.close(); await Promise.all(contexts.map((c) => c.close())); assert.deepEqual(faults, []); } };
  running.push(all);
  return all;
}

const row = (page, name) => page.locator(".row", { has: page.locator(`b.name:text-is("${name}")`) }).first();
const unfold = async (page, name) => { await row(page, name).locator(".turn").click(); };
/** Try until it is so: views hear of things a moment later. */
async function soon(f) {
  for (let i = 0; ; i++) {
    try { return await f(); } catch (e) { if (i === 60) throw e; await new Promise((r) => setTimeout(r, 50)); }
  }
}
const marked = (page, c) => page.locator(`.hex .b.${c}`).evaluateAll((all) => [all.length, Number(all[0]?.dataset.o), Number(all.at(-1)?.dataset.o)]);
const trail = (page) => page.locator(".layer").evaluateAll((all) => all.map((l) => `${l.querySelector(".chip").textContent}${l.classList.contains("active") ? "*" : ""} ${[...l.querySelectorAll(".frame")].map((f) => f.textContent).join(">")}`));
const shot = async (page, name) => { if (process.env.SHOTS) await page.screenshot({ path: join(process.env.SHOTS, `${name}.png`) }); };
const sample = at("../../fixtures/run.tar.gz");

const tests = {
  async "a click in the tree moves the bytes and the map"() {
    const v = await start(sample);
    await unfold(v.tree, "stats.npz");
    await unfold(v.tree, "mean.npy");
    await row(v.tree, "data").click();
    // At the decoded side, in L2, with the layer as it is.
    await soon(async () => assert.deepEqual(await marked(v.bytes, "exact"), [192, 128, 319]));
    await soon(async () => assert.deepEqual(await trail(v.map), ["L0 run.tar.gz>encoded", "L1 (content)>stats.npz>mean.npy", "L2* mean.npy>data"].map((t, i) => i ? t : t.replace("encoded", "(content)"))));
    await soon(async () => assert.match(await v.details.locator("h2").textContent(), /L2 data/));
    for (const k of ["tree", "bytes", "map", "details"]) await shot(v[k], k);
    // Alt+Left goes to the encoded bytes, in any view, and Alt+Right comes back.
    await v.tree.keyboard.press("Alt+ArrowLeft");
    await soon(async () => assert.deepEqual(await marked(v.bytes, "encoded"), [94, 2598, 2691]));
    await shot(v.bytes, "bytes-encoded");
    assert.ok((await trail(v.map))[1].startsWith("L1*"));
    await v.map.locator(".layer").first().click({ position: { x: 5, y: 5 } });
    await soon(async () => assert.equal((await marked(v.bytes, "encoded"))[1], 10));
    await v.bytes.keyboard.press("Alt+ArrowRight");
    await v.bytes.keyboard.press("Alt+ArrowRight");
    await soon(async () => assert.deepEqual(await marked(v.bytes, "exact"), [192, 128, 319]));
    assert.equal(await row(v.tree, "data").getAttribute("aria-selected"), "true");
    await v.end();
  },
  async "a click on a byte opens the tree there"() {
    const v = await start(sample);
    await soon(async () => assert.ok(await row(v.tree, "config.json").isVisible()));
    await unfold(v.tree, "config.json");
    await soon(async () => assert.ok(await row(v.tree, "model_type").isVisible()));
    await unfold(v.tree, "config.json");
    await row(v.tree, "(content)").click();
    await v.bytes.locator(".scroller").focus();
    await v.bytes.getByLabel("Go to offset").fill("0x20f");
    await v.bytes.keyboard.press("Enter");
    await soon(async () => assert.equal(await row(v.tree, "model_type").getAttribute("aria-selected"), "true"));
    await soon(async () => assert.deepEqual(await marked(v.bytes, "exact"), [19, 513, 531]));
    // The same byte once more: one row further out.
    await v.bytes.locator('.hex .b[data-o="528"]').click();
    await v.bytes.locator('.hex .b[data-o="528"]').click();
    await soon(async () => assert.equal(await row(v.tree, "config.json").getAttribute("aria-selected"), "true"));
    // A byte that only the frame around it has is marked in another way.
    await v.bytes.locator('.hex .b[data-o="620"]').click();
    await soon(async () => assert.match(await v.bytes.locator(".foot").textContent(), /around the byte/));
    // Marking bytes with the mouse.
    await v.bytes.locator('.hex .b[data-o="600"]').hover();
    await v.bytes.mouse.down();
    await v.bytes.locator('.hex .b[data-o="610"]').hover();
    await v.bytes.mouse.up();
    await soon(async () => assert.deepEqual(await marked(v.bytes, "exact"), [11, 600, 610]));
    await soon(async () => assert.match(await v.details.locator("div.details").textContent(), /11 bytes at 600/));
    await v.end();
  },
  async "nothing is drawn again when nothing happens"() {
    const v = await start(sample);
    await soon(async () => assert.ok(await row(v.tree, "config.json").isVisible()));
    await new Promise((r) => setTimeout(r, 500));
    for (const k of ["tree", "bytes", "map", "details"]) {
      const [changes, frames] = await v[k].evaluate(() => new Promise((ok) => {
        let n = 0, f = 0;
        const o = new MutationObserver((l) => { n += l.length; });
        o.observe(document.body, { subtree: true, childList: true, attributes: true });
        const count = () => { f++; requestAnimationFrame(count); };
        count();
        setTimeout(() => { o.disconnect(); ok([n, f]); }, 600);
      }));
      if (process.env.VERBOSE) console.log(k, { changes, frames });
      assert.equal(changes, 0, k);
    }
    await v.end();
  },
  async "a locked view stays, and one that comes later knows where things are"() {
    const v = await start(sample, ["tree", "bytes"]);
    await soon(async () => assert.ok(await row(v.tree, "config.json").isVisible()));
    await row(v.tree, "config.json").click();
    await soon(async () => assert.equal((await marked(v.bytes, "exact"))[1], 512));
    await v.bytes.getByRole("button", { name: "follow" }).click();
    await row(v.tree, "run.tar.gz").click();
    await new Promise((r) => setTimeout(r, 200));
    assert.match(await v.bytes.locator(".title").textContent(), /L1/);
    await v.bytes.getByRole("button", { name: "locked" }).click();
    await soon(async () => assert.match(await v.bytes.locator(".title").textContent(), /L0/));
    await v.end();
  },
  async "views come back after a restart"() {
    const v = await start(sample, ["tree"]);
    await unfold(v.tree, "stats.npz");
    await unfold(v.tree, "mean.npy");
    await soon(async () => assert.ok(await row(v.tree, "data").isVisible()));
    await soon(() => assert.ok(v.states.tree?.tree.open.length === 4, JSON.stringify(v.states)));
    const states = v.states;
    await v.end();
    const w = await start(sample, ["tree"], { states });
    await soon(async () => assert.ok(await row(w.tree, "data").isVisible()));
    await w.end();
  },
  async "the program ends, and that is said"() {
    const v = await start(sample, ["tree", "bytes"]);
    await soon(async () => assert.ok(await row(v.tree, "config.json").isVisible()));
    v.process.child.kill("SIGKILL");
    await soon(async () => assert.match(await v.bytes.locator(".status").textContent(), /has ended.*start again/));
    await v.end();
  },
  async "keys alone are enough in the tree"() {
    const v = await start(sample, ["tree", "bytes"]);
    await soon(async () => assert.ok(await row(v.tree, "stats.npz").isVisible()));
    await v.tree.locator(".scroller").focus();
    await v.tree.keyboard.press("End");
    await v.tree.keyboard.press("ArrowRight");
    await soon(async () => assert.ok(await row(v.tree, "mean.npy").isVisible()));
    await v.tree.keyboard.press("ArrowRight");
    await soon(async () => assert.equal(await row(v.tree, "mean.npy").getAttribute("aria-selected"), "true"));
    await v.tree.keyboard.press("ArrowLeft");
    await soon(async () => assert.equal(await row(v.tree, "stats.npz").getAttribute("aria-selected"), "true"));
    await v.tree.keyboard.press("c");
    await soon(async () => assert.equal(await row(v.tree, "config.json").getAttribute("aria-selected"), "true"));
    await v.end();
  },
  async "reading a long file can be stopped and begun again"() {
    const file = join(tmp, "long.gz");
    // Long enough that nobody gets to its end here; text that hardly repeats takes longest.
    const part = gzipSync(randomBytes(9e6).toString("base64"), { level: 1 });
    writeFileSync(file, Buffer.concat(Array(20).fill(part)));
    const v = await start(file, ["tree", "bytes"]);
    await v.tree.getByRole("button", { name: "stop" }).click();
    await soon(async () => assert.match(await v.tree.locator(".status").textContent(), /was stopped/));
    await soon(async () => assert.match(await v.bytes.locator(".status").textContent(), /was stopped/));
    // It is another file by now, and a short one: it is read from the start.
    writeFileSync(file, readFileSync(sample));
    await v.tree.getByRole("button", { name: "read it" }).click();
    await row(v.tree, "config.json").waitFor();
    // The view that did not ask comes, too.
    await v.bytes.locator(".hex").first().waitFor({ timeout: 5000 });
    await v.end();
  },
  async "names from a file are never anything but text"() {
    const file = join(tmp, "evil.json");
    writeFileSync(file, JSON.stringify({ "<img src=x onerror=window.bad=1>": "<script>window.bad=1</script>", "a\u202eb\nc": 1 }));
    const v = await start(file);
    await v.tree.locator(".row").nth(1).click();
    await soon(async () => assert.match(await v.details.locator("h2").textContent(), /<img src=x/));
    assert.match(await v.tree.locator(".row").nth(2).textContent(), /a\\u\{202e\}b\\nc/);
    for (const k of ["tree", "bytes", "map", "details"]) assert.equal(await v[k].evaluate(() => window.bad), undefined);
    await v.end();
  },
  async "a list of 300,000 and a file of many rows stay quick"() {
    const file = join(tmp, "many.json");
    writeFileSync(file, JSON.stringify(Array.from({ length: 300000 }, (_, i) => i)));
    const v = await start(file, ["tree", "bytes"]);
    await soon(async () => assert.ok(await row(v.tree, "0").isVisible()));
    const began = Date.now();
    await v.tree.locator(".scroller").focus();
    await v.tree.keyboard.press("End");
    await soon(async () => assert.equal(await row(v.tree, "299999").getAttribute("aria-selected"), "true"));
    assert.ok(Date.now() - began < 2000, `${Date.now() - began} ms`);
    assert.ok(await v.tree.locator(".row").count() < 60);
    await soon(async () => assert.equal((await marked(v.bytes, "exact"))[0], 6));
    await v.end();
  },
};

const only = process.argv[2];
let bad = 0;
await Promise.all(Object.entries(tests).filter(([n]) => !only || n.includes(only)).map(async ([name, f]) => {
  const began = Date.now();
  try { await f(); console.log(`ok    ${name} (${Date.now() - began} ms)`); } catch (e) { bad++; console.log(`FAIL  ${name}\n${e.stack.split("\n").slice(0, 14).join("\n")}`); }
}));
if (bad && only) for (const v of running) for (const k of Object.keys(SIZES)) {
  // What the views showed when it went wrong: run one test by its name to see it.
  try { console.log(k, (await v[k]?.evaluate(() => document.body.innerText))?.slice(0, 1500)); } catch { /* it was closed */ }
}
await browser.close();
rmSync(tmp, { recursive: true, force: true });
process.exit(bad ? 1 : 0);
