use super::*;

const PAGE: u64 = 16384;
const KEEP: usize = 256;

struct Page {
    data: Vec<u8>,
    holes: Vec<(u64, u64)>,
}

#[derive(Default)]
pub struct Bytes {
    layer: Json,
    depth: u64,
    end: Option<u64>,
    /// How far the layer is known to go while its end is not.
    known: u64,
    pages: HashMap<u64, Option<Page>>,
    top: u64,
    seen: u64,
    wide: u64,
    digits: usize,
    cursor: u64,
    /// Where the marking of a range began, with `v` or the mouse.
    from: Option<u64>,
    clicked: Option<u64>,
    outward: u64,
    locked: bool,
    bar: Bar,
}

impl Bytes {
    fn length(&self) -> u64 {
        self.end.unwrap_or(self.known)
    }

    fn fetch(&mut self, c: &mut Ctx, n: u64) {
        if self.pages.contains_key(&n) {
            return;
        }
        if self.pages.len() >= KEEP {
            if let Some(far) = self.pages.keys().copied().max_by_key(|k| k.abs_diff(n)) {
                self.pages.remove(&far);
            }
        }
        self.pages.insert(n, None);
        c.ask("bytes", json!({"layer": self.layer, "offset": n * PAGE, "length": PAGE}));
    }

    fn pick(&mut self, c: &mut Ctx, o: u64) {
        self.outward = if self.clicked == Some(o) { self.outward + 1 } else { 0 };
        self.clicked = Some(o);
        c.ask("select", json!({"layer": self.layer, "offset": o, "outward": self.outward}));
    }

    fn range(&mut self, c: &mut Ctx, a: u64) {
        let (lo, hi) = (a.min(self.cursor), a.max(self.cursor));
        self.clicked = None;
        c.ask("select", json!({"layer": self.layer, "range": [lo, hi - lo + 1]}));
    }

    fn to(&mut self, o: u64) {
        self.cursor = o.min(self.length().saturating_sub(1));
        self.clicked = None;
        self.top = show(self.top, self.cursor / self.wide.max(1), self.seen, 0);
    }

    /// The byte under a place of the screen: in the numbers or in the text.
    fn under(&self, at: Position) -> Option<u64> {
        let line = u64::from(at.y).checked_sub(1).filter(|y| *y < self.seen)?;
        let (x, wide) = ((at.x as usize).checked_sub(self.digits + 4)? as u64, self.wide);
        let i = if x < wide * 3 { x / 3 } else { x.checked_sub(wide * 3 + 1)? };
        (i < wide).then_some((self.top + line) * wide + i).filter(|o| *o < self.length())
    }

    fn keep(&self, c: &mut Ctx) {
        c.ask("keep", json!({"data": {"locked": self.locked, "layer": self.layer, "depth": self.depth, "cursor": self.cursor}}));
    }

    fn go_to(&mut self, layer: &Json, depth: u64, end: Option<u64>) {
        if *layer != self.layer {
            *self = Bytes { layer: layer.clone(), seen: self.seen, wide: self.wide, digits: self.digits, locked: self.locked, ..Bytes::default() };
        }
        self.depth = depth;
        self.end = end.or(self.end);
        if self.end.is_none() {
            self.known = self.known.max(PAGE);
        }
    }
}

impl View for Bytes {
    fn help(&self) -> &'static str {
        "arrows · Enter selects, again: the node around it · v marks a range · g go to offset · l lock · m find the end · s save"
    }

    fn begin(&mut self, _c: &mut Ctx, a: &Json) {
        let kept = &a["kept"];
        *self = Bytes { seen: self.seen, wide: self.wide.max(16), ..Bytes::default() };
        if kept["locked"] == true {
            self.go_to(&kept["layer"], num(&kept["depth"]), None);
            self.known = self.known.max(num(&kept["cursor"]) + PAGE);
            self.to(num(&kept["cursor"]));
            self.locked = true;
        }
    }

    fn selected(&mut self, c: &mut Ctx) {
        let (stop, mine) = (c.stop().clone(), c.mine(&c.selection));
        if !stop.is_object() || (self.locked && !mine) {
            return;
        }
        self.go_to(&stop["layer"], num(&stop["depth"]), (!stop["end"].is_null()).then(|| num(&stop["end"])));
        if !mine || c.selection["at"].is_null() {
            self.from = None;
            self.clicked = None;
            self.cursor = num(&stop["range"][0]);
            self.known = self.known.max(self.cursor + PAGE);
            self.top = show(self.top, self.cursor / self.wide, self.seen, 3);
        }
    }

    fn answer(&mut self, c: &mut Ctx, q: &Json, a: Answer) {
        if q["layer"] != self.layer {
            return;
        }
        match (q["ask"].as_str().unwrap_or(""), a) {
            ("bytes", Ok((r, data))) => {
                let start = num(&q["offset"]);
                let got = start + data.len() as u64;
                let short = r["short"] == true;
                if !r["end"].is_null() {
                    self.end = Some(num(&r["end"]));
                } else {
                    self.known = if short { got.max(1) } else { self.known.max(got + PAGE) };
                }
                if let (true, Some(why)) = (short, r["why"].as_str()) {
                    c.fail(&format!("Bytes are missing after {}: {why}", count(got)));
                }
                let holes = list(&r["holes"]).iter().map(|h| (num(&h[0]), num(&h[1]))).collect();
                self.pages.insert(start / PAGE, Some(Page { data, holes }));
            }
            ("bytes", Err(e)) => {
                // An empty page: asked for again only when this one is gone, and not with each drawing.
                self.pages.insert(num(&q["offset"]) / PAGE, Some(Page { data: Vec::new(), holes: Vec::new() }));
                c.fail(&e);
            }
            ("measure", Ok((r, _))) => self.end = (!r["end"].is_null()).then(|| num(&r["end"])).or(self.end),
            (_, Err(e)) => c.fail(&e),
            _ => {}
        }
    }

    fn entered(&mut self, c: &mut Ctx, what: &str, s: String) {
        match what {
            "go" => {
                let t: String = s.chars().filter(|x| !matches!(x, ' ' | ',' | '_')).collect();
                let hex = t.strip_prefix("0x").or(t.strip_prefix("0X"));
                let o = match hex {
                    Some(h) => u64::from_str_radix(h, 16).ok(),
                    None => t.parse().ok().or_else(|| u64::from_str_radix(&t, 16).ok()),
                };
                match o {
                    None => c.fail("An offset is a number like 1536 or 0x600"),
                    Some(o) if o >= self.end.unwrap_or(1 << 53) => c.fail(&format!("This layer has {}", size(self.length()))),
                    Some(o) => {
                        self.known = self.known.max(o + PAGE);
                        self.to(o);
                        self.pick(c, o);
                    }
                }
            }
            "save" => {
                let (layer, range) = (c.stop()["layer"].clone(), c.stop()["range"].clone());
                c.save(&s, &layer, &range);
            }
            _ => tree::the_file(c, &s),
        }
    }

    fn key(&mut self, c: &mut Ctx, k: KeyEvent) {
        let (at, wide) = (self.cursor, self.wide);
        match k.code {
            KeyCode::Left => self.to(at.saturating_sub(1)),
            KeyCode::Right => self.to(at + 1),
            KeyCode::Up | KeyCode::Char('k') => self.to(if at < wide { at } else { at - wide }),
            KeyCode::Down | KeyCode::Char('j') => self.to(if at + wide < self.length() { at + wide } else { at }),
            KeyCode::PageUp => self.to(at.saturating_sub(wide * self.seen)),
            KeyCode::PageDown => self.to(at + wide * self.seen),
            KeyCode::Home => self.to(0),
            KeyCode::End => self.to(u64::MAX),
            KeyCode::Esc => self.from = None,
            KeyCode::Char('v') => self.from = if self.from.is_some() { None } else { Some(at) },
            KeyCode::Enter => match self.from.take() {
                Some(a) => self.range(c, a),
                None => self.pick(c, at),
            },
            KeyCode::Char('g') => c.write("go", "Go to offset", ""),
            KeyCode::Char('m') if self.end.is_none() => c.ask("measure", json!({"layer": self.layer})),
            KeyCode::Char('s') if num(&c.stop()["range"][1]) > 0 => {
                let name = format!("bytes-{}.bin", num(&c.stop()["range"][0]));
                c.write("save", &format!("Save {} of L{} into", size(num(&c.stop()["range"][1])), num(&c.stop()["depth"])), &name);
            }
            KeyCode::Char('l') => {
                self.locked = !self.locked;
                self.keep(c);
                if !self.locked {
                    let me = std::mem::take(&mut c.me);
                    self.selected(c);
                    c.me = me;
                }
            }
            _ => {}
        }
        if self.locked && !matches!(k.code, KeyCode::Char('l')) && at != self.cursor && !c.waits("keep") {
            self.keep(c);
        }
    }

    fn mouse(&mut self, c: &mut Ctx, m: MouseEvent, at: Position) {
        use event::{MouseButton::Left, MouseEventKind::*};
        let last = self.length().div_ceil(self.wide).saturating_sub(self.seen);
        if let Some(t) = self.bar.mouse(&m, at) {
            self.top = t;
            return;
        }
        match (m.kind, self.under(at)) {
            (ScrollDown, _) => self.top = (self.top + 3).min(last),
            (ScrollUp, _) => self.top = self.top.saturating_sub(3),
            (Down(Left), Some(o)) => (self.from, self.cursor) = (Some(o), o),
            (Drag(Left), Some(o)) => self.cursor = o,
            (Up(Left), _) => match self.from.take() {
                Some(a) if a == self.cursor => self.pick(c, a),
                Some(a) => self.range(c, a),
                None => {}
            },
            _ => {}
        }
    }

    fn draw(&mut self, c: &mut Ctx, whole: Rect, b: &mut Buffer) {
        let area = beside_bar(whole);
        self.digits = format!("{:x}", self.length()).len().max(6);
        // offset, two for the letter, 3 for each number, one between, the text
        let wide = [32, 16, 8, 4].into_iter().find(|w| self.digits + 5 + w * 4 <= area.width as usize).unwrap_or(4) as u64;
        // 32 are hard to count: only where there is a lot of room.
        let wide = if wide == 32 && area.width < 170 { 16 } else { wide };
        if wide != self.wide {
            self.top = self.top * self.wide / wide;
            self.wide = wide;
            self.top = show(self.top, self.cursor / wide, self.seen, 3);
        }
        self.seen = u64::from(area.height).saturating_sub(1);
        let rows = self.length().div_ceil(wide);
        self.top = self.top.min(rows.saturating_sub(self.seen.min(rows)));
        self.bar.draw(whole, 1, (self.top, self.seen, rows), self.end.is_some(), b);
        let trail = list(&c.selection["trail"]).to_vec();
        let here = trail.iter().position(|t| t["layer"] == self.layer);
        let stop = here.map_or(&Json::Null, |i| &trail[i]);
        let (at, len) = (num(&stop["range"][0]), num(&stop["range"][1]));
        let (letter, style) = match c.selection["link"].as_str() {
            _ if here.is_some_and(|i| i + 1 < trail.len()) => ('E', Style::new().underlined().bold()),
            Some("none") | None => (' ', Style::new()),
            Some("frame") => ('F', Style::new().underlined()),
            Some("range") => ('R', Style::new().reversed()),
            _ => ('=', Style::new().reversed()),
        };
        let frames: Vec<String> = list(&stop["frames"]).iter().map(|f| str_of(&f["name"])).collect();
        let head = match self.end {
            Some(e) => size(e),
            None => format!("at least {} (m finds the end)", size(self.known)),
        };
        let mut lines = vec![Line::from(vec![
            chip(&json!(self.depth)),
            Span::raw(format!(" {head} ")),
            Span::styled(if self.locked { "locked " } else { "" }, Style::new().reversed()),
            Span::styled(frames.join(" › "), DIM),
        ])];
        let marking = self.from.map(|a| (a.min(self.cursor), a.max(self.cursor)));
        for row in self.top..(self.top + self.seen).min(rows) {
            let start = row * wide;
            for n in [start / PAGE, (start + wide - 1) / PAGE] {
                // While the bar is pulled, one after the other: what it goes past can be long work to decode.
                if n * PAGE < self.length() && (self.bar.held.is_none() || !c.waits("bytes")) {
                    self.fetch(c, n);
                }
            }
            let marked = len > 0 && start < at.saturating_add(len) && start + wide > at && letter != ' ';
            let mut s = vec![Span::styled(format!("{start:0w$x}", w = self.digits), color(self.depth)), Span::styled(format!(" {}  ", if marked { letter } else { ' ' }), BOLD)];
            let mut text = vec![Span::raw(" ")];
            for o in start..start + wide {
                if o >= self.length() {
                    s.push(Span::raw("   "));
                    continue;
                }
                let page = self.pages.get(&(o / PAGE)).and_then(|p| p.as_ref());
                let v = page.filter(|p| !p.holes.iter().any(|h| (h.0..h.0.saturating_add(h.1)).contains(&o))).and_then(|p| p.data.get((o % PAGE) as usize)).copied();
                let mut st = if (at..at.saturating_add(len)).contains(&o) { style } else { Style::new() };
                if v.unwrap_or(0) == 0 {
                    st = st.dim();
                }
                if marking.is_some_and(|(lo, hi)| (lo..=hi).contains(&o)) {
                    st = st.bg(Color::Yellow).fg(Color::Black);
                }
                if o == self.cursor {
                    st = st.bg(Color::Blue).fg(Color::White).not_reversed();
                }
                s.push(Span::styled(v.map_or("??".into(), |v| format!("{v:02x}")), st));
                s.push(Span::raw(" "));
                text.push(Span::styled(v.map_or(" ".into(), |v| if (32..127).contains(&v) { (v as char).to_string() } else { "·".into() }), st));
            }
            s.extend(text);
            for n in c.notes.iter().filter(|n| n["here"]["layer"] == self.layer && (start..start + wide).contains(&num(&n["here"]["range"][0]))) {
                s.extend([Span::raw(" "), pin(n)]);
            }
            lines.push(Line::from(s));
        }
        put(b, area, lines);
    }
}
