import { Cancelled, Session, bytesText, count, el } from "./session";

const PAGE = 16384;
const KEEP = 256;

interface Page { data: Uint8Array; end: number | null; short: boolean; why: string | null; holes: [number, number, string][] }

/** The bytes of one layer, of which only what is looked at is asked for. */
export class Layer {
  private pages = new Map<number, Page | "asked">();
  /** How far the layer is known to go while its end is not. */
  known = 0;

  /** `drawn`: there are more bytes to draw. `sized`: it is longer or shorter than was known. `says`: what went wrong. */
  constructor(private s: Session, readonly id: number, public end: number | null, private to: { drawn(): void; sized(): void; says(text: string): void }) {
    this.at(end);
  }

  at(end: number | null) {
    if (end !== null) this.end = end;
    if (this.end === null) this.known = Math.max(this.known, PAGE);
  }
  /** Somebody goes to this offset. */
  reach(o: number) { this.known = Math.max(this.known, o + PAGE); }
  get length() { return this.end ?? this.known; }
  get size() { return this.end === null ? `at least ${bytesText(this.known)}` : bytesText(this.end); }

  private async fetch(n: number) {
    this.pages.set(n, "asked");
    try {
      const got = await this.s.ask<Page>("bytes", { layer: this.id, offset: n * PAGE, length: PAGE });
      this.pages.set(n, got);
      if (this.pages.size > KEEP) for (const k of this.pages.keys()) { if (Math.abs(k - n) > 4) { this.pages.delete(k); break; } }
      const before = [this.end, this.known].join();
      if (got.end !== null) this.end = got.end;
      else if (got.short) this.known = Math.max(1, n * PAGE + got.data.length);
      else this.known = Math.max(this.known, (n + 2) * PAGE);
      if (got.why && got.short) this.to.says(`Bytes are missing after ${count(n * PAGE + got.data.length)}: ${got.why}`);
      if (before !== [this.end, this.known].join()) this.to.sized();
    } catch (e) {
      this.pages.delete(n);
      if (!(e instanceof Cancelled)) this.to.says((e as Error).message);
      return;
    }
    this.to.drawn();
  }

  /** The bytes from `start` on as numbers and as text. `look` says how each is marked. */
  line(start: number, wide: number, look: (o: number, i: number) => string): [HTMLElement, HTMLElement] {
    const n = Math.floor(start / PAGE), page = this.pages.get(n);
    if (!page) void this.fetch(n);
    const data = page && page !== "asked" ? page : null;
    const hex = el("span", "hex"), text = el("span", "text");
    for (let i = 0; i < wide; i++) {
      const o = start + i;
      const v = data?.data[o % PAGE];
      const hole = data?.holes.find((h) => o >= h[0] && o < h[0] + h[1]);
      const past = o >= this.length;
      const c = past ? "b" : `b${look(o, i)}${hole || (data && v === undefined) ? " hole" : ""}${v === 0 ? " zero" : ""}`;
      const h = el("span", c, past ? "  " : hole || v === undefined ? "··" : v.toString(16).padStart(2, "0"));
      const a = el("span", c, past || v === undefined || hole ? " " : v >= 32 && v < 127 ? String.fromCharCode(v) : "·");
      if (!past) h.dataset.o = a.dataset.o = String(o);
      if (hole) h.title = a.title = `Not there: ${hole[2]}`;
      hex.append(h);
      text.append(a);
    }
    return [hex, text];
  }
}

/** The byte that an event is about, or -1. */
export const offsetOf = (e: Event) => { const o = (e.target as HTMLElement).dataset?.o; return o === undefined ? -1 : Number(o); };

/** Which bytes are marked, and how: those of the selection, and a shade lighter the frame around them. */
export function marks(at: number, len: number, mark: string, wide: number, around?: [number, number]) {
  return (o: number, i: number) => o >= at && o < at + len && mark !== "none" ? ` ${mark}${o === at || i === 0 ? " l" : ""}${o === at + len - 1 || i === wide - 1 ? " r" : ""}`
    : around && o >= around[0] && o < around[0] + around[1] ? " around" : "";
}
