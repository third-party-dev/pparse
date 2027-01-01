import { Session, el } from "./session";

/** Canonical address editing and parse-node breadcrumb navigation. */
export function address(s: Session) {
  const input = document.createElement("input");
  input.setAttribute("aria-label", "Unipath");
  const copy = el("button", "small", "Copy");
  const crumbs = el("div", "bar");
  const status = el("span", "says");
  status.setAttribute("role", "status");
  const box = el("div", "address", el("div", "bar", input, copy), crumbs, status);
  input.style.flex = "1";
  let current = "";
  let revision = 0;
  copy.onclick = () => s.host.post({ shell: "copy", text: current });
  input.onkeydown = e => {
    if (e.key !== "Enter") return;
    void s.ask("locate", { unipath: input.value }).then(async result => {
      const last = result.path.at(-1);
      if (last?.row) await s.ask("select", { node: last.row, follow: true });
      status.textContent = "";
    }).catch(error => { status.textContent = error.message; });
  };
  const focus = () => { input.focus(); input.select(); };
  window.addEventListener("keydown", e => {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "l") { focus(); e.preventDefault(); }
  });
  const update = async (selection: any) => {
    const mine = ++revision;
    current = selection?.address ?? "";
    if (document.activeElement !== input) input.value = current;
    crumbs.replaceChildren();
    if (!selection?.node) return;
    const result = await s.ask("breadcrumb", { node: selection.node });
    if (mine !== revision) return;
    result.parts.forEach((part: any, index: number) => {
      if (index) {
        const before = result.parts[index - 1].unipath?.split("#").length ?? 0;
        const hops = part.unipath?.split("#").length ?? 0;
        crumbs.append(document.createTextNode(hops > before ? " # " : " / "));
      }
      const button = el("button", "small", part.label);
      button.onclick = () => { void s.ask("select", { node: part.node, follow: true }); };
      crumbs.append(button);
    });
  };
  s.on("selection", message => { void update(message.selection).catch(error => { status.textContent = error.message; }); });
  const navigate = async (node: unknown) => {
    const result = await s.ask("breadcrumb", { node });
    crumbs.replaceChildren();
    result.parts.forEach((part: any) => {
      const button = el("button", "small", part.label);
      if (part.virtual) button.style.opacity = "0.6";
      button.onclick = () => s.host.post({ shell: "explorer-reveal", node: part.node });
      crumbs.append(button);
    });
  };
  return { box, update, navigate, focus };
}
