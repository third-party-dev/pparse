//! A parse with its notes in one file, for another analyst: a zip that is called `NAME.pparse-session`. It has the name of the file that was
//! parsed, but not its folder. All that is read from one is taken for hostile.

use crate::notes;
use pparse_cbor::Value;
use pparse_core::{SourceKind, Store};
use serde_json::{Value as Json, json};
use std::collections::BTreeMap;
use std::io::{Cursor, Read, Seek, Write};
use std::path::Path;

pub const ENDING: &str = "pparse-session";
const FORMAT: u64 = 1;
/// The most of each part that is read. What a zip claims about lengths is not believed.
const MOST_DUMP: u64 = 2 << 30;
const MOST_ABOUT: u64 = 16 << 20;
/// Of the bytes that somebody looked at, together.
pub const MOST_SEEN: u64 = 64 << 20;

/// Bytes of a layer from an offset on.
pub type Piece = (u64, u64, Vec<u8>);

pub struct Export {
    /// `name`, `length`, `sample`, perhaps `sha256`, `parsers`: id and version.
    pub about: Json,
    pub dump: Vec<u8>,
    pub notes: BTreeMap<String, Json>,
    /// `positions` and `active` of the selection.
    pub view: Json,
    pub seen: Vec<Piece>,
}

/// The dump of a store with the name of the file in place of its path, which has the names of folders and people in it.
pub fn dump_without_folder(store: &Store, name: &str) -> Vec<u8> {
    let old: Vec<String> = store.sources().filter(|s| s.kind == SourceKind::File).map(|s| s.unipath.clone()).collect();
    let mut out = Vec::new();
    store.for_each_record(&mut |mut record| {
        let mut path = String::new();
        if let Value::List(parts) = &mut record {
            if parts.first() == Some(&Value::Text("source")) {
                if let Some(Value::List(row)) = parts.get_mut(1) {
                    if let Some(Value::Text(p)) = row.get(2) {
                        // The path of a layer begins with that of the file.
                        path = old.iter().find_map(|o| p.strip_prefix(o.as_str())).map(|rest| format!("{name}{rest}")).unwrap_or_else(|| name.to_string());
                    }
                    if row.len() > 2 {
                        let row: Vec<Value> = row.iter().enumerate().map(|(i, v)| if i == 2 { Value::Text(&path) } else { v.clone() }).collect();
                        pparse_cbor::encode_value(&mut out, &Value::List(vec![Value::Text("source"), Value::List(row)]));
                        return;
                    }
                }
            }
        }
        pparse_cbor::encode_value(&mut out, &record);
    });
    out
}

pub fn write(out: impl Write + Seek, e: &Export) -> Result<(), String> {
    let said = |e: zip::result::ZipError| e.to_string();
    let mut z = zip::ZipWriter::new(out);
    // The same time for all: when it was made is nobody's business but that of the notes.
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).last_modified_time(zip::DateTime::default()).large_file(true);
    let mut about = e.about.clone();
    about["format"] = json!(FORMAT);
    let mut part = |name: &str, data: &[u8]| -> Result<(), String> {
        z.start_file(name, options).map_err(said)?;
        z.write_all(data).map_err(|e| e.to_string())
    };
    part("about.json", about.to_string().as_bytes())?;
    part("parse.cbor", &e.dump)?;
    part("notes.json", &notes::write(&e.notes))?;
    part("views.json", e.view.to_string().as_bytes())?;
    for (layer, offset, data) in &e.seen {
        part(&format!("bytes/{layer}-{offset}"), data)?;
    }
    z.finish().map_err(said)?;
    Ok(())
}

/// Whether a file is called like an export and is a zip.
pub fn is_one(file: &Path) -> bool {
    let mut head = [0; 4];
    file.extension().is_some_and(|e| e.eq_ignore_ascii_case(ENDING)) && std::fs::File::open(file).and_then(|mut f| f.read_exact(&mut head)).is_ok() && head == *b"PK\x03\x04"
}

/// Read an export, and how many of its notes were none.
pub fn read(file: &Path) -> Result<(Export, usize), String> {
    let f = std::fs::File::open(file).map_err(|e| e.to_string())?;
    let bad = |what: &str| format!("this export is damaged: {what}");
    let mut z = zip::ZipArchive::new(std::io::BufReader::new(f)).map_err(|e| bad(&e.to_string()))?;
    if z.len() > 100_000 {
        return Err(bad("too many parts"));
    }
    let mut part = |name: &str, most: u64| -> Result<Vec<u8>, String> {
        let p = z.by_name(name).map_err(|_| bad(&format!("{name} is missing")))?;
        let mut data = Vec::new();
        p.take(most + 1).read_to_end(&mut data).map_err(|e| bad(&format!("{name}: {e}")))?;
        if data.len() as u64 > most { Err(bad(&format!("{name} is too long"))) } else { Ok(data) }
    };
    let about: Json = serde_json::from_slice(&part("about.json", MOST_ABOUT)?).map_err(|_| bad("about.json"))?;
    match about["format"].as_u64() {
        Some(FORMAT) => {}
        Some(n) if n > FORMAT => return Err("this export was made by a newer version".into()),
        _ => return Err(bad("it has no format")),
    }
    if about["name"].as_str().is_none_or(|n| n.is_empty() || n.len() > 4096) || about["length"].as_u64().is_none() || about["sample"].as_str().is_none() {
        return Err(bad("it does not say which file it is about"));
    }
    let dump = part("parse.cbor", MOST_DUMP)?;
    let (all, wrong) = notes::read(&part("notes.json", notes::MOST_BYTES)?).ok_or_else(|| bad("notes.json"))?;
    let view = part("views.json", MOST_ABOUT).ok().and_then(|v| serde_json::from_slice(&v).ok()).unwrap_or(Json::Null);
    let names: Vec<(String, u64, u64)> = z.file_names().filter_map(|n| {
        let (layer, offset) = n.strip_prefix("bytes/")?.split_once('-')?;
        Some((n.to_string(), layer.parse().ok()?, offset.parse().ok()?))
    }).collect();
    let mut seen = Vec::new();
    let mut left = MOST_SEEN;
    for (name, layer, offset) in names {
        let mut data = Vec::new();
        let p = z.by_name(&name).map_err(|e| bad(&e.to_string()))?;
        p.take(left + 1).read_to_end(&mut data).map_err(|e| bad(&format!("{name}: {e}")))?;
        left = left.checked_sub(data.len() as u64).ok_or_else(|| bad("too many bytes"))?;
        if offset.checked_add(data.len() as u64).is_some() {
            seen.push((layer, offset, data));
        }
    }
    Ok((Export { about, dump, notes: all, view, seen }, wrong))
}

/// A file for tests, in memory.
pub fn to_vec(e: &Export) -> Result<Vec<u8>, String> {
    let mut c = Cursor::new(Vec::new());
    write(&mut c, e)?;
    Ok(c.into_inner())
}
