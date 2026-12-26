//! What the app keeps for the next time, in the data folder of the person: the layout, and for the last files what was open in each view.
//! It is a convenience, so what cannot be read or written is left out without a word.

use pparse_digest::Sha256;
use serde_json::{Value as Json, json};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

const FILES: usize = 50;
const MOST: usize = 4 << 20;

fn place() -> Option<PathBuf> {
    Some(pparse_view::notes::folder()?.with_file_name("app.json"))
}

/// No path is written: the list would say which files somebody looked at.
fn key(file: &Path) -> String {
    let mut h = Sha256::new();
    h.update(file.as_os_str().as_encoded_bytes());
    h.finalize()[..10].iter().map(|b| format!("{b:02x}")).collect()
}

fn all() -> Json {
    let text = place().filter(|p| p.metadata().is_ok_and(|m| m.len() < 2 * MOST as u64)).and_then(|p| std::fs::read(p).ok());
    text.and_then(|t| serde_json::from_slice(&t).ok()).filter(Json::is_object).unwrap_or(json!({}))
}

pub fn read(file: Option<&Path>) -> Json {
    let all = all();
    let states = file.map(key).and_then(|k| all["files"].as_array()?.iter().find(|f| f[0] == json!(k)).map(|f| f[1].clone()));
    json!({"layout": all["layout"], "states": states})
}

pub fn write(file: Option<&Path>, kept: &Json) {
    let (Some(to), Some(file)) = (place(), file) else { return };
    let k = key(file);
    let mut files: Vec<Json> = all()["files"].as_array().cloned().unwrap_or_default();
    files.retain(|f| f[0] != json!(k));
    files.insert(0, json!([k, kept["states"]]));
    files.truncate(FILES);
    let text = json!({"layout": kept["layout"], "files": files}).to_string();
    if text.len() > MOST {
        return;
    }
    let part = to.with_file_name(format!(".app-{}.part", std::process::id()));
    let _ = to.parent().map(std::fs::create_dir_all);
    let done = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&part).and_then(|mut f| f.write_all(text.as_bytes())).and_then(|()| std::fs::rename(&part, &to));
    if done.is_err() {
        let _ = std::fs::remove_file(&part);
    }
}

pub fn base64(b: &[u8]) -> String {
    pparse_view::base64(b)
}
