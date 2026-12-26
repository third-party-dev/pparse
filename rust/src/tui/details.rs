use super::*;

#[derive(Default)]
pub struct Details {
    lines: Vec<Line<'static>>,
    row: Json,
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
        "Up and Down scroll · y copy the path for pparse get · s save the bytes"
    }
    fn begin(&mut self, _c: &mut Ctx, _a: &Json) {}
    fn selected(&mut self, c: &mut Ctx) {
        self.top = 0;
        self.row = Json::Null;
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
        }
        self.seen = area.height as usize;
        self.top = self.top.min(l.len().saturating_sub(self.seen));
        self.lines = l;
        put(b, area, self.lines[self.top..].to_vec());
    }
}
