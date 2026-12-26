//! What the analyst writes: notes, and bookmarks, which are notes without a text. They are never in the store of pparse. While somebody
//! works they are saved in the data folder of the person, and never beside the file that is looked at.

use pparse_digest::Sha256;
use serde_json::{Value as Json, json};
use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

pub const MOST: usize = 10_000;
const MOST_TEXT: usize = 100_000;
/// The longest file with notes that is read.
pub const MOST_BYTES: u64 = 256 << 20;

/// All notes by their ids, as the views get them. What is in one is checked by [`clean`] whenever it comes from outside.
#[derive(Default)]
pub struct Notes {
    pub all: BTreeMap<String, Json>,
    /// Where they are saved, if they are.
    file: Option<PathBuf>,
    /// As they were in that file when it was last read or written. Another session on the same file can write there, too.
    synced: BTreeMap<String, Json>,
    /// Keep the file when there are no notes left: they were given with an export, and would come back otherwise.
    keep_empty: bool,
}

fn short(v: &Json, most: usize) -> Option<String> {
    let s = v.as_str()?;
    (s.chars().count() <= most).then(|| s.to_string())
}

/// The part of a note that people write.
pub fn written(q: &Json) -> Option<(String, String, Vec<String>)> {
    let or_empty = |v: &Json, most| if v.is_null() { Some(String::new()) } else { short(v, most) };
    let tags = match &q["tags"] {
        Json::Null => Vec::new(),
        Json::Array(a) if a.len() <= 50 => a.iter().map(|t| short(t, 100)).collect::<Option<_>>()?,
        _ => return None,
    };
    Some((or_empty(&q["title"], 500)?, or_empty(&q["text"], MOST_TEXT)?, tags))
}

/// A note out of a file that anybody can have made: only what a note has, each of the right type and size.
pub fn clean(n: &Json) -> Option<Json> {
    let (title, text, tags) = written(n)?;
    let whole = |v: &Json| v.as_u64();
    let numbers = |v: &Json, most: usize| v.as_array().filter(|a| a.len() <= most).and_then(|a| a.iter().map(whole).collect::<Option<Vec<u64>>>());
    let a = &n["anchor"];
    let mut trail = Vec::new();
    for t in a["trail"].as_array().filter(|t| !t.is_empty() && t.len() <= 1000)? {
        let range = numbers(&t["range"], 2).filter(|r| r.len() == 2)?;
        trail.push(json!({"range": range, "codec": short(&t["codec"], 100), "end": whole(&t["end"])}));
    }
    let active = whole(&a["active"]).filter(|x| (*x as usize) < trail.len())?;
    let link = ["exact", "frame", "range", "none"].into_iter().find(|l| a["link"] == *l)?;
    let c = &n["context"];
    let strings = |v: &Json, most: usize| -> Vec<String> { v.as_array().map(|l| l.iter().take(most).filter_map(|s| short(s, 2000)).collect()).unwrap_or_default() };
    let fields: Vec<Vec<String>> = c["fields"].as_array().map(|l| l.iter().take(50).map(|f| strings(f, 2)).filter(|f| f.len() == 2).collect()).unwrap_or_default();
    Some(json!({
        "id": short(&n["id"], 64).filter(|s| !s.is_empty())?, "number": whole(&n["number"]).filter(|n| *n < 1 << 32)?, "made": whole(&n["made"]), "title": title, "text": text, "tags": tags,
        "anchor": {"positions": numbers(&a["positions"], 1000), "node": a["node"] == true, "link": link, "active": active, "at": whole(&a["at"]), "trail": trail, "sha256": short(&a["sha256"], 64)},
        "context": {"name": short(&c["name"], 400), "brief": short(&c["brief"], 400), "path": short(&c["path"], 20_000), "way": strings(&c["way"], 1000), "parsers": strings(&c["parsers"], 100), "fields": fields},
    }))
}

/// Notes from a file: those that are none are left out, and how many that were is said.
pub fn read(data: &[u8]) -> Option<(BTreeMap<String, Json>, usize)> {
    let v: Json = serde_json::from_slice(data).ok()?;
    let list = v["notes"].as_array()?;
    let all: BTreeMap<String, Json> = list.iter().take(MOST).filter_map(clean).map(|n| (n["id"].as_str().unwrap_or_default().to_string(), n)).collect();
    let bad = list.len() - all.len();
    Some((all, bad))
}

pub fn write(all: &BTreeMap<String, Json>) -> Vec<u8> {
    json!({"format": 1, "notes": all.values().collect::<Vec<_>>()}).to_string().into_bytes()
}

impl Notes {
    /// Go on with the notes of a file, or with `given` ones if there are none yet.
    pub fn open(folder: Option<&Path>, key: &str, given: Option<BTreeMap<String, Json>>) -> (Notes, Option<String>) {
        let mut n = Notes { file: folder.map(|f| f.join(format!("{key}.json"))), keep_empty: given.is_some(), ..Default::default() };
        let mut problem = None;
        match n.on_disk() {
            Ok(Some(all)) => {
                n.synced = all.clone();
                n.all = all;
            }
            Ok(None) => n.all = given.unwrap_or_default(),
            Err(e) => {
                // Never write over notes that could not be read.
                problem = Some(format!("The notes of this file could not be read, so new ones are not saved: {e}"));
                n.file = None;
                n.all = given.unwrap_or_default();
            }
        }
        (n, problem)
    }

    fn on_disk(&self) -> Result<Option<BTreeMap<String, Json>>, String> {
        let Some(file) = &self.file else { return Ok(None) };
        let mut data = Vec::new();
        match std::fs::File::open(file) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
            Ok(f) => f.take(MOST_BYTES).read_to_end(&mut data).map_err(|e| e.to_string())?,
        };
        read(&data).map(|(all, _)| Some(all)).ok_or_else(|| "it is damaged".into())
    }

    /// Save them. What another session has written since is taken in, not written over.
    pub fn save(&mut self) -> Result<(), String> {
        let Some(file) = self.file.clone() else { return Ok(()) };
        let theirs = self.on_disk()?.unwrap_or_default();
        for (id, note) in &theirs {
            if self.synced.get(id) != Some(note) && self.all.get(id) == self.synced.get(id) {
                self.all.insert(id.clone(), note.clone());
            }
        }
        let gone: Vec<String> = self.synced.iter().filter(|(id, n)| !theirs.contains_key(*id) && self.all.get(*id) == Some(n)).map(|(id, _)| id.clone()).collect();
        gone.iter().for_each(|id| drop(self.all.remove(id)));
        let said = |e: std::io::Error| e.to_string();
        if self.all.is_empty() && !self.keep_empty {
            match std::fs::remove_file(&file) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(said(e)),
                _ => {}
            }
        } else {
            let folder = file.parent().ok_or("no folder")?;
            private_folder(folder).map_err(said)?;
            let part = folder.join(format!(".{}.part", pparse_platform::new_uuid()));
            let done = private_file(&part).and_then(|mut f| f.write_all(&write(&self.all)).and_then(|()| f.sync_all())).and_then(|()| std::fs::rename(&part, &file));
            if let Err(e) = done {
                let _ = std::fs::remove_file(&part);
                return Err(said(e));
            }
        }
        self.synced = self.all.clone();
        Ok(())
    }

    pub fn next_number(&self) -> u64 {
        self.all.values().filter_map(|n| n["number"].as_u64()).max().unwrap_or(0) + 1
    }
}

/// For the person alone: notes can say more than the file does.
fn private_folder(p: &Path) -> std::io::Result<()> {
    let mut b = std::fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(p)
}

fn private_file(p: &Path) -> std::io::Result<std::fs::File> {
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    o.open(p)
}

/// Where the notes of a person are.
pub fn folder() -> Option<PathBuf> {
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(p) = var("PPARSE_VIEW_DATA") {
        return Some(p.join("notes"));
    }
    let base = if cfg!(windows) {
        var("LOCALAPPDATA")?
    } else if cfg!(target_os = "macos") {
        var("HOME")?.join("Library/Application Support")
    } else {
        var("XDG_DATA_HOME").filter(|p| p.is_absolute()).or_else(|| Some(var("HOME")?.join(".local/share")))?
    };
    Some(base.join("pparse-view/notes"))
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

/// What a file is known by: its length, and all of its bytes up to 1 MiB, else 16 stretches of 64 KiB from all over it. Quick for a file of
/// any size, wherever it is and whatever it is called.
pub fn sample(file: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(file)?;
    let length = f.metadata()?.len();
    let mut h = Sha256::new();
    h.update(&length.to_le_bytes());
    let mut stretch = |at: u64, most: u64| -> std::io::Result<()> {
        f.seek(SeekFrom::Start(at))?;
        let mut b = Vec::new();
        (&mut f).take(most).read_to_end(&mut b)?;
        h.update(&b);
        Ok(())
    };
    if length <= 1 << 20 {
        stretch(0, length)?;
    } else {
        for i in 0..16u64 {
            stretch((u128::from(i) * u128::from(length - 65536) / 15) as u64, 65536)?;
        }
    }
    Ok(hex(&h.finalize()))
}
