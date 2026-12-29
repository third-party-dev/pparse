use super::*;

/// The layers from left to right, each with the frames around the selection.
#[derive(Default)]
pub struct Map {
    first: usize,
    /// What a click does: from and to which column, in which line (all if none), and the question.
    hits: Vec<(u16, u16, Option<u16>, &'static str, Json)>,
}

struct Box_ {
    title: Vec<Span<'static>>,
    inside: Vec<(Vec<Span<'static>>, Option<Json>)>,
    width: usize,
}

fn wide(s: &[Span]) -> usize {
    s.iter().map(Span::width).sum()
}

impl View for Map {
    fn help(&self) -> &'static str {
        "Left and Right along the layers"
    }
    fn begin(&mut self, _c: &mut Ctx, _a: &Json) {
        self.first = 0;
    }
    fn selected(&mut self, _c: &mut Ctx) {}
    fn entered(&mut self, c: &mut Ctx, _what: &str, s: String) {
        tree::the_file(c, &s);
    }
    fn key(&mut self, c: &mut Ctx, k: KeyEvent) {
        match k.code {
            KeyCode::Left | KeyCode::Char('h') => c.ask("step", json!({"by": -1})),
            KeyCode::Right | KeyCode::Char('l') => c.ask("step", json!({"by": 1})),
            KeyCode::Home => c.ask("step", json!({"to": 0})),
            KeyCode::End => c.ask("step", json!({"to": list(&c.selection["trail"]).len().saturating_sub(1)})),
            _ => {}
        }
    }
    fn mouse(&mut self, c: &mut Ctx, m: MouseEvent, at: Position) {
        if let event::MouseEventKind::Down(event::MouseButton::Left) = m.kind {
            if let Some((.., ask, q)) = self.hits.iter().find(|(a, b, y, ..)| (*a..*b).contains(&at.x) && y.is_none_or(|y| y == at.y)) {
                c.ask(ask, q.clone());
            }
        }
    }

    fn draw(&mut self, c: &mut Ctx, area: Rect, b: &mut Buffer) {
        self.hits.clear();
        let trail = list(&c.selection["trail"]);
        let active = num(&c.selection["active"]) as usize;
        let room = (area.width as usize).saturating_sub(8);
        let one = |i: usize, t: &Json| {
            let end = if t["end"].is_null() { "size not known yet".into() } else { size(num(&t["end"])) };
            let name = if i == 0 { str_of(&c.attached["file"]) } else { "decoded".into() };
            let mut title = vec![Span::raw(" "), chip(&t["depth"]), Span::styled(name.chars().take(40).collect::<String>(), BOLD), Span::raw(format!(" {end} "))];
            if i == active {
                title.push(Span::styled("shown ", Style::new().reversed()));
            }
            let frames = list(&t["frames"]);
            let mut inside: Vec<(Vec<Span>, Option<Json>)> = Vec::new();
            for (j, f) in frames.iter().enumerate() {
                let last = j + 1 == frames.len();
                let mut n: String = str_of(&f["name"]).chars().take(40).collect();
                if n.is_empty() {
                    n = "(no name)".into();
                }
                let st = match last {
                    true if i + 1 < trail.len() => Style::new().underlined().bold(),
                    true if c.selection["link"] == "frame" => Style::new().underlined(),
                    true if c.selection["link"] != "none" => Style::new().reversed(),
                    _ => Style::new(),
                };
                let mut s = vec![Span::raw(if j > 0 { " › " } else { "" }), Span::styled(n, st)];
                let whole = f["node"].is_array() && f["encoded"] != true;
                for x in c.notes.iter().filter(|x| x["here"]["layer"] == t["layer"] && x["here"]["range"] == f["range"] && if whole && x["here"]["node"].is_array() { x["here"]["node"] == f["node"] } else { last }) {
                    s.push(pin(x));
                }
                inside.push((s, whole.then(|| json!({"node": f["node"]}))));
            }
            // The frames at the end say the most.
            let mut cut = false;
            while inside.len() > 1 && inside.iter().map(|x| wide(&x.0)).sum::<usize>() + 1 > room {
                inside.remove(0);
                cut = true;
            }
            if cut {
                inside.insert(0, (vec![Span::raw("…")], None));
            }
            let width = inside.iter().map(|x| wide(&x.0)).sum::<usize>().max(wide(&title)).min(room) + 4;
            Box_ { title, inside, width }
        };
        let boxes: Vec<Box_> = trail.iter().enumerate().map(|(i, t)| one(i, t)).collect();
        let codec = |i: usize| -> String {
            let n = num(&trail[i]["inputs"]);
            let parts = if n > 1 { format!(" ({n} parts)") } else { String::new() };
            format!(" →{}{parts}→ ", trail[i]["codec"].as_str().map_or("?".into(), text))
        };
        let until = |from: usize, to: usize| (from..=to).map(|i| boxes[i].width + if i > from { codec(i).chars().count() } else { 0 }).sum::<usize>();
        // As few layers as possible go out of sight at the left, so that the shown one is seen.
        self.first = self.first.min(active);
        while self.first > 0 && until(self.first - 1, active) + 5 <= area.width as usize {
            self.first -= 1;
        }
        while self.first < active && until(self.first, active) + 9 > area.width as usize {
            self.first += 1;
        }
        if area.height < 3 {
            return;
        }
        let end = area.x + area.width;
        let mut x = area.x;
        let mut write = |x: u16, y: u16, s: &str, st: Style| -> u16 {
            if x >= end { x } else { b.set_stringn(x, area.y + y, s, (end - x) as usize, st).0 }
        };
        if self.first > 0 {
            x = write(x, 1, &format!("‹{} ", self.first), BOLD);
        }
        for (i, bx) in boxes.iter().enumerate().skip(self.first) {
            if x >= end {
                break;
            }
            if i > self.first {
                x = write(x, 1, &codec(i), DIM);
            }
            let st = if i == active { color(num(&trail[i]["depth"])).bold() } else { color(num(&trail[i]["depth"])).dim() };
            let sides = if i == active { ["╔", "═", "╗", "║", "╚", "╝"] } else { ["┌", "─", "┐", "│", "└", "┘"] };
            let line = sides[1].repeat(bx.width - 2);
            write(x, 0, &format!("{}{line}{}", sides[0], sides[2]), st);
            write(x, 2, &format!("{}{line}{}", sides[4], sides[5]), st);
            write(x, 1, sides[3], st);
            let mut at = x + 1;
            for s in &bx.title {
                at = write(at, 0, &s.content, s.style);
            }
            at = x + 2;
            for (spans, q) in &bx.inside {
                let from = at;
                for s in spans {
                    at = write(at, 1, &s.content, s.style);
                }
                if let Some(q) = q {
                    self.hits.push((from, at, Some(1), "select", q.clone()));
                }
            }
            let next = (x as usize + bx.width).min(u16::MAX as usize) as u16;
            write(next - 1, 1, sides[3], st);
            self.hits.push((x, next, None, "step", json!({"to": i})));
            x = next;
            if x >= end && i + 1 < boxes.len() {
                let more = format!(" {}›", boxes.len() - i - 1);
                write(end.saturating_sub(more.chars().count() as u16), 1, &more, BOLD);
            }
        }
        for h in &mut self.hits {
            (h.0, h.1) = (h.0 - area.x, h.1 - area.x);
        }
    }
}
