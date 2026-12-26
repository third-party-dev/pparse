import { Attached, Id, Session, bytesText, chip, count, el } from "./session";

export interface Note {
  id: string; number: number; made: number | null; title: string; text: string; tags: string[]; state: "here" | "closed" | "changed";
  here: { node: Id | null; depth: number; layer: number; range: [number, number] } | null;
  anchor: { link: string; active: number; trail: { range: [number, number]; codec: string | null; end: number | null }[] };
  context: { name: string | null; brief: string | null; path: string | null; way: string[]; parsers: string[]; fields: [string, string][] };
}

export const pin = (n: Note) => {
  const p = el("span", "pin", String(n.number));
  p.title = [`Note ${n.number}`, n.title, n.text].filter(Boolean).join("\n").slice(0, 500);
  return p;
};

/** The notes, for a view that shows pins. */
export function pins(s: Session, draw: () => void) {
  let all: Note[] = [];
  const take = (v: { notes: Note[] }) => { all = v.notes; draw(); };
  s.on("notes", take);
  return { get all() { return all; }, load: async () => take(await s.ask("notes")) };
}

export function notes(s: Session, root: HTMLElement, _a: Attached) {
  let all: Note[] = [];
  let editing: string | null = null;
  /** What is being written, so that a message from elsewhere does not take it away. */
  let draft: { title: string; text: string; tags: string } | null = null;
  let sure: string | null = null;
  const list = el("div", "notes");
  const says = el("div", "note");
  says.setAttribute("role", "status");
  const add = el("button", "small", "+ Bookmark");
  add.title = "Bookmark what is selected (Shift+N in any view)";
  add.onclick = () => s.ask("note").then((r) => edit(r.note)).catch(fail);
  const out = el("button", "small", "Export…");
  out.title = "The parse and its notes in one file, for another analyst";
  out.onclick = () => s.host.post({ shell: "export" });
  root.append(el("div", "bar", el("b", "", "Notes"), el("span", "gap"), add, out), says, list);
  const fail = (e: Error) => { says.textContent = e.message; };
  s.on("said", (m) => { says.textContent = m.text; });

  function edit(n: Note) {
    editing = sure = null;
    draw();
    editing = n.id;
    draft = { title: n.title, text: n.text, tags: n.tags.join(", ") };
    draw();
    list.querySelector<HTMLInputElement>("input")?.focus();
  }

  function save(): Promise<unknown> {
    if (!editing || !draft) return Promise.resolve();
    const q = { note: editing, title: draft.title.trim(), text: draft.text, tags: draft.tags.split(",").map((t) => t.trim()).filter(Boolean) };
    const n = all.find((x) => x.id === editing);
    if (n && n.title === q.title && n.text === q.text && n.tags.join() === q.tags.join()) return Promise.resolve();
    return s.ask("note", q).then(() => { says.textContent = ""; }).catch(fail);
  }

  async function finish() {
    await save();
    editing = draft = null;
    draw();
  }

  function form(): HTMLElement {
    const d = draft!;
    const field = (tag: "input" | "textarea", k: keyof typeof d, label: string) => {
      const e = document.createElement(tag);
      e.value = d[k];
      e.placeholder = label;
      e.setAttribute("aria-label", label);
      e.oninput = () => { d[k] = e.value; };
      // Saved as soon as one goes elsewhere, so nothing is lost if the view is closed.
      e.onblur = () => void save();
      return e;
    };
    const f = el("div", "form", field("input", "title", "Title"), field("textarea", "text", "Text"), field("input", "tags", "Tags, with commas between"));
    const done = el("button", "small", "Done");
    done.onclick = () => void finish();
    f.append(done);
    f.addEventListener("keydown", (e) => {
      if (e.key === "Escape" || (e.key === "Enter" && (e.ctrlKey || e.metaKey || (e.target as HTMLElement).tagName === "INPUT"))) { e.preventDefault(); void finish(); }
    });
    return f;
  }

  function card(n: Note): HTMLElement {
    const [t, last] = [n.anchor.trail[n.anchor.active], n.anchor.trail.length - 1];
    const button = (label: string, f: () => void) => { const b = el("button", "link", label); b.onclick = f; return b; };
    const go = () => { says.textContent = ""; s.ask("visit", { note: n.id }).catch(fail); };
    const where = el("div", "where", chip(n.anchor.active), ` ${t.range[1] ? `${count(t.range[0])} to ${count(t.range[0] + t.range[1] - 1)}, ${bytesText(t.range[1])}` : `at ${count(t.range[0])}`}`,
      n.anchor.active < last ? " · encoded side" : n.anchor.link === "range" ? " · marked bytes" : "");
    const from = n.anchor.trail.slice(1).map((x, i) => `${x.codec ?? "?"}: ${bytesText(n.anchor.trail[i].range[1])} in${x.end === null ? "" : `, ${bytesText(x.end)} out`}`);
    const c = n.context;
    const table = el("table", "", ...([["path", c.path], ["codecs", from.join("\n")], ["parsers", c.parsers.join(", ")], ["made", n.made && new Date(n.made * 1000).toLocaleString()], ...c.fields] as [string, string | null][])
      .filter(([, v]) => v).map(([k, v]) => el("tr", "", el("th", "", k), el("td", "", String(v)))));
    const more = el("details", "", el("summary", "", "What was known when it was made"), table);
    const e = el("article", editing === n.id ? "editing" : "",
      el("header", "", pin(n), el("b", "", n.title || [c.name, c.brief].filter(Boolean).join("  ") || "(no name)")),
      ...(editing === n.id ? [form()] : [n.text && el("p", "text", n.text), n.tags.length > 0 && el("div", "tags", ...n.tags.map((x) => el("span", "tag", x)))]),
      n.title && el("div", "format", [...c.way.slice(1, -1), c.name].filter(Boolean).join(" › ")), where,
      n.state === "changed" && el("div", "bad", "Something else is there now than when this was made. The copy below is as it was."),
      more,
      el("footer", "", n.state !== "changed" && button("Go there", go), editing !== n.id && button("Edit", () => { void save().then(() => edit(n)); }),
        button("Delete", () => {
          if (sure !== n.id) { sure = n.id; e.querySelector("footer button:last-child")!.textContent = "Really delete it?"; return; }
          sure = null;
          if (editing === n.id) editing = draft = null;
          s.ask("unnote", { note: n.id }).catch(fail);
        })));
    e.dataset.note = String(n.number);
    e.dataset.id = n.id;
    e.ondblclick = (x) => { if (!(x.target as HTMLElement).closest("input, textarea, button, table, summary")) go(); };
    return e;
  }

  function draw() {
    const open = new Set([...list.querySelectorAll<HTMLElement>("article:has(details[open])")].map((a) => a.dataset.note));
    const top = list.scrollTop;
    // The note that somebody writes in stays the same element and is not even moved, or the cursor would be gone in the middle of a word.
    const writing = editing ? list.querySelector<HTMLElement>(`article.editing[data-id="${CSS.escape(editing)}"]`) : null;
    const cards = all.map((n) => (writing && n.id === editing ? writing : card(n)));
    if (!cards.length) cards.push(el("p", "format", "No notes yet. Select something and press Shift+N, or use + Bookmark: the place and what is known about it are kept, and a text is up to you."));
    [...list.children].forEach((c) => { if (c !== writing) c.remove(); });
    const at = writing ? cards.indexOf(writing) : -1;
    if (at >= 0) { writing!.before(...cards.slice(0, at)); writing!.after(...cards.slice(at + 1)); } else list.replaceChildren(...cards);
    list.querySelectorAll<HTMLElement>("article").forEach((a) => { if (open.has(a.dataset.note)) a.querySelector("details")!.open = true; });
    list.scrollTop = top;
  }

  function take(v: { notes: Note[]; unsaved: string | null }) {
    all = v.notes;
    if (editing && !all.some((n) => n.id === editing)) editing = draft = null;
    if (v.unsaved) says.textContent = v.unsaved;
    draw();
  }
  s.on("notes", take);
  return async (_: Attached) => take(await s.ask("notes"));
}
