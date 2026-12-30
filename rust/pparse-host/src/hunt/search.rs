//! `pparse hunt PATH...`: files, and all that is in folders. Each file has a store of its own, which is dropped when its report is written, and
//! several are hunted at once. The report has them in the order of the walk, so that it is the same each time. What waits for its turn is
//! limited: memory depends on the files that are being worked on, not on how many there are.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use pparse_core::identity::quote;
use pparse_core::{Driver, EndState, Extent, Match, NodeRef, Resolver, RunState, ScanPolicy, Scanner, Store};
use pparse_msg::source::{Entry, Kind, Reason, Stability};
use pparse_platform::memory::{AGAIN, Memory, Piece, inside};
use pparse_platform::source::NoByte;
use pparse_platform::{PluginSet, ReadAt, Registry, SourceSet};

use super::catalog::{Catalog, Names};
use super::relate::{List, Parse, Related, Row, Who, gather, relate};
use super::report::{Disk, Record, Region, place, shown, slice};
use super::*;
use crate::{QUIET, source};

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
    /// What gives memory, its regions, and ranges and files that were not read.
    pub sources: u64,
    pub regions: u64,
    pub not_read: u64,
}

enum What {
    File,
    Folder,
    /// The kind, and where a link leads.
    Other(&'static str, Option<PathBuf>),
    Failed(String),
    /// A source of memory, and a piece of its map.
    Source(Arc<Memory>),
    Piece(Arc<Memory>, Piece),
    /// A file that a source has this name for.
    Object(Arc<Memory>, Vec<u8>),
    /// The time was up before anybody looked at it.
    Late,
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
    programs: source::Programs,
    given: std::vec::IntoIter<String>,
    /// The number and the depth of a folder, and what is left of it, the next at the end.
    folders: Vec<(u64, usize, Vec<PathBuf>)>,
    /// The folder that was named.
    top: PathBuf,
    count: u64,
    /// The source that it is in: its number, what it is, and what is left of its map, the next at the end.
    memory: Option<(u64, String, Arc<Memory>, Vec<Piece>)>,
    /// The same for one that holds names.
    names: Option<(u64, String, Arc<Memory>, std::vec::IntoIter<Entry>)>,
    /// One that was opened before the walk.
    opened: Option<Memory>,
    ranges: Vec<Addresses>,
    allowed: Vec<Addresses>,
    until: Option<Instant>,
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
        if let Some((parent, locator, memory, pieces)) = &mut self.memory {
            if let Some(piece) = pieces.pop() {
                self.count += 1;
                let (label, from) = match &piece {
                    Piece::Region { region, .. } => (region.parts.first().and_then(|p| p.label.as_ref()), region.from),
                    Piece::Not { from, label, .. } => (label.as_ref(), *from),
                };
                // Its name, for what belongs together: a file that is mapped can name others that are.
                let name = label.map(|l| l.as_bytes().to_vec()).unwrap_or_default();
                let path = (0..name.len()).find(|i| name[*i] == b'/' && (*i == 0 || name[*i - 1] == b' '));
                let way = path.map_or_else(|| format!("{from:#x}").into_bytes(), |i| name[i + 1..].to_vec());
                return Some(Item { id: self.count, parent: Some(*parent), path: PathBuf::from(&*locator), name, depth: 1, what: What::Piece(memory.clone(), piece), way: Some(way) });
            }
            self.memory = None;
        }
        if let Some((parent, locator, memory, names)) = &mut self.names {
            if let Some(Entry { name, kind, .. }) = names.next() {
                self.count += 1;
                let what = match kind {
                    Kind::Namespace => What::Failed("names in names are not opened".into()),
                    Kind::Link => What::Other("link", None),
                    Kind::Special => What::Other("special", None),
                    Kind::Bytes | Kind::Both => What::Object(memory.clone(), name.clone()),
                };
                return Some(Item { id: self.count, parent: Some(*parent), path: inside(locator, &name).into(), way: Some(name.clone()), name, depth: 1, what });
            }
            self.names = None;
        }
        while let Some((id, depth, names)) = self.folders.last_mut() {
            let (id, depth) = (*id, *depth);
            match names.pop() {
                Some(path) => return Some(self.item(path, Some(id), depth, false)),
                None => _ = self.folders.pop(),
            }
        }
        let given = self.given.next()?;
        if source::known(&self.programs, &given) {
            self.count += 1;
            let id = self.count;
            let what = match self.opened.take().map_or_else(|| source::open(&self.programs, &given), Ok) {
                Ok(mut m) => {
                    m.until(self.until);
                    let names = m.names.as_mut().map(std::mem::take);
                    let (m, mut pieces) = { let pieces = m.pieces(&self.ranges, &self.allowed); (Arc::new(m), pieces) };
                    pieces.reverse();
                    self.memory = Some((id, given.clone(), m.clone(), pieces));
                    self.names = names.map(|n| (id, given.clone(), m.clone(), n.into_iter()));
                    What::Source(m)
                }
                Err(e) => What::Failed(e),
            };
            return Some(Item { id, parent: None, name: given.as_bytes().to_vec(), path: given.into(), depth: 0, what, way: None });
        }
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
    disks: Vec<Disk>,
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
    /// The disks in them that are in a group.
    disks: BTreeMap<Who, Vec<Disk>>,
    folder: u64,
    counts: Counts,
    walked: Walked,
    failed: Option<String>,
}

pub fn search(o: Options) -> Result<ExitCode, String> {
    if o.positional.is_empty() {
        return Err(format!("hunt takes one or more PATHs; {}", crate::help::hint(Some("hunt"))));
    }
    pparse_platform::give_back_memory();
    let there = |one: &str| std::fs::metadata(one).map(|_| ()).map_err(|e| if pparse_core::is_source(one) { pparse_platform::memory::unknown(one) } else { os_error(e) });
    // A single thing that isn't there is a mistake and not a finding.
    if let [one] = &o.positional[..] {
        if !is_web(one) && !pparse_core::is_source(one) {
            there(one).map_err(|e| format!("{one}: {e}"))?;
        }
    }
    let reg = discover(&o)?;
    let catalog = Catalog::load(&o.hunt.catalogs, !o.hunt.no_catalog, &o.plugins, &reg.scanner())?;
    let catalog = catalog.as_ref();
    let about = catalog.map_or(&[][..], |c| &c.about);
    let programs = o.programs.get().cloned().unwrap_or_default();
    let mut opened = None;
    if let [one] = &o.positional[..] {
        if source::known(&programs, one) {
            opened = Some(source::open(&programs, one).map_err(|e| format!("{one}: {e}"))?);
        } else if !is_web(one) {
            there(one).map_err(|e| format!("{one}: {e}"))?;
        }
    }
    let memory = o.positional.iter().any(|p| source::known(&programs, p));
    if !memory && !(o.hunt.ranges.is_empty() && o.hunt.allowed.is_empty()) {
        return Err("--range and --unsafe are for memory that a source gives, such as dump:/tmp/core".into());
    }
    let until = o.hunt.time.and_then(|t| Instant::now().checked_add(Duration::from_secs(t)));
    // What is wrong for all files is said once.
    let mut parser = reg.scanner().match_for(o.parser.as_deref().unwrap_or(PLUGIN)).ok_or_else(|| format!("no plugin provides {}", o.parser.as_deref().unwrap_or(PLUGIN)))?;
    choose(&o, &mut parser, b"", &reg.scanner())?;
    let folders = memory || o.positional.iter().any(|p| Path::new(p).is_dir());
    let jobs = o.jobs.unwrap_or(if folders { std::thread::available_parallelism().map_or(1, |n| n.get().min(4)) } else { 1 }).clamp(1, 64);
    let plugins: Vec<(String, String)> = reg.plugins().map(|p| (p.id.clone(), p.version.clone())).collect();
    print!("{}", head(&o, about, &plugins));
    let walk = Walk { given: o.positional.clone().into_iter(), folders: Vec::new(), top: PathBuf::new(), count: 0, programs, memory: None, names: None, opened, ranges: o.hunt.ranges.clone(), allowed: o.hunt.allowed.clone(), until };
    let shared = Mutex::new(Shared { walk, taken: 0, written: 0, ready: BTreeMap::new(), rows: Vec::new(), disks: BTreeMap::new(), folder: 0, counts: Counts::default(), walked: Walked::default(), failed: None });
    let room = Condvar::new();
    std::thread::scope(|s| {
        for _ in 1..jobs {
            // As much as the main thread has, for the same reason.
            let _ = std::thread::Builder::new().stack_size(super::super::STACK).spawn_scoped(s, || run(&o, &reg, catalog, jobs, until, &shared, &room));
        }
        run(&o, &reg, catalog, jobs, until, &shared, &room);
    });
    let mut s = shared.into_inner().unwrap_or_else(|e| e.into_inner());
    if let Some(e) = s.failed {
        return Err(e);
    }
    print!("{}", s.groups(&o, &reg, catalog, until));
    print!("{}", foot(&o, about, &s.counts, &s.walked));
    std::io::stdout().flush().map_err(super::super::written)?;
    print_stats(&o);
    Ok(if s.walked.failed > 0 { ExitCode::from(1) } else { ExitCode::SUCCESS })
}

/// A file that nobody looked at, but which is there.
fn empty(item: &Item) -> Row {
    Row { who: Who::Id(item.id), path: item.way.clone().unwrap_or_default(), formats: Vec::new(), names: Some(Vec::new()), ids: Vec::new() }
}

impl Shared {
    /// What belongs together in the folder that is complete.
    fn groups(&mut self, o: &Options, reg: &Registry, catalog: Option<&Catalog>, until: Option<Instant>) -> String {
        let (rows, disks) = (std::mem::take(&mut self.rows), std::mem::take(&mut self.disks));
        if rows.is_empty() {
            return String::new();
        }
        let scanner = reg.scanner();
        let (related, _) = relate(reg, &scanner, reg.plugin_set().0, rows, 0);
        let folder = self.folder.to_string();
        let mut text = related.print(o.hunt.form, 1, &folder, &|who| if let Who::Id(n) = who { n.to_string() } else { String::new() });
        self.walked.not_read += u64::from(Together { o, reg, scanner: &scanner, catalog, until }.open(&related, &disks, &folder, &mut 0, 1, &mut text, &mut self.counts));
        text
    }
}

/// One job: take what is next, make its report, and write all that is due.
#[allow(clippy::too_many_arguments)]
fn run(o: &Options, reg: &Registry, catalog: Option<&Catalog>, jobs: usize, until: Option<Instant>, shared: &Mutex<Shared>, room: &Condvar) {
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
            let Some(mut item) = s.walk.next() else { return };
            s.taken += 1;
            if until.is_some_and(|t| Instant::now() >= t) {
                item.what = match item.what {
                    What::File | What::Object(..) => What::Late,
                    What::Piece(m, Piece::Region { region: r, .. }) => What::Piece(m, Piece::Not { from: r.from, to: r.to, label: r.parts.first().and_then(|p| p.label.clone()), why: "time" }),
                    other => other,
                };
            }
            *s.walked.count(&item.what) += 1;
            item
        };
        let id = item.id;
        let mut disks = Vec::new();
        let made = match item.what {
            What::File => {
                let own = set.take().unwrap_or_else(|| reg.plugin_set().0);
                one(o, reg, &scanner, catalog, own, &item, None, until).map(|m| {
                    set = Some(m.set);
                    disks = m.disks;
                    (m.text, m.counts, Some(m.row), (0, m.late as u64))
                })
            }
            What::Piece(ref memory, Piece::Region { ref region, allowed }) => {
                let mut own = set.take();
                let made = hunted(o, reg, &scanner, catalog, &mut own, &item, memory, region, allowed, until);
                set = own;
                made
            }
            // What was copied in time is judged, however long that takes.
            What::Object(ref memory, ref name) => memory.object(name, until).and_then(|copy| {
                let own = set.take().unwrap_or_else(|| reg.plugin_set().0);
                let m = one(o, reg, &scanner, catalog, own, &item, Some((Box::new(copy), None, String::new())), None)?;
                set = Some(m.set);
                Ok((m.text, m.counts, Some(m.row), (0, m.late as u64)))
            }),
            // It is there, whatever it leads to.
            What::Other("link", _) => Ok((other(o, &item), Counts::default(), Some(empty(&item)), (0, 0))),
            _ => Ok((other(o, &item), Counts::default(), None, (0, 0))),
        };
        let (top, inside) = (item.parent.is_none(), item.way.is_some());
        let mut s = lock();
        match made {
            Ok((text, counts, row, (regions, not_read))) => {
                s.walked.regions += regions;
                s.walked.not_read += not_read;
                s.ready.insert(id, Made { text, counts, row: row.filter(|_| inside), disks, top });
            }
            Err(e) => {
                // A file that can't be read is said, and the hunt goes on.
                *s.walked.count(&item.what) -= 1;
                s.walked.failed += 1;
                let item = Item { what: What::Failed(e), ..item };
                let row = inside.then(|| empty(&item));
                s.ready.insert(id, Made { text: other(o, &item), counts: Counts::default(), row, disks, top });
            }
        }
        while let Some(Made { mut text, counts, row, disks, top }) = { let next = s.written + 1; s.ready.remove(&next) } {
            s.written += 1;
            s.counts.add(&counts);
            if top {
                text.insert_str(0, &s.groups(o, reg, catalog, until));
                s.folder = s.written;
            }
            // One more than are related, so that the report can say that there are more.
            if let Some(row) = row {
                if !disks.is_empty() {
                    s.disks.insert(row.who, disks);
                }
                s.rows.push(row);
            }
            if std::io::stdout().write_all(text.as_bytes()).is_err() {
                s.failed.get_or_insert(QUIET.into());
            }
        }
        room.notify_all();
    }
}

impl Walked {
    fn count(&mut self, what: &What) -> &mut u64 {
        match what {
            What::File | What::Object(..) => &mut self.files,
            What::Folder => &mut self.folders,
            What::Other(..) => &mut self.others,
            What::Failed(_) => &mut self.failed,
            What::Source(_) => &mut self.sources,
            What::Piece(_, Piece::Region { .. }) => &mut self.regions,
            What::Piece(_, Piece::Not { .. }) | What::Late => &mut self.not_read,
        }
    }
}

/// What is said about something that isn't hunted.
fn other(o: &Options, item: &Item) -> String {
    let name = shown(&item.name);
    if let What::Piece(_, Piece::Not { from, to, why, .. }) = &item.what {
        return skipped(o, &Skipped { id: Some(item.id), parent: item.parent.map(|p| p.to_string()), label: Some(&item.name).filter(|n| !n.is_empty()), from: *from, to: *to, why, error: None, depth: item.depth });
    }
    if o.hunt.form == Form::Json {
        let kind = match item.what { What::Folder => "folder", What::Failed(_) => "unreadable", What::Source(_) => "source", What::Late => "skipped", _ => "other" };
        let mut r = Record::new(kind, &item.id.to_string());
        r.opt("parent", item.parent.map(|p| p.to_string()).as_deref());
        r.name("name", Some(&item.name));
        match &item.what {
            What::Failed(e) => r.text("error", e),
            What::Late => r.text("why", "time"),
            What::Source(m) => {
                r.text("path", &String::from_utf8_lossy(&item.name));
                r.text("stability", m.about.stability.name());
                if !m.whole {
                    r.yes("partial");
                }
            }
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
        What::Late if list => format!("# not reached: {whole}: the time was up (--time)\n"),
        What::Late => format!("{:pad$}{name}  not reached: the time was up\n", ""),
        What::Source(m) => {
            let mut out = if list { String::new() } else { format!("{:pad$}{name}\n", "") };
            if !m.whole {
                out += if m.names.is_some() { "# it has more names than are read\n" } else { "# the map has more ranges than are read\n" };
            }
            out
        }
        What::File | What::Object(..) | What::Piece(..) => String::new(),
    }
}

/// Memory that was not read.
struct Skipped<'a> {
    id: Option<u64>,
    parent: Option<String>,
    label: Option<&'a Vec<u8>>,
    from: u64,
    to: u64,
    why: &'a str,
    error: Option<&'a str>,
    depth: usize,
}

fn skipped(o: &Options, s: &Skipped) -> String {
    let place = place(s.from, s.to, s.label.map(Vec::as_slice));
    let why = match (s.why, s.error) {
        (_, Some(e)) => format!("not read: {e}"),
        ("time", _) => "not reached: the time was up".into(),
        ("unsafe", _) => "not read: unsafe (--unsafe)".into(),
        (why, _) => format!("not read: {why}"),
    };
    match o.hunt.form {
        Form::Json => {
            let mut r = Record::new("skipped", &s.id.map(|n| n.to_string()).unwrap_or_default());
            r.opt("parent", s.parent.as_deref());
            r.name("name", s.label.map(Vec::as_slice));
            r.address("address", s.from);
            r.int("size", s.to - s.from);
            r.text("why", s.why);
            r.opt("error", s.error);
            r.end()
        }
        // What the user didn't ask for, and what nobody can read, is only counted: a program has many of these.
        _ if !o.hunt.all && (s.why == "range" || s.why == "unreadable" && s.error.is_none()) => String::new(),
        Form::List => format!("# {place}: {why}\n"),
        Form::Tree => format!("{:pad$}{place}  {why}\n", "", pad = 2 * s.depth),
    }
}

/// The report about something, its row, and how many regions were read beside the first and how many ranges were not.
type Said = (String, Counts, Option<Row>, (u64, u64));

/// Hunt a region of memory. First as it is; if a read fails or the source is slow or moving, a copy of what can be read.
#[allow(clippy::too_many_arguments)]
fn hunted(o: &Options, reg: &Registry, scanner: &Scanner, catalog: Option<&Catalog>, set: &mut Option<PluginSet>, item: &Item, memory: &Memory, r: &pparse_platform::memory::Region, allowed: bool, until: Option<Instant>) -> Result<Said, String> {
    let locator = item.path.to_string_lossy();
    let label = Some(item.name.as_slice()).filter(|n| !n.is_empty());
    let mut copied = memory.copied();
    let mut tries = 0;
    loop {
        let state = memory.state();
        let changed = |tries: &mut usize| {
            *tries += 1;
            if *tries > AGAIN { Err(format!("it changed {tries} times while it was read")) } else { memory.renew(state) }
        };
        let own = |set: &mut Option<PluginSet>| set.take().unwrap_or_else(|| reg.plugin_set().0);
        if !copied {
            let mut w = memory.window(r.from, r.to);
            w.allowed = allowed;
            let missed = w.missed.clone();
            let region = Region { address: r.from, locator: &locator, label, parts: &r.parts, state, read: None };
            let made = one(o, reg, scanner, catalog, own(set), item, Some((Box::new(w), Some(region), String::new())), until);
            match missed.lock().unwrap_or_else(|e| e.into_inner()).take() {
                Some((_, NoByte::Reason(Reason::Changed))) => {
                    changed(&mut tries)?;
                    continue;
                }
                // After its time a source gives nothing.
                Some(_) if !until.is_some_and(|t| Instant::now() >= t) => {
                    copied = true;
                    continue;
                }
                _ => {}
            }
            let m = made?;
            *set = Some(m.set);
            return Ok((m.text, m.counts, Some(m.row), (0, m.late as u64)));
        }
        let read = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let Ok((pieces, holes)) = memory.copy(r.from, r.to, allowed, until) else {
            changed(&mut tries)?;
            continue;
        };
        let (mut text, mut counts, mut row) = (String::new(), Counts::default(), None);
        let regions = pieces.len() as u64;
        for (n, piece) in pieces.into_iter().enumerate() {
            let parts: Vec<_> = r.parts.iter().filter(|p| p.start < piece.to && p.start + p.length > piece.from).map(|p| {
                let (a, b) = (p.start.max(piece.from), (p.start + p.length).min(piece.to));
                pparse_msg::source::Mapped { start: a, length: b - a, ..p.clone() }
            }).collect();
            let label = parts.first().and_then(|p| p.label.as_ref()).map(|l| l.as_bytes());
            let region = Region { address: piece.from, locator: &locator, label, parts: &parts, state, read: (memory.about.stability == Stability::Moving).then_some(read) };
            let more = if n > 0 { format!(":{}", n + 1) } else { String::new() };
            // What was copied in time is judged, however long that takes: nothing is read for it.
            let m = one(o, reg, scanner, catalog, own(set), item, Some((Box::new(piece), Some(region), more)), None)?;
            *set = Some(m.set);
            text += &m.text;
            counts.add(&m.counts);
            row = row.or(Some(m.row));
        }
        for h in &holes {
            let why = if h.why.is_some() { "unreadable" } else { "time" };
            text += &skipped(o, &Skipped { id: None, parent: item.parent.map(|p| p.to_string()), label: label.map(|_| &item.name), from: h.from, to: h.to, why, error: h.why.as_deref(), depth: item.depth });
        }
        // The region is counted already.
        return Ok((text, counts, row, (regions.wrapping_sub(1), holes.len() as u64)));
    }
}

/// What a hunt of one file or region came to.
struct Hunted {
    text: String,
    counts: Counts,
    row: Row,
    set: PluginSet,
    late: bool,
    /// The disks in it that are in a group.
    disks: Vec<Disk>,
}

/// The bytes that a source gave, where they are if that is memory, and what is added to the number of the item.
type Bytes<'a> = (Box<dyn ReadAt>, Option<Region<'a>>, String);

/// Hunt one file, or bytes of memory. The plugins come back, to be used for the next one.
#[allow(clippy::too_many_arguments)]
fn one(o: &Options, reg: &Registry, scanner: &Scanner, catalog: Option<&Catalog>, set: PluginSet, item: &Item, memory: Option<Bytes>, until: Option<Instant>) -> Result<Hunted, String> {
    let (mut store, mut sources) = (Store::new(), SourceSet::new());
    let given = item.path.to_str().filter(|p| is_web(p));
    let memory_free = memory.is_none();
    let (reader, region, more) = memory.map_or((None, None, String::new()), |(b, r, m)| (Some(b), r, m));
    let source = match (reader, given) {
        (Some(b), _) => sources.add_reader(&mut store, &item.path.to_string_lossy(), b, false),
        (_, Some(u)) => sources.add_url(&mut store, u),
        _ => sources.add_file(&mut store, &item.path),
    }
    .map_err(os_error)?;
    let size = match store.source(source).map(|s| s.end) {
        Ok(EndState::Final(n) | EndState::Pending(n)) => n,
        _ => 0,
    };
    let base = item.name.rsplit(|b| *b == b'/').next().unwrap_or(&item.name);
    let mut driver = parse(o, store, set, sources, until);
    let root = begun(o, reg, scanner, &mut driver, base, Extent { source, offset: 0, length: size })?;
    let mut late = driver.stopped();
    // What belongs together is only known of what was read.
    let (row, lists) = if late { (empty(item), Vec::new()) } else { gather(&mut driver, scanner, root, item.id, item.way.as_deref().unwrap_or(&[])) };
    let names = match catalog {
        Some(c) if !late => c.names(&mut driver, root, region.is_none().then_some(base)),
        _ => Names::default(),
    };
    let (store, mut set, _) = driver.into_parts();
    let version = |id: &str| reg.plugin(id).map(|p| p.version.clone());
    let file = File {
        id: format!("{}{more}", item.id),
        parent: item.parent.map(|p| p.to_string()),
        name: &item.name,
        depth: item.depth,
        url: match &region {
            Some(r) => slice(r.locator, r.address, size),
            None if matches!(item.what, What::Object(..)) => item.path.to_string_lossy().into_owned(),
            None => given.map_or_else(|| file_url(&item.path), String::from),
        },
        size,
        late,
        region,
        volumes: &[],
    };
    let (id, url) = (file.id.clone(), file.url.clone());
    let mut style = style(o);
    style.quiet = item.parent.is_some() && !style.all && style.form == Form::Tree;
    let lists_of: Vec<_> = lists.iter().map(|l| l.of).collect();
    let groups = related(reg, scanner, &mut set, lists);
    let mut r = Report::new(&store, scanner, &version, style, file);
    r.related = groups;
    r.names = names;
    r.file(root);
    r.end();
    // A disk in memory, or that a source has a name for, can't be opened once more by its path.
    let (mut disks, mut groups) = (Vec::new(), Vec::new());
    if memory_free && !late {
        disks = r.disks(root, &url);
        for f in &lists_of {
            if let (Some(related), Some(urls)) = (r.related.get(f), r.urls.get(f)) {
                groups.push((related.clone(), urls.iter().map(|(c, path)| (Who::Node(*c), r.disks(*c, path))).collect::<BTreeMap<_, _>>()));
            }
        }
    }
    let (mut text, mut counts, region) = r.region();
    if style.form == Form::List && item.parent.is_some() && !text.is_empty() {
        let title = region.map_or_else(|| shown(&bytes(item.path.as_os_str())), |r| format!("{} {}", shown(r.locator.as_bytes()), place(r.address, r.address + size, r.label)));
        text.insert_str(0, &format!("# {title}\n"));
    }
    let mut done = 0;
    for (related, disks) in groups {
        late |= Together { o, reg, scanner, catalog, until }.open(&related, &disks, &id, &mut done, item.depth + 1, &mut text, &mut counts);
    }
    Ok(Hunted { text, counts, row, set, late, disks })
}

/// A driver for a hunt.
fn parse(o: &Options, store: Store, set: PluginSet, sources: SourceSet, until: Option<Instant>) -> Parse {
    let mut driver = Driver::new(store, set, sources, ScanPolicy::default(), config(o));
    if let Some(t) = until {
        driver.halt_when(move || Instant::now() >= t);
    }
    driver
}

/// The root of a hunt that went as far as it could. `name`: what its bytes are called.
fn begun(o: &Options, reg: &Registry, scanner: &Scanner, driver: &mut Parse, name: &[u8], span: Extent) -> Result<NodeRef, String> {
    let mut chosen: Match = scanner.match_for(o.parser.as_deref().unwrap_or(PLUGIN)).ok_or("the plugin hunt is not there")?;
    choose(o, &mut chosen, name, scanner)?;
    let data = reg.profile(&chosen.name).and_then(|p| p.data());
    // Of a finding, only the root of its format.
    let depth = Some(2);
    driver.policy_mut().depth = depth;
    let (root, state) = scanner.open(driver, &chosen, span, &mut |_: &str| data.clone()).map_err(|e| format!("the hunt can't begin: {e:?}"))?;
    if state == RunState::Idle {
        driver.policy_mut().depth = depth;
        driver.load_all(root).map_err(|e| format!("the hunt failed: {e:?}"))?;
    }
    // Nothing found and nothing looked for are not the same.
    if let Some((_, e)) = driver.store.errors(root).unwrap_or_default().first() {
        return Err(format!("the hunt failed: {}", e.message));
    }
    Ok(root)
}

/// The groups in the containers of a file, by their findings.
fn related(reg: &Registry, scanner: &Scanner, set: &mut PluginSet, lists: Vec<List>) -> BTreeMap<NodeRef, Related> {
    let mut groups = BTreeMap::new();
    for l in lists {
        let own = std::mem::take(set);
        let (related, back) = relate(reg, scanner, own, l.rows, l.left);
        *set = back;
        groups.insert(l.of, related);
    }
    groups
}

/// What a parser takes that needs the other disks of its group (spec/step-contract.md, "What the user gives beside the file").
const VOLUMES: &str = "volumes";
/// Disks of a group that its title names, beside the first.
const NAMED: usize = 10;

/// Hunts in groups of disks.
struct Together<'a> {
    o: &'a Options,
    reg: &'a Registry,
    scanner: &'a Scanner,
    catalog: Option<&'a Catalog>,
    until: Option<Instant>,
}

impl Together<'_> {
    /// Open each group of disks that is complete once more, with all of its disks, and hunt in the volumes that none of them has alone. `disks`: those of each row,
    /// by what it is about. `done`: how many volumes have a number already. Says whether the time was up.
    #[allow(clippy::too_many_arguments)]
    fn open(&self, related: &Related, disks: &BTreeMap<Who, Vec<Disk>>, parent: &str, done: &mut usize, depth: usize, text: &mut String, counts: &mut Counts) -> bool {
        let mut late = false;
        for g in &related.groups {
            let (Some(group), Some(e)) = (&g.group, self.scanner.entry(&g.format)) else { continue };
            let takes = self.reg.plugin(&e.plugin).is_some_and(|p| p.manifest().takes.contains(&VOLUMES));
            if !g.missing.is_empty() || !g.copies.is_empty() || g.left.iter().any(|n| *n > 0) || !takes {
                continue;
            }
            let rows: Vec<&Row> = std::iter::once(&g.anchor).chain(&g.members).filter_map(|i| related.rows.get(*i)).collect();
            let mut all: Vec<&Disk> = Vec::new();
            for d in rows.iter().filter_map(|r| disks.get(&r.who)).flatten().filter(|d| d.format == g.format && d.group == *group) {
                if !all.iter().any(|a| a.id == d.id) {
                    all.push(d);
                }
            }
            let Some(first) = all.iter().position(|d| !d.contents.is_empty()).filter(|_| all.len() > 1) else { continue };
            let whole: BTreeSet<&[u8]> = all.iter().flat_map(|d| &d.contents).filter(|c| !c.2).map(|c| &c.0[..]).collect();
            let wanted: Vec<(&[u8], &str)> = all[first].contents.iter().filter(|c| !whole.contains(&c.0[..])).map(|c| (&c.0[..], c.1.as_str())).collect();
            if wanted.is_empty() {
                continue;
            }
            let names: Vec<String> = rows.iter().map(|r| shown(&r.path)).collect();
            let more = if names.len() > NAMED + 1 { format!(" and {} more", names.len() - NAMED - 1) } else { String::new() };
            let title = format!("{} with {}{more}", names[0], names[1..].iter().take(NAMED).cloned().collect::<Vec<_>>().join(", "));
            match self.o.hunt.form {
                Form::Json => {}
                Form::List => _ = writeln!(text, "# {title}: opened together, and pparse get needs --volumes for what follows"),
                Form::Tree => _ = writeln!(text, "{:pad$}{title}: opened together, and pparse get needs --volumes for what follows", "", pad = 2 * depth),
            }
            let others: Vec<String> = all.iter().enumerate().filter(|(n, _)| *n != first).map(|(_, d)| d.url.clone()).collect();
            late |= self.volumes(&others, &wanted, parent, *done, depth + 1, text, counts);
            *done += wanted.len();
        }
        late
    }

    /// Hunt in volumes of one group. All limits are for the group.
    #[allow(clippy::too_many_arguments)]
    fn volumes(&self, others: &[String], wanted: &[(&[u8], &str)], parent: &str, done: usize, depth: usize, text: &mut String, counts: &mut Counts) -> bool {
        let (o, reg, scanner) = (self.o, self.reg, self.scanner);
        let mut driver = parse(o, Store::new(), reg.plugin_set().0, SourceSet::new(), self.until);
        let mut spans: Vec<Result<Extent, String>> = Vec::new();
        {
            let mut open = |store: &mut Store, sources: &mut SourceSet, path: &[u8]| crate::open_file(o, store, sources, path);
            let mut resolver = Resolver::new(&mut driver, &mut open);
            let given = resolver.give(VOLUMES, &others.iter().map(String::as_str).collect::<Vec<_>>()).map_err(|e| e.text());
            for (_, url) in wanted {
                spans.push(given.clone().and_then(|_| resolver.resolve(&[*url]).and_then(|at| resolver.data(&at)).map_err(|e| e.text())));
            }
        }
        // What is in a volume is no disk of this group.
        driver.give(VOLUMES, Vec::new());
        let version = |id: &str| reg.plugin(id).map(|p| p.version.clone());
        let mut other = reg.plugin_set().0;
        for (n, ((name, url), span)) in wanted.iter().zip(spans).enumerate() {
            let id = format!("{parent}:{}", done + n + 1);
            let late = driver.stopped() || self.until.is_some_and(|t| Instant::now() >= t);
            let begun = span.and_then(|s| if late { Err("the time was up".into()) } else { begun(o, reg, scanner, &mut driver, b"", s).map(|root| (root, s.length)) });
            let (root, size) = match begun {
                Ok(b) => b,
                Err(why) => {
                    match o.hunt.form {
                        Form::Json => {
                            let mut r = Record::new("volume", &id);
                            r.text("parent", parent);
                            r.name("name", Some(name));
                            r.text("path", url);
                            r.texts("volumes", others);
                            r.text("error", &why);
                            *text += &r.end();
                        }
                        Form::List => _ = writeln!(text, "# not read: {}: {why}", shown(name)),
                        Form::Tree => _ = writeln!(text, "{:pad$}{}  not read: {why}", "", shown(name), pad = 2 * depth),
                    }
                    continue;
                }
            };
            let late = driver.stopped();
            let lists = if late { Vec::new() } else { gather(&mut driver, scanner, root, 0, &[]).1 };
            let names = match self.catalog {
                Some(c) if !late => c.names(&mut driver, root, None),
                _ => Names::default(),
            };
            let groups = related(reg, scanner, &mut other, lists);
            let file = File { id, parent: Some(parent.into()), name, depth, url: url.to_string(), size, late, region: None, volumes: others };
            let mut r = Report::new(&driver.store, scanner, &version, style(o), file);
            (r.related, r.names) = (groups, names);
            r.file(root);
            r.end();
            let (said, some, _) = r.region();
            if o.hunt.form == Form::List {
                let _ = writeln!(text, "# {}", shown(name));
            }
            *text += &said;
            counts.add(&some);
        }
        driver.stopped()
    }
}

/// `catalogs`: the id and version of those that give names.
pub fn head(o: &Options, catalogs: &[(String, String)], plugins: &[(String, String)]) -> String {
    match o.hunt.form {
        Form::Tree => String::new(),
        Form::List => "# offset, length, format, confidence, end, evidence, in\n".into(),
        Form::Json => {
            let mut r = Record::new("hunt", "");
            r.int("version", 1);
            r.text("pparse", env!("CARGO_PKG_VERSION"));
            let list = |l: &[(String, String)]| crate::json::to_string(&Value::List(l.iter().map(|(id, v)| Value::Map(vec![(Value::Text("id"), Value::Text(id)), (Value::Text("version"), Value::Text(v))])).collect()));
            r.raw("plugins", &list(plugins));
            if !catalogs.is_empty() {
                r.raw("catalogs", &list(catalogs));
            }
            r.end()
        }
    }
}

pub fn foot(o: &Options, catalogs: &[(String, String)], c: &Counts, w: &Walked) -> String {
    let [sure, likely, weak] = c.levels;
    if o.hunt.form == Form::Json {
        let mut r = Record::new("end", "");
        let numbers = [("files", w.files), ("folders", w.folders), ("others", w.others), ("unreadable", w.failed), ("sure", sure), ("likely", likely), ("weak", weak)];
        for (k, n) in numbers.into_iter().chain([("places", c.places), ("skipped", c.skipped), ("not_kept", c.left), ("not_examined", c.unseen)]) {
            r.int(k, n);
        }
        if !catalogs.is_empty() {
            r.int("named", c.named);
            r.int("named_more", c.named_more);
        }
        if w.sources + w.not_read > 0 || o.hunt.time.is_some() {
            r.int("regions", w.regions);
            r.int("not_read", w.not_read);
        }
        return r.end();
    }
    let mut out = String::new();
    if w.sources + w.not_read > 0 {
        let s = |n: u64| if n == 1 { "" } else { "s" };
        out += &format!("# {} region{} of memory in {} source{}, {} not read\n", w.regions, s(w.regions), w.sources, s(w.sources), w.not_read);
    }
    if (w.sources == 0 || w.files + w.failed + w.folders > 0) && (w.files + w.failed != 1 || w.folders > 0) {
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
    if c.named > 0 {
        let more = if c.named_more > 0 { format!("; {} more were not kept", c.named_more) } else { String::new() };
        out += &format!("# {} named by a catalog and not opened{more}\n", c.named);
    }
    if c.hidden > 0 {
        let how = if o.hunt.form == Form::List { "--least weak" } else { "--all" };
        out += &format!("# {} are not shown: {how} shows all\n", c.hidden);
    }
    if c.left > 0 {
        out += &format!("# {} more were found and not kept: the memory for findings is used up (--memory)\n", c.left);
    }
    out
}
