// The session as a view sees it: questions with answers, and what is told to all. The shell (VS Code, the native app, a test) only
// carries the messages.

export type Num = number | string;
export type Id = [Num, Num];
export type Range = [number, number];
export interface Row {
  node: Id; name: string; kind: string; formats: string[]; brief: string; children: number;
  state: "open" | "closed" | "failed" | "cut"; error: string | null; layer: number | null; depth: number | null; range: Range | null;
  position?: number;
}
export interface Frame { node?: Id; name: string; range: Range; encoded?: boolean }
export interface Stop { layer: number; depth: number; range: Range; end: number | null; codec: string | null; inputs: number | null; frames: Frame[] }
export interface Selection {
  count: number; by: string; node: Id | null; link: "exact" | "frame" | "encoded" | "range" | "none" | "field"; active: number; at: number | null; trail: Stop[];
  /** With the link "field": which one. */
  field?: Field | null;
}
/** Bytes that a value was read from; `key` is the line of the value, and `path` is null for bytes that are in no value. */
export interface Field { i: number; node: Id; name: string; path: string | null; key: string | null; value: string | null; layer: number; range: Range }
export interface Attached {
  open: boolean; file?: string; root?: Row; parse?: string; unidentified?: string | null; selection?: Selection; kept: any; all?: boolean; fields?: boolean; away?: boolean;
  about?: { name: string; length: number; sha256: string | null; others: string[]; wrong: number } | null;
}
export interface Host { post(message: unknown): void; getState(): any; setState(state: any): void }

export class Cancelled extends Error {}

export class Session {
  private next = 1;
  private waiting = new Map<number, { ok: (v: any) => void; no: (e: Error) => void }>();
  private heard: Record<string, ((v: any) => void)[]> = {};
  readonly me: string;

  constructor(readonly host: Host, me: string) {
    this.me = me;
    window.addEventListener("message", (e) => {
      const { json, bytes, shell } = e.data ?? {};
      if (shell) this.hear(shell, e.data);
      else if (json?.tell) this.hear(json.tell, json);
      else if (json) {
        const w = this.waiting.get(json.id);
        this.waiting.delete(json.id);
        if (json.cancelled) w?.no(new Cancelled("stopped"));
        else if (json.error !== undefined) w?.no(new Error(json.error));
        else w?.ok(bytes ? { ...json.ok, data: new Uint8Array(bytes) } : json.ok);
      }
    });
    // The program behind the views has ended or was started again: nothing that was asked will be answered.
    this.on("gone", () => {
      const all = [...this.waiting.values()];
      this.waiting.clear();
      all.forEach((w) => w.no(new Cancelled("gone")));
    });
  }

  private hear(what: string, v: any) { (this.heard[what] ?? []).forEach((f) => f(v)); }

  on(what: string, f: (v: any) => void) { (this.heard[what] ??= []).push(f); }

  ask<T = any>(ask: string, more: object = {}): Promise<T> & { cancel(): void } {
    const id = this.next++;
    const p = new Promise<T>((ok, no) => this.waiting.set(id, { ok, no })) as Promise<T> & { cancel(): void };
    p.cancel = () => { if (this.waiting.has(id)) this.host.post({ ask: "cancel", request: id }); };
    this.host.post({ ...more, id, ask });
    return p;
  }
}

export const same = (a: Id | null | undefined, b: Id | null | undefined) => !!a && !!b && String(a[0]) === String(b[0]) && String(a[1]) === String(b[1]);
export const key = (n: Id) => `${n[0]}.${n[1]}`;
export const count = (n: number) => n.toLocaleString("en-US");
export const bytesText = (n: number) => (n === 1 ? "1 byte" : `${count(n)} bytes`);

/** An element. Text only ever goes in as text: names come out of files that nobody has checked. */
export function el(tag: string, className = "", ...inside: (Node | string | null | undefined | false)[]): HTMLElement {
  const e = document.createElement(tag);
  if (className) e.className = className;
  e.append(...inside.filter((x): x is Node | string => !!x || x === ""));
  return e;
}

export const chip = (depth: number | null) => el("span", depth === null ? "chip none" : `chip c${depth % 6}`, depth === null ? "–" : `L${depth}`);
