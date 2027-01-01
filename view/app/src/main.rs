//! The native app: one window for one file, with a page that docks the views. The page is the shell (`../web/shell.ts`) and the views are
//! the ones of VS Code; this program carries their messages to the shared session, and does what a page cannot: dialogs, the clipboard, and
//! keeping the layout. Linux only as yet.

mod kept;

use gtk::prelude::*;
use pparse_view::{cli, frames, share};
use serde_json::{Value as Json, json};
use std::borrow::Cow;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::unix::WindowExtUnix;
use tao::window::WindowBuilder;
use wry::http::{Request, Response, header};
use wry::{NewWindowResponse, WebContext, WebViewBuilder, WebViewBuilderExtUnix};

const USAGE: &str = "usage: pparse-view-app [--parser NAME] [--plugins DIR]... [FILE]
A window with the views of a file. Without FILE it asks for one.";

/// The pages. What is in them comes from here alone, and they load nothing else and run no other script.
fn page(path: &str) -> Option<(&'static str, &'static [u8], &'static str)> {
    const SHELL: &str = "default-src 'none'; script-src 'self'; style-src 'self'; frame-src 'self'; base-uri 'none'";
    const VIEW: &str = "default-src 'none'; script-src 'self'; style-src 'self'; base-uri 'none'";
    Some(match path {
        "/index.html" => ("text/html", include_bytes!("../web/index.html"), SHELL),
        "/view.html" => ("text/html", include_bytes!("../web/view.html"), VIEW),
        "/shell.js" => ("text/javascript", include_bytes!("../dist/shell.js"), VIEW),
        "/host.js" => ("text/javascript", include_bytes!("../dist/host.js"), VIEW),
        "/view.js" => ("text/javascript", include_bytes!("../dist/view.js"), VIEW),
        "/style.css" => ("text/css", include_bytes!("../../web/src/style.css"), VIEW),
        "/theme.css" => ("text/css", include_bytes!("../web/theme.css"), VIEW),
        "/dock.css" => ("text/css", include_bytes!("../dist/dock.css"), VIEW),
        "/shell.css" => ("text/css", include_bytes!("../web/shell.css"), VIEW),
        _ => return None,
    })
}

const NO_DISPLAY: &str = "no window can be opened: there is no display here, or this user may not use it (DISPLAY, WAYLAND_DISPLAY). In a terminal: pparse-view tui FILE";

enum Happens {
    Page(Json),
    /// A script for the page, from the session of this number.
    Session(u64, String),
    Gone(u64),
    Connected(u64, Result<UnixStream, String>),
    /// Somebody chose a file for a question of the page, or none.
    Chosen(Json, Option<PathBuf>),
}

fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    // The shared session is started from this program, too.
    let r = match args.first().and_then(|a| a.to_str()) {
        Some("daemon") => cli::run(args),
        _ => cli::args(args.into_iter(), USAGE).and_then(|a| a.map_or(Ok(()), run)),
    };
    match r {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("pparse-view-app: {e}");
            std::process::ExitCode::from(2)
        }
    }
}

/// JSON is a value in JavaScript.
fn hear(j: &Json, bytes: Option<&[u8]>) -> String {
    let b = bytes.map_or("null".into(), |b| format!("\"{}\"", kept::base64(b)));
    format!("window.pparseShell && pparseShell.hear({j}, {b})")
}

fn connect(proxy: &EventLoopProxy<Happens>, a: &cli::Args, file: &Path, n: u64) {
    let (proxy, plugins, parser, file) = (proxy.clone(), a.plugins.clone(), a.parser.clone(), file.to_path_buf());
    std::thread::spawn(move || {
        let s = share::connect(&plugins, &file, parser.as_deref()).and_then(|s| Ok((s.try_clone().map_err(|e| e.to_string())?, s)));
        let input = match s {
            Ok((input, out)) => proxy.send_event(Happens::Connected(n, Ok(out))).map(|()| input).ok(),
            Err(e) => proxy.send_event(Happens::Connected(n, Err(e))).map_or(None, |()| None),
        };
        let Some(input) = input else { return };
        let mut r = std::io::BufReader::new(input);
        while let Ok(Some((kind, body))) = frames::read(&mut r) {
            let Some((j, data)) = frames::open(kind, &body) else { break };
            if proxy.send_event(Happens::Session(n, hear(&j, (kind == frames::BYTES).then_some(data)))).is_err() {
                return;
            }
        }
        let _ = proxy.send_event(Happens::Gone(n));
    });
}

/// A dialog of the desktop. What was chosen comes back as an event, with the question.
fn choose(parent: &gtk::ApplicationWindow, proxy: &EventLoopProxy<Happens>, q: Json, title: &str, save: Option<(&Path, String)>) {
    let (action, yes) = if save.is_some() { (gtk::FileChooserAction::Save, "_Save") } else { (gtk::FileChooserAction::Open, "_Open") };
    let d = gtk::FileChooserNative::new(Some(title), Some(parent), action, Some(yes), Some("_Cancel"));
    d.set_modal(true);
    if let Some((folder, name)) = save {
        d.set_do_overwrite_confirmation(true);
        let _ = d.set_current_folder(folder);
        d.set_current_name(&name);
    }
    let proxy = proxy.clone();
    // It lives until it is answered.
    let mine = std::cell::RefCell::new(Some(d.clone()));
    d.connect_response(move |d, r| {
        let file = (r == gtk::ResponseType::Accept).then(|| d.filename()).flatten();
        let _ = proxy.send_event(Happens::Chosen(q.clone(), file));
        d.hide();
        mine.borrow_mut().take();
    });
    d.show();
}

/// A name for a file that is made out of one from a file: no folder, and nothing that is not seen.
fn name_for(s: &Json, end: &str) -> String {
    let s: String = s.as_str().unwrap_or("").chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '_' } else { c }).take(80).collect();
    let s = s.trim_start_matches('.').trim();
    format!("{}{end}", if s.is_empty() { "bytes" } else { s.strip_suffix(end).filter(|_| !end.is_empty()).unwrap_or(s) })
}

fn run(a: cli::Args) -> Result<(), String> {
    if a.rest.len() > 1 {
        return Err(USAGE.into());
    }
    if a.plugins.is_empty() {
        return Err("no plugin directory: use --plugins DIR or set PPARSE_PLUGINS".into());
    }
    let absolute = |p: &Path| std::path::absolute(p).unwrap_or(p.to_path_buf());
    let mut file: Option<PathBuf> = a.rest.first().map(|f| absolute(Path::new(f)));
    let title = |f: &Option<PathBuf>| match f.as_ref().and_then(|f| f.file_name()) {
        Some(n) => format!("{} – pparse", n.to_string_lossy().replace(char::is_control, "·")),
        None => "pparse".into(),
    };
    // The event loop would panic.
    gtk::init().map_err(|_| NO_DISPLAY)?;
    let events = EventLoopBuilder::<Happens>::with_user_event().build();
    let proxy = events.create_proxy();
    let window = WindowBuilder::new().with_title(title(&file)).with_inner_size(tao::dpi::LogicalSize::new(1360.0, 860.0)).build(&events).map_err(|e| e.to_string())?;
    // No cookies, no cache, nothing of the pages is on the disk.
    let mut context = WebContext::new(None);
    context.set_allows_automation(std::env::var_os("PPARSE_VIEW_AUTOMATION").is_some());
    let from_page = proxy.clone();
    let webview = WebViewBuilder::new_with_web_context(&mut context)
        .with_incognito(std::env::var_os("PPARSE_VIEW_AUTOMATION").is_none())
        .with_custom_protocol("pparse".into(), |_, r: Request<Vec<u8>>| {
            let b = match page(r.uri().path()) {
                Some((kind, body, policy)) => Response::builder().header(header::CONTENT_TYPE, format!("{kind}; charset=utf-8")).header(header::CONTENT_SECURITY_POLICY, policy).body(Cow::Borrowed(body)),
                None => Response::builder().status(404).body(Cow::Borrowed(&b""[..])),
            };
            b.expect("a response of fixed parts")
        })
        .with_ipc_handler(move |r: Request<String>| {
            if let Ok(j) = serde_json::from_str(r.body()) {
                let _ = from_page.send_event(Happens::Page(j));
            }
        })
        .with_navigation_handler(|u| u.starts_with("pparse://localhost/") || u == "about:blank")
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_devtools(std::env::var_os("PPARSE_VIEW_DEVTOOLS").is_some())
        .with_url("pparse://localhost/index.html")
        .build_gtk(window.default_vbox().ok_or("the window has no place for a page")?)
        .map_err(|e| e.to_string())?;

    let mut out: Option<UnixStream> = None;
    let mut connection = 0;
    events.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        let say = |script: String| drop(webview.evaluate_script(&script));
        let begin = |file: &Option<PathBuf>, error: Option<String>| {
            let boot = json!({"name": file.as_ref().and_then(|f| f.file_name()).map(|n| n.to_string_lossy()), "error": error, "kept": kept::read(file.as_deref())});
            say(format!("pparseShell.begin({boot})"));
        };
        let event = match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                *flow = ControlFlow::Exit;
                return;
            }
            Event::UserEvent(e) => e,
            _ => return,
        };
        let send = |out: &mut Option<UnixStream>, q: &Json| {
            // If the session is gone, the thread that reads says so.
            if let Some(o) = out {
                let _ = frames::write(o, &frames::json(q));
            }
        };
        match event {
            Happens::Session(n, script) if n == connection => say(script),
            Happens::Gone(n) if n == connection => {
                out = None;
                say("pparseShell.gone('The program that reads the file has ended.')".into());
            }
            Happens::Connected(n, r) if n == connection => match r {
                Ok(s) => {
                    out = Some(s);
                    begin(&file, None);
                }
                Err(e) => begin(&file, Some(e)),
            },
            Happens::Page(m) => match m["do"].as_str().unwrap_or("") {
                "ready" | "restart" => {
                    connection += 1;
                    out = None;
                    match &file {
                        Some(f) => connect(&proxy, &a, f, connection),
                        None => begin(&None, None),
                    }
                }
                // What names a file is only ever asked by this program, after a dialog.
                "ask" if !matches!(m["q"]["ask"].as_str(), Some("open" | "save" | "export" | "file") | None) => send(&mut out, &m["q"]),
                "copy" => gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD).set_text(m["text"].as_str().unwrap_or("")),
                "keep" => kept::write(file.as_deref(), &m["kept"]),
                "choose" => {
                    let folder = file.as_ref().and_then(|f| f.parent()).unwrap_or(Path::new("/")).to_path_buf();
                    let own = file.as_ref().and_then(|f| f.file_name()).map_or(Json::Null, |n| json!(n.to_string_lossy()));
                    let (title, save) = match m["what"].as_str() {
                        Some("save") => ("Save bytes", Some((folder.as_path(), name_for(&m["name"], "")))),
                        Some("export") => ("Export", Some((folder.as_path(), name_for(&own, ".pparse-session")))),
                        Some("file") => ("Where is the file of this export?", None),
                        Some("open") => ("Open a file", None),
                        _ => return,
                    };
                    choose(window.gtk_window(), &proxy, m.clone(), title, save);
                }
                _ => {}
            },
            Happens::Chosen(m, to) => {
                let what = m["what"].as_str().unwrap_or("").to_string();
                match to {
                    Some(f) if what == "open" => {
                        if file.is_none() {
                            file = Some(f);
                            window.set_title(&title(&file));
                            connection += 1;
                            connect(&proxy, &a, file.as_deref().unwrap_or(Path::new("")), connection);
                        } else if let Err(e) = another(&a, &f) {
                            say(format!("pparseShell.say({})", json!(e)));
                        }
                    }
                    Some(f) => {
                        let mut q = m["q"].clone();
                        (q["ask"], q["path"]) = (json!(what), json!(f));
                        send(&mut out, &q);
                    }
                    None if m["q"].is_object() => say(hear(&json!({"id": m["q"]["id"], "cancelled": true}), None)),
                    None => {}
                }
            }
            _ => {}
        }
    })
}

/// Another file has another window, and that is another program.
fn another(a: &cli::Args, file: &Path) -> Result<(), String> {
    let mut c = std::process::Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
    for p in &a.plugins {
        c.arg("--plugins").arg(p);
    }
    let mut child = c.arg("--").arg(file).spawn().map_err(|e| e.to_string())?;
    std::thread::spawn(move || child.wait());
    Ok(())
}
