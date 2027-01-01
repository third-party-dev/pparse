// The page of the native app: a dock with one frame for each view. It has the part here that the extension has in VS Code.
import { DockviewApi, SerializedDockview, createDockview, themeDark, themeLight } from "dockview-core";
import { el, Session } from "../../web/src/session";
import { address } from "../../web/src/address";

const VIEWS: Record<string, string> = { explorer: "Explorer", tree: "Tree", bytes: "Bytes", map: "Map", details: "Details", notes: "Notes", overview: "Overview", layers: "Layers" };
interface Boot { name: string | null; error: string | null; kept: { layout: SerializedDockview | null; states: Record<string, any> | null } }

const post = (m: object) => (window as any).ipc.postMessage(JSON.stringify(m));
const frames = new Map<string, HTMLIFrameElement>();
let states: Record<string, any> = {};
let dock: DockviewApi | null = null;
let next = 1;
const asked = new Map<number, { view: string; id: number; own?: (v: any) => void }>();

const says = el("span", "bad");
says.setAttribute("role", "status");
const name = el("b", "");
const open = el("button", "small", "Open…");
open.title = "Open a file (Ctrl+O)";
open.onclick = () => post({ do: "choose", what: "open" });
const add = document.createElement("select");
add.setAttribute("aria-label", "Add a view");
add.append(new Option("Add a view", ""), ...Object.entries(VIEWS).map(([k, v]) => new Option(v, k)));
add.onchange = () => { if (add.value) show(add.value); add.value = ""; };
const reset = el("button", "small", "Reset layout");
reset.onclick = () => { dock?.clear(); arrange(); };
const place = el("div", "");
place.id = "dock";
const none = el("div", "none", el("p", "", "No file is open."), (() => { const b = el("button", "small", "Open a file…"); b.onclick = open.onclick; return b; })());
document.body.append(el("div", "top", open, name, el("span", "gap"), says, add, reset), none);
const addressSession = new Session({
  post(message: any) {
    if (message.shell === "copy") post({ do: "copy", text: String(message.text) });
    else ask("__address", message);
  },
  getState: () => ({}),
  setState: () => {},
}, "__address");
const addressBar = address(addressSession);
const awayNote = el("span", "says");
addressBar.box.append(awayNote);
document.body.append(addressBar.box);

const looks = matchMedia("(prefers-color-scheme: dark)");

/** Told to a view, as the extension tells a webview. */
const tell = (id: string, m: object) => frames.get(id)?.contentWindow?.postMessage(m, location.origin);

function ask(view: string, q: any) {
  if (q.ask === "cancel") {
    for (const [id, a] of asked) if (a.view === view && a.id === q.request) post({ do: "ask", q: { ask: "cancel", request: id } });
    return;
  }
  const id = next++;
  asked.set(id, { view, id: q.id });
  post({ do: "ask", q: { ...q, id, view } });
}

/** A question with a file in it: the program shows the dialog, and asks. */
const choose = (what: string, q: object, more: object = {}) => new Promise<any>((own) => {
  const id = next++;
  asked.set(id, { view: "", id: 0, own });
  post({ do: "choose", what, q: { ...q, id, view: "" }, ...more });
});

async function shell(view: string, m: any) {
  const said = (text: string) => tell(view, { shell: "said", text });
  const count = (n: number, one: string) => (n === 1 ? `1 ${one}` : `${n.toLocaleString("en-US")} ${one}s`);
  if (m.shell === "explorer-path") {
    void addressBar.navigate(m.node).catch(error => { says.textContent = error.message; });
  } else if (m.shell === "explorer-reveal") {
    frames.forEach((_, id) => tell(id, { shell: "explorer-reveal", node: m.node }));
  } else if (m.shell === "copy") post({ do: "copy", text: String(m.text) });
  else if (m.shell === "restart") post({ do: "restart" });
  else if (m.shell === "save") {
    const a = await choose("save", { layer: m.layer, range: m.range }, { name: String(m.name) });
    if (!a.cancelled) said(a.ok ? `${count(a.ok.saved, "byte")} saved` : a.error);
  } else if (m.shell === "file") {
    const a = await choose("file", {});
    if (!a.cancelled) said(a.error ?? "");
  } else if (m.shell === "export") {
    const with_ = await options();
    if (!with_) return;
    const a = await choose("export", with_);
    if (!a.cancelled) said(a.ok ? `Exported with ${count(a.ok.notes, "note")}${with_.bytes ? ` and ${count(a.ok.bytes, "byte")}` : ", without bytes"}.` : a.error);
  }
}

/** What goes into an export besides the tree and the notes. Asked each time. */
function options(): Promise<{ hash: boolean; bytes: boolean } | null> {
  const box = (on: boolean) => { const i = document.createElement("input"); i.type = "checkbox"; i.checked = on; return i; };
  const hash = box(true), bytes = box(false);
  const d = document.createElement("dialog");
  const cancel = el("button", "small", "Cancel"), go = el("button", "small", "Export…");
  d.append(el("b", "", "Export for another analyst"), el("p", "", "The tree and all notes are in it, but neither the file nor its folder. What else?"),
    el("label", "", hash, " The SHA-256 of the whole file", el("span", "format", "Takes a while for a large file. A quick check of samples is always in it.")),
    el("label", "", bytes, " The bytes that were looked at", el("span", "format", "Up to 64 MB. Else the other analyst needs the file to see any.")),
    el("div", "buttons", cancel, go));
  document.body.append(d);
  return new Promise((done) => {
    let r: { hash: boolean; bytes: boolean } | null = null;
    cancel.onclick = () => d.close();
    go.onclick = () => { r = { hash: hash.checked, bytes: bytes.checked }; d.close(); };
    d.onclose = () => { d.remove(); done(r); };
    d.showModal();
  });
}

let keeping = 0;
function keep() {
  clearTimeout(keeping);
  keeping = window.setTimeout(() => { if (dock) post({ do: "keep", kept: { layout: dock.toJSON(), states } }); }, 300);
}

function show(view: string, position?: any, width?: number, height?: number) {
  let n = 1;
  while (dock!.getPanel(`${view}-${n}`)) n++;
  const id = `${view}-${n}`;
  return dock!.addPanel({ id, component: view, title: VIEWS[view], position, initialWidth: width, initialHeight: height });
}

/** The map above, then tree, bytes and details side by side, the notes behind the details and the overview and the layers behind the bytes. */
function arrange() {
  const [w, h] = [place.clientWidth, place.clientHeight];
  const bytes = show("bytes");
  show("map", { direction: "above", referencePanel: bytes.id }, undefined, Math.min(140, h / 4));
  const tree = show("tree", { direction: "left", referencePanel: bytes.id }, w * 0.16);
  show("explorer", { direction: "left", referencePanel: tree.id }, w * 0.12);
  const details = show("details", { direction: "right", referencePanel: bytes.id }, w * 0.25);
  show("notes", { direction: "within", referencePanel: details.id });
  show("overview", { direction: "within", referencePanel: bytes.id });
  show("layers", { direction: "within", referencePanel: bytes.id });
  bytes.api.setActive();
  details.api.setActive();
}

function start(kept: Boot["kept"]) {
  none.replaceWith(place);
  const theme = () => (looks.matches ? themeDark : themeLight);
  dock = createDockview(place, {
    // A frame that is moved in the page loads again. So they lie over the dock, and stay.
    defaultRenderer: "always",
    // The dragging of the system is not to be relied on in an embedded web view.
    dndStrategy: "pointer",
    theme: theme(),
    createComponent: ({ id, name: view }) => {
      const f = document.createElement("iframe");
      f.title = VIEWS[view];
      f.src = `view.html?view=${encodeURIComponent(view)}&id=${encodeURIComponent(id)}`;
      frames.set(id, f);
      return { element: f, init() {}, dispose() { if (frames.get(id) === f) frames.delete(id); } };
    },
  });
  looks.addEventListener("change", () => {
    dock!.updateOptions({ theme: theme() });
    frames.forEach((f) => f.contentDocument?.body.classList.toggle("dark", looks.matches));
  });
  try {
    // Only what this version knows.
    if (!kept.layout || !Object.values(kept.layout.panels).every((p) => (p.contentComponent ?? "") in VIEWS)) throw 0;
    dock.fromJSON(kept.layout);
    if (!dock.panels.length) throw 0;
  } catch { dock.clear(); arrange(); }
  dock.onDidLayoutChange(keep);
}

(window as any).pparseShell = {
  focusAddress() { addressBar.focus(); },
  /** The program is there, with a file or without one, the first time or once more. */
  begin(b: Boot) {
    name.textContent = b.name ?? "";
    says.textContent = "";
    if (b.error) {
      says.textContent = b.error;
      frames.forEach((_, id) => tell(id, { shell: "gone", why: b.error }));
      return;
    }
    if (!b.name) return;
    void addressSession.ask("attach").then(attached => {
      void addressBar.update(attached.selection);
      awayNote.textContent = attached.away ? "Export opened without its file. The displayed path belongs to the export." : "";
    }).catch(error => { says.textContent = error.message; });
    if (dock) { frames.forEach((_, id) => tell(id, { shell: "gone" })); return; }
    states = b.kept.states ?? {};
    start(b.kept);
  },
  say(text: string) { says.textContent = text; },
  gone(why: string) {
    window.postMessage({ json: { tell: "gone", why } }, location.origin);
    asked.forEach((a) => a.own?.({ error: why }));
    asked.clear();
    frames.forEach((_, id) => tell(id, { shell: "gone", why }));
  },
  hear(json: any, bytes: string | null) {
    if (json.tell) { window.postMessage({ json }, location.origin); frames.forEach((_, id) => tell(id, { json })); return; }
    const a = asked.get(json.id);
    asked.delete(json.id);
    if (a?.own) a.own(json);
    else if (a?.view === "__address") window.postMessage({ json: { ...json, id: a.id } }, location.origin);
    else if (a) tell(a.view, { json: { ...json, id: a.id }, bytes: bytes === null ? undefined : Uint8Array.from(atob(bytes), (c) => c.charCodeAt(0)) });
  },
  host: (id: string) => ({
    post(m: any) { if (m.shell) void shell(id, m); else if (!["open", "save", "export", "file"].includes(m.ask)) ask(id, m); },
    getState: () => states[id],
    setState(s: any) { states[id] = s; keep(); },
  }),
};

window.addEventListener("keydown", (e) => { if (e.ctrlKey && e.key.toLowerCase() === "o") { e.preventDefault(); open.click(); } });
// A frame takes the mouse for itself. If a tab or an edge is pulled quickly, the dock would never hear that it moves: so no frame has it while
// a button is down out here.
const held = (on: boolean) => () => place.classList.toggle("held", on);
window.addEventListener("pointerdown", held(true), true);
for (const e of ["pointerup", "pointercancel", "blur"]) window.addEventListener(e, held(false), true);
post({ do: "ready" });
