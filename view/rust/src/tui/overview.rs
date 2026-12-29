use super::*;

/// Where the rows of the tree are in the layer that is shown, one line for each lane, and what none of them explains.
#[derive(Default)]
pub struct Overview {
    layer: Json,
    from: u64,
    to: u64,
    /// What came last, and what is to be drawn: for these bytes and this width.
    seen: Json,
    wanted: Option<(u64, u64, u16)>,
    stale: bool,
    top: usize,
    width: u16,
    /// Where a drag began.
    from_x: Option<u16>,
}

impl Overview {
    fn all(&self) -> u64 {
        num(&self.seen["known"])
    }
    /// Show these bytes, as far as they are in the layer.
    fn look(&mut self, from: u64, length: u64) {
        let n = length.max(16).min(self.all());
        self.from = from.min(self.all() - n);
        self.to = self.from + n;
    }
    fn zoom(&mut self, larger: bool) {
        let n = self.to - self.from;
        match larger {
            true => self.look(self.from + n / 4, n / 2),
            false => self.look(self.from.saturating_sub(n / 2), n.saturating_mul(2)),
        }
    }
    fn at(&self, x: u16) -> u64 {
        self.from + (u128::from(self.to - self.from) * u128::from(x) / u128::from(self.width.max(1))) as u64
    }
    fn block(&self, x: u16, y: u16) -> Option<&Json> {
        let (a, z) = (self.at(x), self.at(x + 1).max(self.at(x) + 1));
        let lane = match (y as usize).checked_sub(2)? {
            0 => return None,
            n => &self.seen["lanes"][n - 1 + self.top],
        };
        list(lane).iter().find(|b| num(&b["range"][0]) < z && num(&b["range"][0]) + num(&b["range"][1]) > a)
    }
    fn gap(&self, c: &mut Ctx, back: bool) {
        let r = &c.stop()["range"];
        let from = if back { num(&r[0]) } else { num(&r[0]) + if c.selection["link"] == "range" || num(&r[0]) > 0 { num(&r[1]) } else { 0 } };
        c.ask("gap", json!({"layer": self.layer, "from": from, "back": back, "least": 16, "zeros": false}));
    }
}

impl View for Overview {
    fn help(&self) -> &'static str {
        "Left and Right move · + - larger, smaller · 0 all · Up and Down more lanes · u the next unexplained bytes, U before · a click selects, pulling shows a part larger"
    }
    fn begin(&mut self, _c: &mut Ctx, _a: &Json) {
        *self = Overview::default();
    }
    fn selected(&mut self, c: &mut Ctx) {
        let s = c.stop().clone();
        if !s.is_object() {
            return;
        }
        if s["layer"] != self.layer {
            *self = Overview { layer: s["layer"].clone(), ..Overview::default() };
            return;
        }
        let (a, z) = (num(&s["range"][0]), num(&s["range"][0]) + num(&s["range"][1]));
        if self.to > 0 && (z <= self.from || a >= self.to) {
            let n = self.to - self.from;
            self.look(a.saturating_sub(n / 2), n);
        }
    }
    fn told(&mut self, _c: &mut Ctx, t: &Json) {
        self.stale |= t["tell"] == "changed";
    }
    fn answer(&mut self, c: &mut Ctx, q: &Json, a: Answer) {
        match (q["ask"].as_str().unwrap_or(""), a) {
            ("overview", Ok((r, _))) if r["layer"] == self.layer => {
                if self.to == 0 {
                    self.to = num(&r["known"]);
                    self.wanted = Some((0, self.to, self.width));
                }
                self.seen = r;
            }
            ("gap", Ok((r, _))) => bytes::unexplained(c, q, &r),
            (_, Err(e)) => c.fail(&e),
            _ => {}
        }
    }
    fn entered(&mut self, c: &mut Ctx, _what: &str, s: String) {
        tree::the_file(c, &s);
    }
    fn key(&mut self, c: &mut Ctx, k: KeyEvent) {
        let n = self.to - self.from;
        match k.code {
            KeyCode::Left | KeyCode::Char('h') => self.look(self.from.saturating_sub((n / 5).max(1)), n),
            KeyCode::Right | KeyCode::Char('l') => self.look(self.from.saturating_add((n / 5).max(1)), n),
            KeyCode::Char('+' | '=') => self.zoom(true),
            KeyCode::Char('-') => self.zoom(false),
            KeyCode::Char('0') => self.look(0, u64::MAX),
            KeyCode::Up | KeyCode::Char('k') => self.top = self.top.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => self.top = (self.top + 1).min(list(&self.seen["lanes"]).len().saturating_sub(1)),
            KeyCode::Char(k @ ('u' | 'U')) => self.gap(c, k == 'U'),
            _ => {}
        }
    }
    fn mouse(&mut self, c: &mut Ctx, m: MouseEvent, at: Position) {
        use event::{MouseButton::Left, MouseEventKind::*};
        match m.kind {
            ScrollUp => self.zoom(true),
            ScrollDown => self.zoom(false),
            Down(Left) => self.from_x = Some(at.x),
            Up(Left) => match self.from_x.take() {
                Some(x) if x == at.x => match self.block(at.x, at.y).cloned() {
                    Some(b) if b["node"].is_array() => c.ask("select", json!({"node": b["node"]})),
                    Some(b) if b["many"].is_number() => self.look(num(&b["range"][0]), num(&b["range"][1])),
                    Some(b) => c.ask("select", json!({"layer": self.layer, "range": b["range"]})),
                    None => c.ask("select", json!({"layer": self.layer, "offset": self.at(at.x)})),
                },
                Some(x) => {
                    let (a, z) = (self.at(x.min(at.x)), self.at(x.max(at.x) + 1));
                    self.look(a, z - a);
                }
                None => {}
            },
            _ => {}
        }
    }

    fn draw(&mut self, c: &mut Ctx, area: Rect, b: &mut Buffer) {
        self.width = area.width;
        if self.layer.is_null() || area.width < 10 {
            return;
        }
        let want = (self.from, self.to, self.width);
        if (self.wanted != Some(want) || self.stale) && !c.waits("overview") {
            (self.wanted, self.stale) = (Some(want), false);
            let mut q = json!({"layer": self.layer, "width": self.width.max(10)});
            if self.to > 0 {
                (q["offset"], q["length"]) = (json!(self.from), json!(self.to - self.from));
            }
            c.ask("overview", q);
        }
        if self.seen["layer"] != self.layer || self.to <= self.from {
            return;
        }
        let depth = num(&self.seen["depth"]);
        let un = &self.seen["unexplained"];
        let closed = num(&self.seen["closed"]);
        let end = if self.seen["end"].is_null() { format!("at least {}", size(self.all())) } else { size(self.all()) };
        let head = vec![
            chip(&self.seen["depth"]),
            Span::raw(format!(" {end} · {} in {} unexplained", size(num(&un["bytes"])), if num(&un["count"]) == 1 { "1 place".into() } else { format!("{} places", count(num(&un["count"]))) })),
            Span::styled(if closed > 0 { format!(" · {} closed", count(closed)) } else { String::new() }, DIM),
        ];
        put(b, area, vec![Line::from(head), Line::styled(format!("{} (0x{:x}) to {} (0x{:x})", count(self.from), self.from, count(self.to), self.to), DIM)]);
        // The columns that a range has: one at least.
        let (from, n, wide) = (self.from, u128::from(self.to - self.from), u128::from(area.width));
        let columns = |r: &Json| {
            let (a, z) = (num(&r[0]).max(from), (num(&r[0]).saturating_add(num(&r[1]))).min(self.to));
            (a < z).then(|| {
                let x = (u128::from(a - from) * wide / n) as u16;
                (x, ((u128::from(z - from) * wide).div_ceil(n) as u16).clamp(x + 1, area.width))
            })
        };
        let stop = c.stop();
        let mark = (stop["layer"] == self.layer).then(|| columns(&stop["range"])).flatten();
        if area.height > 2 {
            for (x, z) in list(&self.seen["gaps"]).iter().filter_map(columns) {
                b.set_string(area.x + x, area.y + 2, "░".repeat((z - x) as usize), DIM);
            }
            if let Some((x, z)) = mark {
                b.set_style(Rect { x: area.x + x, y: area.y + 2, width: z - x, height: 1 }, Style::new().bg(Color::Yellow));
            }
        }
        let lanes = list(&self.seen["lanes"]);
        self.top = self.top.min(lanes.len().saturating_sub(1));
        for (y, lane) in (area.y + 3..area.bottom()).zip(&lanes[self.top..]) {
            for (i, k) in list(lane).iter().enumerate() {
                let Some((x, z)) = columns(&k["range"]) else { continue };
                let mine = k["node"].is_array() && k["node"] == c.selection["node"] && k["into"].is_null();
                // Neighbours are told apart by their shade.
                let mut st = color(depth).reversed();
                if i % 2 == 1 {
                    st = st.dim();
                }
                if mine {
                    st = Style::new().bg(Color::Yellow).fg(Color::Black).bold();
                }
                let name = match (&k["many"], &k["into"]) {
                    (Json::Number(n), _) => format!("▒{n} rows"),
                    (_, Json::Null) => str_of(&k["name"]),
                    _ => format!("→{}", str_of(&k["name"])),
                };
                if k["state"] == "closed" && !mine {
                    st = color(depth).underlined();
                }
                b.set_string(area.x + x, y, " ".repeat((z - x) as usize), st);
                if z - x > 2 {
                    b.set_stringn(area.x + x, y, name, (z - x) as usize, st);
                }
            }
        }
    }
}
