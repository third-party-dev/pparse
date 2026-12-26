// One session: a program for one parse, and the views that hang on it. Nothing here knows VS Code, so tests use it, too.
import { ChildProcess, spawn } from "node:child_process";

export interface View { id: string; post(message: unknown): void }

const JSON_KIND = 1, BYTES_KIND = 2;

export class SessionProcess {
  private child: ChildProcess;
  private views = new Map<string, View>();
  private asked = new Map<number, { view: string; id: number; own?: (v: any) => void }>();
  private next = 1;
  private rest: Buffer[] = [];
  private have = 0;
  private errors = "";
  private over = false;
  /** Told once, when the program ends without being asked to. */
  onEnd: (why: string) => void = () => {};

  constructor(program: string, plugins: string[], file: string) {
    // The session is shared with the terminal views and the native app, if they show the same file.
    this.child = spawn(program, ["connect", ...plugins.flatMap((p) => ["--plugins", p]), file], { stdio: ["pipe", "pipe", "pipe"] });
    this.child.stdout!.on("data", (d: Buffer) => this.take(d));
    this.child.stderr!.on("data", (d: Buffer) => { this.errors = (this.errors + d).slice(-2000); });
    this.child.stdin!.on("error", () => {});
    this.child.on("error", (e) => this.end(`The program could not be started: ${e.message}`));
    this.child.on("close", (code, signal) => this.end(`The program that reads the file has ended (${signal ?? code}). ${this.errors.trim().split("\n").at(-1) ?? ""}`.trim()));
  }

  add(view: View) { this.views.set(view.id, view); }
  remove(id: string) { this.views.delete(id); return this.views.size; }

  /** A question of a view. Its numbers are its own; the program gets others. */
  ask(view: string, q: any) {
    if (typeof q !== "object" || q === null) return;
    if (q.ask === "cancel") {
      for (const [id, a] of this.asked) if (a.view === view && a.id === q.request) this.send({ ask: "cancel", request: id });
      return;
    }
    const id = this.next++;
    this.asked.set(id, { view, id: q.id });
    this.send({ ...q, id, view });
  }

  /** A question of the shell itself. */
  query(q: object): Promise<any> & { cancel(): void } {
    const id = this.next++;
    const p = new Promise((ok) => {
      this.asked.set(id, { view: "", id: 0, own: ok });
      this.send({ ...q, id, view: "" });
    }) as Promise<any> & { cancel(): void };
    p.cancel = () => this.send({ ask: "cancel", request: id });
    return p;
  }

  private send(v: object) {
    if (this.over) return;
    const body = Buffer.from(JSON.stringify(v));
    const head = Buffer.alloc(5);
    head.writeUInt32LE(body.length + 1);
    head[4] = JSON_KIND;
    this.child.stdin!.write(Buffer.concat([head, body]));
  }

  private take(d: Buffer) {
    this.rest.push(d);
    this.have += d.length;
    if (this.have < 4) return;
    let all = this.rest.length === 1 ? this.rest[0] : Buffer.concat(this.rest);
    while (all.length >= 4 && all.length >= 4 + all.readUInt32LE(0)) {
      const n = all.readUInt32LE(0);
      this.frame(all[4], all.subarray(5, 4 + n));
      all = all.subarray(4 + n);
    }
    this.rest = [all];
    this.have = all.length;
  }

  private frame(kind: number, body: Buffer) {
    const n = kind === BYTES_KIND ? body.readUInt32LE(0) : 0;
    const json = JSON.parse((kind === BYTES_KIND ? body.subarray(4, 4 + n) : body).toString());
    if (json.tell) { this.views.forEach((v) => v.post({ json })); return; }
    const a = this.asked.get(json.id);
    this.asked.delete(json.id);
    if (a?.own) a.own(json);
    else if (a) this.views.get(a.view)?.post(kind === BYTES_KIND ? { json: { ...json, id: a.id }, bytes: new Uint8Array(body.subarray(4 + n)) } : { json: { ...json, id: a.id } });
  }

  private end(why: string) {
    if (this.over) return;
    this.over = true;
    this.asked.forEach((a) => a.own?.({ error: why }));
    this.views.forEach((v) => v.post({ shell: "gone", why }));
    this.onEnd(why);
  }

  /** End it. The program ends when its input does; if it is in the middle of long work, it is killed. */
  close() {
    this.over = true;
    this.child.stdin!.end();
    const late = setTimeout(() => this.child.kill("SIGKILL"), 1000);
    this.child.on("close", () => clearTimeout(late));
  }
}
