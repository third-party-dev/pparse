//! One session for all programs that look at the same file: a process of its own behind a local socket, which only this user can open. The
//! first program that wants it starts it, and it ends some time after the last one has gone, so that a pane that was closed by mistake
//! comes back where it was.
#![cfg(unix)]

use crate::server;
use pparse_digest::Sha256;
use std::fs::File;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::time::{Duration, Instant};

/// How long a session waits for somebody to come back.
const GRACE: Duration = Duration::from_secs(20);

fn folder() -> Result<PathBuf, String> {
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let dir = var("PPARSE_VIEW_RUN").or_else(|| Some(var("XDG_RUNTIME_DIR")?.join("pparse-view"))).unwrap_or_else(|| {
        let who = std::env::var("USER").unwrap_or_default().replace(|c: char| !c.is_ascii_alphanumeric(), "_");
        std::env::temp_dir().join(format!("pparse-view-{who}"))
    });
    let said = |e: std::io::Error| format!("{}: {e}", dir.display());
    if let Some(p) = dir.parent() {
        std::fs::create_dir_all(p).map_err(said)?;
    }
    match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(said(e)),
        _ => {}
    }
    // In a folder that all can write to somebody else can have been first.
    let m = std::fs::symlink_metadata(&dir).map_err(said)?;
    let probe = dir.join(format!(".{}", pparse_platform::new_uuid()));
    let mine = File::create(&probe).and_then(|f| f.metadata()).map(|p| p.uid());
    let _ = std::fs::remove_file(&probe);
    if !m.is_dir() || m.permissions().mode() & 0o077 != 0 || mine.map_err(said)? != m.uid() {
        return Err(format!("{} is not a folder that is yours alone", dir.display()));
    }
    Ok(dir)
}

/// What a session is found by: the file as it is now, the parser, and what the programs speak. A file that has changed is another one.
fn key(file: &Path, parser: Option<&str>) -> Result<String, String> {
    let said = |e: std::io::Error| format!("{}: {}", file.display(), e.to_string().split(" (os error").next().unwrap_or_default());
    let full = file.canonicalize().map_err(said)?;
    let m = full.metadata().map_err(said)?;
    let mut h = Sha256::new();
    // Where the notes go, too: a session has one place for them.
    let notes = crate::notes::folder().unwrap_or_default();
    for part in [notes.as_os_str().as_encoded_bytes(), full.as_os_str().as_encoded_bytes(), format!("{} {} {} {}", m.len(), m.mtime(), m.mtime_nsec(), crate::session::PROTOCOL).as_bytes(), parser.unwrap_or("").as_bytes()] {
        h.update(&(part.len() as u64).to_le_bytes());
        h.update(part);
    }
    Ok(crate::notes::hex(&h.finalize()[..10]))
}

/// Join the session of a file, or start one.
pub fn connect(plugins: &[PathBuf], file: &Path, parser: Option<&str>) -> Result<UnixStream, String> {
    let socket = folder()?.join(format!("{}.sock", key(file, parser)?));
    if let Ok(s) = UnixStream::connect(&socket) {
        return Ok(s);
    }
    let full = file.canonicalize().map_err(|e| e.to_string())?;
    let start = || start(plugins, &full, parser);
    let mut child = start()?;
    let began = Instant::now();
    loop {
        if let Ok(s) = UnixStream::connect(&socket) {
            // It is nobody's child to wait for but ours.
            std::thread::spawn(move || child.wait());
            return Ok(s);
        }
        if let Ok(Some(status)) = child.try_wait() {
            if !status.success() {
                return Err(format!("the session ended at once ({status})"));
            }
            // There was one already. Its socket is there soon, or it is just ending: then it takes another one.
            std::thread::sleep(Duration::from_millis(30));
            child = start()?;
        }
        if began.elapsed() > Duration::from_secs(10) {
            return Err("the session does not answer".into());
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn start(plugins: &[PathBuf], full: &Path, parser: Option<&str>) -> Result<std::process::Child, String> {
    let mut c = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
    c.arg("daemon").arg(full);
    for p in plugins {
        c.arg("--plugins").arg(p);
    }
    if let Some(p) = parser {
        c.args(["--parser", p]);
    }
    // Apart from the terminal and the program that started it: the others go on when those end.
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0).current_dir("/").spawn().map_err(|e| format!("the session could not be started: {e}"))
}

/// The session itself. Ends when nobody has been there for a while.
pub fn daemon(plugins: Vec<PathBuf>, file: PathBuf, parser: Option<String>) -> Result<(), String> {
    let (dir, key) = (folder()?, key(&file, parser.as_deref())?);
    let locked = dir.join(format!("{key}.lock"));
    let lock = File::create(&locked).map_err(|e| e.to_string())?;
    // There is one already; or there was, and what is locked here is no longer the one that others find.
    let mine = lock.try_lock().is_ok() && std::fs::metadata(&locked).is_ok_and(|m| lock.metadata().is_ok_and(|l| (l.dev(), l.ino()) == (m.dev(), m.ino())));
    if !mine {
        return Ok(());
    }
    let socket = dir.join(format!("{key}.sock"));
    // Whoever has the lock has the socket: this one is of a session that was killed.
    let _ = std::fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket).map_err(|e| format!("{}: {e}", socket.display()))?;
    let hub = server::start(plugins, Some((file, parser)));
    let grace = std::env::var("PPARSE_VIEW_GRACE").ok().and_then(|g| g.parse().ok()).map(Duration::from_millis).unwrap_or(GRACE);
    let here = Arc::new(AtomicU64::new(0));
    {
        let here = here.clone();
        std::thread::spawn(move || {
            for (conn, stream) in (1u64..).zip(listener.incoming()) {
                let Ok(stream) = stream else { std::thread::sleep(Duration::from_millis(50)); continue };
                let Ok(out) = stream.try_clone() else { continue };
                here.fetch_add(1, SeqCst);
                let (hub, here) = (hub.clone(), here.clone());
                std::thread::spawn(move || {
                    hub.serve_until_gone(conn, stream, out);
                    here.fetch_sub(1, SeqCst);
                });
            }
        });
    }
    let mut alone = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(50).min(grace));
        if here.load(SeqCst) > 0 {
            alone = Instant::now();
        } else if alone.elapsed() >= grace {
            // Nobody new finds it from here on. A last one of our own, which is hung up on, comes after all that found it before.
            let away = dir.join(format!("{key}.end"));
            if std::fs::rename(&socket, &away).is_err() {
                break;
            }
            if let Ok(mut last) = UnixStream::connect(&away) {
                let _ = std::io::Write::write_all(&mut last, &[0; 4]);
                let _ = std::io::Read::read(&mut last, &mut [0]);
                std::thread::sleep(Duration::from_millis(5));
            }
            if here.load(SeqCst) == 0 {
                let _ = std::fs::remove_file(&away);
                break;
            }
            // Somebody came: go on.
            let _ = std::fs::rename(&away, &socket);
            alone = Instant::now();
        }
    }
    let _ = std::fs::remove_file(&locked);
    Ok(())
}

/// Pass what a shell says on stdin to the shared session, and back to stdout.
pub fn relay(stream: UnixStream) -> Result<(), String> {
    let mut to = stream.try_clone().map_err(|e| e.to_string())?;
    let done = Arc::new(AtomicU64::new(0));
    let asked = done.clone();
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut to);
        asked.store(1, SeqCst);
        let _ = to.shutdown(std::net::Shutdown::Both);
    });
    let mut from = stream;
    let mut out = std::io::stdout().lock();
    let mut buffer = vec![0; 1 << 16];
    loop {
        match std::io::Read::read(&mut from, &mut buffer) {
            Ok(n) if n > 0 => std::io::Write::write_all(&mut out, &buffer[..n]).and_then(|()| std::io::Write::flush(&mut out)).map_err(|e| e.to_string())?,
            _ if done.load(SeqCst) == 1 => return Ok(()),
            _ => return Err("the session of this file has ended".into()),
        }
    }
}
