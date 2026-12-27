import { el } from "./session";

/** A row of boxes that scrolls sideways if it is long. At an edge with more behind it, a button says how many. */
export function sideways(strip: HTMLElement, box: string) {
  const left = el("button", "edge left"), right = el("button", "edge right");
  left.onclick = () => strip.scrollBy({ left: -strip.clientWidth * 0.8, behavior: "smooth" });
  right.onclick = () => strip.scrollBy({ left: strip.clientWidth * 0.8, behavior: "smooth" });
  function edges() {
    const boxes = [...strip.querySelectorAll<HTMLElement>(box)];
    const before = boxes.filter((b) => b.offsetLeft + b.offsetWidth / 2 < strip.scrollLeft).length;
    const after = boxes.filter((b) => b.offsetLeft + b.offsetWidth / 2 > strip.scrollLeft + strip.clientWidth).length;
    left.hidden = !before;
    right.hidden = !after;
    left.textContent = `‹ ${before}`;
    right.textContent = `${after} ›`;
  }
  strip.addEventListener("scroll", edges);
  return {
    left, right, edges,
    /** Scroll just far enough to see it. */
    show(at: HTMLElement) {
      const [l, r] = [at.offsetLeft - 34, at.offsetLeft + at.offsetWidth + 34];
      if (l < strip.scrollLeft || at.offsetWidth > strip.clientWidth) strip.scrollLeft = l;
      else if (r > strip.scrollLeft + strip.clientWidth) strip.scrollLeft = r - strip.clientWidth;
    },
  };
}
