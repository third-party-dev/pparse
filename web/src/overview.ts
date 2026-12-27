import { gaps } from "./seek";
import { Attached, Cancelled, Id, Range, Selection, Session, Stop, bytesText, chip, count, el, same } from "./session";

interface Block { range: Range; node?: Id | null; name?: string | null; state?: string | null; into?: number | null; many?: number }
interface Seen { layer: number; depth: number; end: number | null; known: number; offset: number; length: number; lanes: Block[][]; more: number; gaps: Range[]; unexplained: { count: number; bytes: number }; closed: number }

/** Every layer of the way as a strip, and under the one that is shown its rows, where their bytes are: size, order and gaps at a glance. */
export function overview(s: Session, root: HTMLElement, _a: Attached) {
  let sel: Selection | undefined;
  let latest = 0;
  /** What is seen of the layer that is shown. */
  let from = 0, to = 0, layer = -1;
  let near: Seen | null = null;
  let strips = new Map<number, Seen>();

  const title = el("span", "title");
  const button = (text: string, what: string, f: () => void) => { const b = el("button", "small", text) as HTMLButtonElement; b.title = what; b.onclick = f; return b; };
  const finish = button("find its end", "Decode this layer to its end, to know how long it is", () => void measure());
  const least = document.createElement("select");
  least.setAttribute("aria-label", "Shortest unexplained place to visit");
  least.append(...[[1, "from 1 byte"], [16, "from 16 bytes"], [512, "from 512 bytes"], [65536, "from 64 KB"]].map(([v, t]) => new Option(String(t), String(v))));
  least.value = "16";
  const zeros = button("skip zeros", "Pass over places that have nothing but zeros, as padding", () => { zeros.setAttribute("aria-pressed", String(zeros.getAttribute("aria-pressed") !== "true")); keep(); });
  zeros.setAttribute("aria-pressed", "true");
  least.onchange = () => keep();
  const layers = el("div", "strips");
  const axis = el("div", "axis");
  const flame = el("div", "flame");
  flame.tabIndex = 0;
  flame.setAttribute("aria-label", "Rows of the tree over the bytes of the layer");
  const foot = el("div", "foot");
  const note = el("div", "says");
  note.setAttribute("role", "status");
  root.append(el("div", "bar", title, finish, el("span", "gap"), el("span", "format", "unexplained:"), button("◂", "The place before (Shift+U)", () => hop(true)), button("▸", "The next place (U)", () => hop(false)), least, zeros,
    button("−", "Show more of the layer (-)", () => zoom(2)), button("+", "Show less of it, larger (+)", () => zoom(0.5)), button("whole", "The whole layer (0)", () => look(0, whole()))), layers, axis, flame, note, foot);

  const say = (text: string, bad = false) => { note.replaceChildren(text ? el("span", bad ? "bad" : "", text) : ""); };
  const next = gaps(s, say);
  const stop = (): Stop | undefined => sel?.trail[sel.active];
  const whole = () => near?.known ?? strips.get(layer)?.known ?? 0;
  const keep = () => s.host.setState({ ...s.host.getState(), overview: { least: least.value, zeros: zeros.getAttribute("aria-pressed") } });
  const hop = (back: boolean) => {
    const t = stop();
    if (t) void next(t.layer, back ? t.range[0] : t.range[0] + (sel!.link === "range" || t.range[0] > 0 ? t.range[1] : 0), back, { least: Number(least.value), zeros: zeros.getAttribute("aria-pressed") !== "true" });
  };

  /** Show these bytes, if they are bytes of the layer. */
  function look(a: number, b: number) {
    const all = whole();
    const n = Math.min(all, Math.max(16, Math.round(b - a)));
    from = Math.max(0, Math.min(Math.round(a), all - n));
    to = from + n;
    void fetch();
  }
  function zoom(by: number, at = (from + to) / 2) { look(at - (at - from) * by, at + (to - at) * by); }

  let asking = false, again = false;
  async function fetch() {
    if (asking) { again = true; return; }
    if (!sel || !flame.clientWidth) return;
    asking = true;
    try {
      do {
        again = false;
        const now = layer, width = flame.clientWidth;
        for (const t of sel!.trail) if (!strips.has(t.layer)) strips.set(t.layer, await s.ask("overview", { layer: t.layer, width: Math.max(10, width - 60), lanes: 4 }));
        if (now !== layer) { again = true; continue; }
        if (!to) to = strips.get(layer)?.known ?? 0;
        near = await s.ask<Seen>("overview", { layer: now, offset: from, length: to - from, width });
      } while (again);
      draw();
    } catch (e) { if (!(e instanceof Cancelled)) say((e as Error).message, true); }
    finally { asking = false; }
  }

  /** Put something where its bytes are. */
  function put(e: HTMLElement, r: Range, a: number, b: number) {
    const [x, y] = [Math.max(r[0], a), Math.min(r[0] + r[1], b)];
    e.style.left = `${((x - a) / (b - a)) * 100}%`;
    e.style.width = `${(Math.max(0, y - x) / (b - a)) * 100}%`;
    return e;
  }
  const seen = (r: Range, a: number, b: number) => r[0] < b && r[0] + r[1] > a;

  function draw() {
    const t = stop();
    if (!t || !near || near.layer !== layer) return;
    root.className = `overview c${t.depth % 6}`;
    title.replaceChildren(chip(t.depth), ` ${near.end === null ? `at least ${bytesText(near.known)}` : bytesText(near.end)}`);
    finish.hidden = near.end !== null;
    layers.replaceChildren(...sel!.trail.map((x, i) => {
      const o = strips.get(x.layer);
      const strip = el("div", "strip-box");
      if (o?.known) {
        strip.append(...o.gaps.map((g) => put(el("i", "hole"), g, 0, o.known)));
        o.lanes.forEach((lane, j) => strip.append(...lane.map((b) => { const e = put(el("i", `mini${b.into != null ? " into" : ""}`), b.range, 0, o.known); e.style.top = `${j * 5 + 2}px`; return e; })));
        strip.append(put(el("i", "here"), [x.range[0], Math.max(1, x.range[1])], 0, o.known));
        if (i === sel!.active && (from > 0 || to < o.known)) strip.append(put(el("i", "lens"), [from, to - from], 0, o.known));
      }
      strip.title = i === sel!.active ? "Pull over a part to see it larger" : `Show L${x.depth}`;
      strip.onpointerdown = (e) => pull(e, strip, i, o?.known ?? 0);
      return el("div", `strip-line c${x.depth % 6}${i === sel!.active ? " active" : ""}`, chip(x.depth), strip);
    }));
    axis.replaceChildren(el("span", "", `${count(from)} · 0x${from.toString(16)}`), el("span", "", bytesText(to - from)), el("span", "", `${count(to)} · 0x${to.toString(16)}`));
    const rows: HTMLElement[] = [el("div", "lane gaps", ...near.gaps.filter((g) => seen(g, from, to)).map((g) => {
      const e = put(el("button", "block hole"), g, from, to);
      e.title = `${bytesText(g[1])} at ${count(g[0])} that no row explains`;
      e.setAttribute("aria-label", e.title);
      e.onclick = () => s.ask("select", { layer: near!.layer, range: g }).catch(() => {});
      return e;
    }))];
    for (const lane of near.lanes) {
      const there = lane.filter((b) => seen(b.range, from, to));
      if (!there.length && rows.length > 1 && !near.lanes.slice(near.lanes.indexOf(lane)).some((l) => l.some((b) => seen(b.range, from, to)))) break;
      rows.push(el("div", "lane", ...there.map((b) => {
        const mine = !!b.node && same(b.node, sel!.node) && b.into == null;
        const e = put(el("button", `block${b.many ? " many" : ""}${b.into != null ? " into" : ""}${b.state && b.state !== "open" ? ` ${b.state}` : ""}${mine ? " mine" : ""}`), b.range, from, to);
        // A label where there is room for one.
        if (((Math.min(to, b.range[0] + b.range[1]) - Math.max(from, b.range[0])) / (to - from)) * flame.clientWidth > 26) e.textContent = b.many ? `${count(b.many)} rows` : (b.into != null ? `→ ${b.name ?? "decoded"}` : b.name || "(no name)");
        e.title = `${b.many ? `${count(b.many)} rows, too narrow to be told apart` : b.name || "(no name)"}\n${bytesText(b.range[1])} at ${count(b.range[0])}${b.into != null ? "\nencoded: another layer is made from these" : b.state === "closed" ? "\nnot opened yet" : b.state === "failed" ? "\ncould not be read" : ""}`;
        e.setAttribute("aria-label", e.title.replace("\n", ", "));
        const larger = () => look(b.range[0] - b.range[1] * 0.03, b.range[0] + b.range[1] * 1.03);
        e.onclick = (x) => { if (x.detail > 1) return; if (b.many) larger(); else s.ask("select", b.node ? { node: b.node } : { layer: near!.layer, range: b.range }).catch((y) => say(y.message, true)); };
        e.ondblclick = larger;
        return e;
      })));
    }
    if (near.more) rows.push(el("div", "format", "What nests deeper is not drawn."));
    // The buttons are new ones: who was on one with the keys stays in the picture.
    const had = flame.contains(document.activeElement);
    flame.replaceChildren(...rows);
    if (had && document.activeElement !== flame) flame.focus({ preventScroll: true });
    const u = near.unexplained, share = near.known ? (u.bytes / near.known) * 100 : 0;
    foot.textContent = `${u.bytes ? `${bytesText(u.bytes)} (${share < 0.1 ? "under 0.1" : share.toFixed(1)}%) in ${u.count === 1 ? "1 place" : `${count(u.count)} places`} that no row explains` : "Every byte has a row"}${near.closed ? ` · ${near.closed === 1 ? "1 closed node" : `${count(near.closed)} closed nodes`} here: what is in ${near.closed === 1 ? "it" : "them"} is not known` : ""}`;
  }

  /** On the strip of the layer that is shown, a part is chosen by pulling. A click there goes to the place, and on another strip to its layer. */
  function pull(e: PointerEvent, strip: HTMLElement, position: number, known: number) {
    if (e.button || !known) return;
    const box = strip.getBoundingClientRect();
    const at = (x: PointerEvent) => Math.max(0, Math.min(1, (x.clientX - box.left) / box.width)) * known;
    const first = at(e), mark = el("i", "lens");
    const mine = position === sel!.active;
    const move = (x: PointerEvent) => { if (mine) { strip.append(mark); put(mark, [Math.min(first, at(x)), Math.abs(at(x) - first)], 0, known); } };
    const up = (x: PointerEvent) => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      const last = at(x);
      if (!mine) s.ask("step", { to: position }).catch(() => {});
      else if (Math.abs(x.clientX - e.clientX) > 3) look(Math.min(first, last), Math.max(first, last));
      else look(first - (to - from) / 2, first + (to - from) / 2);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    e.preventDefault();
  }

  let measuring: { cancel(): void } | null = null;
  async function measure() {
    if (measuring) { measuring.cancel(); return; }
    const ask = s.ask("measure", { layer });
    measuring = ask;
    finish.textContent = "stop";
    try { await ask; strips = new Map(); from = to = 0; } catch (e) { if (!(e instanceof Cancelled)) say((e as Error).message, true); }
    finally { measuring = null; finish.textContent = "find its end"; void fetch(); }
  }

  flame.addEventListener("wheel", (e) => {
    const part = (e.clientX - flame.getBoundingClientRect().left) / flame.clientWidth;
    if (e.ctrlKey) zoom(e.deltaY > 0 ? 1.25 : 0.8, from + part * (to - from));
    else if (Math.abs(e.deltaX) > Math.abs(e.deltaY) || e.shiftKey || (to - from < whole() && flame.scrollHeight <= flame.clientHeight)) {
      const by = ((e.deltaX || e.deltaY) / flame.clientWidth) * (to - from);
      look(from + by, to + by);
    } else return;
    e.preventDefault();
  }, { passive: false });
  root.addEventListener("keydown", (e) => {
    if (e.altKey || e.ctrlKey || e.metaKey || (e.target as HTMLElement).closest("select")) return;
    const by = (to - from) / 5;
    const kin = (step: number) => {
      const i = near?.lanes.findIndex((l) => l.some((b) => b.into == null && b.node && same(b.node, sel?.node))) ?? -1;
      const me = near?.lanes[i]?.find((b) => b.node && same(b.node, sel?.node));
      if (step < 0) { const f = stop()?.frames.filter((x) => x.node); const up = f?.at(-2)?.node; if (up) s.ask("select", { node: up }).catch(() => {}); return; }
      const [a, b] = me ? [me.range[0], me.range[0] + me.range[1]] : [from, to];
      for (const l of near?.lanes.slice(i + 1) ?? []) {
        const kid = l.find((x) => x.node && x.range[0] >= a && x.range[0] + x.range[1] <= b);
        if (kid) { s.ask("select", { node: kid.node }).catch(() => {}); return; }
      }
    };
    switch (e.key) {
      case "ArrowLeft": look(from - by, to - by); break;
      case "ArrowRight": look(from + by, to + by); break;
      case "ArrowUp": kin(-1); break;
      case "ArrowDown": kin(1); break;
      case "+": case "=": zoom(0.5); break;
      case "-": zoom(2); break;
      case "0": look(0, whole()); break;
      case "u": hop(false); break;
      case "U": hop(true); break;
      default: return;
    }
    e.preventDefault();
  });

  function follow(x: Selection) {
    if (x.count < latest) return;
    latest = x.count;
    sel = x;
    const t = stop();
    if (!t) return;
    if (t.layer !== layer) { layer = t.layer; near = null; from = 0; to = strips.get(layer)?.known ?? 0; }
    // It comes into sight, as near as it was looked at.
    else if (to && (t.range[0] + t.range[1] <= from || t.range[0] >= to)) { const half = (to - from) / 2, mid = t.range[0] + Math.min(t.range[1], half) / 2; look(mid - half, mid + half); return; }
    draw();
    void fetch();
  }
  s.on("selection", ({ selection }) => follow(selection));
  let soon = 0;
  s.on("changed", () => { clearTimeout(soon); soon = window.setTimeout(() => { strips = new Map(); void fetch(); }, 150); });
  new ResizeObserver(() => { strips = new Map(); void fetch(); }).observe(flame);
  return async (a: Attached) => {
    latest = 0;
    layer = -1;
    strips = new Map();
    const kept = s.host.getState()?.overview;
    if (kept) { least.value = kept.least; zeros.setAttribute("aria-pressed", kept.zeros); }
    if (a.selection) follow(a.selection);
  };
}
