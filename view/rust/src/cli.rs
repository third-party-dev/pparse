//! The command line. The native app has it, too, since it is what starts a shared session.

use crate::{frames, server};
use serde_json::{Value as Json, json};
use std::ffi::OsString;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

pub const USAGE: &str = "usage:
  pparse-view tui FILE                a tmux window with all views of a file
  pparse-view tui VIEW FILE           one view in this terminal: tree, bytes, map, details, notes, overview
                                     or layers
  pparse-view connect FILE            the protocol (PROTOCOL.md) over stdin and stdout, in the session that all programs on this file share
  pparse-view serve [FILE]            the same in a session of its own; without FILE, the first request opens one
  pparse-view explore FILE [UNIPATH] [--json] [--depth N] [--fold SPEC]
  pparse-view ask FILE                requests as lines of JSON on stdin, answers as lines of JSON

options:
  --parser NAME     read the file as this format
  --plugins DIR     where the plugins of pparse are (more than once if need be). Else PPARSE_PLUGINS (separated as in PATH), or the folder
                    `plugins` beside this program";

pub struct Args {
    pub plugins: Vec<PathBuf>,
    pub parser: Option<String>,
    pub rest: Vec<OsString>,
    pub json: bool,
    pub depth: usize,
    pub fold: String,
}

/// `None`: the help was asked for and given.
pub fn args(args: impl Iterator<Item = OsString>, usage: &str) -> Result<Option<Args>, String> {
    let mut args = args;
    let mut out = Args { plugins: Vec::new(), parser: None, rest: Vec::new(), json: false, depth: 3, fold: "auto".into() };
    let mut names = false;
    while let Some(a) = args.next() {
        match a.to_str() {
            _ if names => out.rest.push(a),
            Some("--") => names = true,
            Some("--plugins") => out.plugins.push(PathBuf::from(args.next().ok_or("--plugins takes a folder")?)),
            Some("--json") => out.json = true,
            Some("--depth") => out.depth = args.next().and_then(|v| v.to_str().and_then(|v| v.parse().ok())).filter(|v| *v <= 64).ok_or("--depth takes a number from 0 to 64")?,
            Some("--fold") => {
                out.fold = args.next().and_then(|v| v.into_string().ok()).ok_or("--fold takes a mode")?;
                crate::explorer::Fold::parse(&out.fold)?;
            }
            Some("--parser") => out.parser = Some(args.next().and_then(|p| p.into_string().ok()).ok_or("--parser takes a name")?),
            Some("--help" | "-h") => {
                println!("{usage}");
                return Ok(None);
            }
            Some("--version") => {
                println!("pparse-view {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            Some(o) if o.starts_with("--") => return Err(format!("unknown option {o}\n{usage}")),
            _ => out.rest.push(a),
        }
    }
    if out.plugins.is_empty() {
        out.plugins = default_plugins();
    }
    // A shared session starts elsewhere.
    out.plugins = out.plugins.iter().map(|p| std::path::absolute(p).unwrap_or(p.clone())).collect();
    Ok(Some(out))
}

fn default_plugins() -> Vec<PathBuf> {
    let env: Vec<PathBuf> = std::env::var_os("PPARSE_PLUGINS").map(|p| std::env::split_paths(&p).filter(|p| !p.as_os_str().is_empty()).collect()).unwrap_or_default();
    if !env.is_empty() {
        return env;
    }
    let Some(here) = std::env::current_exe().ok().and_then(|e| e.canonicalize().ok()).and_then(|e| e.parent().map(Path::to_path_buf)) else { return Vec::new() };
    if here.join("plugins").is_dir() {
        return vec![here.join("plugins")];
    }
    // In the repository of pparse: view/{rust,app}/target/release. More plugins may be in a repository beside it.
    let Some(pparse) = here.ancestors().nth(4) else { return Vec::new() };
    [pparse.to_path_buf(), pparse.join("../pparse-models")].iter().flat_map(|p| [p.join("rust/target/release"), p.join("bundles")]).filter(|p| here.ends_with("target/release") && p.is_dir()).collect()
}

pub fn run(list: Vec<OsString>) -> Result<(), String> {
    let Some(a) = args(list.into_iter(), USAGE)? else { return Ok(()) };
    if a.plugins.is_empty() {
        return Err("no plugin directory: use --plugins DIR or set PPARSE_PLUGINS".into());
    }
    let words: Vec<&str> = a.rest.iter().map(|r| r.to_str().unwrap_or("")).collect();
    let file = |i: usize| PathBuf::from(&a.rest[i]);
    match words[..] {
        ["explore", _] | ["explore", _, _] => explore(&a, &file(1), words.get(2).copied()),
        ["serve"] => own(a.plugins, None),
        ["serve", _] => own(a.plugins.clone(), Some((file(1), a.parser.clone()))),
        ["ask", _] => ask(a.plugins.clone(), file(1), a.parser.clone()),
        #[cfg(unix)]
        ["connect", _] => crate::share::relay(crate::share::connect(&a.plugins, &file(1), a.parser.as_deref())?),
        // Without sockets each program has a session of its own.
        #[cfg(not(unix))]
        ["connect", _] => own(a.plugins.clone(), Some((file(1), a.parser.clone()))),
        #[cfg(unix)]
        ["daemon", _] => crate::share::daemon(a.plugins.clone(), file(1), a.parser.clone()),
        #[cfg(unix)]
        ["tui", _] => crate::tui::tmux(&a, &file(1)),
        #[cfg(unix)]
        ["tui", view, _] => crate::tui::view(&a, view, &file(2)),
        _ => Err(USAGE.into()),
    }
}

fn own(plugins: Vec<PathBuf>, file: Option<(PathBuf, Option<String>)>) -> Result<(), String> {
    server::start(plugins, file).serve(1, std::io::stdin().lock(), std::io::stdout());
    Ok(())
}

/// Requests as lines of JSON; each is answered before the next is sent. For tests, and to look at the protocol.
fn ask(plugins: Vec<PathBuf>, file: PathBuf, parser: Option<String>) -> Result<(), String> {
    let hub = server::start(plugins, Some((file, parser)));
    let (theirs, mut ours) = std::io::pipe().map_err(|e| e.to_string())?;
    let (mut answers, out) = std::io::pipe().map_err(|e| e.to_string())?;
    let serving = std::thread::spawn(move || hub.serve(1, theirs, out));
    let mut stdout = std::io::stdout().lock();
    let mut id = 0u64;
    for text in std::io::stdin().lock().lines() {
        let text = text.map_err(|e| e.to_string())?;
        if text.trim().is_empty() || text.starts_with('#') {
            continue;
        }
        let mut q: Json = serde_json::from_str(&text).map_err(|e| format!("{text}: {e}"))?;
        id += 1;
        q["id"] = json!(id);
        frames::write(&mut ours, &frames::json(&q)).map_err(|e| e.to_string())?;
        loop {
            let (kind, body) = frames::read(&mut answers).map_err(|e| e.to_string())?.ok_or("the session has ended")?;
            let (mut v, data) = frames::open(kind, &body).ok_or("the session sent something else")?;
            if kind == frames::BYTES {
                v["bytes"] = json!(data.iter().map(|b| format!("{b:02x}")).collect::<String>());
            }
            if v["tell"] == "progress" {
                continue;
            }
            let done = v["id"] == json!(id);
            // What is told comes after the answer that caused it.
            writeln!(stdout, "{v}").map_err(|e| e.to_string())?;
            if done {
                break;
            }
        }
    }
    drop(ours);
    while let Ok(Some((kind, body))) = frames::read(&mut answers) {
        if let Some((v, _)) = frames::open(kind, &body) {
            writeln!(stdout, "{v}").map_err(|e| e.to_string())?;
        }
    }
    let _ = serving.join();
    Ok(())
}


fn explore(args: &Args, file: &Path, unipath: Option<&str>) -> Result<(), String> {
    use crate::session::{Answer, Session};
    let registry = crate::engine::discover(&args.plugins);
    let mut session = Session::new(registry, Default::default(), std::rc::Rc::new(|_| {}));
    session.open_file(file, args.parser.as_deref()).map_err(|e| format!("{e:?}"))?;
    fn ask(session: &mut Session, q: Json) -> Result<Json, String> {
        match session.answer("explore-cli", &q).map_err(|e| format!("{e:?}"))? {
            Answer::Json(value) => Ok(value),
            _ => Err("unexpected bytes answer".into()),
        }
    }
    let parent = match unipath {
        Some(address) => {
            let found = ask(&mut session, json!({"ask": "locate", "unipath": address, "fold": args.fold}))?;
            Some(found["path"].as_array().and_then(|p| p.last()).ok_or("empty location")?["id"].clone())
        }
        None => None,
    };
    enum Action { Page(Option<Json>, usize, u64), Entry(Json, usize) }
    let mut pending = vec![Action::Page(parent, 0, 0)];
    let mut stdout = std::io::stdout().lock();
    while let Some(action) = pending.pop() {
        match action {
            Action::Page(parent, depth, start) => {
                if start == 0 {
                    if let Some(id) = &parent {
                        let entry = crate::explorer::Entry::parse(id)?;
                        if entry.kind != crate::explorer::Kind::Fold {
                            ask(&mut session, json!({"ask": "load", "node": crate::rows::node_id(entry.node)}))?;
                        }
                    }
                }
                let page = ask(&mut session, json!({"ask": "explore", "node": parent, "start": start, "count": 1000, "fold": args.fold}))?;
                let entries = page["entries"].as_array().ok_or("missing entries")?;
                let next = start + entries.len() as u64;
                if next < page["total"].as_u64().unwrap_or(0) {
                    pending.push(Action::Page(parent, depth, next));
                }
                pending.extend(entries.iter().rev().map(|entry| Action::Entry(entry.clone(), depth)));
            }
            Action::Entry(entry, depth) => {
                if args.json {
                    writeln!(stdout, "{}", json!({"depth": depth, "entry": entry})).map_err(|e| e.to_string())?;
                } else {
                    let rail = if entry["kind"] == "field" { "| " } else { "" };
                    writeln!(stdout, "{}{}{}", "  ".repeat(depth), rail, entry["name"].as_str().unwrap_or("")).map_err(|e| e.to_string())?;
                }
                if depth < args.depth { pending.push(Action::Page(Some(entry["id"].clone()), depth + 1, 0)); }
            }
        }
    }
    Ok(())
}
