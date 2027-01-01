use super::*;
use std::collections::{BTreeMap, HashSet, VecDeque};

const PAGE: u64 = 200;

/// A row that is there. Children come in pages.
struct Item {
    row: Json,
    parent: Option<usize>,
    position: u64,
    level: usize,
    open: bool,
    total: u64,
    kids: BTreeMap<u64, usize>,
    /// Pages that were asked for: whether they have come.
    pages: HashMap<u64, bool>,
    /// Lines on the screen for this one and all under it.
    size: u64,
}

/// A row to go to by its positions. What is on the way is opened, one answer after the other.
struct Goal {
    path: Vec<u64>,
    /// Open it, too, or else make it the one with the cursor.
    open: bool,
    count: u64,
}

#[derive(Default)]
pub struct Tree {
    all: Vec<Item>,
    cursor: usize,
    top: u64,
    seen: u64,
    bar: Bar,
    goals: VecDeque<Goal>,
    back_to: Option<u64>,
    busy: HashSet<usize>,
    found: Vec<Json>,
    total: u64,
    closed: u64,
    now: i64,
    sought: String,
}

impl Tree {
    fn add(&mut self, row: Json, parent: Option<usize>, position: u64) -> usize {
        let level = parent.map_or(0, |p| self.all[p].level + 1);
        self.all.push(Item { row, parent, position, level, open: false, total: 0, kids: BTreeMap::new(), pages: HashMap::new(), size: 1 });
        self.all.len() - 1
    }

    fn grow(&mut self, i: usize, by: i64) {
        self.all[i].size = self.all[i].size.saturating_add_signed(by);
        let mut p = self.all[i].parent;
        while let Some(x) = p.filter(|x| self.all[*x].open) {
            self.all[x].size = self.all[x].size.saturating_add_signed(by);
            p = self.all[x].parent;
        }
    }

    /// The item in a line, or the parent and position of one that has not come yet.
    fn at(&self, mut line: u64) -> Result<usize, (usize, u64)> {
        let mut i = 0;
        loop {
            if line == 0 {
                return Ok(i);
            }
            line -= 1;
            let (mut position, mut before, mut inside) = (line, 0, None);
            for (p, k) in &self.all[i].kids {
                let size = self.all[*k].size;
                if size < 2 {
                    continue;
                }
                let start = p + before;
                if line < start {
                    break;
                }
                if line < start + size {
                    inside = Some((*k, line - start));
                    break;
                }
                before += size - 1;
                position = line - before;
            }
            match inside {
                Some((k, rest)) => (i, line) = (k, rest),
                None => return self.all[i].kids.get(&position).copied().ok_or((i, position)),
            }
        }
    }

    fn line_of(&self, mut i: usize) -> u64 {
        let mut line = 0;
        while let Some(p) = self.all[i].parent {
            let me = self.all[i].position;
            line += 1 + me + self.all[p].kids.range(..me).map(|(_, k)| self.all[*k].size - 1).sum::<u64>();
            i = p;
        }
        line
    }

    fn fetch(&mut self, c: &mut Ctx, i: usize, position: u64) {
        let start = position / PAGE * PAGE;
        if let std::collections::hash_map::Entry::Vacant(e) = self.all[i].pages.entry(start) {
            e.insert(false);
            let node = &self.all[i].row["node"];
            c.ask("rows", json!({"node": node, "start": start, "count": PAGE, "item": i}));
        }
    }

    fn unfold(&mut self, c: &mut Ctx, i: usize) {
        if self.all[i].open || self.busy.contains(&i) {
            return;
        }
        if self.all[i].row["state"] == "closed" {
            self.busy.insert(i);
            c.ask("load", json!({"node": self.all[i].row["node"], "item": i}));
            return;
        }
        let total = num(&self.all[i].row["children"]);
        if total == 0 {
            return;
        }
        let under: u64 = self.all[i].kids.values().map(|k| self.all[*k].size - 1).sum();
        self.all[i].open = true;
        self.all[i].total = total;
        self.grow(i, (total + under) as i64);
        self.fetch(c, i, 0);
        self.keep(c);
    }

    fn fold(&mut self, c: &mut Ctx, i: usize) {
        if !self.all[i].open {
            return;
        }
        self.grow(i, 1 - self.all[i].size as i64);
        self.all[i].open = false;
        let mut p = Some(self.cursor);
        while let Some(x) = p {
            if x == i {
                self.cursor = i;
            }
            p = self.all[x].parent;
        }
        self.keep(c);
    }

    /// What is open, by position, for the next tree view in a terminal: this pane can be killed.
    fn keep(&self, c: &mut Ctx) {
        if c.attached["all"] == true || !self.goals.is_empty() {
            return;
        }
        let mut open: Vec<Vec<u64>> = Vec::new();
        let mut todo = vec![(0, vec![])];
        while let Some((i, path)) = todo.pop().filter(|_| open.len() < 300) {
            if self.all[i].open {
                todo.extend(self.all[i].kids.iter().rev().filter(|(_, k)| self.all[**k].open).map(|(p, k)| (*k, [&path[..], &[*p]].concat())));
                open.push(path);
            }
        }
        c.ask("keep", json!({"data": {"open": open, "top": self.top}}));
    }

    /// Go on towards the goals, as far as what has come allows.
    fn advance(&mut self, c: &mut Ctx) {
        'goals: while let Some(g) = self.goals.front() {
            if !g.open && g.count != num(&c.selection["count"]) {
                self.goals.pop_front();
                continue;
            }
            let (path, open) = (g.path.clone(), g.open);
            let mut i = 0;
            for (n, p) in path.iter().map(Some).chain([None]).enumerate() {
                if (n < path.len() || open) && !self.all[i].open {
                    self.unfold(c, i);
                    if self.busy.contains(&i) {
                        return;
                    }
                }
                let Some(p) = p else { break };
                match self.all[i].kids.get(p) {
                    Some(k) => i = *k,
                    None if self.all[i].open && *p < self.all[i].total && self.all[i].pages.get(&(p / PAGE * PAGE)) != Some(&true) => {
                        self.fetch(c, i, *p);
                        return;
                    }
                    // Not there: the parse is another one than when this was kept, or it could not be opened.
                    None => {
                        self.goals.pop_front();
                        continue 'goals;
                    }
                }
            }
            self.goals.pop_front();
            if !open {
                self.cursor = i;
                self.top = show(self.top, self.line_of(i), self.seen, 3);
            }
            if !self.goals.iter().any(|g| g.open) {
                if let Some(t) = self.back_to.take() {
                    self.top = t;
                }
                self.keep(c);
            }
        }
    }

    fn choose(&mut self, c: &mut Ctx, i: usize) {
        self.cursor = i;
        self.top = show(self.top, self.line_of(i), self.seen, 0);
        c.ask("select", json!({"node": self.all[i].row["node"]}));
    }

    fn go(&mut self, c: &mut Ctx, line: u64) {
        match self.at(line.min(self.all[0].size - 1)) {
            Ok(i) => self.choose(c, i),
            // It comes soon; then the key works.
            Err((i, p)) => {
                self.fetch(c, i, p);
                self.top = show(self.top, line, self.seen, 0);
            }
        }
    }

    fn visit(&mut self, c: &mut Ctx, to: i64) {
        if self.found.is_empty() {
            return;
        }
        self.now = to.rem_euclid(self.found.len() as i64);
        c.ask("select", json!({"node": self.found[self.now as usize], "follow": true}));
        self.says(c);
    }

    fn says(&self, c: &mut Ctx) {
        let mut s = match self.total {
            0 => "No match".to_string(),
            t => format!("{} of {} (n next, p before)", count(self.now as u64 + 1), count(t)),
        };
        if self.closed > 0 {
            s += &format!(" · {} closed not searched: o opens and searches", count(self.closed));
        }
        c.say(s);
    }
}

impl View for Tree {
    fn help(&self) -> &'static str {
        "arrows · Enter opens · / find, n next, p before · a all nodes · Ctrl+L address · y copy address"
    }

    fn begin(&mut self, c: &mut Ctx, a: &Json) {
        *self = Tree { seen: self.seen, ..Tree::default() };
        self.add(a["root"].clone(), None, 0);
        let kept = if a["all"] == true { &Json::Null } else { &a["kept"] };
        for p in list(&kept["open"]) {
            self.goals.push_back(Goal { path: list(p).iter().map(num).collect(), open: true, count: 0 });
        }
        if self.goals.is_empty() {
            // The file, and what is in it if that is one thing.
            self.goals.push_back(Goal { path: vec![], open: true, count: 0 });
            if num(&a["root"]["children"]) == 1 {
                self.goals.push_back(Goal { path: vec![0], open: true, count: 0 });
            }
        } else {
            self.back_to = Some(num(&kept["top"]));
        }
        if let Some(why) = a["unidentified"].as_str() {
            c.say(format!("Shown as plain bytes: {}.", text(why)));
        }
        self.advance(c);
    }

    fn selected(&mut self, c: &mut Ctx) {
        let s = c.selection.clone();
        if s["node"].is_null() || (c.mine(&s) && self.all[self.cursor].row["node"] == s["node"]) {
            return;
        }
        c.ask("path", json!({"node": s["node"], "count": s["count"]}));
    }

    fn told(&mut self, c: &mut Ctx, t: &Json) {
        if t["tell"] == "changed" {
            for i in self.all.iter_mut().filter(|i| i.row["node"] == t["row"]["node"]) {
                i.row = t["row"].clone();
            }
            self.advance(c);
        }
    }

    fn answer(&mut self, c: &mut Ctx, q: &Json, a: Answer) {
        let i = num(&q["item"]) as usize;
        match (q["ask"].as_str().unwrap_or(""), a) {
            // Of a tree that was there before.
            ("rows" | "load", _) if self.all.get(i).is_none_or(|x| x.row["node"] != q["node"]) => return,
            ("locate", Ok((r, _))) => {
                if let Some(entry) = list(&r["path"]).last() {
                    c.ask("select", json!({"node": entry["row"], "follow": true}));
                }
            }
            ("rows", Ok((r, _))) => {
                let start = num(&q["start"]);
                for (n, row) in list(&r["rows"]).iter().enumerate() {
                    let p = start + n as u64;
                    if !self.all[i].kids.contains_key(&p) {
                        let k = self.add(row.clone(), Some(i), p);
                        self.all[i].kids.insert(p, k);
                    }
                }
                self.all[i].pages.insert(start, true);
                let (total, had) = (num(&r["total"]), self.all[i].total);
                if self.all[i].open && total != had {
                    self.grow(i, total as i64 - had as i64);
                    self.all[i].total = total;
                }
            }
            ("rows", Err(_)) => {
                self.all[i].pages.remove(&num(&q["start"]));
                self.goals.clear();
            }
            ("load", a) => {
                self.busy.remove(&i);
                match a {
                    Ok((r, _)) => {
                        self.all[i].row = r["row"].clone();
                        // Somebody pressed a key for it, or a goal goes through it.
                        self.unfold(c, i);
                    }
                    Err(e) => {
                        self.all[i].row["error"] = json!(e);
                        self.goals.clear();
                    }
                }
            }
            ("path", Ok((r, _))) if num(&q["count"]) == num(&c.selection["count"]) => {
                self.goals.retain(|g| g.open);
                self.goals.push_back(Goal { path: list(&r["path"]).iter().skip(1).map(|r| num(&r["position"])).collect(), open: false, count: num(&q["count"]) });
            }
            ("find", Ok((r, _))) => {
                self.found = list(&r["found"]).to_vec();
                (self.total, self.closed) = (num(&r["total"]), num(&r["closed"]));
                self.visit(c, num(&r["before"]) as i64);
                self.says(c);
            }
            ("find" | "fold", Err(e)) => c.fail(&e),
            _ => {}
        }
        self.advance(c);
    }

    fn entered(&mut self, c: &mut Ctx, what: &str, s: String) {
        if what == "address" {
            c.ask("locate", json!({"unipath": s}));
        } else if what == "find" {
            self.found.clear();
            self.sought = s;
            if !self.sought.is_empty() {
                c.ask("find", json!({"text": self.sought}));
            }
        } else {
            the_file(c, &s);
        }
    }

    fn key(&mut self, c: &mut Ctx, k: KeyEvent) {
        let (i, line) = (self.cursor, self.line_of(self.cursor));
        match k.code {
            KeyCode::Char('l') if k.modifiers.contains(KeyModifiers::CONTROL) => {
                let address = str_of(&c.selection["address"]);
                c.write("address", "Unipath", &address);
            }
            KeyCode::Char('y') => c.copy = c.selection["address"].as_str().map(str::to_string),
            KeyCode::Down | KeyCode::Char('j') => self.go(c, line + 1),
            KeyCode::Up | KeyCode::Char('k') => self.go(c, line.saturating_sub(1)),
            KeyCode::PageDown => self.go(c, line + self.seen),
            KeyCode::PageUp => self.go(c, line.saturating_sub(self.seen)),
            KeyCode::Home => self.go(c, 0),
            KeyCode::End => self.go(c, u64::MAX),
            KeyCode::Right if self.all[i].open => self.go(c, line + 1),
            KeyCode::Right => self.unfold(c, i),
            KeyCode::Left if self.all[i].open => self.fold(c, i),
            KeyCode::Left => {
                if let Some(p) = self.all[i].parent {
                    self.choose(c, p);
                }
            }
            KeyCode::Enter | KeyCode::Char(' ') if self.all[i].open => self.fold(c, i),
            KeyCode::Enter | KeyCode::Char(' ') => self.unfold(c, i),
            KeyCode::Char('/') => c.write("find", "Find a name or value", ""),
            KeyCode::Char('n') if !self.found.is_empty() => self.visit(c, self.now + 1),
            KeyCode::Char('p') if !self.found.is_empty() => self.visit(c, self.now - 1),
            KeyCode::Char('n' | 'p') if !self.sought.is_empty() => c.ask("find", json!({"text": self.sought})),
            KeyCode::Char('o') if self.closed > 0 && !self.sought.is_empty() => c.ask("find", json!({"text": self.sought, "open": true})),
            KeyCode::Char('a') => c.ask("fold", json!({"all": c.attached["all"] != true})),
            _ => {}
        }
    }

    fn mouse(&mut self, c: &mut Ctx, m: MouseEvent, at: Position) {
        use event::{MouseButton, MouseEventKind::*};
        let last = self.all[0].size.saturating_sub(self.seen);
        if let Some(t) = self.bar.mouse(&m, at) {
            self.top = t;
            return;
        }
        match m.kind {
            ScrollDown => self.top = (self.top + 3).min(last),
            ScrollUp => self.top = self.top.saturating_sub(3),
            Down(MouseButton::Left) => {
                let Some(line) = u64::from(at.y).checked_sub(1 + u64::from(c.attached["about"].is_object())) else { return };
                let line = self.top + line;
                let Ok(i) = (if line < self.all[0].size { self.at(line) } else { return }) else { return };
                let turn = 4 + self.all[i].level * 2;
                if (turn..turn + 2).contains(&(at.x as usize)) {
                    if self.all[i].open { self.fold(c, i) } else { self.unfold(c, i) }
                } else {
                    self.choose(c, i);
                }
            }
            _ => {}
        }
    }

    fn draw(&mut self, c: &mut Ctx, area: Rect, b: &mut Buffer) {
        let mut lines = vec![Line::styled(str_of(&c.selection["address"]), Style::new().dim())];
        let about = &c.attached["about"];
        if about.is_object() {
            let mut s = match c.attached["away"] == true {
                true => format!("An export, without {} itself (f: give the file)", str_of(&about["name"])),
                false => "An export, with its file".to_string(),
            };
            if !list(&about["others"]).is_empty() {
                s += " · made with other parsers";
            }
            if num(&about["wrong"]) > 0 {
                s += &format!(" · {} damaged notes left out", num(&about["wrong"]));
            }
            lines.push(Line::styled(s, Style::new().reversed()));
        }
        self.seen = u64::from(area.height).saturating_sub(lines.len() as u64);
        self.top = self.top.min(self.all[0].size.saturating_sub(self.seen));
        self.bar.draw(area, lines.len() as u16, (self.top, self.seen, self.all[0].size), true, b);
        let area = beside_bar(area);
        for line in self.top..(self.top + self.seen).min(self.all[0].size) {
            let i = match self.at(line) {
                Ok(i) => i,
                Err((p, position)) => {
                    lines.push(Line::styled(format!("{}…", " ".repeat(6 + (self.all[p].level + 1) * 2)), DIM));
                    // While the bar is pulled, one after the other: not all that it goes past.
                    if self.bar.held.is_none() || !c.waits("rows") {
                        self.fetch(c, p, position);
                    }
                    continue;
                }
            };
            let (it, r) = (&self.all[i], &self.all[i].row);
            let turn = match (it.open, r["state"] == "closed" || num(&r["children"]) > 0) {
                (true, _) => "▾ ",
                (_, true) => "▸ ",
                _ => "  ",
            };
            let hit = self.found.contains(&r["node"]);
            let mut name = str_of(&r["name"]);
            if name.is_empty() {
                name = "(no name)".into();
            }
            let mut s = vec![chip(&r["depth"]), Span::raw(" "), Span::raw(" ".repeat((it.level * 2).min(200))), Span::raw(turn), Span::styled(name, if hit { BOLD.underlined() } else { BOLD })];
            let formats: Vec<String> = list(&r["formats"]).iter().map(str_of).collect();
            if !formats.is_empty() {
                s.push(Span::styled(format!(" {}", formats.join(" › ")), DIM));
            }
            let brief = str_of(&r["brief"]);
            if !brief.is_empty() {
                s.push(Span::raw(format!("  {brief}")));
            } else if num(&r["children"]) > 1 {
                s.push(Span::styled(format!(" {}", count(num(&r["children"]))), DIM));
            }
            if self.busy.contains(&i) {
                s.push(Span::styled(" reading… (Esc stops it)", DIM));
            } else if let Some(e) = r["error"].as_str() {
                s.push(Span::styled(format!(" {}", text(e)), BAD));
            } else if r["state"] == "failed" || r["state"] == "cut" {
                s.push(Span::styled(if r["state"] == "cut" { " cut off" } else { " could not be read" }, BAD));
            }
            for n in c.notes.iter().filter(|n| n["here"]["node"] == r["node"] && !r["node"].is_null()) {
                s.extend([Span::raw(" "), pin(n)]);
            }
            let line = Line::from(s);
            lines.push(match (c.selection["node"] == r["node"], i == self.cursor) {
                (true, _) => line.style(Style::new().reversed()),
                (_, true) => line.style(Style::new().underlined()),
                _ => line,
            });
        }
        put(b, area, lines);
    }
}

pub fn the_file(c: &mut Ctx, s: &str) {
    match path(s) {
        Ok(p) => c.ask("file", json!({"path": p})),
        Err(e) => c.fail(&e),
    }
}
