import { Layer, marks as marked, offsetOf } from "./layer";
import { pin, pins } from "./notes";
import { Scroller } from "./scroller";
import { Attached, Range, Selection, Session, Stop, bytesText, chip, count, el } from "./session";
import { sideways } from "./sideways";

const ROW = 20;
const SVG = "http://www.w3.org/2000/svg";

/** Every layer from the file to the selection in a column of its own, with the same selection in each. Ribbons lead from the encoded bytes to
 *  what was made from them: a light one to the whole layer, a strong one to the bytes that are marked in it. */
export function layers(s: Session, root: HTMLElement, a: Attached) {
  let file = a.file ?? "";
  let latest = 0;
  let sel: Selection | undefined;
  let columns: Column[] = [];
  /** Bytes in a line, the same in all columns. */
  let wide = 8;
  const strip = el("div", "side");
  const side = sideways(strip, ".column");
  const note = el("div", "note");
  note.setAttribute("role", "status");
  root.append(note, el("div", "around-side", side.left, strip, side.right));
  const fail = (e: Error) => { note.textContent = e.message; };
  const noted = pins(s, () => columns.forEach((c) => c.list.redraw()));
  const encoded = (i: number) => !!sel && i < sel.trail.length - 1;

  class Column {
    readonly box = el("div");
    readonly head = el("button", "column-head");
    readonly foot = el("div", "foot");
    readonly list = new Scroller(ROW, (first, n) => this.draw(first, n));
    readonly data: Layer;
    /** What leads here from the column before it. */
    readonly ribbon = el("div", "ribbon");
    cursor = 0;
    private from = -1;
    private to = -1;
    private clicked = -1;
    private outward = 0;

    constructor(public stop: Stop, readonly i: number) {
      this.data = new Layer(s, stop.layer, stop.end, { drawn: () => this.list.redraw(), sized: () => { this.size(); arrange(); }, says: (t) => { note.textContent = t; } });
      this.box.append(this.head, this.list.box, this.foot);
      this.head.onclick = () => s.ask("step", { to: this.i }).catch(fail);
      const l = this.list;
      l.box.tabIndex = 0;
      l.page.addEventListener("mousedown", (e) => {
        const o = offsetOf(e);
        if (o < 0 || e.button) return;
        this.from = this.to = this.cursor = o;
        l.box.focus({ preventScroll: true });
        e.preventDefault();
        // It ends wherever the mouse is let go.
        window.addEventListener("mouseup", () => {
          const [lo, hi] = [Math.min(this.from, this.to), Math.max(this.from, this.to)];
          this.from = this.to = -1;
          if (lo === hi) this.pick(lo);
          else { this.clicked = -1; s.ask("select", { layer: stop.layer, range: [lo, hi - lo + 1] }).catch(fail); }
          l.redraw();
        }, { once: true });
      });
      l.page.addEventListener("mousemove", (e) => { const o = offsetOf(e); if (this.from >= 0 && o >= 0 && o !== this.to) { this.to = o; l.redraw(); } });
      l.box.addEventListener("keydown", (e) => {
        if (e.altKey || e.ctrlKey || e.metaKey) return;
        const steps: Record<string, number> = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -wide, ArrowDown: wide, PageUp: -wide * l.seen, PageDown: wide * l.seen, Home: -Infinity, End: Infinity };
        if (e.key in steps) {
          this.cursor = Math.max(0, Math.min(this.data.length - 1, this.cursor + steps[e.key]));
          this.clicked = -1;
          l.show(Math.floor(this.cursor / wide));
          l.redraw();
        } else if (e.key === "Enter") this.pick(this.cursor);
        else return;
        e.preventDefault();
      });
    }

    /** A click in bytes that the next layer was made from goes to this layer: a selection there would end the way here, and take the columns behind it
     *  away. One more click selects what is there. */
    private pick(o: number) {
      const [at, len] = this.stop.range;
      note.textContent = "";
      if (encoded(this.i) && sel!.active !== this.i && o >= at && o < at + len) { this.clicked = -1; s.ask("step", { to: this.i }).catch(fail); return; }
      this.outward = o === this.clicked ? this.outward + 1 : 0;
      this.clicked = o;
      s.ask("select", { layer: this.stop.layer, offset: o, outward: this.outward }).catch(fail);
    }

    get digits() { return Math.max(6, this.data.length.toString(16).length); }

    size() {
      const { depth, codec } = this.stop;
      this.box.className = `column c${depth % 6}${sel!.active === this.i ? " active" : ""}`;
      this.head.replaceChildren(chip(depth), el("b", "", this.i ? `decoded by ${codec ?? "?"}` : file || "the file"), el("span", "gap"), el("span", "format", this.data.size));
      this.head.title = `Show L${depth} in the other views`;
      this.list.box.setAttribute("aria-label", `Bytes of L${depth}`);
      const [at, len] = this.stop.range;
      const where = `${bytesText(len)} at ${count(at)}`;
      const f = sel!.link === "field" ? sel!.field : null;
      const words = { exact: "", field: f ? `${f.name}: ` : "", encoded: "", frame: "Around the byte: ", range: "Marked: ", none: "No bytes of its own. In: " };
      const next = sel!.trail[this.i + 1];
      this.foot.textContent = next ? `Hatched: L${next.depth} was made from these ${where}${next.inputs && next.inputs > 1 ? `, and from ${count(next.inputs - 1)} more parts` : ""}` : `${words[sel!.link]}${where}`;
      this.foot.title = this.foot.textContent;
      this.list.resize(Math.ceil(this.data.length / wide));
    }

    see() {
      const [at, len] = this.stop.range;
      this.cursor = at;
      const row = Math.floor(at / wide), rows = Math.ceil(Math.max(1, len) / wide);
      if (row < this.list.top || row + Math.min(rows, this.list.seen - 4) > this.list.top + this.list.seen) this.list.to(row - 3);
    }

    /** From where to where a range is seen, in pixels of the list. What is out of sight is at the edge. */
    seen([at, len]: Range): [number, number] {
      const high = this.list.box.clientHeight;
      const y = (row: number) => Math.max(0, Math.min(high, (row - this.list.top) * ROW));
      const [from, to] = [y(Math.floor(at / wide)), y(Math.ceil((at + Math.max(1, len)) / wide))];
      return to - from >= 3 ? [from, to] : from > high / 2 ? [Math.min(from, high - 3), Math.min(from, high - 3) + 3] : [from, from + 3];
    }

    private draw(first: number, n: number) {
      ribbons();
      // A long chain has columns that nobody sees. Theirs are drawn when they come into sight.
      if (this.box.offsetLeft > strip.scrollLeft + strip.clientWidth || this.box.offsetLeft + this.box.offsetWidth < strip.scrollLeft) return;
      const [at, len] = this.stop.range;
      const around = this.stop.frames.filter((f) => f.range[1] > 0 && (f.range[0] !== at || f.range[1] !== len)).at(-1)?.range;
      const link = sel!.link;
      const looks = marked(at, len, encoded(this.i) ? "encoded" : link === "none" || link === "frame" ? link : "exact", wide, around);
      const [lo, hi] = this.from < 0 ? [0, -1] : [Math.min(this.from, this.to), Math.max(this.from, this.to)];
      const here = noted.all.filter((x) => x.here?.layer === this.stop.layer);
      const lines: HTMLElement[] = [];
      for (let r = first; r < first + n; r++) {
        const start = r * wide;
        lines.push(el("div", "line", el("span", "offset", start.toString(16).padStart(this.digits, "0")),
          ...this.data.line(start, wide, (o, i) => looks(o, i) + (o >= lo && o <= hi ? " drag" : "") + (o === this.cursor ? " cursor" : "")),
          ...here.filter((x) => x.here!.range[0] >= start && x.here!.range[0] < start + wide).map((x) => { const p = pin(x); p.onclick = () => s.ask("visit", { note: x.id }).catch(fail); return p; })));
      }
      this.list.page.replaceChildren(...lines);
    }
  }

  let drawing = 0;
  function ribbons() {
    drawing ||= requestAnimationFrame(() => {
      drawing = 0;
      columns.forEach((c, i) => {
        const before = columns[i - 1];
        if (!before) return;
        const high = c.list.box.clientHeight, w = c.ribbon.clientWidth, top = c.list.box.getBoundingClientRect().top - c.ribbon.getBoundingClientRect().top;
        const from = before.seen(before.stop.range);
        const band = (to: [number, number], name: string) => {
          const p = document.createElementNS(SVG, "path");
          p.setAttribute("class", name);
          p.setAttribute("d", `M0 ${from[0]}C${w / 2} ${from[0]} ${w / 2} ${to[0]} ${w} ${to[0]}V${to[1]}C${w / 2} ${to[1]} ${w / 2} ${from[1]} 0 ${from[1]}Z`);
          return p;
        };
        const svg = document.createElementNS(SVG, "svg");
        svg.setAttribute("width", String(w));
        svg.setAttribute("height", String(high));
        svg.setAttribute("aria-hidden", "true");
        svg.style.top = `${top}px`;
        svg.append(band(c.seen([0, c.data.length]), "whole"), band(c.seen(c.stop.range), "part"));
        c.ribbon.className = `ribbon c${c.stop.depth % 6}`;
        const label = el("span", "codec-name", c.stop.codec ?? "?");
        label.style.top = `${top + (from[0] + from[1] + c.seen(c.stop.range)[0] + c.seen(c.stop.range)[1]) / 4}px`;
        c.ribbon.title = `${c.stop.codec ?? "?"}: ${bytesText(before.stop.range[1])} of L${before.stop.depth} became the ${c.data.size} of L${c.stop.depth}`;
        c.ribbon.replaceChildren(svg, label);
      });
    });
  }

  /** The columns are as wide as their lines. `fit`: these get longer or shorter with the room. Not after a click, or the byte would move away under the mouse. */
  function arrange(fit = false) {
    if (!columns.length || !strip.clientWidth) return;
    const probe = el("span", "probe", "0".repeat(100));
    strip.append(probe);
    const ch = probe.getBoundingClientRect().width / 100;
    probe.remove();
    // An offset, for each byte two digits with a gap and one letter, and the margins, the scroll bar and a pin.
    const width = (c: Column, w: number) => Math.ceil((c.digits + w * 3.6) * ch + 78);
    const all = (w: number) => columns.reduce((n, c) => n + width(c, w), 24) + (columns.length - 1) * 72;
    const was = wide;
    if (fit) wide = all(16) <= strip.clientWidth ? 16 : 8;
    columns.forEach((c) => {
      c.box.style.width = `${width(c, wide)}px`;
      if (was === wide) return;
      const top = c.list.top;
      c.list.resize(Math.ceil(c.data.length / wide));
      c.list.to((top * was) / wide);
    });
    side.edges();
    ribbons();
  }

  function follow(x: Selection) {
    if (x.count < latest) return;
    latest = x.count;
    const before = sel;
    sel = x;
    const same = columns.length === x.trail.length && columns.every((c, i) => c.stop.layer === x.trail[i].layer);
    // The columns that go on being on the way stay as they are.
    const old = columns;
    let on = true;
    columns = x.trail.map((t, i) => (on &&= old[i]?.stop.layer === t.layer) ? old[i] : new Column(t, i));
    const moved = columns.map((c, i) => !before || c !== old[i] || c.stop.range.join() !== x.trail[i].range.join());
    columns.forEach((c, i) => { c.stop = x.trail[i]; c.data.at(c.stop.end); c.size(); });
    // Only what changes: a list that is taken out of the page and put back is at its top again.
    old.forEach((c, i) => { if (c !== columns[i]) { c.box.remove(); c.ribbon.remove(); } });
    columns.forEach((c, i) => { if (c !== old[i]) strip.append(...(i ? [c.ribbon, c.box] : [c.box])); });
    arrange(x.by !== s.me);
    // Somebody who clicked in a column looks at the place already. Else each goes there, unless it is only another layer of the same way.
    const mine = x.by === s.me && x.at !== null ? x.active : -1;
    columns.forEach((c, i) => { if (moved[i] && i !== mine) c.see(); c.list.redraw(); });
    if (columns[x.active] && (!before || before.active !== x.active || !same)) side.show(columns[x.active].box);
    side.edges();
    ribbons();
  }

  strip.addEventListener("scroll", () => columns.forEach((c) => c.list.redraw()));
  new ResizeObserver(() => { arrange(true); columns.forEach((c) => c.list.redraw()); }).observe(strip);
  s.on("selection", ({ selection }) => follow(selection));
  return async (b: Attached) => {
    file = b.file ?? "";
    latest = 0;
    sel = undefined;
    columns = [];
    strip.replaceChildren();
    void noted.load().catch(() => {});
    if (b.selection) follow(b.selection);
  };
}
