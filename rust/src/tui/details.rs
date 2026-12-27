use super::*;

#[derive(Default)]
pub struct Details {
    lines: Vec<Line<'static>>,
    row: Json,
    /// Where its values were read.
    fields: Vec<Json>,
    /// The one that was asked for last, and how many selections are still to come from that: keys can be faster than these.
    at: Option<usize>,
    asked: usize,
    /// Bring the selected one into view.
    jump: bool,
    top: usize,
    seen: usize,
}

fn place(n: u64) -> String {
    format!("{}  {n:#x}", count(n))
}

/// Text over as many lines as it needs, the first after a word that names it.
pub fn wrap(name: &str, s: &str, width: usize, style: Style) -> Vec<Line<'static>> {
    let left = if name.is_empty() { 0 } else { 14 };
    let room = width.saturating_sub(left).max(8);
    let mut out = Vec::new();
    for part in s.split('\n') {
        let mut line = String::new();
        let mut used = 0;
        let part = text(part);
        for c in part.chars() {
            let w = Span::raw(c.to_string()).width();
            if used + w > room {
                // Between two words, if there is such a place not too far back.
                let rest = match line.rfind(' ').filter(|i| *i > room / 2 && c != ' ') {
                    Some(i) => line.split_off(i + 1),
                    None => String::new(),
                };
                out.push(std::mem::replace(&mut line, rest));
                used = Span::raw(line.as_str()).width();
            }
            line.push(c);
            used += w;
        }
        out.push(line);
    }
    let first = text(name);
    out.into_iter().enumerate().map(|(i, l)| Line::from(vec![Span::styled(format!("{:<w$}{}", if i == 0 { first.as_str() } else { "" }, if left > 0 { " " } else { "" }, w = left.saturating_sub(1)), DIM), Span::styled(l, style)])).collect()
}

impl View for Details {
    fn help(&self) -> &'static str {
        "Up and Down scroll · y copy the path for pparse get · s save the bytes · f and F: the bytes that a value was read from, one after the other"
    }
    fn begin(&mut self, _c: &mut Ctx, _a: &Json) {}
    fn selected(&mut self, c: &mut Ctx) {
        self.jump = true;
        // With one of its values selected it stays the same.
        if c.selection["link"] != "field" || self.row["row"]["node"] != c.selection["node"] {
            self.top = 0;
            self.row = Json::Null;
            self.fields.clear();
            self.asked = 0;
        }
        let i = if c.selection["link"] == "field" { c.selection["field"]["i"].as_u64().map(|i| i as usize) } else { None };
        // Each key that was asked for comes back as a selection; one that nobody asked for here is from another view.
        if self.asked == 0 || i == self.at {
            (self.at, self.asked) = (i, 0);
        } else {
            self.asked -= 1;
        }
        if c.selection["node"].is_null() {
            self.lines = Vec::new();
        } else {
            c.ask("node", json!({"node": c.selection["node"], "count": c.selection["count"]}));
        }
    }
    fn told(&mut self, c: &mut Ctx, t: &Json) {
        if t["tell"] == "changed" && t["row"]["node"] == c.selection["node"] {
            c.ask("node", json!({"node": c.selection["node"], "count": c.selection["count"]}));
        }
    }
    fn answer(&mut self, c: &mut Ctx, q: &Json, a: Answer) {
        match (q["ask"].as_str().unwrap_or(""), a) {
            ("node", _) if q["count"] != c.selection["count"] => {}
            ("node", Ok((d, _))) => {
                self.row = d;
                self.lines.clear();
                c.ask("fields", json!({"node": self.row["row"]["node"], "count": c.selection["count"]}));
            }
            ("fields", _) if q["count"] != c.selection["count"] => {}
            ("fields", Ok((f, _))) => {
                self.fields = list(&f["fields"]).to_vec();
                self.lines.clear();
            }
            ("address", Ok((p, _))) => {
                let p = p["path"].as_str().unwrap_or("").to_string();
                c.say(format!("Copied: {}", text(&p)));
                c.copy = Some(p);
            }
            (_, Err(e)) => c.fail(&e),
            _ => {}
        }
    }
    fn entered(&mut self, c: &mut Ctx, what: &str, s: String) {
        if what == "save" {
            let t = list(&c.selection["trail"]).last().cloned().unwrap_or_default();
            c.save(&s, &t["layer"], &t["range"]);
        } else {
            tree::the_file(c, &s);
        }
    }
    fn key(&mut self, c: &mut Ctx, k: KeyEvent) {
        let t = list(&c.selection["trail"]).last().cloned().unwrap_or_default();
        match k.code {
            KeyCode::Up | KeyCode::Char('k') => self.top = self.top.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => self.top += 1,
            KeyCode::PageUp => self.top = self.top.saturating_sub(self.seen),
            KeyCode::PageDown => self.top += self.seen,
            KeyCode::Home => self.top = 0,
            KeyCode::Char(x @ ('f' | 'F')) if self.row.is_object() => {
                let n = self.fields.len();
                if n == 0 {
                    c.say("This parser doesn't say where it read the values");
                    return;
                }
                let i = match (self.at, x) {
                    (None, 'f') => 0,
                    (None, _) => n - 1,
                    (Some(i), 'f') => (i + 1) % n,
                    (Some(i), _) => (i + n - 1) % n,
                };
                self.at = Some(i);
                self.asked += 1;
                c.ask("select", json!({"node": self.row["row"]["node"], "field": i}));
            }
            KeyCode::Char('y') if self.row.is_object() => c.ask("address", json!({"node": self.row["row"]["node"]})),
            KeyCode::Char('s') if num(&t["range"][1]) > 0 => {
                // A name out of the file is no path.
                let name: String = self.row["row"]["name"].as_str().unwrap_or("").chars().take(60).map(|x| if x.is_alphanumeric() || "._-".contains(x) { x } else { '_' }).collect();
                let name = if name.trim_matches(['.', '_']).is_empty() { "bytes.bin".into() } else { name.trim_start_matches('.').to_string() };
                c.write("save", &format!("Save {} of L{} into", size(num(&t["range"][1])), num(&t["depth"])), &name);
            }
            _ => {}
        }
    }
    fn mouse(&mut self, _c: &mut Ctx, m: MouseEvent, _at: Position) {
        match m.kind {
            event::MouseEventKind::ScrollDown => self.top += 3,
            event::MouseEventKind::ScrollUp => self.top = self.top.saturating_sub(3),
            _ => {}
        }
    }
    fn draw(&mut self, c: &mut Ctx, area: Rect, b: &mut Buffer) {
        let width = area.width as usize;
        let mut l = Vec::new();
        let mut chosen = None;
        let t = list(&c.selection["trail"]).last().cloned().unwrap_or_default();
        if c.selection["link"] == "range" || c.selection["node"].is_null() {
            l.push(Line::from(vec![chip(&t["depth"]), Span::raw(format!(" {} at {}", size(num(&t["range"][1])), place(num(&t["range"][0]))))]));
            l.push(Line::styled(if c.selection["node"].is_null() { "No node has these bytes." } else { "The node around them:" }, DIM));
        }
        let d = &self.row;
        if d.is_object() {
            let row = &d["row"];
            l.push(Line::from(vec![chip(&row["depth"]), Span::raw(" "), Span::styled(str_of(&row["name"]), BOLD)]));
            if let Some(e) = row["error"].as_str() {
                l.extend(wrap("", e, width, BAD));
            }
            if !self.fields.is_empty() {
                l.push(Line::styled(format!("read from {} places: f, F", self.fields.len()), DIM));
            }
            let mut add = |k: &str, v: &str, st: Style| l.extend(wrap(k, v, width, st));
            for n in list(&d["nodes"]) {
                for f in list(&n["fields"]).iter().take(500) {
                    add(f[0].as_str().unwrap_or(""), f[1].as_str().unwrap_or(""), Style::new());
                }
                add("kind", n["kind"].as_str().unwrap_or(""), Style::new());
                add("parser", &list(&n["parser"]).iter().map(str_of).collect::<Vec<_>>().join(" "), Style::new());
                if n["range"].is_array() {
                    add("bytes", &format!("{} at {}", size(num(&n["range"][1])), place(num(&n["range"][0]))), Style::new());
                }
                if n["failed"] == true || n["cut"] == true {
                    add("state", if n["cut"] == true { "cut off" } else { "could not be read" }, BAD);
                }
                for e in list(&n["errors"]) {
                    add("error", e.as_str().unwrap_or(""), BAD);
                }
                add("", "", Style::new());
            }
            if row["range"].is_array() {
                add("", "Where it starts", BOLD);
                add(&format!("in L{}", num(&row["depth"])), &place(num(&row["range"][0])), Style::new());
                for s in list(&d["starts"]) {
                    add(&format!("in {}", s[0].as_str().unwrap_or("")), &place(num(&s[1])), Style::new());
                }
            } else {
                add("", "This node has no bytes of its own.", DIM);
            }
            if !self.fields.is_empty() {
                add("", "", Style::new());
                add("", "Where it was read", BOLD);
            }
            let on = if c.selection["link"] == "field" { c.selection["field"]["i"].clone() } else { Json::Null };
            for f in &self.fields {
                let style = if f["i"] == on { Style::new().reversed() } else if f["path"].is_null() { DIM } else { Style::new() };
                if f["i"] == on {
                    chosen = Some(l.len());
                }
                l.extend(wrap("", &format!("{}: {} at {}", str_of(&f["name"]), size(num(&f["range"][1])), place(num(&f["range"][0]))), width, style));
            }
        }
        self.jump |= self.seen != area.height as usize;
        self.seen = area.height as usize;
        if let Some(i) = chosen.filter(|_| std::mem::take(&mut self.jump)) {
            if i < self.top || i >= self.top + self.seen {
                self.top = i.saturating_sub(self.seen / 2);
            }
        }
        self.top = self.top.min(l.len().saturating_sub(self.seen));
        self.lines = l;
        put(b, area, self.lines[self.top..].to_vec());
    }
}
