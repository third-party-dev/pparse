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
// Never the notes of whoever runs this; and each session has its own, but for a test that wants the same again.
const data = (name) => { process.env.PPARSE_VIEW_DATA = join(tmp, "data", name); };
// Nor their sessions; and those of a test end soon after it.
process.env.PPARSE_VIEW_RUN = join(tmp, "run");
process.env.PPARSE_VIEW_GRACE = "100";
let sessions = 0;
const program = process.env.PPARSE_VIEW ?? at("../../rust/target/release/pparse-view");
const plugins = ["", "../pparse-models/"].map((p) => at(`../../../${p}rust/target/release`)).filter(existsSync);
const chrome = process.env.CHROME ?? ["/usr/bin/google-chrome", "/usr/bin/chromium", "/usr/bin/chromium-browser"].find(existsSync);
const browser = await chromium.launch({
  executablePath: chrome,
  // Each view has a window of its own and all are seen at once, as in VS Code. Without this Chrome slows down all but one.
  args: ["--disable-backgrounding-occluded-windows", "--disable-renderer-backgrounding", "--disable-background-timer-throttling"],
});
const running = [];
const SIZES = { explorer: [480, 560], tree: [420, 560], bytes: [760, 560], map: [900, 130], details: [360, 560], notes: [360, 560], overview: [900, 420], layers: [1300, 560] };

async function start(file, kinds = ["tree", "bytes", "map", "details"], options = {}) {
  data(options.data ?? String(sessions++));
  let process = new SessionProcess(program, plugins, file);
  const contexts = [];
  const views = {}, faults = [], shell = [];
  const states = options.states ?? {};
  for (const kind of kinds) {
    const context = await browser.newContext();
    // All tests run at once, so a busy machine needs its time.
    context.setDefaultTimeout(12000);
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
    await page.exposeFunction("toShell", (m) => { if (m.shell) shell.push(m); else process.ask(kind, m); });
    await page.exposeFunction("keepState", (s) => { states[kind] = s; });
    await page.setContent(`<!DOCTYPE html><html><body data-view="${kind}" data-id="${kind}"${options.dark ? ' class="dark"' : ""}></body></html>`);
    if (options.dark) await page.addStyleTag({ content: ":root{--vscode-editor-background:#1e1e1e;--vscode-editor-foreground:#ddd;--vscode-descriptionForeground:#aaa;--vscode-panel-border:#444;--vscode-errorForeground:#f48771}" });
    await page.addStyleTag({ path: at("../src/style.css") });
    await page.evaluate((s) => { let state = s; window.pparseHost = { post: (m) => window.toShell(m), getState: () => state, setState: (x) => { state = x; window.keepState(x); } }; }, states[kind] ?? null);
    await page.addScriptTag({ path: at("../../extension/dist/web/view.js") });
    views[kind] = page;
  }
  const all = { ...views, states, faults, shell, get process() { return process; }, async end() { process.close(); await Promise.all(contexts.map((c) => c.close())); assert.deepEqual(faults, []); } };
  running.push(all);
  return all;
}

const row = (page, name) => page.locator(".row", { has: page.locator(`b.name:text-is("${name}")`) }).first();
const unfold = async (page, name) => { await row(page, name).locator(".turn").click(); };
/** Try until it is so: views hear of things a moment later. */
async function soon(f) {
  for (let i = 0; ; i++) {
    try { return await f(); } catch (e) { if (i === 240) throw e; await new Promise((r) => setTimeout(r, 50)); }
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
    // And on, over the outermost row, to the innermost again.
    let round = 1;
    for (; round < 12 && await row(v.tree, "model_type").getAttribute("aria-selected") !== "true"; round++) {
      const before = await v.tree.locator('[aria-selected="true"]').textContent();
      await v.bytes.locator('.hex .b[data-o="528"]').click();
      await soon(async () => assert.notEqual(await v.tree.locator('[aria-selected="true"]').textContent(), before));
    }
    assert.ok(round > 2 && round < 12, `${round} clicks`);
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
  async "bytes are found in this layer and in the others"() {
    const v = await start(sample);
    await soon(async () => assert.ok(await row(v.tree, "stats.npz").isVisible()));
    await row(v.tree, "config.json").click();
    const says = v.bytes.locator(".find .says");
    await soon(async () => assert.match(await v.bytes.locator(".title").textContent(), /L1/));
    await v.bytes.locator(".scroller").focus();
    await v.bytes.keyboard.press("Control+f");
    await v.bytes.keyboard.type("ustar");
    const at = async (what) => { await v.bytes.keyboard.press("Enter"); await soon(async () => assert.match(await says.textContent(), what)); };
    await at(/^The text at 1,281 \(0x501\) of L1$/);
    await at(/^The text at 2,305/);
    await at(/from the start again$/);
    await soon(async () => assert.deepEqual(await marked(v.bytes, "exact"), [5, 257, 261]));
    // Back over the start to the last one.
    await v.bytes.keyboard.press("Shift+Enter");
    await soon(async () => assert.match(await says.textContent(), /at 2,305 .*from the end again$/));
    // Bytes that only the file itself has: nothing in this layer, and then in all.
    await v.bytes.getByLabel("Find text or bytes").fill("1f 8b ?? 00");
    await at(/^The bytes 1f 8b \?\? 00 are not in L1\.$/);
    await v.bytes.getByRole("button", { name: "all layers" }).click();
    await v.bytes.getByLabel("Find text or bytes").fill("zz top");
    await at(/^This text is not in any of the 2 layers\. 3 closed nodes can have more layers\.$/);
    await v.bytes.getByLabel("Find text or bytes").fill("1f 8b ?? 00");
    await at(/at 0 \(0x0\) of L0$/);
    await soon(async () => assert.match(await v.bytes.locator(".title").textContent(), /L0/));
    await soon(async () => assert.equal(await v.map.locator(".layer").count(), 1));
    await v.end();
  },
  async "a value leads to its bytes, and a byte to its value"() {
    const v = await start(sample);
    await soon(async () => assert.ok(await row(v.tree, "model.safetensors").isVisible()));
    await row(v.tree, "model.safetensors").click();
    const size = v.details.locator("th button", { hasText: /^size$/ }).first();
    await soon(async () => assert.ok(await size.isVisible()));
    await size.click();
    await soon(async () => assert.deepEqual(await marked(v.bytes, "exact"), [12, 1148, 1159]));
    await soon(async () => assert.match(await v.bytes.locator(".foot").textContent(), /^size of model\.safetensors/));
    assert.ok(await row(v.tree, "model.safetensors").evaluate((e) => e.classList.contains("selected")));
    if (process.env.SHOTS) for (const k of ["details", "bytes"]) await v[k].screenshot({ path: join(process.env.SHOTS, `field-${k}.png`) });
    // A byte of the header is the archive's as before, and is said to be the entry's, too.
    await v.bytes.locator('[data-o="1130"]').first().click();
    await soon(async () => assert.match(await v.bytes.locator(".foot").textContent(), /this byte: mode of model\.safetensors|this byte: uid of model\.safetensors/));
    await soon(async () => assert.deepEqual(await marked(v.bytes, "read"), [8, 1124, 1131]));
    await v.bytes.locator(".foot button.link", { hasText: /^(mode|uid)$/ }).click();
    await soon(async () => assert.equal((await marked(v.bytes, "exact"))[0], 8));
    // Turned off for all.
    await v.details.getByText("Don't ask for places").click();
    await soon(async () => assert.ok(await v.details.getByText("Ask for places", { exact: true }).isVisible()));
    assert.equal(await v.details.locator("th button").count(), 0);
  },

  async "the overview shows where rows are, and leads to what none explains"() {
    const v = await start(sample, ["tree", "overview", "bytes"]);
    await soon(async () => assert.ok(await row(v.tree, "stats.npz").isVisible()));
    await row(v.tree, "stats.npz").click();
    const o = v.overview, block = (n) => o.locator(".block", { hasText: n }).first();
    await soon(async () => assert.equal(await o.locator(".strip-line").count(), 2));
    await soon(async () => assert.match(await o.locator(".foot").textContent(), /3 closed nodes here/));
    // Closed ones are opened in the tree, and are seen here.
    await unfold(v.tree, "model.safetensors");
    await unfold(v.tree, "config.json");
    await soon(async () => assert.match(await o.locator(".foot").textContent(), /1 closed node here/));
    // Larger by a double click, and one more click selects for all.
    await o.locator('.block[aria-label^="model.safetensors"]').dblclick();
    await soon(async () => assert.ok(await block("layer1.weight").isVisible()));
    await soon(async () => assert.equal(await o.locator(".lens").count(), 1));
    await o.locator('.block[aria-label^="layer1.weight, 128"]').click();
    await soon(async () => assert.deepEqual(await marked(v.bytes, "exact"), [128, 1688, 1815]));
    await soon(async () => assert.equal(await o.locator(".block.mine").count(), 1));
    if (process.env.SHOTS) await o.screenshot({ path: join(process.env.SHOTS, "overview.png") });
    // What no row explains, from here on: passes over zeros.
    await o.locator(".flame").focus();
    await o.keyboard.press("u");
    await soon(async () => assert.match(await o.locator(".says").textContent(), /^\d+ bytes that no row explains, in /));
    const first = await marked(v.bytes, "exact");
    assert.ok(first[1] >= 1816, `${first}`);
    await o.keyboard.press("0");
    await soon(async () => assert.equal(await o.locator(".lens").count(), 0));
    await o.keyboard.press("ArrowDown");
    // On the strip of the file: its layer.
    await o.locator(".strip-box").first().click();
    await soon(async () => assert.match(await o.locator(".title").textContent(), /L0/));
    await soon(async () => assert.match(await v.bytes.locator(".title").textContent(), /L0/));
    await v.end();
  },
  async "the scopes are above the bytes, and stay while one goes outward"() {
    const v = await start(sample);
    await unfold(v.tree, "config.json");
    await row(v.tree, "model_type").click();
    const names = () => v.bytes.locator(".scope").allTextContents(), now = () => v.bytes.locator(".scope.now").textContent();
    const all = ["run.tar.gz", "(content)", "config.json", "model_type"];
    await soon(async () => assert.deepEqual([await names(), await now()], [all, "model_type"]));
    const byte = v.bytes.locator('[data-o="527"]').first();
    for (const n of ["model_type", "config.json", "(content)", "model_type"]) {
      await byte.click();
      await soon(async () => assert.deepEqual([await names(), await now()], [all, n]));
    }
    // A click on a scope selects it, in its own layer. What was in it is not the way any more.
    await v.bytes.locator(".scope", { hasText: "config.json" }).click();
    await soon(async () => assert.deepEqual(await names(), all.slice(0, 3)));
    await soon(async () => assert.deepEqual(await marked(v.bytes, "exact"), [33, 512, 544]));
    if (process.env.SHOTS) await v.bytes.screenshot({ path: join(process.env.SHOTS, "scopes.png") });
    await v.bytes.locator(".scope", { hasText: "run.tar.gz" }).click();
    await soon(async () => assert.match(await v.bytes.locator(".title").textContent(), /593 bytes/));
  },

  async "the layers are side by side, with the same selection in each"() {
    const v = await start(sample, ["tree", "layers", "bytes"]);
    await unfold(v.tree, "stats.npz");
    await unfold(v.tree, "mean.npy");
    await row(v.tree, "data").click();
    const l = v.layers, column = (i) => l.locator(".column").nth(i);
    const in_ = (i, c) => column(i).locator(`.hex .b.${c}`).evaluateAll((all) => [all.length, Number(all[0]?.dataset.o), Number(all.at(-1)?.dataset.o)]);
    await soon(async () => assert.equal(await l.locator(".column").count(), 3));
    await soon(async () => assert.deepEqual([(await in_(0, "encoded"))[1], (await in_(1, "encoded")).slice(0, 2), (await in_(2, "exact"))[1]], [10, [94, 2598], 128]));
    assert.match(await column(1).locator(".foot").textContent(), /L2 was made from these 94 bytes at 2,598/);
    assert.match(await column(2).locator(".foot").textContent(), /^192 bytes at 128/);
    assert.deepEqual(await l.locator(".codec-name").allTextContents(), ["gzip", "zip"]);
    // The strong ribbon begins and ends where the marks do.
    const ends = await l.evaluate(() => {
      const [, c1, c2] = document.querySelectorAll(".column"), r = document.querySelectorAll(".ribbon")[1];
      const box = r.querySelector(".part").getBoundingClientRect(), y = (c, k) => c.querySelector(`.b.${k}`).getBoundingClientRect().top;
      const d = r.querySelector(".part").getAttribute("d").match(/^M0 ([\d.]+)C.* ([\d.]+)V/), top = r.querySelector("svg").getBoundingClientRect().top;
      return [Number(d[1]) + top - y(c1, "encoded"), Number(d[2]) + top - y(c2, "exact"), box.width];
    });
    assert.ok(Math.abs(ends[0]) < 2 && Math.abs(ends[1]) < 2 && ends[2] > 50, `${ends}`);
    if (process.env.SHOTS) await l.screenshot({ path: join(process.env.SHOTS, "layers.png") });
    // A click in what is hatched goes to that layer, and all columns stay. The other views come along.
    await column(1).locator('[data-o="2600"]').first().click();
    await soon(async () => assert.ok(await column(1).evaluate((e) => e.classList.contains("active"))));
    await soon(async () => assert.deepEqual(await marked(v.bytes, "encoded"), [94, 2598, 2691]));
    assert.equal(await l.locator(".column").count(), 3);
    await l.keyboard.press("Alt+ArrowRight");
    await soon(async () => assert.ok(await column(2).evaluate((e) => e.classList.contains("active"))));
    // Elsewhere it selects what is there, and the way ends in this layer. What was looked at does not move.
    const top = await column(1).locator(".scroller").evaluate((e) => e.scrollTop);
    await column(1).locator('[data-o="2592"]').first().click();
    await soon(async () => assert.equal(await l.locator(".column").count(), 2));
    assert.equal(await column(1).locator(".scroller").evaluate((e) => e.scrollTop), top);
    // Bytes that are pulled over are marked for all.
    await column(0).locator('[data-o="1"]').first().hover();
    await l.mouse.down();
    await column(0).locator('[data-o="5"]').first().hover();
    await l.mouse.up();
    await soon(async () => assert.deepEqual(await marked(v.bytes, "exact"), [5, 1, 5]));
    assert.equal(await l.locator(".column").count(), 1);
    // Keys go through the bytes of a column.
    await column(0).locator(".scroller").focus();
    await l.keyboard.press("Home");
    await l.keyboard.press("ArrowRight");
    await soon(async () => assert.equal(await column(0).locator(".hex .cursor").getAttribute("data-o"), "1"));
  },

  async "a long chain of layers scrolls sideways"() {
    const file = join(tmp, "chain.gz");
    let inner = Buffer.from('{"name":"inner"}');
    for (let i = 0; i < 7; i++) inner = gzipSync(inner);
    writeFileSync(file, inner);
    const v = await start(file, ["tree", "layers"], { sizes: { layers: [900, 420] } });
    await soon(async () => assert.ok(await row(v.tree, "chain.gz").isVisible()));
    await v.tree.locator(".scroller").focus();
    await soon(async () => {
      await v.tree.keyboard.press("End");
      await v.tree.keyboard.press("ArrowRight");
      assert.ok(await row(v.tree, "name").isVisible());
    });
    await row(v.tree, "name").click();
    const l = v.layers;
    await soon(async () => assert.equal(await l.locator(".column").count(), 8));
    // The last one is seen, and how many there are on the left.
    const inside = (i) => l.locator(".column").nth(i).evaluate((e) => { const s = e.parentElement.getBoundingClientRect(), b = e.getBoundingClientRect(); return b.left >= s.left && b.right <= s.right; });
    await soon(async () => assert.ok(await inside(7)));
    await soon(async () => assert.match(await l.locator(".edge.left").textContent(), /‹ [56]/));
    for (let i = 0; i < 7; i++) await l.keyboard.press("Alt+ArrowLeft");
    await soon(async () => assert.ok(await inside(0)));
    await soon(async () => assert.equal(await l.locator(".column").nth(0).locator('.hex [data-o="0"]').textContent(), "1f"));
    if (process.env.SHOTS) await l.screenshot({ path: join(process.env.SHOTS, "chain.png") });
  },

  async "a search goes through the tree and takes the other views along"() {
    const v = await start(sample);
    await soon(async () => assert.ok(await row(v.tree, "stats.npz").isVisible()));
    await v.tree.keyboard.press("Control+f");
    await v.tree.keyboard.type("weight");
    await soon(async () => assert.match(await v.tree.locator(".says").textContent(), /No match · 3 closed nodes not searched/));
    await v.tree.getByRole("button", { name: "search those too" }).click();
    await soon(async () => assert.match(await v.tree.locator(".says").textContent(), /^\d+ matches$/));
    const total = Number((await v.tree.locator(".says").textContent()).split(" ")[0]);
    await v.tree.getByLabel("Find a name or value").focus();
    const seen = [];
    for (let i = 0; i < total; i++) {
      await v.tree.keyboard.press("Enter");
      await soon(async () => assert.match(await v.tree.locator(".says").textContent(), new RegExp(`^${i + 1} of`)));
      await soon(async () => assert.match(await v.tree.locator(".row.selected").textContent(), /weight/));
      const node = await soon(async () => { const n = await v.tree.locator(".row.selected").getAttribute("data-node"); assert.notEqual(n, seen.at(-1)); return n; });
      seen.push(node);
    }
    assert.equal(new Set(seen).size, total);
    await shot(v.tree, "search");
    await soon(async () => assert.match(await v.details.locator("h2").textContent(), /weight/));
    await soon(async () => assert.ok((await marked(v.bytes, "exact"))[0] > 0));
    // Round to the first, and back over it to the last.
    await v.tree.keyboard.press("Enter");
    await soon(async () => assert.equal(await v.tree.locator(".row.selected").getAttribute("data-node"), seen[0]));
    await v.tree.keyboard.press("Shift+Enter");
    await soon(async () => assert.equal(await v.tree.locator(".row.selected").getAttribute("data-node"), seen.at(-1)));
    await v.tree.keyboard.press("Escape");
    await soon(async () => assert.equal(await v.tree.locator(".row.hit").count(), 0));
    await v.end();
  },
  async "a byte is as wide as any other, however it is marked"() {
    const v = await start(sample, ["tree", "bytes", "map"]);
    const size = (c) => v.bytes.evaluate((c) => [".hex", ".text"].map((p) => { const r = document.querySelector(`.line ${p} .b${c}`)?.getBoundingClientRect(); return r && [r.width, r.height].map((n) => Math.round(n * 100) / 100); }), c);
    const plain = await soon(async () => { const x = await size(":not(.exact):not(.frame)").then((x) => x[0] ? x : size("")); assert.ok(x[0]); return x; });
    const mark = async (c, f) => { await f(); await soon(async () => { const x = await size(`.${c}`); assert.ok(x[0], c); assert.deepEqual(x, plain, c); }); };
    await mark("frame", () => v.bytes.locator(".hex .b").nth(37).click());
    await shot(v.bytes, "bytes-frame");
    await mark("drag", async () => { await v.bytes.locator(".hex .b").nth(3).hover(); await v.bytes.mouse.down(); await v.bytes.locator(".hex .b").nth(40).hover(); });
    await v.bytes.mouse.up();
    await mark("exact", async () => {});
    await unfold(v.tree, "stats.npz");
    await unfold(v.tree, "mean.npy");
    await row(v.tree, "data").click();
    await mark("encoded", () => v.tree.keyboard.press("Alt+ArrowLeft"));
    await v.end();
  },
  async "a bookmark is made with one key, seen everywhere, and gone back to"() {
    const v = await start(sample, ["tree", "bytes", "map", "details", "notes"], { data: "bookmarks" });
    await unfold(v.tree, "stats.npz");
    await unfold(v.tree, "mean.npy");
    await row(v.tree, "data").click();
    await v.tree.keyboard.press("Shift+N");
    await soon(async () => assert.equal(await row(v.tree, "data").locator(".pin").textContent(), "1"));
    // One step to the encoded side, and a note with a text there.
    await v.tree.keyboard.press("Alt+ArrowLeft");
    await soon(async () => assert.equal((await marked(v.bytes, "encoded"))[1], 2598));
    await v.notes.getByRole("button", { name: "+ Bookmark" }).click();
    await v.notes.getByLabel("Title").fill("Compressed with an odd setting?");
    await v.notes.getByLabel("Text").fill("Compare this stream\nwith one that numpy writes.");
    await v.notes.getByLabel("Tags").fill("to-check, zip");
    // Something from another view while one writes takes nothing away.
    await row(v.tree, "config.json").click();
    await v.tree.keyboard.press("Shift+N");
    await soon(async () => assert.equal(await v.notes.locator("article").count(), 3));
    assert.equal(await v.notes.getByLabel("Tags").inputValue(), "to-check, zip");
    await v.notes.getByRole("button", { name: "Done" }).click();
    const odd = v.notes.locator("article", { hasText: "odd setting" });
    await soon(async () => assert.match(await odd.textContent(), /L1 2,598 to 2,691, 94 bytes · encoded side/));
    await soon(async () => assert.equal(await odd.locator(".tag").count(), 2));
    await v.bytes.locator(".scroller").click({ position: { x: 5, y: 5 } });
    // Back to it: the layer, the side and the range.
    await odd.getByRole("button", { name: "Go there" }).click();
    await soon(async () => assert.deepEqual(await marked(v.bytes, "encoded"), [94, 2598, 2691]));
    await soon(async () => assert.ok((await trail(v.map))[1].startsWith("L1*")));
    await soon(async () => assert.equal(await v.bytes.locator(".line .pin").textContent(), "2"));
    await soon(async () => assert.deepEqual(await v.map.locator(".pin").allTextContents(), ["2", "1"]));
    for (const k of ["notes", "map", "bytes", "tree"]) await shot(v[k], `noted-${k}`);
    // Deleting asks once more.
    const second = v.notes.locator("article", { hasText: "config.json" });
    await second.getByRole("button", { name: "Delete" }).click();
    await second.getByRole("button", { name: "Really delete it?" }).click();
    await soon(async () => assert.equal(await v.notes.locator("article").count(), 2));
    await v.end();
    // The next day.
    const w = await start(sample, ["tree", "notes"], { data: "bookmarks" });
    await soon(async () => assert.equal(await w.notes.locator("article").count(), 2));
    await w.notes.locator("article", { hasText: "odd setting" }).getByRole("button", { name: "Go there" }).click();
    await soon(async () => assert.equal(await row(w.tree, "data").getAttribute("aria-selected"), "true"));
    await w.end();
  },
  async "an export opens for somebody who does not have the file"() {
    const v = await start(sample, ["tree", "bytes"]);
    await unfold(v.tree, "stats.npz");
    await row(v.tree, "mean.npy").click();
    await soon(async () => assert.match(await v.bytes.locator(".title").textContent(), /L2 320/));
    await v.tree.keyboard.press("Shift+N");
    await soon(async () => assert.equal(await v.tree.locator(".pin").count(), 1));
    const to = join(tmp, "sent.pparse-session");
    assert.ok((await v.process.query({ ask: "export", path: to })).ok);
    await v.end();
    const w = await start(to, ["tree", "bytes"]);
    await soon(async () => assert.match(await w.tree.locator(".banner").textContent(), /An export, without run.tar.gz itself/));
    await soon(async () => assert.equal(await row(w.tree, "mean.npy").locator(".pin").count(), 1));
    await soon(async () => assert.equal(await w.bytes.locator(".hex .hole").count(), 320));
    // What was not opened says why it cannot be.
    await unfold(w.tree, "config.json");
    await soon(async () => assert.match(await row(w.tree, "config.json").textContent(), /the file itself is not here/));
    await shot(w.tree, "export-tree");
    await w.tree.getByRole("button", { name: "Choose the file…" }).click();
    await soon(() => assert.deepEqual(w.shell.at(-1), { shell: "file", name: "run.tar.gz" }));
    assert.ok((await w.process.query({ ask: "file", path: sample })).ok);
    await soon(async () => assert.match(await w.tree.locator(".banner").textContent(), /with its file/));
    await soon(async () => assert.equal(await w.bytes.locator(".hex .hole").count(), 0));
    await unfold(w.tree, "config.json");
    await soon(async () => assert.ok(await row(w.tree, "model_type").isVisible()));
    await w.end();
  },
  async "all nodes can be shown, and a path copied and bytes saved"() {
    const v = await start(sample);
    await unfold(v.tree, "stats.npz");
    await row(v.tree, "mean.npy").click();
    await soon(async () => assert.match(await v.details.locator("h2").textContent(), /mean.npy/));
    await v.details.getByRole("button", { name: "Copy path" }).click();
    await soon(() => assert.match(v.shell[0]?.text ?? "", /run.tar.gz#dat\+gzip:\/#ns\+tar:\/stats.npz#ns\+zip:\/mean.npy$/));
    await v.details.getByRole("button", { name: "Save bytes" }).click();
    await soon(() => assert.deepEqual(v.shell[1], { shell: "save", layer: 3, range: [0, 320], name: "mean.npy" }));
    const before = await v.tree.locator(".row").count();
    await v.tree.getByRole("button", { name: "all nodes" }).click();
    await soon(async () => assert.equal(await v.tree.getByRole("button", { name: "all nodes" }).getAttribute("aria-pressed"), "true"));
    await soon(async () => assert.match(await v.tree.locator(".row.selected").textContent(), /mean.npy/));
    await soon(async () => assert.ok(await v.tree.locator(".row").count() > before));
    await shot(v.tree, "all-nodes");
    await v.tree.getByRole("button", { name: "all nodes" }).click();
    await soon(async () => assert.equal(await v.tree.locator(".row").count(), before));
    await v.end();
  },
  async "nothing is drawn again when nothing happens"() {
    const v = await start(sample);
    await soon(async () => assert.ok(await row(v.tree, "config.json").isVisible()));
    await new Promise((r) => setTimeout(r, 500));
    for (const k of ["tree", "bytes", "map", "details"]) {
      assert.equal(await v[k].locator(".status").textContent(), "", k);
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
    await soon(async () => assert.ok(await row(v.tree, "stats.npz").isVisible()));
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
    writeFileSync(file, Buffer.concat(Array(40).fill(part)));
    const v = await start(file, ["tree", "bytes"]);
    // At once: a real click first waits until nothing moves, and a quick decoder can be done by then.
    await v.tree.getByRole("button", { name: "stop" }).dispatchEvent("click");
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
  async "Explorer keeps the mixed parse branch open while folding names"() {
    const v = await start(at("../../../fixtures/compact.h5"), ["explorer"]);
    const explorer = v.explorer;
    await explorer.getByRole("treeitem").first().waitFor();
    await explorer.getByRole("treeitem").first().getByRole("button").click();
    const raw = explorer.getByRole("treeitem").filter({ hasText: "node-tree" });
    await raw.waitFor();
    await raw.getByRole("button").click();
    await soon(async () => assert.equal(await raw.getAttribute("aria-expanded"), "true"));
    const before = await explorer.getByRole("treeitem").allTextContents();
    await explorer.getByRole("combobox", { name: "Fold by" }).selectOption("none");
    await soon(async () => assert.equal(await explorer.getByRole("treeitem").filter({ hasText: "node-tree" }).getAttribute("aria-expanded"), "true"));
    assert.deepEqual(await explorer.getByRole("treeitem").allTextContents(), before);
    await v.end();
  },
  async "Explorer opens the parse and selects the same node as Tree"() {
    const v = await start(at("../../fixtures/run.tar.gz"), ["explorer", "tree", "details"]);
    await v.explorer.getByRole("treeitem").first().waitFor();
    await v.explorer.getByRole("treeitem").first().getByRole("button").click();
    await soon(async () => assert.ok(await v.explorer.getByRole("treeitem").count() > 1));
    const child = v.explorer.getByRole("treeitem").nth(1);
    await child.click();
    await soon(async () => assert.ok((await v.details.locator("h2").textContent()).length > 0));
    await v.explorer.getByRole("combobox", { name: "Fold by" }).selectOption("none");
    await v.explorer.getByRole("treeitem").first().waitFor();
    assert.deepEqual(v.faults ?? [], []);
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
  try { await f(); console.log(`ok    ${name} (${Date.now() - began} ms)`); } catch (e) { bad++; console.log(`FAIL  ${name}\n${e.stack.split("\n").slice(0, 8).join("\n")}`); }
}));
if (bad && only) for (const v of running) for (const k of Object.keys(SIZES)) {
  // What the views showed when it went wrong: run one test by its name to see it.
  try { console.log(k, (await v[k]?.evaluate(() => document.body.innerText))?.slice(0, 1500)); } catch { /* it was closed */ }
}
await browser.close();
rmSync(tmp, { recursive: true, force: true });
process.exit(bad ? 1 : 0);
