import { Attached, Cancelled, Selection, Session, Stop, bytesText, chip, count, el } from "./session";
import { Note, pin, pins } from "./notes";
import { Scroller } from "./scroller";

const WIDE = 16;
const PAGE = 16384;
const KEEP = 256;

interface Page { data: Uint8Array; end: number | null; short: boolean; why: string | null; holes: [number, number, string][] }

export function bytes(s: Session, root: HTMLElement, _a: Attached) {
  let layer = 0;
  let depth = 0;
  let end: number | null = null;
  /** How far the layer is known to go while its end is not. */
  let known = 0;
  let selection: Selection | undefined;
  let locked = false;
  let outward = 0, clicked = -1;
  let from = -1, to = -1;
  let cursor = 0;
  let pages = new Map<number, Page | "asked">();
  let latest = 0;

  const list = new Scroller(20, draw);
  list.box.tabIndex = 0;
  list.box.setAttribute("aria-label", "Bytes of the layer");
  const title = el("span", "title");
  const go = document.createElement("input");
  go.placeholder = "Go to offset";
  go.setAttribute("aria-label", "Go to offset");
  go.size = 12;
  const lock = el("button", "small", "follow") as HTMLButtonElement;
  const finish = el("button", "small", "find its end") as HTMLButtonElement;
  const foot = el("div", "foot");
  const note = el("div", "note");
  root.append(el("div", "bar", title, el("span", "gap"), finish, go, lock), note, list.box, foot);

  const marks = pins(s, () => list.redraw());
  const length = () => end ?? known;

  function resize() {
    list.resize(Math.ceil(length() / WIDE));
    title.replaceChildren(chip(depth), ` ${end === null ? `at least ${bytesText(known)}` : bytesText(end)}`);
    finish.hidden = end !== null;
  }

  function change(l: number, d: number, e: number | null) {
    if (l !== layer) {
      pages = new Map();
      layer = l;
      known = 0;
      end = null;
      from = to = clicked = -1;
      cursor = 0;
      list.top = 0;
      note.textContent = "";
    }
    depth = d;
    if (e !== null) end = e;
    if (end === null) known = Math.max(known, PAGE);
    root.className = `bytes c${depth % 6}`;
    resize();
  }

  async function fetch(n: number) {
    if (pages.has(n)) return;
    const [mine, of] = [pages, layer];
    mine.set(n, "asked");
    try {
      const got: Page & { data: Uint8Array } = await s.ask("bytes", { layer: of, offset: n * PAGE, length: PAGE });
      if (mine !== pages) return;
      mine.set(n, got);
      if (mine.size > KEEP) for (const k of mine.keys()) { if (Math.abs(k - n) > 4) { mine.delete(k); break; } }
      const before = [end, known].join();
      if (got.end !== null) end = got.end;
      else if (got.short) known = Math.max(1, n * PAGE + got.data.length);
      else known = Math.max(known, (n + 2) * PAGE);
      if (got.why && got.short) note.textContent = `Bytes are missing after ${count(n * PAGE + got.data.length)}: ${got.why}`;
      if (before !== [end, known].join()) resize();
    } catch (e) {
      if (mine === pages) mine.delete(n);
      if (!(e instanceof Cancelled)) note.textContent = (e as Error).message;
      return;
    }
    list.redraw();
  }

  const here = (): Stop | undefined => selection?.trail.find((t) => t.layer === layer);

  function draw(first: number, n: number) {
    const stop = here();
    const frames = stop?.frames.filter((f) => f.range[1] > 0) ?? [];
    const [at, len] = stop?.range ?? [0, 0];
    const encoded = !!stop && !!selection && selection.trail.indexOf(stop) < selection.trail.length - 1;
    const mark = selection?.link === "none" ? "none" : encoded ? "encoded" : selection?.link === "frame" ? "frame" : "exact";
    // The frame around the selection, a shade lighter.
    const around = frames.filter((f) => f.range[0] !== at || f.range[1] !== len).at(-1)?.range;
    const digits = Math.max(6, length().toString(16).length);
    const [lo, hi] = from < 0 ? [0, -1] : [Math.min(from, to), Math.max(from, to)];
    const noted: Note[] = marks.all.filter((x) => x.here?.layer === layer);
    const lines: HTMLElement[] = [];
    for (let r = first; r < first + n; r++) {
      const start = r * WIDE;
      const page = pages.get(Math.floor(start / PAGE));
      if (!page) void fetch(Math.floor(start / PAGE));
      const line = el("div", "line");
      const bars = el("span", "bars");
      frames.slice(-4).forEach((f) => {
        const b = el("i", f.range[0] < start + WIDE && f.range[0] + f.range[1] > start ? "on" : "");
        b.title = f.name;
        if (f.node) b.onclick = () => s.ask("select", { node: f.node }).catch(() => {});
        bars.append(b);
      });
      const hex = el("span", "hex"), text = el("span", "text");
      for (let i = 0; i < WIDE; i++) {
        const o = start + i;
        const data = page && page !== "asked" ? page : null;
        const v = data?.data[o % PAGE];
        const hole = data?.holes.find((h) => o >= h[0] && o < h[0] + h[1]);
        const past = o >= length();
        let c = "b";
        if (!past) {
          if (o >= at && o < at + len && mark !== "none") c += ` ${mark}${o === at || i === 0 ? " l" : ""}${o === at + len - 1 || i === WIDE - 1 ? " r" : ""}`;
          else if (around && o >= around[0] && o < around[0] + around[1]) c += " around";
          if (o >= lo && o <= hi) c += " drag";
          if (o === selection?.at || o === cursor) c += o === cursor ? " cursor" : "";
          if (hole || (data && v === undefined)) c += " hole";
          if (v === 0) c += " zero";
        }
        const h = el("span", c, past ? "  " : hole || v === undefined ? "··" : v.toString(16).padStart(2, "0"));
        const a = el("span", c, past ? " " : v === undefined || hole ? " " : v >= 32 && v < 127 ? String.fromCharCode(v) : "·");
        if (!past) h.dataset.o = a.dataset.o = String(o);
        if (hole) h.title = a.title = `Not there: ${hole[2]}`;
        hex.append(h);
        text.append(a);
      }
      const here = noted.filter((x) => x.here!.range[0] >= start && x.here!.range[0] < start + WIDE);
      line.append(bars, el("span", "offset", start.toString(16).padStart(digits, "0")), hex, text, ...here.map((x) => {
        const p = pin(x);
        p.onclick = () => s.ask("visit", { note: x.id }).catch((e) => { note.textContent = e.message; });
        return p;
      }));
      lines.push(line);
    }
    list.page.replaceChildren(...lines);
  }

  function describe() {
    const stop = here();
    if (!stop || !selection) { foot.replaceChildren(); return; }
    const i = selection.trail.indexOf(stop);
    const parts: (Node | string)[] = [`${count(stop.range[0])} to ${count(stop.range[0] + Math.max(1, stop.range[1]) - 1)} (${bytesText(stop.range[1])})`];
    const before = selection.trail[i - 1], after = selection.trail[i + 1];
    const link = (label: string, position: number) => {
      const b = el("button", "link", label);
      b.onclick = () => s.ask("step", { to: position }).catch(() => {});
      return b;
    };
    if (before) parts.push(" · ", link(`◂ made from ${bytesText(before.range[1])} of L${before.depth}`, i - 1));
    if (after) parts.push(" · ", link(`decoded in L${after.depth} ▸`, i + 1));
    const words = { frame: "around the byte, which no node has for its own", none: "this node has no bytes; the frame around it is shown", exact: "", encoded: "", range: "marked bytes" };
    if (words[selection.link]) parts.push(` · ${words[selection.link]}`);
    foot.replaceChildren(...parts);
  }

  function follow(sel: Selection) {
    if (sel.count < latest) return;
    latest = sel.count;
    const mine = sel.by === s.me;
    selection = sel;
    const stop = sel.trail[sel.active];
    if (stop && (!locked || mine) ) {
      change(stop.layer, stop.depth, stop.end);
      const [at, len] = stop.range;
      if (!mine || sel.at === null) {
        cursor = at;
        const row = Math.floor(at / WIDE);
        const rows = Math.ceil(Math.max(1, len) / WIDE);
        if (row < list.top || row + Math.min(rows, list.seen - 4) > list.top + list.seen) list.to(row - 3);
      }
    }
    describe();
    list.redraw();
    save();
  }

  function save() { s.host.setState({ ...s.host.getState(), bytes: { locked } }); }

  function setLock(on: boolean) {
    locked = on;
    lock.textContent = locked ? "locked" : "follow";
    lock.title = locked ? "This view stays where it is. Click to follow the selection." : "This view follows the selection. Click to lock it.";
    lock.setAttribute("aria-pressed", String(locked));
    save();
    if (!locked && selection) { const x = selection; latest = 0; follow({ ...x, by: "" }); }
  }
  lock.onclick = () => setLock(!locked);

  const pick = (offset: number) => {
    outward = offset === clicked ? outward + 1 : 0;
    clicked = offset;
    s.ask("select", { layer, offset, outward }).catch((e) => { note.textContent = e.message; });
  };

  const offsetOf = (e: Event) => { const o = (e.target as HTMLElement).dataset?.o; return o === undefined ? -1 : Number(o); };
  let down = false;
  list.page.addEventListener("mousedown", (e) => {
    const o = offsetOf(e);
    if (o < 0 || e.button) return;
    down = true;
    from = to = cursor = o;
    list.box.focus({ preventScroll: true });
    e.preventDefault();
  });
  list.page.addEventListener("mousemove", (e) => {
    const o = offsetOf(e);
    if (down && o >= 0 && o !== to) { to = o; list.redraw(); }
  });
  window.addEventListener("mouseup", () => {
    if (!down) return;
    down = false;
    const [a, b] = [Math.min(from, to), Math.max(from, to)];
    from = to = -1;
    if (a === b) pick(a);
    else { clicked = -1; s.ask("select", { layer, range: [a, b - a + 1] }).catch(() => {}); }
  });

  go.addEventListener("keydown", (e) => {
    if (e.key === "Escape") list.box.focus();
    if (e.key !== "Enter") return;
    const t = go.value.trim().replace(/[ ,_]/g, "");
    const o = /^(0x[0-9a-f]+|\d+)$/i.test(t) ? Number(t) : /^[0-9a-f]+$/i.test(t) ? parseInt(t, 16) : NaN;
    if (!Number.isSafeInteger(o) || (end !== null && o >= end)) { note.textContent = Number.isNaN(o) ? "An offset is a number like 1536 or 0x600" : `This layer has ${bytesText(length())}`; return; }
    note.textContent = "";
    known = Math.max(known, o + PAGE);
    resize();
    cursor = o;
    list.to(Math.floor(o / WIDE) - 3);
    list.box.focus();
    clicked = -1;
    pick(o);
  });

  let measuring: { cancel(): void } | null = null;
  finish.onclick = async () => {
    if (measuring) { measuring.cancel(); return; }
    const of = layer;
    const ask = s.ask("measure", { layer });
    measuring = ask;
    finish.textContent = "stop";
    try { const m = await ask; if (of === layer && m.end !== null) { end = m.end; resize(); } }
    catch (e) { if (!(e instanceof Cancelled)) note.textContent = (e as Error).message; }
    finally { measuring = null; finish.textContent = "find its end"; }
  };

  list.box.addEventListener("keydown", (e) => {
    if (e.altKey || e.ctrlKey || e.metaKey) return;
    const steps: Record<string, number> = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -WIDE, ArrowDown: WIDE, PageUp: -WIDE * list.seen, PageDown: WIDE * list.seen, Home: -Infinity, End: Infinity };
    if (e.key in steps) {
      cursor = Math.max(0, Math.min(length() - 1, cursor + steps[e.key]));
      clicked = -1;
      list.show(Math.floor(cursor / WIDE));
      list.redraw();
    } else if (e.key === "Enter") pick(cursor);
    else if (e.key === "g") go.focus();
    else if (e.key === "l") setLock(!locked);
    else return;
    e.preventDefault();
  });

  s.on("selection", ({ selection }) => follow(selection));

  return async (a: Attached) => {
    latest = 0;
    layer = 0;
    pages = new Map();
    void marks.load().catch(() => {});
    setLock(false);
    if (a.selection) follow({ ...a.selection, by: "" });
    if (s.host.getState()?.bytes?.locked) setLock(true);
  };
}
