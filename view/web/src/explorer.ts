import { Attached, Id, Session, el, same } from "./session";
import { Scroller } from "./scroller";

interface Entry {
  id: unknown; kind: string; name: string; row: Id; unipath: string | null;
  objects?: number;
  size?: number | string | null;
  mount?: string[];
  occurrence: { index: number; total: number; current: boolean } | null;
}
interface Page { entries: Entry[]; total: number; partial?: boolean }
interface Item { entry: Entry; parent: Item | null; children: Item[]; open: boolean; total: number }

/** Explorer and raw parse branches share the session's selected parse node. */
export function explorer(s: Session, root: HTMLElement, attached: Attached) {
  let roots: Item[] = [], visible: Item[] = [], cursor = 0, epoch = 0;
  const fold = document.createElement("select");
  for (const [value, label] of [["auto", "Auto"], ["/", "/"], [".", "."], ["both", "Both"], ["none", "None"]]) fold.add(new Option(label, value));
  fold.setAttribute("aria-label", "Fold by");
  const status = el("div", "says");
  status.setAttribute("role", "status");
  const search = document.createElement("input");
  search.placeholder = "Find names";
  search.setAttribute("aria-label", "Find Explorer names");
  const list = new Scroller(22, draw);
  list.box.tabIndex = 0;
  list.box.setAttribute("role", "tree");
  list.box.setAttribute("aria-label", "Explorer");
  root.append(el("div", "bar", document.createTextNode("Fold by "), fold, search), list.box, status);

  function flatten() {
    visible = [];
    function visit(items: Item[]) {
      for (const item of items) {
        visible.push(item);
        if (item.open) visit(item.children);
      }
    }
    visit(roots);
    cursor = Math.max(0, Math.min(cursor, visible.length - 1));
    list.resize(visible.length);
  }

  async function page(parent: Item | null, start = 0) {
    const version = epoch;
    const answer = await s.ask<Page>("explore", { node: parent?.entry.id, start, count: 200, fold: fold.value });
    if (version !== epoch) return;
    if (answer.partial) status.textContent = "Showing names flat for this large namespace.";
    const items = answer.entries.map(entry => ({ entry, parent, children: [], open: false, total: 0 }));
    if (parent) {
      parent.children.push(...items);
      parent.total = answer.total;
    } else roots = items;
    flatten();
  }

  async function expand(item: Item) {
    if (!item.children.length) {
      if (item.entry.kind !== "fold") await s.ask("load", { node: item.entry.row });
      await page(item);
    } else if (item.open && item.children.length < item.total) {
      await page(item, item.children.length);
    }
    item.open = true;
    flatten();
  }

  async function select(item: Item) {
    s.host.post({ shell: "explorer-path", node: item.entry.id });
    if (item.entry.kind !== "fold" && item.entry.kind !== "node-tree") await s.ask("select", { node: item.entry.row });
  }

  function draw(first: number, count: number) {
    list.page.replaceChildren();
    visible.slice(first, first + count).forEach((item, offset) => {
      let depth = 0;
      for (let parent = item.parent; parent; parent = parent.parent) depth++;
      const raw = item.entry.kind === "node-tree" || item.entry.kind === "field";
      const row = el("div", first + offset === cursor ? "row selected" : "row");
      row.style.paddingLeft = `${depth * 16}px`;
      row.style.fontStyle = raw ? "italic" : "normal";
      row.setAttribute("role", "treeitem");
      row.setAttribute("aria-level", String(depth + 1));
      row.setAttribute("aria-expanded", String(item.open));
      row.setAttribute("aria-selected", String(first + offset === cursor));
      const toggle = el("button", "small", item.open ? "−" : "+");
      toggle.onclick = () => {
        cursor = first + offset;
        if (item.open) { item.open = false; flatten(); }
        else void expand(item).catch(report);
      };
      const badge = item.entry.occurrence;
      const name = `${item.entry.kind === "field" ? "| " : ""}${item.entry.name}${badge ? ` [${badge.index}]${badge.current ? " (current)" : ""}` : ""}`;
      row.append(toggle, document.createTextNode(name));
      if (item.entry.kind === "mount" && item.parent) row.append(el("span", "badge", "mount"));
      const details = [item.entry.size == null ? "" : `${item.entry.size} B`, ...(item.entry.mount ?? [])].filter(Boolean);
      if (details.length) row.append(el("span", "explorer-info", details.join(" ")));
      if (item.entry.objects) {
        const object = el("button", "small", "o");
        object.title = "Select the object at this prefix";
        object.onclick = event => { event.stopPropagation(); void s.ask("select", { node: item.entry.row }).catch(report); };
        row.append(object);
      }
      row.onclick = () => { cursor = first + offset; list.redraw(); void select(item).catch(report); };
      row.ondblclick = () => void expand(item).catch(report);
      if (item.open && item.children.length < item.total) {
        const more = el("button", "small", "More");
        more.onclick = event => { event.stopPropagation(); void page(item, item.children.length).catch(report); };
        row.append(more);
      }
      list.page.append(row);
    });
  }

  function report(error: unknown) { status.textContent = (error as Error).message; }

  async function reveal(node: unknown) {
    const result = await s.ask<{ path: Entry[]; positions: number[] }>("locate", { node, fold: fold.value });
    let siblings = roots;
    for (let i = 0; i < result.path.length; i++) {
      const entry = result.path[i];
      const item = siblings.find(item => JSON.stringify(item.entry.id) === JSON.stringify(entry.id));
      if (!item) return;
      if (i === result.path.length - 1) {
        cursor = visible.indexOf(item);
        list.show(cursor, 2);
        list.redraw();
      } else {
        if (!item.open) await expand(item);
        while (item.children.length <= result.positions[i + 1] && item.children.length < item.total) await page(item, item.children.length);
        siblings = item.children;
      }
    }
  }

  let typed = "", typedAt = 0;
  list.box.onkeydown = e => {
    const item = visible[cursor];
    if (!item) return;
    if (e.key === "ArrowDown") cursor = Math.min(visible.length - 1, cursor + 1);
    else if (e.key === "ArrowUp") cursor = Math.max(0, cursor - 1);
    else if (e.key === "Home") cursor = 0;
    else if (e.key === "End") cursor = visible.length - 1;
    else if (e.key === "PageDown") cursor = Math.min(visible.length - 1, cursor + list.seen);
    else if (e.key === "PageUp") cursor = Math.max(0, cursor - list.seen);
    else if (e.key === "ArrowRight" || e.key === "Enter") void expand(item).then(() => select(item)).catch(report);
    else if (e.key === "ArrowLeft" || e.key === "Backspace") {
      if (item.open) { item.open = false; flatten(); }
      else if (item.parent) cursor = visible.indexOf(item.parent);
    } else if (e.key.length === 1 && !e.ctrlKey && !e.metaKey) {
      typed = Date.now() - typedAt > 1000 ? e.key : typed + e.key;
      typedAt = Date.now();
      const found = visible.findIndex(candidate => candidate.entry.name.toLowerCase().startsWith(typed.toLowerCase()));
      if (found >= 0) cursor = found;
    } else return;
    e.preventDefault();
    void select(visible[cursor]).catch(report);
    list.show(cursor, 2);
    list.redraw();
  };
  let found: Id[] = [], query = "", match = -1;
  async function find(by: number) {
    if (query !== search.value) {
      const answer = await s.ask("find", { text: search.value });
      found = answer.found;
      query = search.value;
      match = -1;
    }
    if (found.length) {
      match = (match + by + found.length) % found.length;
      await reveal(found[match]);
      await s.ask("select", { node: found[match], follow: true });
      status.textContent = `${match + 1} of ${found.length}`;
    } else status.textContent = "No match";
  }
  search.onkeydown = e => {
    if (e.key === "Enter") { e.preventDefault(); void find(e.shiftKey ? -1 : 1).catch(report); }
  };
  window.addEventListener("keydown", e => {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f") { search.focus(); e.preventDefault(); }
    else if (e.key === "F3") { e.preventDefault(); void find(e.shiftKey ? -1 : 1).catch(report); }
  });
  s.on("explorer-reveal", message => { void reveal(message.node).catch(report); });
  s.on("selection", message => {
    if (message.selection?.by === s.me) return;
    const selected = message.selection?.node as Id | undefined;
    if (selected && !same(visible[cursor]?.entry.row, selected)) void reveal(selected).catch(report);
  });
  fold.onchange = () => {
    const opened = new Set(visible.filter(item => item.open).map(item => JSON.stringify(item.entry.id)));
    const focused = JSON.stringify(visible[cursor]?.entry.id);
    epoch++;
    async function restore(items: Item[]) {
      for (const item of items) {
        if (opened.has(JSON.stringify(item.entry.id))) {
          await expand(item);
          await restore(item.children);
        }
      }
    }
    void page(null).then(() => restore(roots)).then(() => {
      const selected = visible.findIndex(item => JSON.stringify(item.entry.id) === focused);
      if (selected >= 0) cursor = selected;
      flatten();
    }).catch(report);
  };
  return async (_a: Attached) => { epoch++; await page(null); };
}
