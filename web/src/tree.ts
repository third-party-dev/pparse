import { Attached, Cancelled, Row, Selection, Session, chip, count, el, key, same } from "./session";
import { Scroller } from "./scroller";

const PAGE = 200;

/** A row that is there, with the open ones under it. Children come in pages, so a list of a million is as good as a short one. */
class Item {
  open = false;
  total = 0;
  kids = new Map<number, Item>();
  asked = new Set<number>();
  /** Rows on the screen for this one and all under it. */
  size = 1;
  constructor(public row: Row, readonly parent: Item | null, readonly position: number, readonly level: number) {}

  /** More or fewer rows under it. Those above it count them as far as they are open. */
  grow(by: number) {
    this.size += by;
    for (let p = this.parent; p?.open; p = p.parent) p.size += by;
  }
}

export function tree(s: Session, root: HTMLElement, attached: Attached) {
  let top = new Item(attached.root!, null, 0, 0);
  let cursor: Item = top;
  let selection: Selection | undefined;
  let typed = "", typedAt = 0;
  const busy = new Map<Item, { cancel(): void }>();
  const list = new Scroller(22, draw);
  list.box.tabIndex = 0;
  list.box.setAttribute("role", "tree");
  list.box.setAttribute("aria-label", "Tree of the file");
  root.append(list.box);

  const resize = () => list.resize(top.size);

  /** The item in a line of the screen, or the parent and position of one that was not fetched yet. */
  function at(line: number): Item | { parent: Item; position: number } {
    let item = top;
    for (;;) {
      if (line === 0) return item;
      line -= 1;
      let position = line, found: Item | undefined;
      let before = 0;
      for (const kid of openKids(item)) {
        const start = kid.position + before;
        if (line < start) break;
        if (line < start + kid.size) { found = kid; line -= start; break; }
        before += kid.size - 1;
        position = line - before;
      }
      if (found) { item = found; continue; }
      const kid = item.kids.get(position);
      return kid ?? { parent: item, position };
    }
  }

  const openKids = (i: Item) => [...i.kids.values()].filter((k) => k.size > 1).sort((a, b) => a.position - b.position);

  function lineOf(item: Item): number {
    let line = 0;
    for (let i = item; i.parent; i = i.parent) {
      line += 1 + i.position;
      for (const k of openKids(i.parent)) if (k.position < i.position) line += k.size - 1;
    }
    return line;
  }

  async function fetch(item: Item, position: number) {
    const start = Math.floor(position / PAGE) * PAGE;
    if (item.asked.has(start)) return;
    item.asked.add(start);
    try {
      const { rows, total } = await s.ask("rows", { node: item.row.node, start, count: PAGE });
      rows.forEach((r: Row, i: number) => { if (!item.kids.has(start + i)) item.kids.set(start + i, new Item(r, item, start + i, item.level + 1)); });
      if (item.open && total !== item.total) item.grow(total - item.total);
      item.total = total;
    } catch (e) {
      item.asked.delete(start);
      if (!(e instanceof Cancelled)) throw e;
    }
    resize();
  }

  async function unfold(item: Item): Promise<void> {
    if (item.open) return;
    if (item.row.state === "closed") {
      if (busy.has(item)) return;
      const load = s.ask("load", { node: item.row.node });
      busy.set(item, load);
      list.redraw();
      try { item.row = (await load).row; }
      catch (e) { if (!(e instanceof Cancelled)) item.row = { ...item.row, error: String((e as Error).message) }; return; }
      finally { busy.delete(item); list.redraw(); }
    }
    if (!item.row.children || item.open) return;
    item.open = true;
    item.total = item.row.children;
    // Only what is open under it counts, and that stayed as it was.
    item.grow(item.total + openKids(item).reduce((n, k) => n + k.size - 1, 0));
    resize();
    await fetch(item, 0);
    keep();
  }

  function fold(item: Item) {
    if (!item.open) return;
    item.grow(1 - item.size);
    item.open = false;
    for (let c: Item | null = cursor; c; c = c.parent) if (c === item) cursor = item;
    resize();
    keep();
  }

  /** Which rows are open, by position: numbers of nodes are others in the next session. */
  let keeping = 0;
  function keep() {
    clearTimeout(keeping);
    keeping = window.setTimeout(() => {
      const open: number[][] = [];
      const go = (i: Item, path: number[]) => {
        if (!i.open || open.length > 300) return;
        open.push(path);
        openKids(i).forEach((k) => go(k, [...path, k.position]));
      };
      go(top, []);
      s.host.setState({ ...s.host.getState(), tree: { open, top: list.top } });
    }, 200);
  }
  list.box.addEventListener("scroll", keep);

  async function goTo(path: Row[]): Promise<Item | null> {
    let item = top;
    for (const r of path.slice(1)) {
      await unfold(item);
      await fetch(item, r.position!);
      const next = item.kids.get(r.position!);
      if (!next) return null;
      next.row = r;
      item = next;
    }
    return item;
  }

  let latest = 0;
  async function follow(sel: Selection) {
    if (sel.count < latest) return;
    latest = sel.count;
    selection = sel;
    list.redraw();
    if (!sel.node || (sel.by === s.me && same(cursor.row.node, sel.node))) return;
    try {
      const { path } = await s.ask("path", { node: sel.node });
      if (sel.count !== latest) return;
      const item = await goTo(path);
      if (!item || sel.count !== latest) return;
      cursor = item;
      list.show(lineOf(item), 3);
      list.redraw();
    } catch (e) { if (!(e instanceof Cancelled)) throw e; }
  }

  function choose(item: Item) {
    cursor = item;
    list.show(lineOf(item));
    list.redraw();
    s.ask("select", { node: item.row.node }).catch(() => {});
  }

  function draw(first: number, n: number) {
    const rows: HTMLElement[] = [];
    for (let line = first; line < first + n; line++) {
      const it = at(line);
      if (!(it instanceof Item)) {
        void fetch(it.parent, it.position);
        const e = el("div", "row wait", "…");
        e.style.paddingLeft = `${46 + (it.parent.level + 1) * 14}px`;
        rows.push(e);
        continue;
      }
      const r = it.row;
      const can = r.state === "closed" || r.children > 0;
      const turn = el("span", `turn${can ? "" : " no"}`, can ? (it.open ? "▾" : "▸") : "");
      turn.onclick = (e) => { e.stopPropagation(); it.open ? fold(it) : void unfold(it); };
      const mine = same(selection?.node, r.node);
      const e = el("div", `row${mine ? ` selected ${selection!.link}` : ""}${it === cursor ? " cursor" : ""}`,
        chip(r.depth), turn, el("b", "name", r.name || "(no name)"),
        r.formats.length > 0 && el("span", "format", r.formats.join(" › ")),
        r.brief && el("span", "brief", r.brief),
        r.children > 1 && !r.brief && el("span", "format", count(r.children)));
      if (busy.has(it)) {
        const stop = el("button", "small", "stop");
        stop.onclick = (x) => { x.stopPropagation(); busy.get(it)?.cancel(); };
        e.append(el("span", "format", "reading…"), stop);
      } else if (r.state === "failed" || r.error) e.append(el("span", "bad", r.error ?? "could not be read"));
      else if (r.state === "cut") e.append(el("span", "bad", "cut off"));
      turn.style.marginLeft = `${it.level * 14}px`;
      e.title = [r.name, r.error].filter(Boolean).join("\n");
      e.setAttribute("role", "treeitem");
      e.setAttribute("aria-level", String(it.level + 1));
      e.setAttribute("aria-selected", String(mine));
      if (can) e.setAttribute("aria-expanded", String(it.open));
      e.dataset.node = key(r.node);
      e.onclick = () => choose(it);
      e.ondblclick = () => { it.open ? fold(it) : void unfold(it); };
      rows.push(e);
    }
    list.page.replaceChildren(...rows);
  }

  list.box.addEventListener("keydown", (e) => {
    if (e.altKey || e.ctrlKey || e.metaKey) return;
    const line = lineOf(cursor);
    const move = (to: number) => {
      const it = at(Math.max(0, Math.min(to, top.size - 1)));
      if (it instanceof Item) choose(it);
      else void fetch(it.parent, it.position).then(() => { const i = it.parent.kids.get(it.position); if (i) choose(i); });
    };
    switch (e.key) {
      case "ArrowDown": move(line + 1); break;
      case "ArrowUp": move(line - 1); break;
      case "PageDown": move(line + list.seen); break;
      case "PageUp": move(line - list.seen); break;
      case "Home": move(0); break;
      case "End": move(top.size - 1); break;
      case "ArrowRight": cursor.open ? move(line + 1) : void unfold(cursor); break;
      case "ArrowLeft": cursor.open ? fold(cursor) : cursor.parent && choose(cursor.parent); break;
      case "Enter": case " ": cursor.open ? fold(cursor) : void unfold(cursor); break;
      case "Escape": busy.forEach((b) => b.cancel()); break;
      default:
        // Typing goes to the next row under the same parent that begins so.
        if (e.key.length !== 1 || !cursor.parent) return;
        typed = Date.now() - typedAt > 800 ? e.key : typed + e.key;
        typedAt = Date.now();
        const kids = [...cursor.parent.kids.values()].sort((a, b) => a.position - b.position);
        const from = kids.indexOf(cursor) + (typed.length === 1 ? 1 : 0);
        const hit = [...kids.slice(from), ...kids.slice(0, from)].find((k) => k.row.name.toLowerCase().startsWith(typed.toLowerCase()));
        if (hit) choose(hit);
    }
    e.preventDefault();
  });

  function find(i: Item, node: Row["node"]): Item | null {
    if (same(i.row.node, node)) return i;
    for (const k of i.kids.values()) { const f = find(k, node); if (f) return f; }
    return null;
  }
  s.on("changed", ({ row }) => { const i = find(top, row.node); if (i) { i.row = row; list.redraw(); } });
  s.on("selection", ({ selection }) => void follow(selection));

  return async (a: Attached) => {
    latest = 0;
    top = new Item(a.root!, null, 0, 0);
    cursor = top;
    resize();
    const kept = s.host.getState()?.tree;
    if (kept?.open?.length) {
      for (const path of kept.open as number[][]) {
        let item: Item | undefined = top;
        for (const p of path) { await fetch(item!, p); item = item!.kids.get(p); if (!item) break; }
        if (item) await unfold(item);
      }
      list.to(kept.top ?? 0);
    } else {
      // The first two levels: the file and what is in it.
      await unfold(top);
      const only = top.total === 1 ? top.kids.get(0) : undefined;
      if (only) await unfold(only);
    }
    if (a.selection) await follow(a.selection);
  };
}
