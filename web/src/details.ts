import { Attached, Cancelled, Selection, Session, bytesText, chip, count, el } from "./session";

export function details(s: Session, root: HTMLElement, _a: Attached) {
  let latest = 0;
  let shown = "";
  const body = el("div", "details");
  body.tabIndex = 0;
  root.append(body);
  const place = (n: number) => `${count(n)}  0x${n.toString(16)}`;
  const line = (k: string, v: string | Node) => el("tr", "", el("th", "", k), el("td", "", v));

  async function follow(sel: Selection) {
    if (sel.count < latest) return;
    latest = sel.count;
    const now = JSON.stringify([sel.node, sel.link, sel.trail]);
    if (now === shown) return;
    if (!sel.node || sel.link === "range") {
      shown = now;
      const t = sel.trail.at(-1);
      body.replaceChildren(el("p", "", t ? `${bytesText(t.range[1])} at ${place(t.range[0])} of L${t.depth}.` : "Nothing is selected."));
      if (!sel.node) { body.append(el("p", "format", "No node has these bytes.")); return; }
    }
    try {
      const d = await s.ask("node", { node: sel.node });
      if (sel.count !== latest) return;
      shown = now;
      const parts: HTMLElement[] = [];
      if (sel.link === "range") parts.push(...([...body.children] as HTMLElement[]).slice(0, 1), el("p", "format", "The node around them:"));
      parts.push(el("h2", "", chip(d.row.depth), ` ${d.row.name || "(no name)"}`));
      if (d.row.error) parts.push(el("p", "bad", d.row.error));
      for (const n of d.nodes) {
        const t = el("table", "", ...n.fields.map(([k, v]: [string, string]) => line(k, v)));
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
      body.replaceChildren(...parts);
    } catch (e) { if (!(e instanceof Cancelled)) body.replaceChildren(el("p", "bad", (e as Error).message)); }
  }
  s.on("selection", ({ selection }) => void follow(selection));
  s.on("changed", () => { shown = ""; });
  return async (a: Attached) => { latest = 0; shown = ""; if (a.selection) await follow(a.selection); };
}
