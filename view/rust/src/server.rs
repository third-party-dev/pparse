//! Requests from connections, one after the other, to one session on a thread of its own. `cancel` overtakes them.

use crate::engine::{Fail, discover};
use crate::frames;
use crate::session::{Answer, Session};
use serde_json::{Value as Json, json};
use std::collections::{BTreeMap, HashSet};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{Receiver, Sender, channel, sync_channel};
use std::sync::{Arc, Mutex};

type Out = std::sync::mpsc::SyncSender<Vec<u8>>;
/// Frames that a connection may be behind. One that does not read is dropped and does not stop the others.
const BEHIND: usize = 1024;

enum Request {
    Ask(u64, Json),
    /// The connection asks nothing more.
    End(u64),
}

#[derive(Default)]
struct Shared {
    out: BTreeMap<u64, Out>,
    /// Requests that were cancelled before their turn, and the one that is worked on.
    cancelled: HashSet<(u64, u64)>,
    now: Option<(u64, u64)>,
    /// The file is being opened. All wait for that, so anybody may stop it.
    opening: bool,
}

/// What the threads of the connections have of the session.
#[derive(Clone)]
pub struct Hub {
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    to: Sender<Request>,
}

fn lock(m: &Mutex<Shared>) -> std::sync::MutexGuard<'_, Shared> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Shared {
    fn send(&mut self, conn: u64, frame: Vec<u8>) {
        if self.out.get(&conn).is_some_and(|o| o.try_send(frame).is_err()) {
            self.out.remove(&conn);
        }
    }

    fn tell(&mut self, v: &Json) {
        let frame = frames::json(v);
        self.out.retain(|_, o| o.try_send(frame.clone()).is_ok());
    }
}

/// Start the session. With a file, that is opened before anything is answered.
pub fn start(plugins: Vec<PathBuf>, file: Option<(PathBuf, Option<String>)>) -> Hub {
    let (to, from) = channel();
    let hub = Hub { shared: Default::default(), stop: Default::default(), to };
    let (shared, stop) = (hub.shared.clone(), hub.stop.clone());
    // Parsers of deeply nested files recurse.
    let run = move || work(plugins, file, shared, stop, from);
    std::thread::Builder::new().name("session".into()).stack_size(64 << 20).spawn(run).expect("a thread can be made");
    hub
}

fn work(plugins: Vec<PathBuf>, file: Option<(PathBuf, Option<String>)>, shared: Arc<Mutex<Shared>>, stop: Arc<AtomicBool>, from: Receiver<Request>) {
    let tick = {
        let shared = shared.clone();
        Rc::new(move |steps: u64| {
            let mut s = lock(&shared);
            let id = s.now.map(|(_, id)| id);
            s.tell(&json!({"tell": "progress", "id": id, "steps": steps, "read": pparse_platform::bytes_read()}));
        })
    };
    let mut session = Session::new(discover(&plugins), stop.clone(), tick).with_data(crate::notes::folder());
    // Why there is no parse. The file is opened again when somebody attaches with `again`.
    let mut failed = None;
    let open = |session: &mut Session| -> Option<String> {
        let (file, parser) = file.as_ref()?;
        {
            let mut s = lock(&shared);
            stop.store(false, SeqCst);
            s.opening = true;
        }
        let done = session.open_file(file, parser.as_deref());
        lock(&shared).opening = false;
        done.err().map(|e| match e {
            Fail::Cancelled => "Reading the file was stopped".into(),
            Fail::Message(m) => m,
        })
    };
    if file.is_some() {
        failed = open(&mut session);
    }
    for request in from {
        let (conn, q) = match request {
            // Of one that is gone, which is not told anything.
            Request::Ask(conn, _) if !lock(&shared).out.contains_key(&conn) => continue,
            Request::Ask(conn, q) => (conn, q),
            Request::End(conn) => {
                let mut s = lock(&shared);
                s.out.remove(&conn);
                s.cancelled.retain(|(c, _)| *c != conn);
                continue;
            }
        };
        let id = q["id"].as_u64().unwrap_or(0);
        {
            let mut s = lock(&shared);
            if s.cancelled.remove(&(conn, id)) {
                s.send(conn, frames::json(&json!({"id": id, "cancelled": true})));
                continue;
            }
            // Numbers only go up, so what was cancelled too late is never asked again.
            s.cancelled.retain(|(c, i)| *c != conn || *i > id);
            s.now = Some((conn, id));
            stop.store(false, SeqCst);
        }
        if failed.is_some() && q["ask"] == "attach" && q["again"] == true {
            failed = open(&mut session);
            // The others were told that there is nothing.
            lock(&shared).tell(&json!({"tell": "opened"}));
        }
        let view = q["view"].as_str().unwrap_or("").to_string();
        let answer = match &failed {
            Some(why) if !matches!(q["ask"].as_str(), Some("open")) => Err(Fail::Message(why.clone())),
            _ => session.answer(&view, &q),
        };
        if answer.is_ok() {
            failed = None;
        }
        let mut s = lock(&shared);
        s.now = None;
        let frame = match answer {
            Ok(Answer::Json(v)) => frames::json(&json!({"id": id, "ok": v})),
            Ok(Answer::Bytes(v, data)) => frames::bytes(&json!({"id": id, "ok": v}), &data),
            Err(Fail::Cancelled) => frames::json(&json!({"id": id, "cancelled": true})),
            Err(e) => frames::json(&json!({"id": id, "error": text(e)})),
        };
        s.send(conn, frame);
        for n in session.news.drain(..) {
            s.tell(&n);
        }
    }
}

fn text(e: Fail) -> String {
    match e {
        Fail::Cancelled => "cancelled".into(),
        Fail::Message(m) => m,
    }
}

impl Hub {
    /// Serve one connection until it asks nothing more, and answer all that it asked.
    pub fn serve(&self, conn: u64, input: impl Read, output: impl Write + Send + 'static) {
        self.run(conn, input, output, false);
    }

    /// Serve one connection until the other side is gone. What it still waited for is given up.
    pub fn serve_until_gone(&self, conn: u64, input: impl Read, output: impl Write + Send + 'static) {
        self.run(conn, input, output, true);
    }

    fn run(&self, conn: u64, mut input: impl Read, mut output: impl Write + Send + 'static, give_up: bool) {
        let (out, frames_) = sync_channel::<Vec<u8>>(BEHIND);
        lock(&self.shared).out.insert(conn, out);
        let writer = std::thread::spawn(move || {
            for f in frames_ {
                if frames::write(&mut output, &f).is_err() {
                    break;
                }
            }
        });
        // The end of the stream, and what is no frame, end the connection.
        while let Ok(Some((kind, body))) = frames::read(&mut input) {
            let Some((q, _)) = frames::open(kind, &body).filter(|(q, _)| q.is_object()) else { break };
            if q["ask"] == "cancel" {
                let Some(id) = q["request"].as_u64() else { continue };
                let mut s = lock(&self.shared);
                if s.opening || s.now == Some((conn, id)) {
                    self.stop.store(true, SeqCst);
                } else if s.cancelled.len() < 10_000 {
                    s.cancelled.insert((conn, id));
                }
            } else if self.to.send(Request::Ask(conn, q)).is_err() {
                break;
            }
        }
        if give_up {
            let mut s = lock(&self.shared);
            s.out.remove(&conn);
            // Opening goes on: another one can be waiting for it, or come soon.
            if s.now.is_some_and(|(c, _)| c == conn) {
                self.stop.store(true, SeqCst);
            }
        }
        // What was asked before the end is still answered, and then the writer ends.
        let _ = self.to.send(Request::End(conn));
        let _ = writer.join();
    }
}
