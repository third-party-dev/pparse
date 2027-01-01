//! The views in a terminal, one program for each, so that tmux (or the windows of the terminal) docks them. They ask the shared session
//! (`share.rs`) with the same messages as the web views, and show less: PLAN.md says what.

mod bytes;
mod details;
mod map;
mod notes;
mod layers;
mod overview;
mod tree;
mod explorer;

use crate::{base64, cli::Args, frames, share};
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseEvent};
use ratatui::crossterm::{cursor, execute};
use ratatui::prelude::*;
use serde_json::{Value as Json, json};
use std::collections::HashMap;
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

const VIEWS: [&str; 8] = ["explorer", "tree", "bytes", "map", "details", "notes", "overview", "layers"];

/// Text that came from the session, for a terminal: names are out of files that nobody has checked. No control characters, and none that
/// turn the direction of the text or are not seen.
fn text(s: &str) -> String {
    let hidden = |c: char| c.is_control() || matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}');
    s.chars().take(4000).map(|c| if hidden(c) { '·' } else { c }).collect()
}

fn str_of(v: &Json) -> String {
    text(v.as_str().unwrap_or(""))
}

/// Whole numbers beyond 2^53 are text.
fn num(v: &Json) -> u64 {
    v.as_u64().or_else(|| v.as_str()?.parse().ok()).unwrap_or(0)
}

fn list(v: &Json) -> &[Json] {
    v.as_array().map_or(&[], |a| a)
}

fn count(n: u64) -> String {
    let s = n.to_string();
    s.chars().enumerate().flat_map(|(i, c)| (i > 0 && (s.len() - i) % 3 == 0).then_some(',').into_iter().chain([c])).collect()
}

fn size(n: u64) -> String {
    if n == 1 { "1 byte".into() } else { format!("{} bytes", count(n)) }
}

fn color(depth: u64) -> Style {
    Style::new().fg([Color::Blue, Color::Yellow, Color::Magenta, Color::Cyan, Color::Green, Color::Red][depth as usize % 6])
}

fn chip(depth: &Json) -> Span<'static> {
    match depth.is_null() {
        true => Span::styled(" – ", Style::new().dim()),
        false => Span::styled(format!("L{:<2}", num(depth)), color(num(depth)).bold()),
    }
}

const DIM: Style = Style::new().add_modifier(Modifier::DIM);
const BOLD: Style = Style::new().add_modifier(Modifier::BOLD);
const BAD: Style = Style::new().fg(Color::Red);

fn pin(n: &Json) -> Span<'static> {
    Span::styled(format!("({})", num(&n["number"])), BAD.bold())
}

/// A line that somebody writes.
#[derive(Default)]
struct Input {
    text: Vec<char>,
    at: usize,
}

impl Input {
    fn new(s: &str) -> Input {
        let text: Vec<char> = s.chars().collect();
        Input { at: text.len(), text }
    }
    fn get(&self) -> String {
        self.text.iter().collect()
    }
    fn key(&mut self, k: KeyEvent) {
        match k.code {
            KeyCode::Char('u') if k.modifiers.contains(KeyModifiers::CONTROL) => *self = Input::default(),
            KeyCode::Char(c) if !k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => self.put(c),
            KeyCode::Backspace if self.at > 0 => {
                self.at -= 1;
                self.text.remove(self.at);
            }
            KeyCode::Delete if self.at < self.text.len() => drop(self.text.remove(self.at)),
            KeyCode::Left => self.at = self.at.saturating_sub(1),
            KeyCode::Right => self.at = (self.at + 1).min(self.text.len()),
            KeyCode::Home => self.at = 0,
            KeyCode::End => self.at = self.text.len(),
            _ => {}
        }
    }
    fn put(&mut self, c: char) {
        self.text.insert(self.at, c);
        self.at += 1;
    }
    /// The text with the place in it.
    fn spans(&self) -> Vec<Span<'static>> {
        let part = |a: &[char]| Span::raw(text(&a.iter().collect::<String>()));
        let under = self.text.get(self.at).map_or(" ".into(), |c| text(&c.to_string()));
        vec![part(&self.text[..self.at]), Span::styled(under, Style::new().reversed()), part(self.text.get(self.at + 1..).unwrap_or(&[]))]
    }
}

struct Prompt {
    what: &'static str,
    label: String,
    input: Input,
}

type Answer = Result<(Json, Vec<u8>), String>;

/// What all views have.
struct Ctx {
    out: Option<UnixStream>,
    next: u64,
    waiting: HashMap<u64, (Json, Instant)>,
    /// This program, so that a view knows its own selections.
    me: String,
    /// The kind of view: what it keeps is found again by the next one of its kind.
    kind: String,
    status: String,
    bad: bool,
    prompt: Option<Prompt>,
    selection: Json,
    notes: Vec<Json>,
    attached: Json,
    /// Whether it is drawn in a terminal that can be asked to copy.
    copy: Option<String>,
}

impl Ctx {
    /// Ask. The answer comes to `View::answer` with the question.
    fn ask(&mut self, ask: &str, mut q: Json) {
        q["ask"] = json!(ask);
        let id = self.next;
        self.next += 1;
        let mut sent = q.clone();
        sent["id"] = json!(id);
        sent["view"] = json!(if matches!(ask, "keep" | "attach") { &self.kind } else { &self.me });
        self.waiting.insert(id, (q, Instant::now()));
        self.send(&sent);
    }
    fn send(&mut self, q: &Json) {
        // A session that is gone is heard of by the thread that reads.
        if let Some(o) = &mut self.out {
            let _ = frames::write(o, &frames::json(q));
        }
    }
    fn waits(&self, ask: &str) -> bool {
        self.waiting.values().any(|(q, _)| q["ask"] == ask)
    }
    fn say(&mut self, s: impl Into<String>) {
        (self.status, self.bad) = (s.into(), false);
    }
    fn fail(&mut self, s: &str) {
        (self.status, self.bad) = (text(s), true);
    }
    fn write(&mut self, what: &'static str, label: &str, start: &str) {
        self.prompt = Some(Prompt { what, label: label.into(), input: Input::new(start) });
    }
    fn mine(&self, selection: &Json) -> bool {
        selection["by"] == json!(self.me)
    }
    fn stop(&self) -> &Json {
        &self.selection["trail"][num(&self.selection["active"]) as usize]
    }
    /// Save bytes of a layer into a file that is not there yet.
    fn save(&mut self, to: &str, layer: &Json, range: &Json) {
        match new_file(to) {
            Ok(p) => self.ask("save", json!({"path": p, "layer": layer, "range": range})),
            Err(e) => self.fail(&e),
        }
    }
}

/// A path that somebody wrote. The session has another folder than this program.
fn path(s: &str) -> Result<PathBuf, String> {
    let s = s.trim();
    if s.is_empty() {
        return Err("no name was given".into());
    }
    let p = match (s.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => PathBuf::from(s),
    };
    std::path::absolute(p).map_err(|e| e.to_string())
}

fn new_file(s: &str) -> Result<PathBuf, String> {
    let p = path(s)?;
    match p.symlink_metadata() {
        Ok(_) => Err(format!("{} is there already: choose another name", p.display())),
        Err(_) => Ok(p),
    }
}

trait View {
    /// The keys of this view, for the help.
    fn help(&self) -> &'static str;
    fn begin(&mut self, c: &mut Ctx, attached: &Json);
    fn selected(&mut self, c: &mut Ctx);
    fn answer(&mut self, _c: &mut Ctx, _q: &Json, _a: Answer) {}
    fn told(&mut self, _c: &mut Ctx, _t: &Json) {}
    fn key(&mut self, c: &mut Ctx, k: KeyEvent);
    /// Before all other keys: somebody writes in the view itself.
    fn writes(&self) -> bool {
        false
    }
    fn mouse(&mut self, _c: &mut Ctx, _m: MouseEvent, _at: Position) {}
    fn entered(&mut self, _c: &mut Ctx, _what: &str, _text: String) {}
    fn draw(&mut self, c: &mut Ctx, area: Rect, b: &mut Buffer);
}

enum Heard {
    Terminal(Event),
    Frame(u64, Json, Vec<u8>),
    Gone(u64),
}

const HELP: &str = "[ ] along the layers · N bookmark · Esc stop · q close · Q close all";

fn read(stream: UnixStream, connection: u64, to: Sender<Heard>) {
    std::thread::spawn(move || {
        let mut r = std::io::BufReader::new(stream);
        while let Ok(Some((kind, body))) = frames::read(&mut r) {
            let Some((json, data)) = frames::open(kind, &body) else { break };
            if to.send(Heard::Frame(connection, json, data.to_vec())).is_err() {
                return;
            }
        }
        let _ = to.send(Heard::Gone(connection));
    });
}

/// One view in this terminal.
pub fn view(a: &Args, name: &str, file: &Path) -> Result<(), String> {
    let mut view: Box<dyn View> = match name {
        "explorer" => Box::new(explorer::Explorer::default()),
        "tree" => Box::new(tree::Tree::default()),
        "bytes" => Box::new(bytes::Bytes::default()),
        "map" => Box::new(map::Map::default()),
        "details" => Box::new(details::Details::default()),
        "notes" => Box::new(notes::Notes::default()),
        "overview" => Box::new(overview::Overview::default()),
        "layers" => Box::new(layers::Layers::default()),
        _ => return Err(format!("no view {name}: there are {}", VIEWS.join(", "))),
    };
    if !std::io::IsTerminal::is_terminal(&std::io::stdout()) {
        return Err("a view needs a terminal".into());
    }
    let (to, from) = channel();
    let connect = |n: u64| -> Result<UnixStream, String> {
        let s = share::connect(&a.plugins, file, a.parser.as_deref())?;
        read(s.try_clone().map_err(|e| e.to_string())?, n, to.clone());
        Ok(s)
    };
    let first = connect(0)?;
    let mut c = Ctx {
        out: Some(first),
        next: 1,
        waiting: HashMap::new(),
        me: format!("tui-{name}-{}", std::process::id()),
        kind: format!("tui-{name}"),
        status: String::new(),
        bad: false,
        prompt: None,
        selection: Json::Null,
        notes: Vec::new(),
        attached: Json::Null,
        copy: None,
    };
    let mut terminal = ratatui::init();
    let _ = execute!(std::io::stdout(), event::EnableMouseCapture, event::EnableBracketedPaste);
    let keys = to.clone();
    std::thread::spawn(move || {
        while let Ok(e) = event::read() {
            if keys.send(Heard::Terminal(e)).is_err() {
                break;
            }
        }
    });
    let r = go(&mut terminal, &mut c, view.as_mut(), &from, &connect);
    let _ = execute!(std::io::stdout(), event::DisableMouseCapture, event::DisableBracketedPaste, cursor::Show);
    ratatui::restore();
    r
}

fn go(terminal: &mut ratatui::DefaultTerminal, c: &mut Ctx, view: &mut dyn View, from: &Receiver<Heard>, connect: &dyn Fn(u64) -> Result<UnixStream, String>) -> Result<(), String> {
    let mut connection = 0;
    let mut help = false;
    let mut area = Rect::default();
    c.ask("attach", json!({}));
    c.ask("notes", json!({}));
    loop {
        terminal
            .draw(|f| {
                let all = f.area();
                let width = all.width as usize;
                let foot = if let Some(p) = &c.prompt {
                    // The question gets lines of its own if both do not fit.
                    let apart = p.label.chars().count() + 24 > width;
                    let mut lines = if apart { details::wrap("", &p.label, width, BOLD) } else { Vec::new() };
                    let mut spans = if apart { Vec::new() } else { vec![Span::styled(format!("{}: ", p.label), BOLD)] };
                    // The end of what is written is what has to be seen.
                    let room = width.saturating_sub(spans.iter().map(Span::width).sum::<usize>() + 2);
                    let from = p.input.at.saturating_sub(room);
                    spans.extend(Input { text: p.input.text[from..].to_vec(), at: p.input.at - from }.spans());
                    lines.push(Line::from(spans));
                    lines
                } else if help {
                    details::wrap("", &format!("{} · {HELP}", view.help()), width, DIM)
                } else if !c.status.is_empty() {
                    details::wrap("", &c.status, width, if c.bad { BAD } else { Style::new() }).into_iter().take(4).collect()
                } else if c.waiting.values().any(|(q, since)| since.elapsed() > Duration::from_millis(400) && q["ask"] != "keep") {
                    vec![Line::styled(if c.attached.is_null() { "Reading the file… (Esc stops it)" } else { "Working… (Esc stops it)" }, DIM)]
                } else {
                    vec![Line::styled("? keys", DIM)]
                };
                let [body, under] = Layout::vertical([Constraint::Min(0), Constraint::Length((foot.len() as u16).min(all.height))]).areas(all);
                area = body;
                if c.attached["root"].is_object() {
                    view.draw(c, body, f.buffer_mut());
                }
                put(f.buffer_mut(), under, foot);
            })
            .map_err(|e| e.to_string())?;
        if let Some(t) = c.copy.take() {
            // The terminal is asked to copy (OSC 52), which works through tmux and ssh.
            let mut o = std::io::stdout();
            let _ = write!(o, "\x1b]52;c;{}\x07", base64(t.as_bytes())).and_then(|()| o.flush());
        }
        // Now and then without a reason, for the line that says that something takes long.
        let mut next = match c.waiting.is_empty() {
            true => from.recv().ok(),
            false => from.recv_timeout(Duration::from_millis(300)).ok(),
        };
        // All that is there already, before it is drawn again.
        while let Some(h) = next {
            match h {
                Heard::Gone(n) if n == connection => {
                    c.out = None;
                    c.waiting.clear();
                    c.fail("The program that reads the file has ended. r: start it again, q: close");
                }
                Heard::Frame(n, j, data) if n == connection => hear(c, view, j, data),
                Heard::Terminal(Event::Paste(s)) => {
                    if let Some(p) = &mut c.prompt {
                        s.chars().filter(|c| !c.is_control()).for_each(|x| p.input.put(x));
                    } else if view.writes() {
                        for x in s.replace("\r\n", "\n").replace('\r', "\n").chars() {
                            let code = if x == '\n' { KeyCode::Enter } else { KeyCode::Char(x) };
                            view.key(c, KeyEvent::new(code, KeyModifiers::NONE));
                        }
                    }
                }
                Heard::Terminal(Event::Mouse(m)) if c.prompt.is_none() && c.out.is_some() && c.attached["root"].is_object() && !area.is_empty() => {
                    // What was pressed in the view goes on, and ends, outside of it, too.
                    let on = matches!(m.kind, event::MouseEventKind::Drag(_) | event::MouseEventKind::Up(_));
                    if on || area.contains(Position::new(m.column, m.row)) {
                        view.mouse(c, m, Position::new(m.column.clamp(area.x, area.right() - 1) - area.x, m.row.clamp(area.y, area.bottom() - 1) - area.y));
                    }
                }
                Heard::Terminal(Event::Key(k)) if k.kind != KeyEventKind::Release => {
                    if k.code == KeyCode::Char('c') && k.modifiers.contains(KeyModifiers::CONTROL) {
                        return Ok(());
                    }
                    if let Some(mut p) = c.prompt.take() {
                        match k.code {
                            KeyCode::Esc => {}
                            KeyCode::Enter => view.entered(c, p.what, p.input.get()),
                            _ => {
                                p.input.key(k);
                                c.prompt = Some(p);
                            }
                        }
                    } else if view.writes() {
                        view.key(c, k);
                    } else {
                        help = false;
                        if c.out.is_some() {
                            c.say("");
                        }
                        let alt = k.modifiers.contains(KeyModifiers::ALT);
                        match k.code {
                            KeyCode::Char('q') => return Ok(()),
                            KeyCode::Char('Q') => {
                                close_all();
                                return Ok(());
                            }
                            KeyCode::Char('?') => help = true,
                            KeyCode::Char('r') if c.out.is_none() => match connect(connection + 1) {
                                Ok(s) => {
                                    connection += 1;
                                    c.out = Some(s);
                                    c.say("");
                                    c.ask("attach", json!({}));
                                    c.ask("notes", json!({}));
                                }
                                Err(e) => c.fail(&e),
                            },
                            // The file could not be read or that was stopped: once more.
                            KeyCode::Char('r') if c.attached.is_null() => c.ask("attach", json!({"again": true})),
                            _ if c.out.is_none() => {}
                            KeyCode::Esc => {
                                let ids: Vec<u64> = c.waiting.iter().filter(|(_, (q, _))| q["ask"] != "keep").map(|(id, _)| *id).collect();
                                for id in ids {
                                    c.send(&json!({"ask": "cancel", "request": id}));
                                }
                                view.key(c, k);
                            }
                            KeyCode::Char('[') => c.ask("step", json!({"by": -1})),
                            KeyCode::Char(']') => c.ask("step", json!({"by": 1})),
                            KeyCode::Left if alt => c.ask("step", json!({"by": -1})),
                            KeyCode::Right if alt => c.ask("step", json!({"by": 1})),
                            KeyCode::Char('N') => c.ask("note", json!({})),
                            KeyCode::Char('f') if c.attached["away"] == true => {
                                let name = str_of(&c.attached["about"]["name"]);
                                c.write("the file", &format!("Where is {name}?"), "");
                            }
                            _ if c.attached["root"].is_object() => view.key(c, k),
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
            next = from.try_recv().ok();
        }
    }
}

fn hear(c: &mut Ctx, view: &mut dyn View, j: Json, data: Vec<u8>) {
    if let Some(tell) = j["tell"].as_str() {
        match tell {
            "selection" if c.attached.is_object() => take(c, view, &j["selection"]),
            "notes" => {
                c.notes = list(&j["notes"]).to_vec();
                if let Some(e) = j["unsaved"].as_str() {
                    c.fail(e);
                }
                view.told(c, &j);
            }
            "progress" if c.waiting.values().any(|(q, _)| q["ask"] != "keep") => c.say(format!("Working… {} MB read (Esc stops it)", num(&j["read"]) / 1_000_000)),
            "opened" if c.attached.is_null() && !c.waits("attach") => c.ask("attach", json!({})),
            "refresh" | "folded" => {
                c.ask("attach", json!({}));
                c.ask("notes", json!({}));
            }
            _ => view.told(c, &j),
        }
        return;
    }
    let Some((q, _)) = c.waiting.remove(&num(&j["id"])) else { return };
    if c.status.starts_with("Working…") {
        c.say("");
    }
    let a: Answer = match (&j["ok"], &j["error"]) {
        (_, Json::String(e)) => Err(e.clone()),
        _ if j["cancelled"] == true => Err("Stopped.".into()),
        (ok, _) => Ok((ok.clone(), data)),
    };
    match (q["ask"].as_str().unwrap_or(""), a) {
        ("attach", Ok((a, _))) => {
            if a["open"] != true {
                c.fail("No file is open.");
                return;
            }
            c.attached = a.clone();
            c.selection = Json::Null;
            view.begin(c, &a);
            take(c, view, &a["selection"]);
        }
        ("attach", Err(e)) => c.fail(&format!("{e} r: read it once more, q: close")),
        ("notes", Ok((n, _))) => {
            c.notes = list(&n["notes"]).to_vec();
            view.told(c, &json!({"tell": "notes"}));
        }
        ("note", Ok((n, _))) if q["note"].is_null() => c.say(format!("Bookmark {} made", num(&n["note"]["number"]))),
        ("save", Ok((s, _))) => c.say(format!("{} saved", size(num(&s["saved"])))),
        ("file", Ok(_)) => c.say("The file is there now."),
        // The selection is told to all, and nothing is kept back by a view that could not keep.
        ("select" | "step" | "keep" | "visit", Ok(_)) => {}
        ("step" | "keep", Err(_)) => {}
        ("select" | "visit" | "note" | "unnote" | "save" | "file", Err(e)) => c.fail(&e),
        (_, a) => view.answer(c, &q, a),
    }
}

fn take(c: &mut Ctx, view: &mut dyn View, s: &Json) {
    if s.is_object() && (c.selection.is_null() || num(&s["count"]) >= num(&c.selection["count"])) {
        c.selection = s.clone();
        view.selected(c);
    }
}

/// Lines into the area, from its top.
fn put(b: &mut Buffer, area: Rect, lines: Vec<Line>) {
    for (y, l) in lines.iter().enumerate().take(area.height as usize) {
        b.set_line(area.x, area.y + y as u16, l, area.width);
    }
}

/// The bar at the right edge: how much of all is seen, and where. It is there only if not all is seen, but its column is always kept.
#[derive(Default)]
struct Bar {
    x: u16,
    y: u16,
    height: u16,
    /// What was drawn: the first line that is seen, how many are, and how many there are.
    view: (u64, u64, u64),
    /// The mouse has it, at this place of the thumb.
    held: Option<u16>,
}

impl Bar {
    /// Where the thumb begins, and its length.
    fn thumb(&self) -> (u16, u16) {
        let ((top, seen, all), h) = (self.view, u128::from(self.height));
        let length = (h * u128::from(seen) / u128::from(all.max(1))).clamp(1, h.max(1));
        let (free, last) = (h.saturating_sub(length), u128::from(all.saturating_sub(seen)).max(1));
        let mut start = (u128::from(top) * free + last / 2) / last;
        // At an end only if it is the end.
        if free > 1 {
            start = match top {
                0 => 0,
                t if u128::from(t) >= last => free,
                _ => start.clamp(1, free - 1),
            };
        }
        (start.min(free) as u16, length as u16)
    }

    /// The first line that is to be seen, if the mouse is about the bar.
    fn mouse(&mut self, m: &MouseEvent, at: Position) -> Option<u64> {
        use event::{MouseButton::Left, MouseEventKind::*};
        let (_, seen, all) = self.view;
        let (start, length) = self.thumb();
        let y = at.y.saturating_sub(self.y).min(self.height.saturating_sub(1));
        match m.kind {
            // On the thumb: it is held there. Elsewhere: it comes to the mouse.
            Down(Left) if at.x == self.x && at.y >= self.y && all > seen && self.height > 0 => {
                self.held = Some(if (start..start + length).contains(&y) { y - start } else { length / 2 });
                if (start..start + length).contains(&y) {
                    return Some(self.view.0);
                }
            }
            Drag(Left) if self.held.is_some() => {}
            Up(Left) if self.held.is_some() => {
                self.held = None;
                return Some(self.view.0);
            }
            _ => return None,
        }
        let free = u128::from(self.height - length);
        let start = u128::from(y.saturating_sub(self.held.unwrap_or(0))).min(free);
        // More can come before it is drawn again.
        self.view.0 = (start * u128::from(all - seen)).checked_div(free).unwrap_or(0) as u64;
        Some(self.view.0)
    }

    /// Draw it in the last column, below the first `skip` lines. What is left of the area is for the view.
    fn draw(&mut self, area: Rect, skip: u16, view: (u64, u64, u64), sure: bool, b: &mut Buffer) {
        (self.x, self.y, self.height, self.view) = (area.width.saturating_sub(1), skip, area.height.saturating_sub(skip), view);
        if view.2 <= view.1 || area.width < 2 {
            self.held = None;
            return;
        }
        let (start, length) = self.thumb();
        for y in 0..self.height {
            // Where the end is not known, there is more than the bar shows.
            let (s, st) = if (start..start + length).contains(&y) { ("█", if self.held.is_some() { Style::new().fg(Color::Blue) } else { Style::new() }) } else { (if sure { "│" } else { "┆" }, DIM) };
            b.set_string(area.x + self.x, area.y + skip + y, s, st);
        }
    }
}

/// The area without the column of the bar.
fn beside_bar(area: Rect) -> Rect {
    Rect { width: area.width.saturating_sub(1), ..area }
}

/// How far to scroll so that a line is seen, with some around it.
fn show(top: u64, line: u64, seen: u64, margin: u64) -> u64 {
    let margin = margin.min(seen.saturating_sub(1) / 2);
    // Not drawn yet: how much is seen is not known.
    if seen == 0 || line < top + margin {
        line.saturating_sub(margin)
    } else if line + margin >= top + seen {
        (line + margin + 1).saturating_sub(seen)
    } else {
        top
    }
}

const OURS: &str = "PPARSE_VIEW_WINDOW";

/// Close the window of tmux that `tui FILE` made. A view that somebody put in a window of their own closes only itself.
fn close_all() {
    if let (Some(_), Some(pane)) = (std::env::var_os(OURS), std::env::var_os("TMUX_PANE")) {
        let _ = Command::new("tmux").arg("kill-window").arg("-t").arg(pane).output();
    }
}

/// All views in a window of tmux: in the one that this runs in, or in a new one.
pub fn tmux(a: &Args, file: &Path) -> Result<(), String> {
    // What is wrong with the file is said here, and not in five panes.
    let full = file.canonicalize().map_err(|e| format!("{}: {e}", file.display()))?;
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let inside = std::env::var_os("TMUX").is_some();
    let run = |first: &[&str], view: &str| -> Result<String, String> {
        let mut c = Command::new("tmux");
        c.args(first).args(["-P", "-F", "#{pane_id}"]).arg("-e").arg(format!("{OURS}=1"));
        // The server of tmux has another environment than this program.
        for k in ["PPARSE_VIEW_DATA", "PPARSE_VIEW_RUN", "PPARSE_VIEW_GRACE", "XDG_DATA_HOME", "XDG_RUNTIME_DIR"] {
            if let Some(v) = std::env::var_os(k) {
                let mut kv = std::ffi::OsString::from(format!("{k}="));
                kv.push(v);
                c.arg("-e").arg(quoted(&kv));
            }
        }
        // More than one word: tmux starts it without a shell. And the name of the file is never a name of a window, which tmux would expand.
        c.arg(quoted(me.as_os_str())).args(["tui", view]);
        for p in &a.plugins {
            c.arg("--plugins").arg(quoted(p.as_os_str()));
        }
        if let Some(p) = &a.parser {
            c.arg("--parser").arg(quoted(p.as_ref()));
        }
        c.arg("--").arg(quoted(full.as_os_str()));
        let o = c.output().map_err(|e| format!("tmux could not be started ({e}). Without it, each view runs in a terminal of its own: pparse-view tui tree FILE"))?;
        match o.status.success() {
            true => Ok(String::from_utf8_lossy(&o.stdout).trim().to_string()),
            false => Err(format!("tmux: {}", String::from_utf8_lossy(&o.stderr).trim())),
        }
    };
    let (w, h) = ratatui::crossterm::terminal::size().unwrap_or((160, 45));
    let (w, h) = (w.to_string(), h.to_string());
    let tree = match inside {
        true => run(&["new-window", "-n", "pparse"], "tree")?,
        false => run(&["new-session", "-d", "-n", "pparse", "-x", &w, "-y", &h], "tree")?,
    };
    let built = (|| {
        run(&["split-window", "-d", "-f", "-v", "-b", "-l", "5", "-t", &tree], "map")?;
        let bytes = run(&["split-window", "-d", "-h", "-l", "70%", "-t", &tree], "bytes")?;
        let details = run(&["split-window", "-d", "-h", "-l", "32%", "-t", &bytes], "details")?;
        run(&["split-window", "-d", "-v", "-l", "45%", "-t", &details], "notes")
    })();
    if let Err(e) = built {
        let _ = Command::new("tmux").args(["kill-window", "-t", &tree]).output();
        return Err(format!("{e} (is the terminal too small?)"));
    }
    if !inside {
        let s = Command::new("tmux").args(["attach-session", "-t", &tree]).status().map_err(|e| e.to_string())?;
        if !s.success() {
            return Err("tmux could not show the window".into());
        }
    }
    Ok(())
}

/// A word that ends in `;` would end the command for tmux.
fn quoted(s: &std::ffi::OsStr) -> std::ffi::OsString {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    let mut b = s.as_bytes().to_vec();
    if b.last() == Some(&b';') {
        b.pop();
        b.extend_from_slice(b"\\;");
    }
    std::ffi::OsString::from_vec(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_and_numbers() {
        assert_eq!(text("a\x1b[31m\u{202e}b\n\u{200b}c\u{9b}ü日"), "a·[31m·b··c·ü日");
        assert_eq!((count(1234567), count(123), size(1)), ("1,234,567".into(), "123".into(), "1 byte".into()));
        assert_eq!(["", "a", "ab", "abc", "abcd"].map(|s| base64(s.as_bytes())), ["", "YQ==", "YWI=", "YWJj", "YWJjZA=="]);
        // A bar of 10 lines: the thumb is at an end only at the end, and goes where it is pulled to.
        let mut bar = Bar { x: 5, y: 1, height: 10, view: (0, 20, 1000), held: None };
        let mut mouse = |kind, y, top| {
            bar.view.0 = top;
            let t = bar.mouse(&MouseEvent { kind, column: 5, row: y, modifiers: KeyModifiers::NONE }, Position::new(5, y));
            bar.view.0 = t.unwrap_or(top);
            (t, bar.thumb())
        };
        use event::{MouseButton::Left, MouseEventKind::*};
        assert_eq!(mouse(Drag(Left), 5, 1), (None, (1, 1)));
        assert_eq!(mouse(Down(Left), 10, 0), (Some(980), (9, 1)));
        assert_eq!(mouse(Drag(Left), 9, 980), (Some(871), (8, 1)));
        assert_eq!(mouse(Drag(Left), 0, 871), (Some(0), (0, 1)));
        assert_eq!(mouse(Up(Left), 0, 979), (Some(979), (8, 1)));
        assert_eq!(mouse(Drag(Left), 5, 3), (None, (1, 1)));
        assert_eq!(Bar { height: 40, view: (u64::MAX - 40, 40, u64::MAX), ..Bar::default() }.thumb(), (39, 1));
        assert_eq!((show(0, 5, 10, 3), show(0, 9, 10, 3), show(20, 5, 10, 3), show(0, 0, 0, 3)), (0, 3, 2, 0));
    }
}
