//! `pparse hunt FILE`: where the tags of formats are in a file (spec/hunting.md). These are bare hits: nothing has judged them yet, and
//! most of those in ordinary data are nothing.

use std::io::Write;
use std::process::ExitCode;

use pparse_core::{Driver, EndState, Extent, ScanPolicy, Store};
use pparse_platform::SourceSet;

use super::{Options, config, discover, os_error, print_stats};

pub const USAGE: &str = "
hunting (an option of the build):
  pparse hunt FILE [--plugins DIR]... [--stats]   (places where something could begin: offset, format, tag, checks)

hunt prints raw hits. A hit says where to look, and not what is there. There is a character for each check of the tag: + it passed,
- it failed, ? it could not be tried, because the bytes are not there.";

pub fn hunt(o: Options) -> Result<ExitCode, String> {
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
    writeln!(out, "# raw hits, not judged: offset, format, tag, checks").map_err(quiet)?;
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
