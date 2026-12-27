import { Attached, Cancelled, Field, Selection, Session, bytesText, chip, count, el, same } from "./session";

export function details(s: Session, root: HTMLElement, first: Attached) {
  let latest = 0;
  let asking = first.fields !== false;
  let unfolded = false;
  let shown = "";
  /** The node that is shown. */
  let of = "";
  const body = el("div", "details");
  body.tabIndex = 0;
  root.append(body);
  const place = (n: number) => `${count(n)}  0x${n.toString(16)}`;
  const button = (label: string, title: string, f: () => void) => {
    const b = el("button", "small", label);
    b.title = title;
    b.onclick = f;
    return b;
  };
  const said = el("span", "format");
  said.setAttribute("role", "status");
  s.on("said", (m) => { said.textContent = m.text; });
  /** Save bytes of a layer: the shell asks where to. */
  const save = (layer: number, range: [number, number], name: string) => button("Save bytes…", `${bytesText(range[1])} of this layer into a file`, () => {
    said.textContent = "";
    s.host.post({ shell: "save", layer, range, name });
  });
  const line = (k: string, v: string | Node) => el("tr", "", el("th", "", k), el("td", "", v));

  /** The values of the node lead to the bytes they were read from. */
  async function places(sel: Selection, node: Selection["node"], keys: { node: Selection["node"]; key: string; cell: HTMLElement }[], under: HTMLElement) {
    const flip = button(asking ? "Don't ask for places" : "Ask for places", "Whether the parser is asked where it read the values. It reads their few bytes again for that", () => void s.ask("fields", { on: !asking }).catch(() => {}));
    const { fields } = asking ? await s.ask<{ fields: Field[] }>("fields", { node }) : { fields: [] };
    if (sel.count !== latest) return;
    const now = sel.link === "field" ? sel.field?.i : undefined;
    const pick = (f: Field) => () => void s.ask("select", { node, field: f.i }).catch((e) => { said.textContent = e.message; });
    const where = (f: Field) => `${bytesText(f.range[1])} at ${place(f.range[0])}`;
    for (const { node: of, key, cell } of keys) {
      const mine = fields.filter((f) => f.key === key && same(f.node, of));
      if (!mine.length) continue;
      const on = mine.findIndex((f) => f.i === now);
      // What is in the file more than once: each click goes to the next place.
      const b = button(key, mine.map(where).join("\n"), pick(mine[(on + 1) % mine.length]));
      b.className = `link${on >= 0 ? " on" : ""}`;
      b.setAttribute("aria-label", `${key}: show the bytes it was read from`);
      cell.replaceChildren(b);
    }
    if (fields.length) {
      const all = document.createElement("details");
      all.open = unfolded;
      all.ontoggle = () => { unfolded = all.open; };
      const table = el("table", "");
      for (const f of fields) {
        const b = button(f.name, f.path === null ? "In no value" : `The value ${f.path}`, pick(f));
        b.className = `link${f.i === now ? " on" : ""}`;
        table.append(el("tr", f.path === null ? "plain" : "", el("th", "", b), el("td", "", where(f))));
      }
      all.append(el("summary", "", `Where it was read: ${count(fields.length)} places`), table);
      under.append(all);
    } else if (asking && keys.length) under.append(el("p", "format", "This parser doesn't say where it read the values."));
    under.append(el("p", "buttons", flip));
  }

  async function follow(sel: Selection) {
    if (sel.count < latest) return;
    latest = sel.count;
    const now = JSON.stringify([sel.node, sel.link, sel.trail, sel.field?.i]);
    if (now === shown) return;
    if (!sel.node || sel.link === "range") {
      shown = now;
      const t = sel.trail.at(-1);
      body.replaceChildren(el("p", "", t ? `${bytesText(t.range[1])} at ${place(t.range[0])} of L${t.depth}.` : "Nothing is selected."));
      said.textContent = "";
      if (t && t.range[1]) body.append(el("p", "buttons", save(t.layer, t.range, `bytes-${t.range[0]}.bin`), said));
      if (!sel.node) { body.append(el("p", "format", "No node has these bytes.")); return; }
    }
    try {
      const d = await s.ask("node", { node: sel.node });
      if (sel.count !== latest) return;
      shown = now;
      const parts: HTMLElement[] = [];
      const keys: { node: Selection["node"]; key: string; cell: HTMLElement }[] = [];
      if (sel.link === "range") parts.push(...([...body.children] as HTMLElement[]).slice(0, 2), el("p", "format", "The node around them:"));
      parts.push(el("h2", "", chip(d.row.depth), ` ${d.row.name || "(no name)"}`));
      const path = button("Copy path", "The path of this node that pparse takes: pparse get PATH", async () => {
        try { s.host.post({ shell: "copy", text: (await s.ask("address", { node: d.row.node })).path }); said.textContent = "Copied"; }
        catch (e) { said.textContent = (e as Error).message; }
      });
      const own = d.row.range && d.row.range[1] > 0 && sel.link !== "range";
      if (sel.link !== "range") said.textContent = "";
      parts.push(el("p", "buttons", path, own && save(d.row.layer, d.row.range, d.row.name), sel.link !== "range" && said));
      if (d.row.error) parts.push(el("p", "bad", d.row.error));
      for (const n of d.nodes) {
        const t = el("table", "", ...n.fields.map(([k, v]: [string, string]) => {
          const l = line(k, v);
          keys.push({ node: n.node, key: k, cell: l.firstElementChild as HTMLElement });
          return l;
        }));
        t.append(line("kind", n.kind), line("parser", n.parser.join(" ")));
        if (n.range) t.append(line("bytes", `${bytesText(n.range[1])} at ${place(n.range[0])}`));
        if (n.failed) t.append(line("state", el("span", "bad", "could not be read")));
        else if (n.cut) t.append(line("state", el("span", "bad", "cut off")));
        n.errors.forEach((e: string) => t.append(line("error", el("span", "bad", e))));
        parts.push(t);
      }
      if (d.row.range) {
        parts.push(el("h3", "", "Where it starts"), el("table", "", line(`in L${d.row.depth}`, place(d.row.range[0])), ...d.starts.map(([n, o]: [string, number]) => line(`in ${n}`, place(o)))));
      } else parts.push(el("p", "format", "This node has no bytes of its own."));
      const under = el("div", "places");
      const top = body.scrollTop, again = String(sel.node) === of;
      of = String(sel.node);
      body.replaceChildren(...parts, under);
      body.scrollTop = again ? top : 0;
      await places(sel, d.row.node, keys, under);
      if (again) body.scrollTop = top;
    } catch (e) { if (!(e instanceof Cancelled)) body.replaceChildren(el("p", "bad", (e as Error).message)); }
  }
  s.on("selection", ({ selection }) => void follow(selection));
  s.on("changed", () => { shown = ""; });
  s.on("fields", ({ on }) => {
    asking = on;
    shown = "";
    void s.ask("attach").then((a) => { if (a.selection) { latest = 0; return follow(a.selection); } }).catch(() => {});
  });
  return async (a: Attached) => { latest = 0; shown = ""; asking = a.fields !== false; if (a.selection) await follow(a.selection); };
}
