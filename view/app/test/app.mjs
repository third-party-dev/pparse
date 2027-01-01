// The native app itself, in the web view of the system, on a screen of its own (Xvfb): `../run.sh test` runs it in containers. The mouse
// and the keys come through WebDriver, and what is written in the dialogs of GTK through xdotool. With a folder in SHOTS, pictures go there.
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const at = (p) => new URL(p, import.meta.url).pathname;
const tmp = mkdtempSync(join(tmpdir(), "pv-app-"));
const app = process.env.PPARSE_VIEW_APP ?? at("../target/release/pparse-view-app");
const env = { ...process.env, PPARSE_VIEW_AUTOMATION: "1", PPARSE_VIEW_DATA: join(tmp, "data"), PPARSE_VIEW_RUN: join(tmp, "run"), PPARSE_VIEW_GRACE: "200", GTK_USE_PORTAL: "0", GSETTINGS_BACKEND: "memory", NO_AT_BRIDGE: "1", GDK_BACKEND: "x11", XDG_DATA_HOME: join(tmp, "xdg"), HOME: tmp };
const driver = spawn("WebKitWebDriver", ["--port=4599"], { env, stdio: "inherit" });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function soon(f) {
  for (let i = 0; ; i++) {
    try { return await f(); } catch (e) { if (i === 100) throw e; await sleep(50); }
  }
}
async function http(method, path, body) {
  const r = await fetch(`http://127.0.0.1:4599${path}`, { method, body: body && JSON.stringify(body) });
  const { value } = await r.json();
  if (value?.error) throw new Error(`${path}: ${value.error}: ${value.message}`);
  return value;
}
const KEYS = { Control: "\ue009", ArrowLeft: "\ue012", ArrowRight: "\ue014", ArrowDown: "\ue015", Enter: "\ue007", Alt: "\ue00a", Shift: "\ue008" };
const ELEMENT = "element-6066-11e4-a52e-4f735466cecf";
const x = (...a) => execFileSync("xdotool", a.map(String), { env }).toString().trim();
const shot = (name) => { if (process.env.SHOTS) execFileSync("import", ["-window", "root", join(process.env.SHOTS, `${name}.png`)], { env }); };

async function start(...args) {
  const { sessionId } = await soon(() => http("POST", "/session", { capabilities: { alwaysMatch: { "webkitgtk:browserOptions": { binary: app, args } } } }));
  const s = `/session/${sessionId}`;
  const run = (script, ...a) => http("POST", `${s}/execute/sync`, { script, args: a });
  const find = async (css, text) => {
    const e = await run(`return [...document.querySelectorAll(arguments[0])].find((e) => !arguments[1] || e.textContent.trim().startsWith(arguments[1])) ?? null`, css, text ?? null);
    assert.ok(e, `${css} ${text ?? ""} is not there`);
    return e;
  };
  const me = {
    /** Into the frame of a view, or the page around them. */
    async in(view) {
      await http("POST", `${s}/frame`, { id: null });
      if (view) await http("POST", `${s}/frame`, { id: await soon(() => find(`iframe[title="${view}"]`)) });
    },
    run, find,
    painted: () => http("POST", `${s}/execute/async`, { script: "const done = arguments[0]; requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(done, 50)))", args: [] }),
    click: async (css, text) => { const e = await soon(() => find(css, text)); await http("POST", `${s}/element/${e[ELEMENT]}/click`, {}); },
    async keys(...keys) {
      const k = keys.map((n) => KEYS[n] ?? n);
      await http("POST", `${s}/actions`, { actions: [{ type: "key", id: "k", actions: [...k.map((value) => ({ type: "keyDown", value })), ...k.reverse().map((value) => ({ type: "keyUp", value }))] }] });
    },
    /** All in one request: between two of them WebKit's driver forgets that a button is down. */
    drag: (from, to) => {
      const move = ([x, y], duration) => ({ type: "pointerMove", duration, x: Math.round(x), y: Math.round(y), origin: "viewport" });
      const way = Array.from({ length: 12 }, (_, i) => move(from.map((f, k) => f + ((to[k] - f) * (i + 1)) / 12), 30));
      return http("POST", `${s}/actions`, { actions: [{ type: "pointer", id: "m", parameters: { pointerType: "mouse" }, actions: [move(from, 0), { type: "pointerDown", button: 0 }, ...way, { type: "pause", duration: 200 }, { type: "pointerUp", button: 0 }] }] });
    },
    text: (css) => run(`return [...document.querySelectorAll(arguments[0])].map((e) => e.textContent)`, css),
    async unfold(name) {
      await soon(async () => assert.ok(await run(`const r = [...document.querySelectorAll(".row")].find((r) => r.querySelector(".name")?.textContent === arguments[0]); r?.querySelector(".turn").click(); return !!r`, name)));
    },
    row: (name) => soon(async () => { const e = await run(`return [...document.querySelectorAll(".row .name")].find((n) => n.textContent === arguments[0]) ?? null`, name); assert.ok(e, `no row ${name}`); await http("POST", `${s}/element/${e[ELEMENT]}/click`, {}); }),
    marked: (c) => run(`const a = [...document.querySelectorAll(".hex .b." + arguments[0])]; return [a.length, Number(a[0]?.dataset.o)]`, c),
    end: () => http("DELETE", s),
  };
  return me;
}

/** A dialog of GTK: its window has no title bar here, but the title is known. */
async function dialog(title, path) {
  const w = await soon(() => { const l = x("search", "--onlyvisible", "--name", `^${title}$`).split("\n"); assert.ok(l[0]); return l.at(-1); });
  await sleep(300);
  shot(`dialog-${title.replaceAll(/\W/g, "-")}`);
  x("windowfocus", "--sync", w);
  // Into the field for the name, whatever is in it.
  x("key", "ctrl+a");
  // The dialog for opening has no field until the first letter.
  x("type", path[0]);
  await sleep(300);
  x("type", "--delay", "4", path.slice(1));
  await sleep(300);
  x("key", "Return");
}

const tests = {
  async "a click in Explorer reveals the canonical address"() {
    const a = await start(sample);
    await a.in("Explorer");
    await a.click(".row button");
    await soon(async () => assert.ok((await a.text(".row")).length > 1));
    await a.click(".row:nth-child(2)");
    await a.keys("Control", "l");
    await a.in();
    assert.equal(await a.run('return document.activeElement === document.querySelector(".address input")'), true);
    const address = await soon(async () => {
      const address = await a.run('return document.querySelector(".address input").value');
      assert.match(address, /#(?:dat\+gzip|ns\+pparse):/);
      return address;
    });
    await a.click(".address input");
    await a.run('document.querySelector(".address input").value = "missing#ns+tar:/missing"');
    await a.keys("Enter");
    await soon(async () => assert.match((await a.text(".address [role=status]"))[0], /not in/));
    await a.run('document.querySelector(".address input").value = arguments[0]', address);
    await a.keys("Enter");
    await soon(async () => assert.equal((await a.text(".address [role=status]"))[0], ""));
    await a.end();
  },
  async "a click in the tree moves the other views, and keys go along the layers"() {
    const a = await start(sample);
    await a.in("Tree");
    await a.unfold("stats.npz");
    await a.unfold("mean.npy");
    await a.row("data");
    await a.in("Bytes");
    await soon(async () => assert.deepEqual(await a.marked("exact"), [192, 128]));
    await a.in("Map");
    await soon(async () => assert.deepEqual(await a.text(".layer .chip"), ["L0", "L1", "L2"]));
    await a.in("Tree");
    await a.keys("Alt", "ArrowLeft");
    await a.in("Bytes");
    await soon(async () => assert.deepEqual(await a.marked("encoded"), [94, 2598]));
    await a.in("Tree");
    await a.keys("Shift", "N");
    await soon(async () => assert.deepEqual(await a.text(".row .pin"), ["1"]));
    await sleep(200);
    shot("app");

    // A tab is dragged with the mouse to the left edge of the bytes. The view in it stays the one it was.
    await a.run("window.mark = 7");
    await a.in();
    const [tab, to] = await a.run(`const c = (e, fx, fy) => { const r = e.getBoundingClientRect(); return [r.x + r.width * fx, r.y + r.height * fy].map(Math.round); };
      return [c([...document.querySelectorAll(".dv-tab")].find((t) => t.textContent.includes("Tree")), .4, .5), c(document.querySelector('iframe[title="Bytes"]'), .5, .93)]`);
    await a.drag(tab, to);
    await soon(async () => {
      const [t, b] = await a.run(`return ["Tree", "Bytes"].map((n) => { const r = document.querySelector('iframe[title="' + n + '"]').getBoundingClientRect(); return [r.x, r.y]; })`);
      assert.ok(Math.abs(t[0] - b[0]) < 5 && t[1] > b[1] + 50, `tree at ${t}, bytes at ${b}`);
    });
    await a.in("Tree");
    assert.equal(await a.run("return window.mark"), 7);
    await a.row("config.json");
    await a.in("Bytes");
    await soon(async () => assert.deepEqual(await a.marked("exact"), [33, 512]));
    await sleep(500);
    shot("app-moved");
    await a.end();

    // The next day: the same layout, the same nodes open, the bookmark. And nothing on the disk says which file it was.
    const kept = readFileSync(join(tmp, "data/app.json"), "utf8");
    assert.ok(!kept.includes("run.tar") && !kept.includes(tmp), kept.slice(0, 300));
    await sleep(500);
    const b = await start(sample);
    await b.in("Tree");
    await b.row("data");
    await soon(async () => assert.deepEqual(await b.text(".row .pin"), ["1"]));
    await b.in();
    const [t, y] = await b.run(`return ["Tree", "Bytes"].map((n) => { const r = document.querySelector('iframe[title="' + n + '"]').getBoundingClientRect(); return [r.x, r.y]; })`);
    assert.ok(Math.abs(t[0] - y[0]) < 5 && t[1] > y[1] + 50);
    // And back to how it was at first, with one more view.
    await b.click("button", "Reset layout");
    await b.in("Bytes");
    await soon(async () => assert.equal((await b.marked("exact"))[0], 192));
    // The layers were a tab behind the bytes since the start: nothing of them could be measured until now.
    await b.in();
    await b.click(".dv-tab", "Layers");
    await b.in("Layers");
    await b.painted();
    await soon(async () => assert.deepEqual(await b.text(".column .chip"), ["L0", "L1", "L2"]));
    await soon(async () => {
      const [hatched, exact, off] = await b.run(`const c = [...document.querySelectorAll(".column")], m = (i, k) => c[i].querySelector(".hex .b." + k);
        const d = document.querySelectorAll(".ribbon .part")[1].getAttribute("d").match(/^M0 ([\\d.]+)C/), top = document.querySelectorAll(".ribbon svg")[1].getBoundingClientRect().top;
        return [m(1, "encoded")?.dataset.o, m(2, "exact")?.dataset.o, Number(d[1]) + top - m(1, "encoded").getBoundingClientRect().top]`);
      assert.deepEqual([hatched, exact], ["2598", "128"]);
      assert.ok(Math.abs(off) < 3, `the ribbon is ${off} away from the bytes`);
    });
    await sleep(300);
    shot("app-layers");
    await b.end();
  },
  async "bytes are saved, and an export made and opened, with the dialogs"() {
    const a = await start(sample);
    await a.in("Tree");
    await a.unfold("config.json");
    await a.row("config.json");
    await a.in("Details");
    await soon(async () => assert.match((await a.text("h2"))[0], /config.json/));
    await a.click("button", "Save bytes");
    await dialog("Save bytes", join(tmp, "saved.json"));
    await soon(() => assert.equal(readFileSync(join(tmp, "saved.json"), "utf8"), '{"model_type":"tiny","layers":1}\n'));
    await soon(async () => assert.ok((await a.text("[role=status]")).includes("33 bytes saved")));
    await a.in();
    await a.click(".dv-tab", "Notes");
    await a.in("Notes");
    // A click right after the tab came up is lost: the driver sends it before WebKit has painted the frame.
    await a.painted();
    await a.click("button", "Export");
    await a.in();
    await a.click("dialog button", "Export");
    await dialog("Export", join(tmp, "sent.pparse-session"));
    await soon(() => assert.ok(existsSync(join(tmp, "sent.pparse-session"))));
    await a.end();
    const b = await start(join(tmp, "sent.pparse-session"));
    await b.in("Tree");
    await soon(async () => assert.match((await b.text(".banner"))[0], /An export/));
    await soon(async () => assert.ok((await b.text(".row .name")).includes("model_type") || (await b.text(".row .name")).includes("config.json")));
    await b.end();
  },
  async "without a file it asks for one, and one that is not there is said"() {
    const a = await start();
    await a.in();
    await a.click(".none button", "Open a file");
    await dialog("Open a file", sample);
    await a.in("Tree");
    await soon(async () => assert.ok((await a.text(".row .name")).includes("config.json")));
    await a.end();
    const b = await start("/not/there");
    await b.in();
    await soon(async () => assert.match((await b.text("[role=status]"))[0], /No such file/));
    await b.end();
  },
};

const sample = join(tmp, "run.tar.gz");
copyFileSync(at("../../fixtures/run.tar.gz"), sample);
let bad = 0;
for (const [name, f] of Object.entries(tests)) {
  if (process.argv[2] && !name.startsWith(process.argv[2])) continue;
  const began = Date.now();
  try { await f(); console.log(`ok    ${name} (${Date.now() - began} ms)`); }
  catch (e) { bad++; console.log(`FAIL  ${name}\n${e.stack}`); shot(`failed-${bad}-${name.slice(0, 12).replaceAll(/\W/g, "-")}`); break; }
}
driver.kill();
rmSync(tmp, { recursive: true, force: true });
process.exit(bad ? 1 : 0);
