// The shell in VS Code: one panel for each view, all on one session. VS Code docks them.
import { randomBytes } from "node:crypto";
import { existsSync } from "node:fs";
import { basename, delimiter, dirname, join } from "node:path";
import * as vscode from "vscode";
import { SessionProcess } from "./process";

const VIEWS = { tree: "Tree", bytes: "Bytes", map: "Map", details: "Details", notes: "Notes", overview: "Overview", layers: "Layers" } as const;
type Kind = keyof typeof VIEWS;
const type = (k: string) => `pparseView.${k}`;

/** All views of one parse. The key stays the same after a restart, so that views find each other again. */
class Parse {
  process: SessionProcess;
  readonly panels = new Map<string, vscode.WebviewPanel>();
  positions: number[] | null = null;

  constructor(readonly key: string, readonly file: string, private context: vscode.ExtensionContext) { this.process = this.start(); }

  private start() {
    const [program, plugins] = programs(this.context);
    return new SessionProcess(program, plugins, this.file);
  }

  restart() {
    this.process.close();
    this.process = this.start();
    if (this.positions) void this.process.query({ ask: "go", positions: this.positions });
    for (const [id, panel] of this.panels) {
      this.process.add({ id, post: (m) => void panel.webview.postMessage(m) });
      void panel.webview.postMessage({ shell: "gone" });
    }
  }

  add(kind: Kind, panel: vscode.WebviewPanel) {
    const id = `${kind}-${randomBytes(4).toString("hex")}`;
    this.panels.set(id, panel);
    this.process.add({ id, post: (m) => {
      void panel.webview.postMessage(m);
      if (kind === "tree") this.remember(m);
    } });
    const web = vscode.Uri.joinPath(this.context.extensionUri, "dist", "web");
    panel.webview.options = { enableScripts: true, localResourceRoots: [web] };
    panel.iconPath = undefined;
    panel.onDidChangeViewState(() => { if (panel.active) active = this; });
    panel.webview.onDidReceiveMessage((m) => {
      if (m?.shell === "restart") this.restart();
      else if (m?.shell === "copy") void vscode.env.clipboard.writeText(String(m.text));
      else if (m?.shell === "save") void this.save(m, (text) => void panel.webview.postMessage({ shell: "said", text }));
      // These name files, and that is for people and this shell to do.
      else if (["open", "save", "export", "file"].includes(m?.ask)) return;
      else if (m?.shell === "export") void this.export();
      else if (m?.shell === "file") void this.bring(String(m.name), (text) => void panel.webview.postMessage({ shell: "said", text }));
      else this.process.ask(id, m);
    });
    panel.onDidDispose(() => {
      this.panels.delete(id);
      if (this.process.remove(id) === 0) {
        this.process.close();
        parses.delete(this.key);
        if (active === this) active = undefined;
      }
    });
    panel.webview.html = page(panel.webview, web, kind, id, { key: this.key, file: this.file });
    active = this;
  }

  /** Bytes of a layer into a file that the person names. */
  private async save(m: any, say: (text: string) => void) {
    // A name out of the file: only its last part, and nothing that means something to a file system.
    const name = String(m.name ?? "").split(/[\\/]/).at(-1)!.replace(/[^\p{L}\p{N} ._()-]/gu, "_").replace(/^\.+/, "").slice(0, 100) || "bytes.bin";
    const to = await vscode.window.showSaveDialog({ defaultUri: vscode.Uri.file(join(dirname(this.file), name)), title: "Save bytes" });
    if (!to) return;
    if (to.scheme !== "file") { say("It can only be saved on the disk of this machine"); return; }
    const a = await vscode.window.withProgress({ location: vscode.ProgressLocation.Window, title: "Saving bytes" }, () => this.process.query({ ask: "save", layer: m.layer, range: m.range, path: to.fsPath }));
    say(a.ok ? `Saved ${a.ok.saved} bytes` : (a.error ?? "Stopped"));
  }

  /** The parse and its notes, for another analyst. What goes along is asked each time. */
  async export() {
    const bytes = { label: "The bytes that were looked at", description: "up to 64 MB; else the other analyst needs the file to see any", id: "bytes" };
    const hash = { label: "The SHA-256 of the whole file", description: "takes a while for a large file; a quick check of samples is always in it", id: "hash", picked: true };
    const pick = await vscode.window.showQuickPick([hash, bytes], { canPickMany: true, title: "Export for another analyst", placeHolder: "The tree and all notes are in it, but neither the file nor its folder. What else?" });
    if (!pick) return;
    const to = await vscode.window.showSaveDialog({ title: "Export", defaultUri: vscode.Uri.file(join(dirname(this.file), `${basename(this.file).replace(/\.pparse-session$/, "")}.pparse-session`)), filters: { "pparse session": ["pparse-session"] } });
    if (!to) return;
    if (to.scheme !== "file") { void vscode.window.showErrorMessage("It can only be saved on the disk of this machine."); return; }
    const has = (id: string) => pick.some((p) => p.id === id);
    const a = await vscode.window.withProgress({ location: vscode.ProgressLocation.Notification, title: "Exporting", cancellable: true }, (_, stop) => {
      const q = this.process.query({ ask: "export", path: to.fsPath, hash: has("hash"), bytes: has("bytes") });
      stop.onCancellationRequested(() => q.cancel());
      return q;
    });
    if (a.ok) void vscode.window.showInformationMessage(`Exported with ${a.ok.notes === 1 ? "1 note" : `${a.ok.notes} notes`}${has("bytes") ? ` and ${a.ok.bytes} bytes` : ", without bytes"}.`);
    else if (!a.cancelled) void vscode.window.showErrorMessage(`The export failed: ${a.error}`);
  }

  /** The file of an export that came without it. */
  private async bring(name: string, say: (text: string) => void) {
    const from = (await vscode.window.showOpenDialog({ canSelectMany: false, title: `Where is ${name}?`, openLabel: "Use this file" }))?.[0];
    if (!from) return;
    const a = await this.process.query({ ask: "file", path: from.fsPath });
    say(a.ok ? "" : (a.error ?? ""));
  }

  /** Where the selection is, for the next start of VS Code. */
  private async remember(m: any) {
    const node = m?.json?.tell === "selection" && m.json.selection.node;
    if (!node) return;
    const a = await this.process.query({ ask: "path", node });
    if (!a.ok) return;
    this.positions = a.ok.positions as number[];
    await this.context.workspaceState.update(`at:${this.key}`, this.positions);
  }
}

const parses = new Map<string, Parse>();
let active: Parse | undefined;

function programs(context: vscode.ExtensionContext): [string, string[]] {
  const c = vscode.workspace.getConfiguration("pparseView");
  const here = context.extensionPath;
  const exe = process.platform === "win32" ? "pparse-view.exe" : "pparse-view";
  const first = (all: string[]) => all.find((p) => existsSync(p));
  // In a package, beside the extension; in the repository, where cargo builds.
  const program = c.get<string>("program") || first([join(here, "bin", exe), join(here, "..", "rust", "target", "release", exe)]) || exe;
  const plugins = (c.get<string[]>("plugins") ?? []).filter(Boolean);
  if (plugins.length) return [program, plugins];
  const fromEnv = (process.env.PPARSE_PLUGINS ?? "").split(delimiter).filter(Boolean);
  if (fromEnv.length) return [program, fromEnv];
  const packed = join(here, "bin", "plugins");
  const built = ["pparse", "pparse-models"].flatMap((p) => [join(here, "..", "..", p, "rust", "target", "release"), join(here, "..", "..", p, "bundles")]);
  return [program, existsSync(packed) ? [packed] : built.filter((p) => existsSync(p))];
}

function page(w: vscode.Webview, web: vscode.Uri, kind: Kind, id: string, state: object): string {
  const nonce = randomBytes(16).toString("hex");
  const uri = (f: string) => w.asWebviewUri(vscode.Uri.joinPath(web, f));
  const attribute = (s: string) => s.replace(/&/g, "&amp;").replace(/"/g, "&quot;").replace(/</g, "&lt;");
  return `<!DOCTYPE html><html lang="en"><head><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src ${w.cspSource}; script-src 'nonce-${nonce}'">
<link rel="stylesheet" href="${uri("style.css")}"></head>
<body data-view="${kind}" data-id="${id}" data-state="${attribute(JSON.stringify(state))}"><script nonce="${nonce}" src="${uri("view.js")}"></script></body></html>`;
}

function show(parse: Parse, kind: Kind, column: vscode.ViewColumn, keepFocus = true) {
  const panel = vscode.window.createWebviewPanel(type(kind), `${VIEWS[kind]}: ${basename(parse.file)}`, { viewColumn: column, preserveFocus: keepFocus }, { enableScripts: true });
  parse.add(kind, panel);
}

async function open(context: vscode.ExtensionContext, uri?: vscode.Uri) {
  uri ??= vscode.window.tabGroups.activeTabGroup.activeTab?.input instanceof vscode.TabInputText || vscode.window.tabGroups.activeTabGroup.activeTab?.input instanceof vscode.TabInputCustom
    ? (vscode.window.tabGroups.activeTabGroup.activeTab!.input as { uri: vscode.Uri }).uri : undefined;
  uri ??= (await vscode.window.showOpenDialog({ canSelectMany: false, openLabel: "Open with pparse" }))?.[0];
  if (!uri) return;
  if (uri.scheme !== "file") { void vscode.window.showErrorMessage("pparse can only open files on the disk of this machine."); return; }
  const parse = new Parse(randomBytes(8).toString("hex"), uri.fsPath, context);
  parses.set(parse.key, parse);
  if (vscode.window.tabGroups.all.length === 1 && vscode.workspace.getConfiguration("pparseView").get("arrange", true)) {
    // The map on top, and under it the tree, the bytes and the details. From here on they are ordinary editors.
    await vscode.commands.executeCommand("vscode.setEditorLayout", { orientation: 1, groups: [{ size: 0.2 }, { size: 0.8, groups: [{ size: 0.3 }, { size: 0.46 }, { size: 0.24 }] }] });
    show(parse, "map", 1);
    // Behind the bytes: tabs to turn to.
    show(parse, "layers", 3);
    show(parse, "overview", 3);
    show(parse, "bytes", 3);
    show(parse, "notes", 4);
    show(parse, "details", 4);
    show(parse, "tree", 2, false);
  } else {
    // Somebody has an arrangement already. It is left as it is.
    const beside = vscode.window.tabGroups.all.length > 1 ? (vscode.window.tabGroups.all.find((g) => !g.isActive)?.viewColumn ?? vscode.ViewColumn.Beside) : vscode.ViewColumn.Beside;
    show(parse, "map", beside);
    show(parse, "notes", beside);
    show(parse, "details", beside);
    show(parse, "layers", beside);
    show(parse, "overview", beside);
    show(parse, "bytes", beside);
    show(parse, "tree", vscode.ViewColumn.Active, false);
  }
}

export function activate(context: vscode.ExtensionContext) {
  const step = (by: number) => () => void active?.process.query({ ask: "step", by });
  context.subscriptions.push(
    vscode.commands.registerCommand("pparseView.open", (uri?: vscode.Uri) => open(context, uri)),
    vscode.commands.registerCommand("pparseView.stepLeft", step(-1)),
    vscode.commands.registerCommand("pparseView.stepRight", step(1)),
    vscode.commands.registerCommand("pparseView.export", () => active ? active.export() : vscode.window.showInformationMessage("Open a file with pparse first.")),
    vscode.commands.registerCommand("pparseView.note", async () => {
      const a = active && await active.process.query({ ask: "note" });
      if (!a?.ok) void vscode.window.showInformationMessage(a?.error ?? "Open a file with pparse first.");
      else vscode.window.setStatusBarMessage(`Bookmark ${a.ok.note.number} made`, 2000);
    }),
    vscode.commands.registerCommand("pparseView.addView", async () => {
      if (!active) { void vscode.window.showInformationMessage("Open a file with pparse first."); return; }
      const pick = await vscode.window.showQuickPick((Object.keys(VIEWS) as Kind[]).map((view) => ({ label: VIEWS[view], view })), { placeHolder: `Another view of ${basename(active.file)}` });
      if (pick && active) show(active, pick.view, vscode.ViewColumn.Beside, false);
    }),
    ...(Object.keys(VIEWS) as Kind[]).map((kind) => vscode.window.registerWebviewPanelSerializer(type(kind), {
      async deserializeWebviewPanel(panel: vscode.WebviewPanel, state: any) {
        if (typeof state?.key !== "string" || typeof state?.file !== "string") { panel.dispose(); return; }
        let parse = parses.get(state.key);
        if (!parse) {
          parse = new Parse(state.key, state.file, context);
          parses.set(state.key, parse);
          parse.positions = context.workspaceState.get<number[]>(`at:${state.key}`) ?? null;
          if (parse.positions) void parse.process.query({ ask: "go", positions: parse.positions });
        }
        parse.add(kind, panel);
      },
    })),
    { dispose: () => parses.forEach((p) => p.process.close()) },
  );
  // For tests.
  return { parses };
}
