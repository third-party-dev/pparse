use super::*;
use std::collections::{BTreeMap, VecDeque};

#[derive(Default, Clone)]
struct Item {
    entry: Json,
    parent: Option<usize>,
    children: BTreeMap<u64, usize>,
    total: u64,
    open: bool,
}

/// Loaded pages of the Explorer, with independent expansion for each appearance.
pub struct Explorer {
    items: Vec<Item>,
    visible: Vec<(usize, usize)>,
    cursor: usize,
    fold: usize,
    goal: VecDeque<(Json, u64)>,
    goal_parent: usize,
    found: Vec<Json>,
    found_at: usize,
}

impl Default for Explorer {
    fn default() -> Self {
        Self { items: vec![Item { open: true, ..Item::default() }], visible: Vec::new(),
            cursor: 0, fold: 0, goal: VecDeque::new(), goal_parent: 0,
            found: Vec::new(), found_at: 0 }
    }
}

const FOLDS: [&str; 5] = ["auto", "/", ".", "both", "none"];

impl Explorer {
    fn flatten(&mut self) {
        fn visit(items: &[Item], at: usize, depth: usize, output: &mut Vec<(usize, usize)>) {
            for child in items[at].children.values() {
                output.push((*child, depth));
                if items[*child].open { visit(items, *child, depth + 1, output); }
            }
        }
        self.visible.clear();
        visit(&self.items, 0, 0, &mut self.visible);
        self.cursor = self.cursor.min(self.visible.len().saturating_sub(1));
    }

    fn compact(&mut self) {
        fn copy(old: &[Item], index: usize, parent: Option<usize>, new: &mut Vec<Item>) -> usize {
            let at = new.len();
            new.push(Item { parent, children: BTreeMap::new(), ..old[index].clone() });
            for (position, child) in &old[index].children {
                let child = copy(old, *child, Some(at), new);
                new[at].children.insert(*position, child);
            }
            at
        }
        let mut items = Vec::new();
        copy(&self.items, 0, None, &mut items);
        self.items = items;
        self.goal.clear();
        self.goal_parent = 0;
        self.flatten();
    }

    fn page(&self, c: &mut Ctx, item: usize, start: u64) {
        c.ask("explore", json!({"node": self.items[item].entry["id"], "item": item,
            "start": start, "count": 200, "fold": FOLDS[self.fold]}));
    }

    fn expand(&mut self, c: &mut Ctx, item: usize) {
        if self.items[item].open { return; }
        self.items[item].open = true;
        if self.items[item].children.is_empty() {
            let entry = &self.items[item].entry;
            if entry["kind"] != "fold" {
                c.ask("load", json!({"node": entry["row"], "item": item, "explorer": entry["id"]}));
            } else { self.page(c, item, 0); }
        }
        self.flatten();
    }

    fn choose(&self, c: &mut Ctx) {
        if let Some((item, _)) = self.visible.get(self.cursor) {
            let entry = &self.items[*item].entry;
            if !matches!(entry["kind"].as_str(), Some("fold" | "node-tree")) {
                c.ask("select", json!({"node": entry["row"]}));
            }
        }
    }

    fn advance(&mut self, c: &mut Ctx) {
        while let Some((id, position)) = self.goal.front() {
            let parent = self.goal_parent;
            let Some(child) = self.items[parent].children.get(position).copied() else {
                self.page(c, parent, position / 200 * 200);
                return;
            };
            if self.items[child].entry["id"] != *id { self.goal.clear(); return; }
            self.goal.pop_front();
            self.goal_parent = child;
            if !self.goal.is_empty() { self.expand(c, child); }
            self.flatten();
            if let Some(at) = self.visible.iter().position(|(item, _)| *item == child) { self.cursor = at; }
        }
    }
}

impl View for Explorer {
    fn help(&self) -> &'static str {
        "arrows move/open · Enter fold/open · Backspace up · m more · o prefix object · f fold mode · Ctrl+L address · y copy · Ctrl+F find · n/p next/previous"
    }

    fn begin(&mut self, c: &mut Ctx, _: &Json) {
        *self = Self::default();
        self.page(c, 0, 0);
    }

    fn selected(&mut self, c: &mut Ctx) {
        if c.mine(&c.selection) { return; }
        let same = self.visible.get(self.cursor).is_some_and(|(item, _)| self.items[*item].entry["row"] == c.selection["node"]);
        if !same && !c.selection["node"].is_null() {
            c.ask("locate", json!({"node": c.selection["node"], "fold": FOLDS[self.fold]}));
        }
    }

    fn answer(&mut self, c: &mut Ctx, q: &Json, answer: Answer) {
        let Ok((answer, _)) = answer else { self.goal.clear(); return };
        let item = num(&q["item"]) as usize;
        match q["ask"].as_str() {
            Some("explore") if q["fold"] == FOLDS[self.fold] && self.items.get(item).is_some_and(|item| item.entry["id"] == q["node"]) => {
                let start = num(&q["start"]);
                for (offset, entry) in list(&answer["entries"]).iter().enumerate() {
                    let position = start + offset as u64;
                    if let Some(child) = self.items[item].children.get(&position).copied() {
                        self.items[child].entry = entry.clone();
                    } else {
                        let child = self.items.len();
                        self.items.push(Item { entry: entry.clone(), parent: Some(item), ..Item::default() });
                        self.items[item].children.insert(position, child);
                    }
                }
                self.items[item].total = num(&answer["total"]);
                if answer["partial"] == true { c.say("Showing names flat for this large namespace."); }
                self.flatten();
                self.advance(c);
            }
            Some("load") if self.items.get(item).is_some_and(|item| item.entry["id"] == q["explorer"]) => self.page(c, item, 0),
            Some("locate") if q["fold"] == FOLDS[self.fold] => {
                self.goal = list(&answer["path"]).iter().zip(list(&answer["positions"]))
                    .map(|(entry, position)| (entry["id"].clone(), num(position))).collect();
                self.goal_parent = 0;
                self.advance(c);
                if !q["unipath"].is_null() || q["visit"] == true {
                    if let Some(last) = list(&answer["path"]).last() { c.ask("select", json!({"node": last["row"]})); }
                }
            }
            Some("find") => {
                self.found = list(&answer["found"]).to_vec();
                self.found_at = 0;
                if let Some(node) = self.found.first() {
                    c.ask("locate", json!({"node": node, "fold": FOLDS[self.fold], "visit": true}));
                } else { c.say("No match"); }
            }
            _ => {}
        }
    }

    fn key(&mut self, c: &mut Ctx, key: KeyEvent) {
        let item = self.visible.get(self.cursor).map(|(item, _)| *item).unwrap_or(0);
        match key.code {
            KeyCode::Down => self.cursor = (self.cursor + 1).min(self.visible.len().saturating_sub(1)),
            KeyCode::Up => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.visible.len().saturating_sub(1),
            KeyCode::Right => self.expand(c, item),
            KeyCode::Enter => {
                if self.items[item].open { self.items[item].open = false; self.flatten(); }
                else { self.expand(c, item); }
            }
            KeyCode::Left | KeyCode::Backspace => {
                if self.items[item].open { self.items[item].open = false; self.flatten(); }
                else if let Some(parent) = self.items[item].parent {
                    if let Some(at) = self.visible.iter().position(|(item, _)| *item == parent) { self.cursor = at; }
                }
            }
            KeyCode::Char('o') if num(&self.items[item].entry["objects"]) > 0 => {
                c.ask("select", json!({"node": self.items[item].entry["row"]}));
            }
            KeyCode::Char('m') => {
                let parent = if self.items[item].open { item } else { self.items[item].parent.unwrap_or(0) };
                let next = self.items[parent].children.keys().next_back().map_or(0, |last| last + 1);
                if next < self.items[parent].total { self.page(c, parent, next); }
            }
            KeyCode::Char('f') if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.fold = (self.fold + 1) % FOLDS.len();
                let mut scope = item;
                while scope != 0 && !matches!(self.items[scope].entry["kind"].as_str(), Some("mount" | "node-tree")) {
                    scope = self.items[scope].parent.unwrap_or(0);
                }
                if self.items[scope].entry["kind"] != "node-tree" {
                    self.items[scope].children.clear();
                    let id = self.items[scope].entry["id"].clone();
                    self.compact();
                    let scope = self.items.iter().position(|item| item.entry["id"] == id).unwrap_or(0);
                    self.page(c, scope, 0);
                }
                self.flatten();
            }
            KeyCode::Char('n' | 'p') if !self.found.is_empty() => {
                let by = if key.code == KeyCode::Char('n') { 1 } else { self.found.len() - 1 };
                self.found_at = (self.found_at + by) % self.found.len();
                c.ask("locate", json!({"node": self.found[self.found_at], "fold": FOLDS[self.fold], "visit": true}));
            }
            KeyCode::Char('l') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                let address = str_of(&c.selection["address"]);
                c.write("explorer-address", "Unipath", &address);
            }
            KeyCode::Char('f') if key.modifiers.contains(KeyModifiers::CONTROL) => c.write("explorer-find", "Find names", ""),
            KeyCode::Char('y') => c.copy = c.selection["address"].as_str().map(str::to_string),
            _ => return,
        }
        self.choose(c);
    }

    fn entered(&mut self, c: &mut Ctx, what: &str, text: String) {
        match what {
            "explorer-address" => c.ask("locate", json!({"unipath": text, "fold": FOLDS[self.fold]})),
            "explorer-find" => c.ask("find", json!({"text": text})),
            _ => {}
        }
    }

    fn draw(&mut self, c: &mut Ctx, area: Rect, buffer: &mut Buffer) {
        let header = format!("{}  Fold by {}", str_of(&c.selection["address"]), FOLDS[self.fold]);
        ratatui::widgets::Paragraph::new(header).render(Rect { height: 1, ..area }, buffer);
        let height = area.height.saturating_sub(1) as usize;
        let first = self.cursor.saturating_sub(height.saturating_sub(1));
        for (line, (item, depth)) in self.visible.iter().skip(first).take(height).enumerate() {
            let entry = &self.items[*item].entry;
            let raw = matches!(entry["kind"].as_str(), Some("node-tree" | "field"));
            let mut style = if raw { Style::new().italic() } else { Style::new() };
            if first + line == self.cursor { style = style.reversed(); }
            let occurrence = &entry["occurrence"];
            let badge = if occurrence.is_object() {
                format!(" [{}]{}", num(&occurrence["index"]), if occurrence["current"] == true { " (current)" } else { "" })
            } else { String::new() };
            let badge = if num(&entry["objects"]) > 0 { format!("{badge} o") } else { badge };
            let more = self.items[*item].children.len() < self.items[*item].total as usize;
            let label = format!("{}{} {}{}{}{}", "  ".repeat(*depth),
                if self.items[*item].open { "-" } else { "+" }, if raw { "| " } else { "" },
                str_of(&entry["name"]), badge, if more && self.items[*item].open { " (m: more)" } else { "" });
            ratatui::widgets::Paragraph::new(label).style(style).render(
                Rect { y: area.y + line as u16 + 1, height: 1, ..area }, buffer);
        }
    }
}
