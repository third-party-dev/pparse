//! `pparse hunt PATH...`: files, and all that is in folders. Each file has a store of its own, which is dropped when its report is written, and
//! several are hunted at once. The report has them in the order of the walk, so that it is the same each time. What waits for its turn is
//! limited: memory depends on the files that are being worked on, not on how many there are.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Condvar, Mutex};

use pparse_core::identity::quote;
use pparse_core::{Driver, EndState, Extent, Match, RunState, ScanPolicy, Scanner, Store};
use pparse_platform::{PluginSet, Registry, SourceSet};

use super::relate::{Row, Who, gather, relate};
use super::report::{Record, shown};
use super::*;
use crate::QUIET;

/// Files that may be ahead of the one whose report is next, for each that is worked on.
const AHEAD: usize = 4;

/// What the walk came by.
#[derive(Clone, Copy, Default)]
pub struct Walked {
    pub files: u64,
    pub folders: u64,
    /// Links, devices, pipes and sockets.
    pub others: u64,
    pub failed: u64,
}

enum What {
    File,
    Folder,
    /// The kind, and where a link leads.
    Other(&'static str, Option<PathBuf>),
    Failed(String),
}

struct Item {
    /// Its place in the walk, from 1.
    id: u64,
    parent: Option<u64>,
    path: PathBuf,
    /// As it was given, or its name in the folder.
    name: Vec<u8>,
    depth: usize,
    what: What,
    /// The way from the folder that was named, if one was.
    way: Option<Vec<u8>>,
}

fn bytes(s: &std::ffi::OsStr) -> Vec<u8> {
    s.as_encoded_bytes().to_vec()
}

fn is_web(s: &str) -> bool {
    s.starts_with("http://") || s.starts_with("https://")
}

/// The unipath of a file or a URL.
pub fn url(given: &str) -> String {
    if is_web(given) { given.into() } else { file_url(Path::new(given)) }
}

fn file_url(path: &Path) -> String {
    let whole = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut out = String::from("file://");
    quote(&mut out, &bytes(whole.as_os_str()), b"/:");
    out
}

/// Goes through folders one entry at a time. Of a folder that it is in, it keeps the names that are to come.
struct Walk {
    given: std::vec::IntoIter<String>,
    /// The number and the depth of a folder, and what is left of it, the next at the end.
    folders: Vec<(u64, usize, Vec<PathBuf>)>,
    /// The folder that was named.
    top: PathBuf,
    count: u64,
}

impl Walk {
    fn item(&mut self, path: PathBuf, parent: Option<u64>, depth: usize, named: bool) -> Item {
        self.count += 1;
        let id = self.count;
        let name = if named { bytes(path.as_os_str()) } else { bytes(path.file_name().unwrap_or(path.as_os_str())) };
        // What the user names is followed and opened, whatever it is.
        let meta = if named { std::fs::metadata(&path) } else { std::fs::symlink_metadata(&path) };
        let what = match meta {
            Err(e) => What::Failed(os_error(e)),
            Ok(m) if m.is_dir() => match folder(&path) {
                Ok(names) => {
                    self.folders.push((id, depth + 1, names));
                    What::Folder
                }
                Err(e) => What::Failed(os_error(e)),
            },
            Ok(m) if named && matches!(special(&m), "pipe" | "socket") => What::Failed("it can only be read once: save it in a file first".into()),
            Ok(m) if m.is_file() || named => What::File,
            Ok(m) if m.is_symlink() => What::Other("link", std::fs::read_link(&path).ok()),
            Ok(m) => What::Other(special(&m), None),
        };
        if named {
            self.top.clone_from(&path);
        }
        let way = path.strip_prefix(&self.top).ok().filter(|_| !named).map(|p| bytes(p.as_os_str()));
        Item { id, parent, path, name, depth, what, way }
    }
}

impl Iterator for Walk {
    type Item = Item;

    fn next(&mut self) -> Option<Item> {
        while let Some((id, depth, names)) = self.folders.last_mut() {
            let (id, depth) = (*id, *depth);
            match names.pop() {
                Some(path) => return Some(self.item(path, Some(id), depth, false)),
                None => _ = self.folders.pop(),
            }
        }
        let given = self.given.next()?;
        if is_web(&given) {
            self.count += 1;
            return Some(Item { id: self.count, parent: None, name: given.as_bytes().to_vec(), path: given.into(), depth: 0, what: What::File, way: None });
        }
        Some(self.item(given.into(), None, 0, true))
    }
}

/// What is in a folder, the last one first.
fn folder(path: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut names = std::fs::read_dir(path)?.map(|e| e.map(|e| e.path())).collect::<Result<Vec<_>, _>>()?;
    names.sort_by(|a, b| b.cmp(a));
    Ok(names)
}

fn special(m: &std::fs::Metadata) -> &'static str {
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileTypeExt;
        let t = m.file_type();
        if t.is_fifo() {
            return "pipe";
        }
        if t.is_socket() {
            return "socket";
        }
    }
    let _ = m;
    "device"
}

/// A report that waits for its turn.
struct Made {
    text: String,
    counts: Counts,
    row: Option<Row>,
    /// A folder that was named begins or a file: what came before it is complete.
    top: bool,
}

/// What all jobs share: the walk, and the reports that wait for their turn.
struct Shared {
    walk: Walk,
    /// Items that were taken, and reports that were written.
    taken: u64,
    written: u64,
    ready: BTreeMap<u64, Made>,
    /// The files of the folder that was named, and its number.
    rows: Vec<Row>,
    folder: u64,
    counts: Counts,
    walked: Walked,
    failed: Option<String>,
}

pub fn search(o: Options) -> Result<ExitCode, String> {
    if o.positional.is_empty() {
        return Err("hunt takes one or more PATHs".into());
    }
    // A single thing that isn't there is a mistake and not a finding.
    if let [one] = &o.positional[..] {
        if !is_web(one) {
            std::fs::metadata(one).map_err(|e| format!("{one}: {}", os_error(e)))?;
        }
    }
    pparse_platform::give_back_memory();
    let reg = discover(&o)?;
    // What is wrong for all files is said once.
    let mut parser = reg.scanner().match_for(o.parser.as_deref().unwrap_or(PLUGIN)).ok_or_else(|| format!("no plugin provides {}", o.parser.as_deref().unwrap_or(PLUGIN)))?;
    choose(&o, &mut parser, b"", &reg.scanner())?;
    let folders = o.positional.iter().any(|p| Path::new(p).is_dir());
    let jobs = o.jobs.unwrap_or(if folders { std::thread::available_parallelism().map_or(1, |n| n.get().min(4)) } else { 1 }).clamp(1, 64);
    let plugins: Vec<(String, String)> = reg.plugins().map(|p| (p.id.clone(), p.version.clone())).collect();
    print!("{}", head(&o, &plugins));
    let walk = Walk { given: o.positional.clone().into_iter(), folders: Vec::new(), top: PathBuf::new(), count: 0 };
    let shared = Mutex::new(Shared { walk, taken: 0, written: 0, ready: BTreeMap::new(), rows: Vec::new(), folder: 0, counts: Counts::default(), walked: Walked::default(), failed: None });
    let room = Condvar::new();
    std::thread::scope(|s| {
        for _ in 1..jobs {
            // As much as the main thread has, for the same reason.
            let _ = std::thread::Builder::new().stack_size(super::super::STACK).spawn_scoped(s, || run(&o, &reg, jobs, &shared, &room));
        }
        run(&o, &reg, jobs, &shared, &room);
    });
    let mut s = shared.into_inner().unwrap_or_else(|e| e.into_inner());
    if let Some(e) = s.failed {
        return Err(e);
    }
    print!("{}", s.groups(&o, &reg));
    print!("{}", foot(&o, &s.counts, &s.walked));
    std::io::stdout().flush().map_err(super::super::written)?;
    print_stats(&o);
    Ok(if s.walked.failed > 0 { ExitCode::from(1) } else { ExitCode::SUCCESS })
}

/// A file that nobody looked at, but which is there.
fn empty(item: &Item) -> Row {
    Row { who: Who::Id(item.id), path: item.way.clone().unwrap_or_default(), formats: Vec::new(), names: Some(Vec::new()) }
}

impl Shared {
    /// What belongs together in the folder that is complete.
    fn groups(&mut self, o: &Options, reg: &Registry) -> String {
        let rows = std::mem::take(&mut self.rows);
        if rows.is_empty() {
            return String::new();
        }
        let (related, _) = relate(reg, &reg.scanner(), reg.plugin_set().0, rows, 0);
        related.print(o.hunt.form, 1, &self.folder.to_string(), &|who| if let Who::Id(n) = who { n.to_string() } else { String::new() })
    }
}

/// One job: take what is next, make its report, and write all that is due.
fn run(o: &Options, reg: &Registry, jobs: usize, shared: &Mutex<Shared>, room: &Condvar) {
    let (scanner, mut set) = (reg.scanner(), None);
    let lock = || shared.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        let item = {
            let mut s = lock();
            while s.failed.is_none() && s.taken - s.written >= (jobs * AHEAD) as u64 {
                s = room.wait(s).unwrap_or_else(|e| e.into_inner());
            }
            if s.failed.is_some() {
                return;
            }
            let Some(item) = s.walk.next() else { return };
            s.taken += 1;
            let w = &mut s.walked;
            *match item.what {
                What::File => &mut w.files,
                What::Folder => &mut w.folders,
                What::Other(..) => &mut w.others,
                What::Failed(_) => &mut w.failed,
            } += 1;
            item
        };
        let id = item.id;
        let made = match item.what {
            What::File => {
                let own = set.take().unwrap_or_else(|| reg.plugin_set().0);
                one(o, reg, &scanner, own, &item).map(|(text, counts, row, back)| {
                    set = Some(back);
                    (text, counts, Some(row))
                })
            }
            // It is there, whatever it leads to.
            What::Other("link", _) => Ok((other(o, &item), Counts::default(), Some(empty(&item)))),
            _ => Ok((other(o, &item), Counts::default(), None)),
        };
        let (top, inside) = (item.parent.is_none(), item.way.is_some());
        let mut s = lock();
        match made {
            Ok((text, counts, row)) => _ = s.ready.insert(id, Made { text, counts, row: row.filter(|_| inside), top }),
            Err(e) => {
                // A file that can't be read is said, and the hunt goes on.
                s.walked.files -= 1;
                s.walked.failed += 1;
                let item = Item { what: What::Failed(e), ..item };
                let row = inside.then(|| empty(&item));
                s.ready.insert(id, Made { text: other(o, &item), counts: Counts::default(), row, top });
            }
        }
        while let Some(Made { mut text, counts, row, top }) = { let next = s.written + 1; s.ready.remove(&next) } {
            s.written += 1;
            s.counts.add(&counts);
            if top {
                text.insert_str(0, &s.groups(o, reg));
                s.folder = s.written;
            }
            // One more than are related, so that the report can say that there are more.
            s.rows.extend(row);
            if std::io::stdout().write_all(text.as_bytes()).is_err() {
                s.failed.get_or_insert(QUIET.into());
            }
        }
        room.notify_all();
    }
}

/// What is said about something that isn't hunted.
fn other(o: &Options, item: &Item) -> String {
    let name = shown(&item.name);
    if o.hunt.form == Form::Json {
        let mut r = Record::new(match item.what { What::Folder => "folder", What::Failed(_) => "unreadable", _ => "other" }, &item.id.to_string());
        r.opt("parent", item.parent.map(|p| p.to_string()).as_deref());
        r.name("name", Some(&item.name));
        match &item.what {
            What::Failed(e) => r.text("error", e),
            What::Other(kind, to) => {
                r.text("kind", kind);
                r.name("target", to.as_ref().map(|t| bytes(t.as_os_str())).as_deref());
            }
            _ => r.text("path", &file_url(&item.path)),
        }
        return r.end();
    }
    let (list, pad) = (o.hunt.form == Form::List, 2 * item.depth);
    let whole = shown(&bytes(item.path.as_os_str()));
    match &item.what {
        What::Failed(e) if list => format!("# not read: {whole}: {e}\n"),
        What::Failed(e) => format!("{:pad$}{name}  not read: {e}\n", ""),
        What::Folder if list => String::new(),
        What::Folder => format!("{:pad$}{}/\n", "", name.trim_end_matches('/')),
        What::Other(..) if !o.hunt.all => String::new(),
        What::Other(kind, _) if list => format!("# not followed: {whole}: a {kind}\n"),
        What::Other(kind, _) => format!("{:pad$}{name}  a {kind}, not followed\n", ""),
        What::File => String::new(),
    }
}

/// Hunt one file. The plugins come back, to be used for the next one.
fn one(o: &Options, reg: &Registry, scanner: &Scanner, set: PluginSet, item: &Item) -> Result<(String, Counts, Row, PluginSet), String> {
    let (mut store, mut sources) = (Store::new(), SourceSet::new());
    let given = item.path.to_str().filter(|p| is_web(p));
    let source = match given {
        Some(u) => sources.add_url(&mut store, u),
        None => sources.add_file(&mut store, &item.path),
    }
    .map_err(os_error)?;
    let size = match store.source(source).map(|s| s.end) {
        Ok(EndState::Final(n) | EndState::Pending(n)) => n,
        _ => 0,
    };
    let base = item.name.rsplit(|b| *b == b'/').next().unwrap_or(&item.name);
    let mut chosen: Match = scanner.match_for(o.parser.as_deref().unwrap_or(PLUGIN)).ok_or("the plugin hunt is not there")?;
    choose(o, &mut chosen, base, scanner)?;
    let mut driver = Driver::new(store, set, sources, ScanPolicy::default(), config(o));
    let data = reg.profile(&chosen.name).and_then(|p| p.data());
    // Of a finding, only the root of its format.
    let depth = Some(2);
    driver.policy_mut().depth = depth;
    let span = Extent { source, offset: 0, length: size };
    let (root, state) = scanner.open(&mut driver, &chosen, span, &mut |_: &str| data.clone()).map_err(|e| format!("the hunt can't begin: {e:?}"))?;
    if state == RunState::Idle {
        driver.policy_mut().depth = depth;
        driver.load_all(root).map_err(|e| format!("the hunt failed: {e:?}"))?;
    }
    let (row, lists) = gather(&mut driver, scanner, root, item.id, item.way.as_deref().unwrap_or(&[]));
    let (store, mut set, _) = driver.into_parts();
    // Nothing found and nothing looked for are not the same.
    if let Some((_, e)) = store.errors(root).unwrap_or_default().first() {
        return Err(format!("the hunt failed: {}", e.message));
    }
    let version = |id: &str| reg.plugin(id).map(|p| p.version.clone());
    let file = File {
        id: item.id.to_string(),
        parent: item.parent.map(|p| p.to_string()),
        name: &item.name,
        depth: item.depth,
        url: given.map_or_else(|| file_url(&item.path), String::from),
        size,
    };
    let mut style = style(o);
    style.quiet = item.parent.is_some() && !style.all && style.form == Form::Tree;
    let mut groups = BTreeMap::new();
    for l in lists {
        let (related, back) = relate(reg, scanner, set, l.rows, l.left);
        set = back;
        groups.insert(l.of, related);
    }
    let mut r = Report::new(&store, scanner, &version, style, file);
    r.related = groups;
    r.file(root);
    r.end();
    if style.form == Form::List && item.parent.is_some() && !r.out.is_empty() {
        r.out.insert_str(0, &format!("# {}\n", shown(&bytes(item.path.as_os_str()))));
    }
    Ok((r.out, r.counts, row, set))
}

pub fn head(o: &Options, plugins: &[(String, String)]) -> String {
    match o.hunt.form {
        Form::Tree => String::new(),
        Form::List => "# offset, length, format, confidence, end, evidence, in\n".into(),
        Form::Json => {
            let mut r = Record::new("hunt", "");
            r.int("version", 1);
            r.text("pparse", env!("CARGO_PKG_VERSION"));
            let plugins: Vec<Value> = plugins.iter().map(|(id, v)| Value::Map(vec![(Value::Text("id"), Value::Text(id)), (Value::Text("version"), Value::Text(v))])).collect();
            r.raw("plugins", &crate::json::to_string(&Value::List(plugins)));
            r.end()
        }
    }
}

pub fn foot(o: &Options, c: &Counts, w: &Walked) -> String {
    let [sure, likely, weak] = c.levels;
    if o.hunt.form == Form::Json {
        let mut r = Record::new("end", "");
        let numbers = [("files", w.files), ("folders", w.folders), ("others", w.others), ("unreadable", w.failed), ("sure", sure), ("likely", likely), ("weak", weak)];
        for (k, n) in numbers.into_iter().chain([("places", c.places), ("skipped", c.skipped), ("not_kept", c.left), ("not_examined", c.unseen)]) {
            r.int(k, n);
        }
        return r.end();
    }
    let mut out = String::new();
    if w.files + w.failed != 1 || w.folders > 0 {
        out += &format!("# {} file{} in {} folder{}", w.files, if w.files == 1 { "" } else { "s" }, w.folders, if w.folders == 1 { "" } else { "s" });
        if w.others > 0 {
            out += &format!(", {} links, devices and the like not followed", w.others);
        }
        if w.failed > 0 {
            out += &format!(", {} not read", w.failed);
        }
        out.push('\n');
    }
    out += &format!("# {sure} sure, {likely} likely, {weak} weak; {} places looked at, {} bytes skipped\n", c.places, c.skipped);
    if c.hidden > 0 {
        let how = if o.hunt.form == Form::List { "--least weak" } else { "--all" };
        out += &format!("# {} are not shown: {how} shows all\n", c.hidden);
    }
    if c.left > 0 {
        out += &format!("# {} more were found and not kept: the memory for findings is used up (--memory)\n", c.left);
    }
    out
}
