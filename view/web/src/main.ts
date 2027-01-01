import { bytes } from "./bytes";
import { details } from "./details";
import { layers } from "./layers";
import { map } from "./map";
import { notes } from "./notes";
import { overview } from "./overview";
import { Attached, Cancelled, Host, Session, el } from "./session";
import { explorer } from "./explorer";
import { tree } from "./tree";

declare global { interface Window { pparseHost?: Host; acquireVsCodeApi?: () => { postMessage(m: unknown): void; getState(): any; setState(s: any): void } } }

const VIEWS = { explorer, tree, bytes, map, details, notes, overview, layers };
const { view, id } = document.body.dataset as { view: keyof typeof VIEWS; id: string };

function host(): Host {
  if (window.pparseHost) return window.pparseHost;
  const v = window.acquireVsCodeApi!();
  return { post: (m) => v.postMessage(m), getState: () => v.getState(), setState: (x) => v.setState(x) };
}

const h = host();
// What the shell wants to have back after a restart goes into the state of the view.
if (document.body.dataset.state) h.setState({ ...h.getState(), ...JSON.parse(document.body.dataset.state) });
const s = new Session(h, id);
const root = el("main", view);
const status = el("div", "status");
status.setAttribute("role", "status");
document.body.replaceChildren(root, status);

const say = (text: string, bad = false, ...more: HTMLElement[]) => {
  status.replaceChildren(...(text ? [el("span", bad ? "bad" : "", text), ...more] : []));
};

let begin: ((a: Attached) => Promise<void>) | null = null;
let ready = false;
/** What the status line says when nothing goes on. */
let rest = "";
async function attach(again = false) {
  // Opening decodes and parses. If it takes long, say so, and let it be stopped.
  const ask = s.ask<Attached>("attach", again ? { again } : {});
  waiting = ask;
  const slow = window.setTimeout(() => working("Reading the file…"), 400);
  try {
    const a = await ask;
    // It is read; what the view does now is no reason to say that it is not.
    clearTimeout(slow);
    waiting = null;
    if (!a.open) { say("No file is open.", true); return; }
    banner(a);
    rest = a.unidentified && view === "tree" ? `Shown as plain bytes: ${a.unidentified}.` : "";
    say(rest);
    begin ??= VIEWS[view](s, root, a);
    await begin(a);
    ready = true;
  } catch (e) {
    if (e instanceof Cancelled && e.message === "gone") return;
    const retry = el("button", "small", "read it");
    retry.onclick = () => void attach(true);
    say(e instanceof Cancelled ? "Reading the file was stopped." : (e as Error).message, true, retry);
  } finally { clearTimeout(slow); waiting = null; }
}

let waiting: { cancel(): void } | null = null;
function working(text: string) {
  const stop = el("button", "small", "stop");
  stop.onclick = () => waiting?.cancel();
  say(text, false, ...(waiting ? [stop] : []));
}
s.on("opened", () => { if (!ready && !waiting) void attach(); });

let quiet = 0;
s.on("progress", (p) => {
  if (ready && view !== "tree") return;
  // The button stays the same one, or a click on it could get lost between two of these.
  const text = `Working… ${(p.read / 1e6).toFixed(0)} MB read`;
  if (waiting && status.querySelector("button")) status.firstElementChild!.textContent = text;
  else working(text);
  clearTimeout(quiet);
  quiet = window.setTimeout(() => { if (ready) say(rest); }, 700);
});
s.on("gone", (m) => {
  if (!m.why) { void attach(); return; }
  const again = el("button", "small", "start again");
  again.onclick = () => s.host.post({ shell: "restart" });
  say(m.why, true, again);
});
/** An export that is open without its file: say what is missing, and let it be given. */
const strip = el("div", "banner");
function banner(a: Attached) {
  strip.remove();
  if (view !== "tree" || !a.about) return;
  const parts: (Node | string)[] = [];
  if (a.away) {
    const find = el("button", "small", "Choose the file…");
    find.onclick = () => s.host.post({ shell: "file", name: a.about!.name });
    parts.push(`An export, without ${a.about.name} itself. What was not opened or looked at is not in it. `, find);
  } else parts.push("An export, with its file.");
  if (a.about.others.length) parts.push(` Made with other parsers: ${a.about.others.slice(0, 5).join(", ")}${a.about.others.length > 5 ? "…" : ""}.`);
  if (a.about.wrong) parts.push(` ${a.about.wrong} damaged notes were left out.`);
  strip.replaceChildren(...parts);
  root.before(strip);
}
s.on("refresh", () => void attach());
if (view === "tree") s.on("said", (m) => { rest = m.text; say(rest); });

window.addEventListener("keydown", (e) => {
  const writing = (e.target as HTMLElement).closest?.("input, textarea");
  if (e.key === "N" && e.shiftKey && !e.ctrlKey && !e.altKey && !e.metaKey && !writing) {
    e.preventDefault();
    e.stopPropagation();
    s.ask("note").then((r) => { if (view !== "notes") { say(`Bookmark ${r.note.number} made`); clearTimeout(quiet); quiet = window.setTimeout(() => say(rest), 1500); } }).catch((x) => say(x.message, true));
  }
}, true);
window.addEventListener("keydown", (e) => {
  if ((e.target as HTMLElement).closest?.("input, textarea")) return;
  if (!e.altKey || (e.key !== "ArrowLeft" && e.key !== "ArrowRight")) return;
  e.preventDefault();
  s.ask("step", { by: e.key === "ArrowLeft" ? -1 : 1 }).catch(() => {});
});
window.addEventListener("unhandledrejection", (e) => say(String(e.reason?.message ?? e.reason), true));
void attach();
