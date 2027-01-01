//! The views in a terminal as people have them: in the panes of a tmux of our own, all on one session, which other programs join.
#![cfg(unix)]

use pparse_view::frames;
use serde_json::{Value as Json, json};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

const PROGRAM: &str = env!("CARGO_BIN_EXE_pparse-view");
const PLUGINS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../rust/target/release");
const SAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/run.tar.gz");

struct T {
    dir: PathBuf,
    grace: &'static str,
}

impl T {
    fn new(name: &str, grace: &'static str) -> T {
        // Short: the name of a socket has at most some 100 bytes.
        let dir = std::env::temp_dir().join(format!("ppv-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        T { dir, grace }
    }
    fn with(&self, c: &mut Command) {
        c.env("PPARSE_VIEW_DATA", self.dir.join("data")).env("PPARSE_VIEW_RUN", self.dir.join("run")).env("PPARSE_VIEW_GRACE", self.grace);
        c.env("PPARSE_PLUGINS", PLUGINS).env_remove("TMUX").env_remove("TMUX_PANE").env("TERM", "xterm-256color");
    }
    fn tmux(&self, args: &[&str]) -> Output {
        let mut c = Command::new("tmux");
        self.with(&mut c);
        c.arg("-S").arg(self.dir.join("t")).args(["-f", "/dev/null"]).args(args).output().unwrap()
    }
    fn ask(&self, args: &[&str]) -> String {
        let o = self.tmux(args);
        assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8(o.stdout).unwrap().trim_end().to_string()
    }
    /// All views of a file; the panes by the name of their view.
    fn window(&self, file: &Path) -> std::collections::HashMap<String, String> {
        self.ask(&["new-session", "-d", "-x", "200", "-y", "44"]);
        // From a pane, as a person does it.
        self.ask(&["new-window", "-d", PROGRAM, "tui", &file.to_str().unwrap().replace(';', "\\;")]);
        let mut panes = std::collections::HashMap::new();
        soon("five panes", || {
            panes = self.ask(&["list-panes", "-a", "-F", "#{pane_id}\t#{pane_start_command}"]).lines().filter_map(|l| {
                let (id, c) = l.split_once('\t')?;
                Some((c.split(" tui ").nth(1)?.split(' ').next()?.to_string(), id.to_string()))
            }).filter(|(v, _)| ["tree", "bytes", "map", "details", "notes"].contains(&v.as_str())).collect();
            (panes.len() == 5, format!("{panes:?}"))
        });
        self.settled();
        panes
    }
    /// tmux tells programs their new size a moment after a pane was split: until then a click is taken for one elsewhere.
    fn settled(&self) {
        soon("the size of each pane", || {
            let all = self.ask(&["list-panes", "-a", "-F", "#{pane_tty} #{pane_height} #{pane_width}"]);
            let late: Vec<&str> = all.lines().filter(|l| {
                let (tty, size) = l.split_once(' ').unwrap();
                let is = Command::new("stty").args(["-F", tty, "size"]).output().unwrap();
                String::from_utf8_lossy(&is.stdout).trim() != size
            }).collect();
            (late.is_empty(), format!("{late:?}"))
        });
    }
    fn screen(&self, pane: &str) -> String {
        String::from_utf8_lossy(&self.tmux(&["capture-pane", "-p", "-t", pane]).stdout).into_owned()
    }
    fn see(&self, pane: &str, what: &[&str]) -> String {
        let mut last = String::new();
        soon(&format!("{what:?}"), || {
            last = self.screen(pane);
            (what.iter().all(|w| last.contains(w)), last.clone())
        });
        last
    }
    fn keys(&self, pane: &str, keys: &[&str]) {
        self.ask(&[&["send-keys", "-t", pane], keys].concat());
    }
    fn write(&self, pane: &str, text: &str) {
        self.ask(&["send-keys", "-l", "-t", pane, text]);
    }
    /// The line of a pane with this in it, from 1.
    fn line(&self, pane: &str, what: &str) -> usize {
        self.see(pane, &[what]).lines().position(|l| l.contains(what)).unwrap() + 1
    }
    fn click(&self, pane: &str, x: usize, y: usize) {
        self.write(pane, &format!("\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m"));
    }
    fn connect(&self, file: &str) -> P {
        let mut c = Command::new(PROGRAM);
        self.with(&mut c);
        let mut c = c.args(["connect", file]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        let out = c.stdout.take().unwrap();
        P(c, out, 0)
    }
    fn sockets(&self) -> usize {
        std::fs::read_dir(self.dir.join("run")).map_or(0, |d| d.filter(|f| f.as_ref().unwrap().path().extension().is_some_and(|e| e == "sock")).count())
    }
}

impl Drop for T {
    fn drop(&mut self) {
        let _ = self.tmux(&["kill-server"]);
        // The sessions end by themselves; those that wait long are told by the name of their file, which is only here.
        let _ = Command::new("pkill").args(["-f", &format!("pparse-view daemon {}", self.dir.display())]).output();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

struct P(Child, std::process::ChildStdout, u64);

impl P {
    fn ask(&mut self, mut q: Json) -> Json {
        self.2 += 1;
        q["id"] = json!(self.2);
        frames::write(self.0.stdin.as_mut().unwrap(), &frames::json(&q)).unwrap();
        loop {
            let (k, b) = frames::read(&mut self.1).unwrap().expect("an answer");
            let v = frames::open(k, &b).unwrap().0;
            if v["id"] == q["id"] && v["tell"].is_null() {
                return v;
            }
        }
    }
    fn end(mut self) {
        drop(self.0.stdin.take());
        assert!(self.0.wait().unwrap().success());
    }
}

fn soon(what: &str, mut f: impl FnMut() -> (bool, String)) {
    let began = Instant::now();
    loop {
        let (ok, is) = f();
        if ok {
            return;
        }
        assert!(began.elapsed() < Duration::from_secs(10), "{what} did not come; there is\n{is}");
        std::thread::sleep(Duration::from_millis(30));
    }
}

fn no_tmux() -> bool {
    let no = Command::new("tmux").arg("-V").output().is_err();
    if no {
        println!("SKIPPED: tmux is not there");
    }
    no
}

/// The sample under a name of its own, so that its session can be told from others.
fn copy(t: &T, name: &str) -> PathBuf {
    let f = t.dir.join(name);
    std::fs::copy(SAMPLE, &f).unwrap();
    f
}

#[test]
fn a_key_in_one_pane_moves_all_and_a_killed_pane_comes_back() {
    if no_tmux() {
        return;
    }
    let t = T::new("panes", "20000");
    // A name that would be a command for tmux or a shell.
    let file = copy(&t, "run #(touch bad);");
    let p = t.window(&file);
    t.see(&p["tree"], &["(content)", "stats.npz"]);
    // Down to the array, with keys alone.
    t.keys(&p["tree"], &["Down", "Down", "Down", "Down", "Enter"]);
    t.see(&p["tree"], &["mean.npy"]);
    t.keys(&p["tree"], &["Down", "Enter"]);
    t.see(&p["tree"], &["data  F32 6×8"]);
    t.keys(&p["tree"], &["Down"]);
    t.see(&p["bytes"], &["L2", "320 bytes", "mean.npy › data", "000080 = "]);
    let map = t.see(&p["map"], &["L0", "→gzip→", "L1", "→zip→", "L2", "shown"]);
    assert!(map.contains('║'), "{map}");
    t.see(&p["details"], &["dtype", "\"F32\"", "192 bytes at 128"]);
    // Along the map to the encoded side, in another pane.
    t.keys(&p["map"], &["Left"]);
    t.see(&p["bytes"], &["10,240 bytes", "000a20 E "]);
    // A bookmark, and a text for it.
    t.keys(&p["bytes"], &["N"]);
    t.see(&p["notes"], &["(1) data F32 6×8", "encoded side"]);
    t.see(&p["bytes"], &["(1)"]);
    t.keys(&p["notes"], &["e"]);
    t.see(&p["notes"], &["Title"]);
    t.write(&p["notes"], "Odd");
    t.keys(&p["notes"], &["Tab"]);
    t.write(&p["notes"], "one");
    t.keys(&p["notes"], &["Enter"]);
    t.write(&p["notes"], "two");
    t.keys(&p["notes"], &["Tab"]);
    t.write(&p["notes"], "zip, q");
    t.keys(&p["notes"], &["Enter"]);
    t.see(&p["notes"], &["(1) Odd", "one\ntwo", "#zip #q"]);

    // The same session for a program that is no terminal, as VS Code has it.
    let mut other = t.connect(file.to_str().unwrap());
    let a = other.ask(json!({"ask": "attach", "view": "x"}));
    assert_eq!((&a["ok"]["selection"]["active"], &a["ok"]["selection"]["link"]), (&json!(1), &json!("encoded")));
    assert_eq!(t.sockets(), 1);
    other.ask(json!({"ask": "select", "layer": 1, "offset": 3}));
    t.see(&p["bytes"], &["593 bytes", "000000 "]);
    other.end();

    // A pane is killed and made again: what was open is open.
    t.keys(&p["tree"], &["q"]);
    soon("the pane to end", || (!t.ask(&["list-panes", "-a", "-F", "#{pane_id}"]).lines().any(|l| l == p["tree"]), String::new()));
    let again = t.ask(&["split-window", "-d", "-P", "-F", "#{pane_id}", "-t", &p["bytes"], PROGRAM, "tui", "tree", "--", &format!("{}\\;", file.to_str().unwrap().trim_end_matches(';'))]);
    t.see(&again, &["data  F32 6×8"]);
    // All of them at once.
    t.keys(&p["map"], &["Q"]);
    soon("the window to close", || {
        let l = t.ask(&["list-panes", "-a", "-F", "#{pane_id}"]);
        (l.lines().count() == 1, l)
    });
    assert!(!Path::new("bad").exists() && !t.dir.join("bad").exists());
}

#[test]
fn the_mouse_a_search_offsets_ranges_and_files() {
    if no_tmux() {
        return;
    }
    let t = T::new("mouse", "20000");
    let file = copy(&t, "run.tar.gz");
    let p = t.window(&file);
    // From the first line on.
    t.see(&p["bytes"], &["\n000000 = "]);
    let y = t.line(&p["tree"], "stats.npz");
    let x = t.screen(&p["tree"]).lines().nth(y - 1).unwrap().chars().position(|c| c == '▸').unwrap() + 1;
    t.click(&p["tree"], x, y);
    t.see(&p["tree"], &["mean.npy"]);
    let y = t.line(&p["tree"], "mean.npy");
    t.click(&p["tree"], x + 6, y);
    t.see(&p["bytes"], &["L2", "NUMPY"]);
    // The map: the layer in the middle.
    let l = t.see(&p["map"], &["L1"]);
    let x = l.lines().next().unwrap().chars().position(|c| c == '1').unwrap();
    t.click(&p["map"], x, 1);
    t.see(&p["bytes"], &["10,240 bytes"]);
    // A search opens nothing by itself, and says so.
    t.keys(&p["tree"], &["/"]);
    t.write(&p["tree"], "model_type");
    t.keys(&p["tree"], &["Enter"]);
    t.see(&p["tree"], &["No match", "not searched"]);
    t.keys(&p["tree"], &["o"]);
    t.see(&p["tree"], &["1 of 1", "model_type"]);
    t.see(&p["bytes"], &["config.json › model_type"]);
    // The bar at the right edge of the bytes: a press on it goes there, and it is pulled, also past its end.
    let ask = |what: &str| t.ask(&["display-message", "-p", "-t", &p["bytes"], what]).parse::<usize>().unwrap();
    let (w, h) = (ask("#{pane_width}"), ask("#{pane_height}"));
    let thumb = |screen: String| screen.lines().enumerate().filter(|(_, l)| l.ends_with('█')).map(|(i, _)| i + 1).collect::<Vec<_>>();
    t.see(&p["bytes"], &["│", "█"]);
    t.click(&p["bytes"], w, h - 1);
    t.see(&p["bytes"], &["0027f0 "]);
    assert_eq!(*thumb(t.screen(&p["bytes"])).last().unwrap(), h - 1);
    let at = thumb(t.screen(&p["bytes"]))[0];
    t.write(&p["bytes"], &format!("\x1b[<0;{w};{at}M"));
    t.write(&p["bytes"], &format!("\x1b[<32;{w};{}M", h / 2));
    soon("the middle", || {
        let s = t.screen(&p["bytes"]);
        let first = s.lines().nth(1).and_then(|l| u64::from_str_radix(l.get(..6)?, 16).ok()).unwrap_or(0);
        ((0x1000..0x1800).contains(&first), s)
    });
    t.write(&p["bytes"], &format!("\x1b[<32;3;1M\x1b[<0;3;{h}m"));
    let s = t.see(&p["bytes"], &["000000 "]);
    assert_eq!(thumb(s)[0], 2);
    // Pulling marked no bytes, and the tree, which fits, has none.
    t.see(&p["bytes"], &["model_type"]);
    assert!(!t.screen(&p["tree"]).contains('█'));
    // An offset, a range, and its bytes in a file.
    t.keys(&p["bytes"], &["g"]);
    t.write(&p["bytes"], "0xa00");
    t.keys(&p["bytes"], &["Enter"]);
    t.see(&p["bytes"], &["000a00 F"]);
    t.keys(&p["bytes"], &["v", "Right", "Right", "Right", "Enter"]);
    t.see(&p["bytes"], &["000a00 R"]);
    t.see(&p["details"], &["4 bytes at 2,560"]);
    let to = t.dir.join("saved.bin");
    t.keys(&p["bytes"], &["s", "C-u"]);
    t.write(&p["bytes"], to.to_str().unwrap());
    t.keys(&p["bytes"], &["Enter"]);
    t.see(&p["bytes"], &["4 bytes saved"]);
    assert_eq!(std::fs::read(&to).unwrap(), b"PK\x03\x04");
    // Never over a file that is there.
    t.keys(&p["bytes"], &["s", "C-u"]);
    t.write(&p["bytes"], file.to_str().unwrap());
    t.keys(&p["bytes"], &["Enter"]);
    t.see(&p["bytes"], &["is there already"]);
    assert_eq!(std::fs::read(&file).unwrap(), std::fs::read(SAMPLE).unwrap());
    // An export, which opens in a pane as any file does.
    let to = t.dir.join("sent.pparse-session");
    t.keys(&p["notes"], &["x", "C-u"]);
    t.write(&p["notes"], to.to_str().unwrap());
    t.keys(&p["notes"], &["Enter"]);
    t.see(&p["notes"], &["y or n"]);
    t.keys(&p["notes"], &["Enter"]);
    t.see(&p["notes"], &["Exported with 0 notes"]);
    std::fs::remove_file(&file).unwrap();
    let e = t.ask(&["new-window", "-d", "-P", "-F", "#{pane_id}", PROGRAM, "tui", "tree", to.to_str().unwrap()]);
    t.see(&e, &["An export, without run.tar.gz", "config.json"]);
}

#[test]
fn names_from_a_file_cannot_speak_to_the_terminal() {
    if no_tmux() {
        return;
    }
    let t = T::new("names", "300");
    // The title of the window, a color, the direction of the text, a new line.
    let bad = "\u{1b}]2;taken\u{7}\u{1b}[31mred\u{9b}2J\u{202e}back\nline";
    let file = t.dir.join("bad.json");
    std::fs::write(&file, json!({bad: bad, "after": 1}).to_string()).unwrap();
    let p = t.window(&file);
    t.see(&p["tree"], &["after"]);
    t.keys(&p["tree"], &["Down"]);
    t.see(&p["details"], &["red", "back"]);
    for (v, pane) in &p {
        let raw = t.ask(&["capture-pane", "-p", "-e", "-t", pane]);
        assert!(!raw.contains("\u{1b}]") && !raw.contains('\u{202e}') && !raw.contains('\u{9b}'), "{v}: {raw:?}");
        assert_ne!(t.ask(&["display-message", "-p", "-t", pane, "#{pane_title}"]), "taken", "{v}");
    }
    // Any size of a pane, however small.
    for (w, h) in [("40", "12"), ("12", "6"), ("300", "80"), ("2", "2")] {
        t.ask(&["resize-window", "-t", &p["tree"], "-x", w, "-y", h]);
        std::thread::sleep(Duration::from_millis(150));
    }
    assert_eq!(t.ask(&["list-panes", "-t", &p["tree"]]).lines().count(), 5);
}

#[test]
fn a_session_is_shared_private_and_ends() {
    let t = T::new("share", "200");
    let file = copy(&t, "run.tar.gz");
    let f = file.to_str().unwrap();
    // Many at the same moment, and there is one session.
    let mut all: Vec<P> = (0..8).map(|_| t.connect(f)).collect();
    let parses: Vec<Json> = all.iter_mut().map(|p| p.ask(json!({"ask": "attach"}))["ok"]["parse"].clone()).collect();
    assert!(parses.iter().all(|p| p.is_string() && *p == parses[0]), "{parses:?}");
    assert_eq!(t.sockets(), 1);
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(t.dir.join("run")).unwrap().permissions().mode() & 0o777, 0o700);
    // It lives as long as one is there, and a little longer.
    let last = all.pop().unwrap();
    all.into_iter().for_each(P::end);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(t.sockets(), 1);
    last.end();
    soon("the end of the session", || (t.sockets() == 0, String::new()));
    // Come and go just when it ends, again and again: nobody is turned away.
    let quick = T::new("quick", "20");
    let q = copy(&quick, "run.tar.gz");
    std::thread::scope(|s| (0..4u64).for_each(|n| drop(s.spawn({
        let (quick, q) = (&quick, &q);
        move || for i in 0..25u64 {
            let mut p = quick.connect(q.to_str().unwrap());
            assert!(p.ask(json!({"ask": "attach"}))["ok"]["parse"].is_string());
            p.end();
            std::thread::sleep(Duration::from_millis(12 + (i * 7 + n * 5) % 30));
        }
    }))));
    // A file that has changed since is another one.
    let mut a = t.connect(f);
    let old = a.ask(json!({"ask": "attach"}))["ok"]["parse"].clone();
    std::fs::write(&file, "{}").unwrap();
    let mut b = t.connect(f);
    let new = b.ask(json!({"ask": "attach"}));
    assert_ne!(new["ok"]["parse"], old);
    a.end();
    b.end();
    // A folder that others can look into is not used.
    std::fs::set_permissions(t.dir.join("run"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let c = t.connect(f).0.wait_with_output().unwrap();
    assert!(!c.status.success() && String::from_utf8_lossy(&c.stderr).contains("not a folder that is yours alone"));
    std::fs::set_permissions(t.dir.join("run"), std::fs::Permissions::from_mode(0o700)).unwrap();
    // A file that is not there is said at once.
    let c = t.connect("/not/there").0.wait_with_output().unwrap();
    assert!(String::from_utf8_lossy(&c.stderr).contains("No such file"));
}

#[test]
fn bytes_are_found_and_the_overview_leads_to_gaps() {
    if no_tmux() {
        return;
    }
    let t = T::new("seek", "400");
    let p = t.window(Path::new(SAMPLE));
    let bytes = &p["bytes"];
    t.see(&p["tree"], &["stats.npz"]);
    t.see(bytes, &["593 bytes"]);
    // Not in this layer, and then in all.
    t.keys(bytes, &["/"]);
    t.write(bytes, "ustar");
    t.keys(bytes, &["Enter"]);
    t.see(bytes, &["ustar is not in this layer"]);
    t.keys(bytes, &["a"]);
    t.keys(bytes, &["n"]);
    t.see(bytes, &["The text at 257 (0x101)", "10,240 bytes"]);
    t.keys(bytes, &["n"]);
    t.see(bytes, &["The text at 1,281"]);
    t.keys(bytes, &["p"]);
    t.see(bytes, &["The text at 257"]);

    // The overview in a pane of its own.
    let o = t.ask(&["new-window", "-d", "-P", "-F", "#{pane_id}", PROGRAM, "tui", "overview", SAMPLE]);
    let s = t.see(&o, &["10,240 bytes", "unexplained", "(content)", "2 closed"]);
    assert!(s.contains('░'), "{s}");
    t.keys(&o, &["u"]);
    t.see(&o, &["that no row explains, in (content)"]);
    t.see(bytes, &["000200"]);
    // Larger, and a click selects.
    t.keys(&o, &["0", "+"]);
    t.see(&o, &["stats.n", "2,560 (0xa00) to 7,680"]);
}

#[test]
fn values_lead_to_their_bytes() {
    if no_tmux() {
        return;
    }
    let t = T::new("fields", "400");
    let p = t.window(Path::new(SAMPLE));
    t.see(&p["tree"], &["stats.npz"]);
    t.keys(&p["tree"], &["Home", "Down", "Down", "Right", "Down"]);
    let d = &p["details"];
    t.see(d, &["read from 15 places"]);
    t.keys(d, &["f"]);
    t.see(&p["bytes"], &["› name"]);
    t.keys(d, &["F"]);
    t.keys(d, &["f", "f", "f"]);
    t.see(&p["bytes"], &["› uid"]);
    t.see(d, &["uid: 8 bytes at 1,132"]);
    // It stays in sight in a smaller pane.
    t.ask(&["resize-pane", "-t", d, "-y", "30"]);
    t.see(d, &["Where it was read", "uid: 8 bytes at 1,132"]);
    t.ask(&["resize-pane", "-t", d, "-y", "9"]);
    t.see(d, &["uid: 8 bytes at 1,132"]);
    // With another node it begins again.
    t.keys(&p["tree"], &["Up", "Up", "Up"]);
    t.see(d, &["config.json", "read from 15 places"]);
    t.keys(d, &["f"]);
    t.see(&p["bytes"], &["config.json › name"]);
}

#[test]
fn layers_are_side_by_side() {
    if no_tmux() {
        return;
    }
    let t = T::new("layers", "400");
    let p = t.window(Path::new(SAMPLE));
    t.see(&p["tree"], &["stats.npz"]);
    let l = t.ask(&["new-window", "-d", "-P", "-F", "#{pane_id}", PROGRAM, "tui", "layers", SAMPLE]);
    t.settled();
    t.see(&l, &["593 bytes"]);
    t.keys(&p["tree"], &["End", "Right"]);
    t.see(&p["tree"], &["mean.npy"]);
    t.keys(&p["tree"], &["Down", "Right"]);
    t.see(&p["tree"], &["data"]);
    t.keys(&p["tree"], &["End"]);
    let s = t.see(&l, &["593 bytes", "10,240 bytes", "320 bytes", "gzip", "zip", "000080 =", "000a20 E"]);
    let first = s.lines().next().unwrap().to_string();
    // A click on underlined bytes goes to their layer, and all columns stay.
    let head = first.find("10,240").map(|i| first[..i].chars().count()).unwrap();
    let y = t.line(&l, "000a28");
    t.click(&l, head + 12, y);
    t.see(&p["bytes"], &["10,240 bytes", "000a20 E"]);
    t.see(&l, &["593 bytes", "10,240 bytes", "320 bytes"]);
    // One more selects there, and the way ends in this layer.
    t.click(&l, head + 12, y);
    soon("two columns", || {
        let s = t.screen(&l);
        (s.contains("10,240 bytes (content) › stats.npz") && !s.contains("320 bytes"), s)
    });
    assert_eq!(t.line(&l, "000a28"), y, "nothing moves under the mouse");
    // In a small pane there is the active one, and how many are not seen.
    t.keys(&p["tree"], &["End"]);
    t.see(&l, &["320 bytes"]);
    t.ask(&["resize-window", "-t", &l, "-x", "70", "-y", "20"]);
    t.see(&l, &["320 bytes", "‹2"]);
    t.keys(&l, &["["]);
    t.see(&l, &["10,240 bytes", "‹1", "1›"]);
}

#[test]
fn explorer_keeps_the_complete_parse_beside_the_namespace() {
    if no_tmux() { return; }
    let t = T::new("explorer", "100");
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/compact.h5");
    let pane = t.ask(&["new-session", "-d", "-P", "-F", "#{pane_id}", "-x", "160", "-y", "40",
        PROGRAM, "tui", "explorer", "--plugins", PLUGINS, file.to_str().unwrap()]);
    t.see(&pane, &["compact.h5"]);
    t.keys(&pane, &["Enter"]);
    t.see(&pane, &["node-tree", "ns+hdf5:/"]);
    t.keys(&pane, &["Down", "Enter"]);
    t.see(&pane, &["node-tree", "ns+hdf5:/", "| links"]);
    t.keys(&pane, &["f"]);
    t.see(&pane, &["node-tree", "ns+hdf5:/", "| links"]);
    t.keys(&pane, &["q"]);
}
