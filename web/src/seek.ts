import { Cancelled, Session } from "./session";

/** Go on asking until it is found or there is nothing more. The session does a part with each request, so that other views get answers between. */
export function seek<T extends { next: number | null }>(s: Session, ask: string, q: { from?: number } & Record<string, unknown>, on: (at: number) => void) {
  let stopped = false, now: { cancel(): void } | null = null;
  const done = (async (): Promise<T> => {
    const more = { ...q };
    for (;;) {
      if (stopped) throw new Cancelled("stopped");
      const a = s.ask<T>(ask, more);
      now = a;
      const r = await a;
      if (stopped) throw new Cancelled("stopped");
      if (r.next === null) return r;
      Object.assign(more, { from: r.next }, "passed" in r ? { passed: (r as any).passed } : {});
      on(r.next);
    }
  })();
  return { done, cancel() { stopped = true; now?.cancel(); } };
}

export interface Gap { range: [number, number] | null; at: number; around: string | null; next: number | null; passed: number }
/** Which gaps are worth a visit. The bytes and the overview have the same. */
export interface Which { least: number; zeros: boolean }

/** The next bytes that no row of the tree explains, or those before. They are selected, for all views. */
export function gaps(s: Session, say: (text: string, bad?: boolean) => void) {
  let going: { cancel(): void } | null = null;
  return async (layer: number, from: number, back: boolean, which: Which) => {
    going?.cancel();
    say("");
    const run = seek<Gap>(s, "gap", { layer, from, back, ...which }, (at) => say(`Looking for more than zeros at ${at.toLocaleString("en-US")}… (Esc stops)`));
    going = run;
    try {
      const g = await run.done;
      if (!g.range) { say(`Nothing more that is unexplained ${back ? "before" : "after"} this${g.passed ? `, but for ${g.passed === 1 ? "one place" : `${g.passed.toLocaleString("en-US")} places`} with zeros only` : ""}.`); return; }
      await s.ask("select", { layer, range: g.range });
      say(`${g.range[1].toLocaleString("en-US")} bytes that no row explains${g.around ? `, in ${g.around}` : ""}.`);
    } catch (e) { say(e instanceof Cancelled ? "Stopped." : (e as Error).message, !(e instanceof Cancelled)); }
    finally { if (going === run) going = null; }
  };
}
