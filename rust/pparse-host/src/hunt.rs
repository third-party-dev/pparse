//! `pparse hunt FILE`: what begins where in a file (spec/hunting.md). That is a parse by the plugin `hunt`, whose findings are the nodes. With
//! `--raw` there are only the places where a tag is, and with `--judge` what the plugins say to each of them.

mod catalog;
mod frames;
mod relate;
mod report;
mod search;

use std::io::Write;
use std::process::ExitCode;

use pparse_cbor::{Decoder, Limits, Value, encode_value};
use pparse_core::{Driver, EndState, Extent, FixedChoice, Match, NodeRef, ScanPolicy, Scanner, Store};

use report::{Counts, File, Form, LEVELS, Reasons, Report, Style};
use pparse_msg::hunt::Verdict;
use pparse_platform::SourceSet;
use pparse_platform::memory::Addresses;

use super::{Options, config, discover, os_error, print_stats};

pub const USAGE: &str = "
hunting (an option of the build):
  pparse hunt PATH... [--as tree|list|json] [--paths] [--map] [--all] [--reasons auto|always|never] [--jobs N]
                   [--everything] [--least sure|likely|weak] [--memory MIB] [--decoded MIB] [--contents N] [--levels N]
                   [--time SECONDS] [--range FROM-TO]... [--unsafe FROM-TO]...
                   [--parser hunt-disk|hunt-memory] [--plugins DIR]... [the other options of parse]   (what begins where in a file that no parser knows, such as an image of a disk)
                   [--catalog FILE]... [--no-catalog]
  pparse hunt FILE --raw | --judge [--plugins DIR]... [--stats]   (each place where something could begin: offset, format, tag, checks)

A finding has the range that the format can have at most, and says how sure it is: sure, likely or weak. Its end is exact, claimed by a
header, or open. --least is the least sure that is shown (default likely), and the rest is counted. --depth N and --dump show what the parsers of the formats make of the findings, too.
hunt goes on behind a finding whose end is right; --everything searches what is inside it, too. hunt-disk takes only findings that
begin at a multiple of 512, hunt-memory of 16. --memory is what the findings may take (default 256 MiB, beside the plugins): near it,
what is below them is dropped, and if they alone are too many, the rest is only counted. --batch N is how many places are looked at together, and changes no result.
What containers hold is searched, too: entries, what is unpacked, and gaps between them. The last field of such a finding says where it is. For all of the
hunt, 16 containers may be in one another (--levels), 100,000 things in containers (--contents), and 256 MiB and 20 times the file may be unpacked (--decoded).
What is behind a limit, encrypted or damaged is listed as not examined.
A PATH can also be memory that a source gives, if this pparse has one for it, such as dump:/tmp/core: each region of its map is hunted, and what is found has an address.
--range says which addresses (also FROM+LENGTH, and with 0x hexadecimal), and --unsafe which may be read though reading them can do harm. --time is when nothing more
is read: what was found until then is kept, and the report says what was not reached.
What no parser reads gets a name from a catalog, by some of its bytes or its extension: it is called named and not sure, likely or weak, and was not opened. --no-catalog
leaves out the catalogs that come with pparse and its plugins, and --catalog adds one that tools/catalog/make_catalog.py made.
With --raw there is a character for each check of the tag: + it passed, - it failed, ? it could not be tried, because the bytes are
not there. --judge adds what the plugin of the format says: no, undecided and why, or candidate with start, length, end, how much of it
was checked, and the evidence.";

#[derive(Default)]
pub struct Choices {
    /// The command is `hunt`.
    pub on: bool,
    pub raw: bool,
    pub judge: bool,
    pub everything: bool,
    pub batch: Option<u64>,
    pub memory: Option<u64>,
    pub decoded: Option<u64>,
    pub contents: Option<u64>,
    pub levels: Option<u64>,
    /// The place in `LEVELS` of the least that is shown.
    pub least: Option<usize>,
    pub form: Form,
    pub reasons: Reasons,
    pub map: bool,
    pub all: bool,
    pub paths: bool,
    /// For sources with addresses: what is hunted, if not all, and what may be read though the map calls it unsafe.
    pub ranges: Vec<Addresses>,
    pub allowed: Vec<Addresses>,
    /// Files with more formats without a parser, and whether pparse's own are left out.
    pub catalogs: Vec<String>,
    pub no_catalog: bool,
    /// Seconds after which nothing more is read.
    pub time: Option<u64>,
}

pub fn form(name: &str) -> Result<Form, String> {
    match name {
        "tree" => Ok(Form::Tree),
        "list" => Ok(Form::List),
        "json" => Ok(Form::Json),
        _ => Err(format!("--as takes tree, list or json, not {name}")),
    }
}

pub fn reasons(name: &str) -> Result<Reasons, String> {
    match name {
        "auto" => Ok(Reasons::Auto),
        "always" => Ok(Reasons::Always),
        "never" => Ok(Reasons::Never),
        _ => Err(format!("--reasons takes auto, always or never, not {name}")),
    }
}


pub fn level(name: &str) -> Result<Option<usize>, String> {
    LEVELS.iter().position(|l| *l == name).map(Some).ok_or_else(|| format!("--least takes sure, likely or weak, not {name}"))
}

pub fn addresses(option: &str, text: &str) -> Result<Addresses, String> {
    pparse_platform::memory::addresses(text).ok_or_else(|| format!("{option} takes FROM-TO or FROM+LENGTH, such as 0x7f0000000000+0x1000, not {text}"))
}

/// A number of MiB, as bytes.
pub fn size(option: &str, text: &str) -> Result<u64, String> {
    text.parse::<u64>().ok().filter(|n| *n > 0).and_then(|n| n.checked_mul(1 << 20)).ok_or_else(|| format!("{option} takes a number of MiB, not {text}"))
}

pub fn count(option: &str, text: &str) -> Result<u64, String> {
    text.parse().map_err(|_| format!("{option} takes a number, not {text}"))
}

/// The options of a hunt, on top of those of the profile.
pub fn choose(o: &Options, chosen: &mut Match, name: &[u8], scanner: &Scanner) -> Result<(), String> {
    if !o.hunt.on {
        return Ok(());
    }
    if chosen.plugin != PLUGIN {
        return Err(format!("{} does not hunt; --parser takes hunt, hunt-disk or hunt-memory", chosen.name));
    }
    let fixed = if let FixedChoice::Value(v) = &chosen.fixed { v.clone() } else { Vec::new() };
    let mut pairs = match Decoder::new(&fixed, Limits::DEFAULT).and_then(|mut d| d.value()) {
        Ok(Value::Map(pairs)) => pairs,
        _ => Vec::new(),
    };
    if o.hunt.everything {
        pairs.push((Value::Text("everything"), Value::Bool(true)));
    }
    if let Some(n) = o.hunt.batch {
        pairs.push((Value::Text("batch"), Value::Int(n.into())));
    }
    let formats = formats(scanner, name);
    pairs.push((Value::Text("name"), std::str::from_utf8(name).map_or(Value::Bytes(name), Value::Text)));
    pairs.push((Value::Text("formats"), Value::List(formats.iter().map(|f| Value::Text(f)).collect())));
    if !pairs.is_empty() {
        let mut out = Vec::new();
        encode_value(&mut out, &Value::Map(pairs));
        chosen.fixed = FixedChoice::Value(out);
    }
    Ok(())
}

/// The formats with an extension that a name has.
pub fn formats<'s>(scanner: &'s Scanner, name: &[u8]) -> Vec<&'s str> {
    scanner.named(name).take(16).map(|e| e.name.as_str()).collect()
}

const PLUGIN: &str = "hunt";

pub fn hunt(mut o: Options) -> Result<ExitCode, String> {
    let one = o.hunt.raw || o.hunt.judge || o.dump.is_some() || o.depth.is_some() || o.record.is_some() || o.size.is_some() || o.resume.is_some();
    if let Some(p) = o.positional.iter().find(|p| one && pparse_core::is_source(p) && !std::path::Path::new(p).exists()) {
        return Err(format!("{p}: --raw, --judge, --dump, --depth, --record, --size and --resume are for one file: save the range with get --bytes first"));
    }
    if o.hunt.raw || o.hunt.judge {
        return raw(o);
    }
    o.hunt.on = true;
    o.parser.get_or_insert_with(|| PLUGIN.into());
    // These are about one parse, and those of `parse`.
    if o.dump.is_some() || o.depth.is_some() || o.record.is_some() || o.size.is_some() || o.resume.is_some() {
        return super::parse(o);
    }
    search::search(o)
}

fn style(o: &Options) -> Style {
    let h = &o.hunt;
    Style { form: h.form, reasons: h.reasons, least: h.least.unwrap_or(1), map: h.map, all: h.all, paths: h.paths, quiet: false }
}

/// The report about a parse of one file.
pub fn print(out: &mut impl Write, store: &Store, root: NodeRef, o: &Options, scanner: &Scanner, version: &dyn Fn(&str) -> Option<String>) {
    let given = o.positional.first().map_or("", String::as_str);
    let size = store.sources().next().map_or(0, |s| if let EndState::Final(n) | EndState::Pending(n) = s.end { n } else { 0 });
    let file = File { id: "1".into(), parent: None, name: given.as_bytes(), depth: 0, url: search::url(given), size, late: false, region: None };
    let mut r = Report::new(store, scanner, version, style(o), file);
    r.file(root);
    r.end();
    let counts = r.counts;
    let _ = out.write_all((search::head(o, &[], &[]) + &r.out + &search::foot(o, &[], &counts, &search::Walked { files: 1, ..Default::default() })).as_bytes());
}

fn raw(o: Options) -> Result<ExitCode, String> {
    let [file] = &o.positional[..] else { return Err("hunt takes one FILE".into()) };
    let reg = discover(&o)?;
    let (set, _) = reg.plugin_set();
    let (mut store, mut sources) = (Store::new(), SourceSet::new());
    let added = if file.starts_with("http://") || file.starts_with("https://") { sources.add_url(&mut store, file) } else { sources.add_file(&mut store, file.as_ref()) };
    let source = added.map_err(|e| format!("{file}: {}", os_error(e)))?;
    let length = match store.source(source).map(|s| s.end) {
        Ok(EndState::Final(n) | EndState::Pending(n)) => n,
        _ => 0,
    };
    let space = Extent { source, offset: 0, length };
    let mut driver = Driver::new(store, set, sources, ScanPolicy::default(), config(&o));
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    let quiet = |_| super::QUIET.to_string();
    let title = if o.hunt.judge { "# judged hits: offset, format, tag, checks, verdict" } else { "# raw hits, not judged: offset, format, tag, checks" };
    writeln!(out, "{title}").map_err(quiet)?;
    let (mut count, mut from) = (0u64, (length > 0).then_some(0));
    while let Some(offset) = from {
        let found = driver.sweep_range(space, Extent { source, offset, length: length - offset }, None, 1, 65_536);
        for h in &found.hits {
            let (entry, tag, checks) = found.matcher.about(h.tag);
            write!(out, "{}\t{entry}\t{tag}\t", h.offset).map_err(quiet)?;
            for n in 0..checks {
                let mark = if h.passed >> n & 1 == 1 { "+" } else if h.unknown >> n & 1 == 1 { "?" } else { "-" };
                out.write_all(mark.as_bytes()).map_err(quiet)?;
            }
            if o.hunt.judge {
                let said = driver.judge_hit(space, entry, tag, h.offset);
                out.write_all(b"\t").and_then(|()| told(&mut out, &said)).map_err(quiet)?;
            }
            writeln!(out).map_err(quiet)?;
        }
        count += found.hits.len() as u64;
        from = found.next;
    }
    writeln!(out, "# {count} hits in {length} bytes").map_err(quiet)?;
    out.flush().map_err(quiet)?;
    print_stats(&o);
    Ok(ExitCode::SUCCESS)
}

fn told(out: &mut impl Write, verdict: &[u8]) -> std::io::Result<()> {
    match Verdict::decode(verdict, &Limits::DEFAULT) {
        Ok(Verdict::Candidate(c)) => {
            write!(out, "candidate {} {} {} {}{} {}", c.start, c.length, c.end.name(), c.checked, if c.part { " part" } else { "" }, c.evidence.join(","))?;
            c.variant.map_or(Ok(()), |v| write!(out, " {v}"))
        }
        Ok(Verdict::Undecided(why)) => write!(out, "undecided {why}"),
        _ => out.write_all(b"no"),
    }
}
