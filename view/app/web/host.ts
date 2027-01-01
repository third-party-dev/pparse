// Before the view in each frame: who it is, and its host. The shell is the page around it, from the same place.
const [view, id] = [new URLSearchParams(location.search).get("view")!, new URLSearchParams(location.search).get("id")!];
Object.assign(document.body.dataset, { view, id });
document.body.classList.toggle("dark", matchMedia("(prefers-color-scheme: dark)").matches);
(window as any).pparseHost = (window.parent as any).pparseShell.host(id);
window.addEventListener("keydown", event => {
  if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "l") {
    event.preventDefault();
    event.stopImmediatePropagation();
    (window.parent as any).pparseShell.focusAddress();
  }
}, true);
export {};
