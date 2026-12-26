use super::*;

/// Somebody writes: the title, the text and the tags of a note.
struct Form {
    id: Json,
    fields: [Input; 3],
    at: usize,
}

#[derive(Default)]
pub struct Notes {
    at: usize,
    top: usize,
    sure: bool,
    /// Where an export goes, while it is asked what else goes into it.
    export: PathBuf,
    form: Option<Form>,
    /// Which note is in which line of the screen.
    lines: Vec<usize>,
}

const LABELS: [&str; 3] = ["Title", "Text", "Tags"];

impl Notes {
    fn go(&mut self, c: &Ctx, by: isize) {
        self.at = self.at.saturating_add_signed(by).min(c.notes.len().saturating_sub(1));
    }
}

impl View for Notes {
    fn help(&self) -> &'static str {
        "Enter goes there · e edit · d delete · x export"
    }
    fn begin(&mut self, _c: &mut Ctx, _a: &Json) {}
    fn selected(&mut self, _c: &mut Ctx) {}
    fn told(&mut self, c: &mut Ctx, _t: &Json) {
        self.go(c, 0);
        self.sure = false;
    }
    fn answer(&mut self, c: &mut Ctx, q: &Json, a: Answer) {
        match (q["ask"].as_str().unwrap_or(""), a) {
            ("export", Ok((r, _))) => c.say(format!("Exported with {} notes and {}", num(&r["notes"]), if q["bytes"] == true { size(num(&r["bytes"])) } else { "no bytes".into() })),
            (_, Err(e)) => c.fail(&e),
            _ => {}
        }
    }
    fn writes(&self) -> bool {
        self.form.is_some()
    }
    fn entered(&mut self, c: &mut Ctx, what: &str, s: String) {
        match what {
            "export" => match new_file(&s) {
                Ok(p) => {
                    c.write("bytes", "Put the bytes that were looked at into it, too? y or n", "n");
                    self.export = p;
                }
                Err(e) => c.fail(&e),
            },
            "bytes" => {
                let bytes = s.trim().eq_ignore_ascii_case("y") || s.trim().eq_ignore_ascii_case("yes");
                c.ask("export", json!({"path": self.export, "hash": true, "bytes": bytes}));
            }
            _ => tree::the_file(c, &s),
        }
    }
    fn key(&mut self, c: &mut Ctx, k: KeyEvent) {
        if let Some(f) = &mut self.form {
            let control = k.modifiers.contains(KeyModifiers::CONTROL);
            match k.code {
                KeyCode::Esc => self.form = None,
                KeyCode::Tab | KeyCode::Down => f.at = (f.at + 1) % 3,
                KeyCode::BackTab | KeyCode::Up => f.at = (f.at + 2) % 3,
                KeyCode::Enter if f.at == 1 && !control => f.fields[1].put('\n'),
                KeyCode::Char('s') if control => self.done(c),
                KeyCode::Enter => self.done(c),
                _ => f.fields[f.at].key(k),
            }
            return;
        }
        let sure = std::mem::take(&mut self.sure);
        let id = c.notes.get(self.at).map_or(Json::Null, |n| n["id"].clone());
        match k.code {
            KeyCode::Up | KeyCode::Char('k') => self.go(c, -1),
            KeyCode::Down | KeyCode::Char('j') => self.go(c, 1),
            KeyCode::Home => self.at = 0,
            KeyCode::End => self.go(c, isize::MAX),
            KeyCode::Char('x') => {
                let name = str_of(&c.attached["file"]).replace('/', "_");
                c.write("export", "Export the parse and the notes into", &format!("{}.pparse-session", name.trim_end_matches(".pparse-session")));
            }
            _ if id.is_null() => {}
            KeyCode::Enter => c.ask("visit", json!({"note": id})),
            KeyCode::Char('d') if sure => c.ask("unnote", json!({"note": id})),
            KeyCode::Char('d') => {
                self.sure = true;
                c.say("d once more deletes the note");
            }
            KeyCode::Char('e') => {
                let n = &c.notes[self.at];
                let tags: Vec<&str> = list(&n["tags"]).iter().filter_map(Json::as_str).collect();
                let field = |k: &str| Input::new(n[k].as_str().unwrap_or(""));
                self.form = Some(Form { id, fields: [field("title"), field("text"), Input::new(&tags.join(", "))], at: 0 });
            }
            _ => {}
        }
    }
    fn mouse(&mut self, c: &mut Ctx, m: MouseEvent, at: Position) {
        match m.kind {
            _ if self.form.is_some() => {}
            event::MouseEventKind::ScrollDown => self.go(c, 1),
            event::MouseEventKind::ScrollUp => self.go(c, -1),
            event::MouseEventKind::Down(event::MouseButton::Left) => {
                if let Some(i) = self.lines.get(at.y as usize).copied().filter(|i| *i < c.notes.len()) {
                    // Once chooses it, once more goes there.
                    if i == self.at {
                        c.ask("visit", json!({"note": c.notes[i]["id"]}));
                    }
                    self.at = i;
                }
            }
            _ => {}
        }
    }
    fn draw(&mut self, c: &mut Ctx, area: Rect, b: &mut Buffer) {
        let width = area.width as usize;
        self.lines.clear();
        if let Some(f) = &self.form {
            let mut l = vec![Line::styled("Tab: next field · Enter: save · Esc: leave it as it was", DIM)];
            for (i, field) in f.fields.iter().enumerate() {
                l.push(Line::styled(if i == 1 { format!("{} (Ctrl+S: save)", LABELS[i]) } else if i == 2 { format!("{}, with commas between", LABELS[i]) } else { LABELS[i].into() }, if i == f.at { BOLD.underlined() } else { DIM }));
                if i == f.at {
                    // The place can be in any line of it, and what is before it has to be seen.
                    let (mut start, mut part) = (0, Vec::new());
                    for line in field.text.split(|x| *x == '\n') {
                        for (n, piece) in line.chunks(width.max(9) - 1).chain(line.is_empty().then_some(&[][..])).enumerate() {
                            let from = start + n * (width.max(9) - 1);
                            let here = field.at >= from && (field.at < from + piece.len() || (field.at == start + line.len() && from + piece.len() == start + line.len()));
                            part.push((here, if here { Line::from(Input { text: piece.to_vec(), at: field.at - from }.spans()) } else { Line::raw(text(&piece.iter().collect::<String>())) }));
                        }
                        start += line.len() + 1;
                    }
                    let room = (area.height as usize).saturating_sub(5).max(1);
                    let at = part.iter().position(|p| p.0).unwrap_or(0);
                    l.extend(part.into_iter().map(|p| p.1).skip((at + 1).saturating_sub(room)).take(room));
                } else {
                    l.extend(details::wrap("", &field.get(), width, Style::new()).into_iter().take(3));
                }
            }
            put(b, area, l);
            return;
        }
        let mut l: Vec<(usize, Line)> = Vec::new();
        for (i, n) in c.notes.iter().enumerate() {
            let x = &n["context"];
            let mut name = str_of(&n["title"]);
            if name.is_empty() {
                name = format!("{} {}", str_of(&x["name"]), str_of(&x["brief"])).trim().to_string();
            }
            let head = Line::from(vec![pin(n), Span::raw(" "), Span::styled(name, BOLD)]);
            l.push((i, if i == self.at { head.style(Style::new().reversed()) } else { head }));
            let (trail, active) = (list(&n["anchor"]["trail"]), num(&n["anchor"]["active"]) as usize);
            let r = &trail.get(active).unwrap_or(&Json::Null)["range"];
            let side = if active + 1 < trail.len() { " · encoded side" } else if n["anchor"]["link"] == "range" { " · marked bytes" } else { "" };
            l.push((i, Line::from(vec![Span::raw("    "), chip(&json!(active)), Span::raw(format!(" {} at {}{side}", size(num(&r[1])), count(num(&r[0]))))])));
            if let Some(text) = n["text"].as_str().filter(|t| !t.is_empty()) {
                l.extend(details::wrap("", text, width, Style::new()).into_iter().take(if i == self.at { 200 } else { 3 }).map(|x| (i, x)));
            }
            let tags: Vec<String> = list(&n["tags"]).iter().map(|t| format!("#{}", str_of(t))).collect();
            if !tags.is_empty() {
                l.push((i, Line::styled(tags.join(" "), DIM)));
            }
            if n["state"] == "changed" {
                l.push((i, Line::styled("Something else is there now than when this was made.", BAD)));
            }
        }
        if l.is_empty() {
            l = details::wrap("", "No notes yet. Select something and press N in any view.", width, DIM).into_iter().map(|x| (0, x)).collect();
        }
        // All of the chosen note, or its beginning if it is longer than the view.
        let height = area.height as usize;
        let from = l.iter().position(|x| x.0 == self.at).unwrap_or(0);
        let to = l.iter().rposition(|x| x.0 == self.at).unwrap_or(0) + 1;
        self.top = self.top.max(to.saturating_sub(height)).min(from).min(l.len().saturating_sub(1));
        self.lines = l[self.top..].iter().map(|x| x.0).collect();
        put(b, area, l.drain(self.top..).map(|x| x.1).collect());
    }
}

impl Notes {
    fn done(&mut self, c: &mut Ctx) {
        let Some(f) = self.form.take() else { return };
        let [title, body, tags] = f.fields.map(|x| x.get());
        let tags: Vec<&str> = tags.split(',').map(str::trim).filter(|t| !t.is_empty()).collect();
        c.ask("note", json!({"note": f.id, "title": title.trim(), "text": body, "tags": tags}));
    }
}
