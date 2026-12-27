use super::{bytes::Bytes, *};

/// Between two columns stands the codec.
const GAP: u16 = 10;

/// The bytes of each layer from the file to the selection, side by side. A column is the view of the bytes, bound to its layer.
#[derive(Default)]
pub struct Layers {
    columns: Vec<Bytes>,
    /// Which columns are seen, and where: the column, from and to.
    drawn: Vec<(usize, u16, u16)>,
    /// The column that the mouse was pressed in: it hears of all until the button is let go.
    held: Option<usize>,
    /// The layers and ranges of the way that is shown.
    way: Vec<(Json, Json)>,
    /// Where the keys go.
    active: usize,
    /// Bytes in a line, and the width of the pane that this was chosen for: 0 to choose again.
    wide: u16,
    fits: u16,
}

impl Layers {
    /// In what the next layer was made from, a click goes to this layer. A selection would end the way here, and take the columns behind it away.
    fn steps(&self, c: &Ctx, i: usize, o: u64) -> bool {
        let trail = list(&c.selection["trail"]);
        i + 1 < trail.len() && i != self.active && {
            let r = &trail[i]["range"];
            (num(&r[0])..num(&r[0]).saturating_add(num(&r[1]))).contains(&o)
        }
    }
}

impl View for Layers {
    fn help(&self) -> &'static str {
        "the keys go to the layer that is reversed, and are those of the bytes: arrows · Enter selects · v marks a range · g go to offset · / find · a click on underlined bytes goes to their layer, one more selects"
    }

    fn begin(&mut self, _c: &mut Ctx, _a: &Json) {
        *self = Layers::default();
    }

    fn selected(&mut self, c: &mut Ctx) {
        let trail = list(&c.selection["trail"]).to_vec();
        let mine = c.mine(&c.selection) && !c.selection["at"].is_null();
        self.active = num(&c.selection["active"]) as usize;
        // Not after a click here, or the byte would move away under the mouse.
        if !c.mine(&c.selection) {
            self.fits = 0;
        }
        let way: Vec<(Json, Json)> = trail.iter().map(|t| (t["layer"].clone(), t["range"].clone())).collect();
        let same = way.iter().zip(&self.way).take_while(|(a, b)| a.0 == b.0).count();
        // The columns that go on being on the way stay as they are.
        self.columns.truncate(same);
        self.columns.resize_with(trail.len(), Bytes::default);
        for (i, t) in trail.iter().enumerate() {
            // Who clicked in a column looks at the place already. On another layer of the same way nothing moves.
            let moved = i >= same || self.way[i] != way[i];
            self.columns[i].bind(t, moved && !(mine && i == self.active));
        }
        (self.way, self.held) = (way, None);
    }

    fn answer(&mut self, c: &mut Ctx, q: &Json, a: Answer) {
        // What was asked for a layer goes to its column; what was asked for another one, as in a search, to the one with the keys.
        let own = matches!(q["ask"].as_str(), Some("bytes" | "measure"));
        let i = if own { self.way.iter().position(|w| w.0 == q["layer"]) } else { Some(self.active) };
        if let Some(column) = i.and_then(|i| self.columns.get_mut(i)) {
            column.answer(c, q, a);
        }
    }

    fn entered(&mut self, c: &mut Ctx, what: &str, s: String) {
        match self.columns.get_mut(self.active) {
            Some(column) => column.entered(c, what, s),
            None => tree::the_file(c, &s),
        }
    }

    fn key(&mut self, c: &mut Ctx, k: KeyEvent) {
        // They follow the selection, always.
        if k.code != KeyCode::Char('l') {
            if let Some(column) = self.columns.get_mut(self.active) {
                column.key(c, k);
            }
        }
    }

    fn mouse(&mut self, c: &mut Ctx, m: MouseEvent, at: Position) {
        use event::{MouseButton::Left, MouseEventKind::*};
        let there = self.drawn.iter().find(|d| (d.1..d.2).contains(&at.x)).map(|d| d.0);
        if let Down(Left) = m.kind {
            self.held = there;
        }
        let Some(&(i, from, to)) = self.held.or(there).and_then(|i| self.drawn.iter().find(|d| d.0 == i)) else { return };
        let inside = Position::new(at.x.clamp(from, to - 1) - from, at.y);
        if let Down(Left) = m.kind {
            let go = if at.y == 0 { i != self.active } else { self.columns[i].under(inside).is_some_and(|o| self.steps(c, i, o)) };
            if go || at.y == 0 {
                self.held = None;
                if go {
                    c.ask("step", json!({"to": i}));
                }
                return;
            }
        } else if self.held.is_none() && matches!(m.kind, Up(_) | Drag(_)) {
            return;
        }
        self.columns[i].mouse(c, m, inside);
        if let Up(_) = m.kind {
            self.held = None;
        }
    }

    fn draw(&mut self, c: &mut Ctx, area: Rect, b: &mut Buffer) {
        self.drawn.clear();
        let trail = list(&c.selection["trail"]).to_vec();
        let n = self.columns.len().min(trail.len());
        if n == 0 {
            return;
        }
        self.active = self.active.min(n - 1);
        // Lines of 16 bytes if all have room for them, else of 8.
        let digits: Vec<u16> = self.columns.iter().map(|c| c.digits_now() as u16).collect();
        let width = |i: usize, w: u16| digits[i] + 6 + w * 4;
        let all = |w: u16| (0..n).map(|i| width(i, w)).sum::<u16>() + GAP * (n as u16 - 1);
        if self.fits != area.width {
            self.wide = if n < 100 && all(16) <= area.width { 16 } else { 8 };
            self.fits = area.width;
        }
        let w = self.wide;
        // As many as there is room for, with the active one, and rather those before it.
        let (mut first, mut last, mut used) = (self.active, self.active, width(self.active, w));
        while first > 0 && used + GAP + width(first - 1, w) <= area.width {
            first -= 1;
            used += GAP + width(first, w);
        }
        while last + 1 < n && used + GAP + width(last + 1, w) <= area.width {
            last += 1;
            used += GAP + width(last, w);
        }
        let mut x = area.x;
        for i in first..=last {
            let wide = width(i, w).min(area.right() - x);
            let place = Rect { x, width: wide, ..area };
            self.columns[i].draw(c, place, b);
            if i == self.active {
                b.set_style(Rect { height: 1, ..place }, Style::new().reversed());
            }
            self.drawn.push((i, x - area.x, x - area.x + wide));
            x += wide;
            if i < last && area.height > 2 {
                let name: String = str_of(&trail[i + 1]["codec"]).chars().take(GAP as usize - 2).collect();
                let line = |s: String| Line::styled(format!("{s:^w$}", w = GAP as usize), color(num(&trail[i + 1]["depth"])));
                put(b, Rect { x, y: area.y + area.height / 2 - 1, width: GAP, height: 2 }, vec![line(name), line("───▸".into())]);
                x += GAP;
            }
        }
        // How many there are that are not seen.
        for (much, x, s) in [(first, area.x, format!("‹{first}")), (n - 1 - last, area.right().saturating_sub(3), format!("{}›", n - 1 - last))] {
            if much > 0 && area.height > 1 {
                b.set_string(x, area.bottom() - 1, s, Style::new().reversed());
            }
        }
    }
}
