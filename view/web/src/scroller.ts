// A list of any length of which only what is seen is made. A browser cannot scroll more than some 30 million pixels, so the scroll bar of a
// longer list is a scale, and the wheel and keys still move row by row.

const MOST = 8_000_000;

export class Scroller {
  readonly box = document.createElement("div");
  readonly page = document.createElement("div");
  private spacer = document.createElement("div");
  private rows = 0;
  private set = -1;
  private frame = 0;
  /** The first row that is seen, with a fraction. */
  top = 0;

  constructor(readonly rowHeight: number, private draw: (first: number, count: number) => void) {
    this.box.className = "scroller";
    this.page.className = "page";
    this.spacer.className = "spacer";
    this.box.append(this.page, this.spacer);
    this.box.addEventListener("scroll", () => {
      if (Math.abs(this.box.scrollTop - this.set) >= 1) {
        this.top = this.scaled() ? (this.box.scrollTop / this.room()) * this.last() : this.box.scrollTop / this.rowHeight;
        this.set = this.box.scrollTop;
      }
      this.redraw();
    });
    this.box.addEventListener("wheel", (e) => {
      if (!this.scaled() || e.ctrlKey) return;
      e.preventDefault();
      this.to(this.top + (e.deltaMode === 1 ? e.deltaY : e.deltaY / this.rowHeight));
    }, { passive: false });
    new ResizeObserver(() => this.to(this.top)).observe(this.box);
  }

  private full() { return this.rows * this.rowHeight; }
  private scaled() { return this.full() > MOST; }
  private room() { return Math.max(1, Math.min(this.full(), MOST) - this.box.clientHeight); }
  private last() { return Math.max(0, this.rows - this.box.clientHeight / this.rowHeight); }
  get seen() { return Math.max(1, Math.floor(this.box.clientHeight / this.rowHeight)); }

  resize(rows: number) {
    this.rows = rows;
    this.spacer.style.height = `${Math.min(this.full(), MOST)}px`;
    this.to(this.top);
  }

  to(top: number) {
    if (!this.box.clientHeight) { this.top = Math.max(0, top); return; }
    this.top = Math.max(0, Math.min(top, this.last()));
    const at = this.scaled() ? (this.top / Math.max(1, this.last())) * this.room() : this.top * this.rowHeight;
    this.box.scrollTop = at;
    this.set = this.box.scrollTop;
    this.redraw();
  }

  /** Move as little as it takes to see a row, but leave some lines around it when it was not seen. */
  show(row: number, around = 0) {
    if (row >= Math.ceil(this.top) && row + 1 <= this.top + this.box.clientHeight / this.rowHeight) return;
    this.to(row < this.top ? row - around : row + 1 + around - this.seen);
  }

  redraw() {
    if (this.frame) return;
    this.frame = requestAnimationFrame(() => {
      this.frame = 0;
      if (!this.box.clientHeight) return;
      const first = Math.floor(this.top);
      const n = Math.min(this.rows - first, Math.ceil(this.box.clientHeight / this.rowHeight) + 1);
      this.page.style.transform = `translateY(${this.box.scrollTop - (this.top - first) * this.rowHeight}px)`;
      this.draw(first, Math.max(0, n));
    });
  }
}
