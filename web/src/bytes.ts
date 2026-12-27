import { Attached, Cancelled, Field, Selection, Session, Stop, bytesText, chip, count, el } from "./session";
import { Note, pin, pins } from "./notes";
import { Scroller } from "./scroller";
import { gaps, seek } from "./seek";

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
  /** The field that has the byte which was clicked here. */
  let read: { field: Field; node: Selection["node"]; name: string; at: number } | null = null;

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

  // The search: Ctrl+F goes there, Enter to the next one, Shift+Enter to the one before.
  const what = document.createElement("input");
  what.placeholder = "Find text, or bytes: 50 4b ?? 04 (Ctrl+F)";
  what.setAttribute("aria-label", "Find text or bytes");
  what.title = 'A text, or bytes with two digits each, as in 50 4b ?? 04 or 0x504b. In quotes it is always a text: "50 4b"';
  const back = el("button", "small", "↑"), on = el("button", "small", "↓"), every = el("button", "small", "all layers");
  back.title = "The one before (Shift+Enter)";
  on.title = "The next one (Enter)";
  every.title = "Go on in the other layers, too";
  every.setAttribute("aria-pressed", "false");
  every.onclick = () => every.setAttribute("aria-pressed", String(every.getAttribute("aria-pressed") !== "true"));
  const says = el("div", "says");
  says.setAttribute("role", "status");
  let seeking: { cancel(): void } | null = null;
  const say = (text: string, bad = false) => { says.replaceChildren(...(text ? [el("span", bad ? "bad" : "", text)] : [])); says.hidden = !text; };
  const hop = gaps(s, say);
  say("");
  root.append(el("div", "bar", title, el("span", "gap"), finish, go, lock), el("div", "find", el("div", "bar", what, back, on, every), says), note, list.box, foot);

  interface Hit { at: number | null; length: number; text: boolean; bytes: string; next: number | null; missing: boolean }
  async function find(up: boolean) {
    seeking?.cancel();
    if (!what.value) { say(""); return; }
    const mine = { cancel() { stopped = true; now?.cancel(); } };
    let stopped = false, now: { cancel(): void } | null = null;
    seeking = mine;
    say("Searching…");
    const stop = el("button", "small", "stop");
    stop.onclick = () => mine.cancel();
    says.append(" ", stop);
    try {
      const { layers, closed, total } = every.getAttribute("aria-pressed") === "true" ? await s.ask("layers") : { layers: [], closed: 0, total: 0 };
      const others = (layers as { layer: number; depth: number }[]).filter((l) => l.layer !== layer);
      const after = others.filter((l) => l.layer > layer), before = others.filter((l) => l.layer < layer);
      const start = up ? cursor : hit?.layer === layer && hit.at === cursor ? cursor + 1 : cursor;
      // From here on, then the layers that follow, and round to here again.
      const way: { layer: number; depth: number; from?: number; until?: number }[] = [{ layer, depth, from: start },
        ...(up ? [...before.reverse(), ...after.reverse()] : [...after, ...before]), { layer, depth, until: start }];
      let missing = false, first: Hit | null = null;
      for (const [i, w] of way.entries()) {
        const run = seek<Hit>(s, "search", { layer: w.layer, what: what.value, back: up, from: w.from, until: w.until }, (at) => {
          says.firstElementChild!.textContent = `Searching L${w.depth} at ${count(at)}${end !== null && w.layer === layer ? ` of ${count(end)}` : ""}…`;
        });
        now = run;
        if (stopped) run.cancel();
        const r = await run.done;
        first ??= r;
        missing ||= r.missing;
        if (r.at === null) continue;
        hit = { layer: w.layer, at: r.at };
        await s.ask("select", { layer: w.layer, range: [r.at, r.length] });
        const round = i > 0 && w.layer === layer ? (up ? ", from the end again" : ", from the start again") : "";
        if (seeking === mine) say(`${r.text ? "The text" : `The bytes ${r.bytes}`} at ${count(r.at)} (0x${r.at.toString(16)}) of L${w.depth}${round}`);
        return;
      }
      say([`${first?.text ? "This text" : `The bytes ${first?.bytes}`} ${first?.text ? "is" : "are"} not in ${others.length ? `any of ${total === others.length + 1 ? "the" : "the first"} ${count(others.length + 1)} layers` : `L${depth}`}.`,
        missing ? "Some bytes are missing and could not be searched." : "", closed ? `${closed === 1 ? "1 closed node" : `${count(closed)} closed nodes`} can have more layers.` : ""].filter(Boolean).join(" "), true);
    } catch (e) { if (seeking === mine) say(e instanceof Cancelled ? "Stopped." : (e as Error).message, !(e instanceof Cancelled)); }
    finally { if (seeking === mine) seeking = null; }
  }
  let hit: { layer: number; at: number } | null = null;
  back.onclick = () => void find(true);
  on.onclick = () => void find(false);
  what.addEventListener("keydown", (e) => {
    if (e.key === "Enter") void find(e.shiftKey);
    else if (e.key === "Escape") { if (seeking) seeking.cancel(); else { say(""); list.box.focus(); } }
    else return;
    e.preventDefault();
  });
  window.addEventListener("keydown", (e) => {
    if ((e.ctrlKey || e.metaKey) && !e.altKey && e.key.toLowerCase() === "f") { what.focus(); what.select(); e.preventDefault(); }
    else if (e.key === "F3") { void find(e.shiftKey); e.preventDefault(); }
  });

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
          if (read && read.field.layer === layer && o >= read.field.range[0] && o < read.field.range[0] + read.field.range[1]) c += " read";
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
    const words = { frame: "around the byte, which no node has for its own", none: "this node has no bytes; the frame around it is shown", exact: "", encoded: "", range: "marked bytes", field: "" };
    if (words[selection.link]) parts.push(` · ${words[selection.link]}`);
    const f = selection.link === "field" ? selection.field : null;
    if (f) parts.unshift(el("b", "", f.name), ` of ${stop.frames.at(-1)?.name ?? "the node"} · `);
    else if (read && read.field.layer === layer) {
      const { field, node, name } = read;
      const b = el("button", "link", field.name);
      b.title = `${field.value !== null ? `${field.path} = ${field.value}` : "In no value"}\n${bytesText(field.range[1])} at ${count(field.range[0])}`;
      b.onclick = () => s.ask("select", { node, field: field.i }).catch((e) => { note.textContent = e.message; });
      parts.push(" · this byte: ", b, ` of ${name}`);
    }
    foot.replaceChildren(...parts);
  }

  /** Which value the byte is part of. It comes after the selection, which doesn't wait for it. */
  async function ofWhat(offset: number) {
    const got = await s.ask("field", { layer, offset }).catch(() => null);
    if (clicked !== offset || !got?.field || got.field.layer !== layer || selection?.link === "field") return;
    read = { ...got, at: offset };
    describe();
    list.redraw();
  }

  function follow(sel: Selection) {
    if (sel.count < latest) return;
    latest = sel.count;
    const mine = sel.by === s.me;
    selection = sel;
    if (sel.at !== clicked || sel.link === "field") read = null;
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
    void ofWhat(offset);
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
    else if (e.key === "u" || e.key === "U") {
      const t = here(), kept = s.host.getState()?.overview;
      const on = t && cursor >= t.range[0] && cursor < t.range[0] + t.range[1] && selection?.link === "range";
      void hop(layer, e.key === "U" ? cursor : on ? t.range[0] + t.range[1] : cursor, e.key === "U", { least: Number(kept?.least ?? 16), zeros: kept?.zeros === "false" });
    } else if (e.key === "Escape") seeking?.cancel();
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
