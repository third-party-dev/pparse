use pparse_view::{frames, server};
use serde_json::{Value as Json, json};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "usage:
  pparse-view serve [FILE] [--parser NAME] [--plugins DIR]...
  pparse-view ask FILE [--parser NAME] [--plugins DIR]...   (requests as lines of JSON on stdin, answers as lines of JSON)

serve speaks the protocol (PROTOCOL.md) over stdin and stdout, for one parse. Without FILE, the first request opens one.
Plugin directories come from --plugins, or PPARSE_PLUGINS (separated as in PATH).";

fn main() -> ExitCode {
    match run(std::env::args_os().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("pparse-view: {e}");
            ExitCode::from(2)
        }
    }
}

fn run(args: Vec<std::ffi::OsString>) -> Result<(), String> {
    let mut args = args.into_iter();
    let (mut plugins, mut parser, mut rest) = (Vec::new(), None, Vec::new());
    while let Some(a) = args.next() {
        match a.to_str() {
            Some("--plugins") => plugins.push(PathBuf::from(args.next().ok_or("--plugins takes a folder")?)),
            Some("--parser") => parser = Some(args.next().and_then(|p| p.into_string().ok()).ok_or("--parser takes a name")?),
            Some("--help" | "-h") => {
                println!("{USAGE}");
                return Ok(());
            }
            Some(o) if o.starts_with("--") => return Err(format!("unknown option {o}\n{USAGE}")),
            _ => rest.push(a),
        }
    }
    if plugins.is_empty() {
        plugins = std::env::var_os("PPARSE_PLUGINS").map(|p| std::env::split_paths(&p).filter(|p| !p.as_os_str().is_empty()).collect()).unwrap_or_default();
    }
    if plugins.is_empty() {
        return Err("no plugin directory: use --plugins DIR or set PPARSE_PLUGINS".into());
    }
    let mut rest = rest.into_iter();
    let command = rest.next().ok_or(USAGE)?;
    let file = rest.next().map(PathBuf::from);
    if rest.next().is_some() {
        return Err(format!("too many arguments\n{USAGE}"));
    }
    match (command.to_str(), file) {
        (Some("serve"), file) => {
            server::start(plugins, file.map(|f| (f, parser))).serve(1, std::io::stdin().lock(), std::io::stdout());
            Ok(())
        }
        (Some("ask"), Some(file)) => ask(plugins, file, parser),
        _ => Err(USAGE.into()),
    }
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
