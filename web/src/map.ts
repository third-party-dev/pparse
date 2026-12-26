import { pin, pins } from "./notes";
import { Attached, Selection, Session, bytesText, chip, el, same } from "./session";

/** The layers from left to right, with the frames around the selection in each. A long chain scrolls sideways. */
export function map(s: Session, root: HTMLElement, a: Attached) {
  let latest = 0;
  let file = a.file ?? "";
  let sel: Selection | undefined;
  const marks = pins(s, () => draw());
  const strip = el("div", "strip");
  strip.tabIndex = 0;
  strip.setAttribute("aria-label", "Layers from the file to the selection");
  const left = el("button", "edge left"), right = el("button", "edge right");
  left.onclick = () => strip.scrollBy({ left: -strip.clientWidth * 0.8, behavior: "smooth" });
  right.onclick = () => strip.scrollBy({ left: strip.clientWidth * 0.8, behavior: "smooth" });
  root.append(left, strip, right);
  const step = (q: object) => s.ask("step", q).catch(() => {});

  function draw() {
    if (!sel) return;
    const parts: HTMLElement[] = [];
    sel.trail.forEach((t, i) => {
      if (i) {
        const more = t.inputs && t.inputs > 1 ? ` (${t.inputs} parts)` : "";
        parts.push(el("div", "codec", el("span", "arrow", "→"), el("span", "", `${t.codec ?? "?"}${more}`)));
      }
      const active = i === sel!.active;
      const box = el("div", `layer c${t.depth % 6}${active ? " active" : ""}`);
      box.dataset.layer = String(t.layer);
      const frames = el("div", "frames");
      t.frames.forEach((f, j) => {
        if (j) frames.append(el("span", "then", "›"));
        const b = el("button", `frame${j === t.frames.length - 1 ? ` last ${i < sel!.trail.length - 1 ? "encoded" : `is-${sel!.link}`}` : ""}`, f.name || "(no name)");
        b.title = `${f.name}\n${bytesText(f.range[1])} at ${f.range[0]}`;
        b.onclick = (e) => { e.stopPropagation(); f.node && !f.encoded ? s.ask("select", { node: f.node }).catch(() => {}) : step({ to: i }); };
        const noted = marks.all.filter((n) => n.here?.layer === t.layer && n.here.range[0] === f.range[0] && n.here.range[1] === f.range[1]
          && (n.here.node && f.node && !f.encoded ? same(n.here.node, f.node) : j === t.frames.length - 1));
        frames.append(b, ...noted.map((n) => { const p = pin(n); p.onclick = (e) => { e.stopPropagation(); s.ask("visit", { note: n.id }).catch(() => {}); }; return p; }));
      });
      const size = t.end === null ? "size not known yet" : bytesText(t.end);
      box.append(el("div", "head", chip(t.depth), el("b", "", i ? "decoded" : file), el("span", "format", size), active && el("span", "shown", "shown")), frames);
      box.onclick = () => step({ to: i });
      parts.push(box);
    });
    strip.replaceChildren(...parts);
    const at = strip.querySelector<HTMLElement>(".active");
    if (at) {
      // Just far enough to see the active layer.
      const [l, r] = [at.offsetLeft - 34, at.offsetLeft + at.offsetWidth + 34];
      if (l < strip.scrollLeft || at.offsetWidth > strip.clientWidth) strip.scrollLeft = l;
      else if (r > strip.scrollLeft + strip.clientWidth) strip.scrollLeft = r - strip.clientWidth;
    }
    edges();
  }

  function edges() {
    const boxes = [...strip.querySelectorAll<HTMLElement>(".layer")];
    const before = boxes.filter((b) => b.offsetLeft + b.offsetWidth / 2 < strip.scrollLeft).length;
    const after = boxes.filter((b) => b.offsetLeft + b.offsetWidth / 2 > strip.scrollLeft + strip.clientWidth).length;
    left.hidden = !before;
    right.hidden = !after;
    left.textContent = `‹ ${before}`;
    right.textContent = `${after} ›`;
  }
  strip.addEventListener("scroll", edges);
  new ResizeObserver(draw).observe(strip);
  strip.addEventListener("wheel", (e) => { if (!e.shiftKey && Math.abs(e.deltaY) > Math.abs(e.deltaX)) { strip.scrollLeft += e.deltaY; e.preventDefault(); } }, { passive: false });
  strip.addEventListener("keydown", (e) => {
    if (e.altKey || (e.key !== "ArrowLeft" && e.key !== "ArrowRight")) return;
    step({ by: e.key === "ArrowLeft" ? -1 : 1 });
    e.preventDefault();
  });

  const follow = (x: Selection) => { if (x.count >= latest) { latest = x.count; sel = x; draw(); } };
  s.on("selection", ({ selection }) => follow(selection));
  return async (b: Attached) => { file = b.file ?? ""; latest = 0; void marks.load().catch(() => {}); if (b.selection) follow(b.selection); };
}
