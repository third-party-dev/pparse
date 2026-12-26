//! The session on the sample of the design, and rules that hold for every file, on fixtures of pparse. Needs the release plugins of pparse
//! (packages/pparse/tools/build.sh).

use pparse_view::engine::discover;
use pparse_view::session::{Answer, Session};
use serde_json::{Value as Json, json};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};

fn at(p: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(p)
}

fn plugins() -> Vec<PathBuf> {
    let dir = at("../pparse/rust/target/release");
    assert!(dir.join("libpparse_plugin_tar.so").exists() || std::fs::read_dir(&dir).is_ok_and(|mut d| d.any(|f| f.is_ok_and(|f| f.file_name().to_string_lossy().contains("tar.")))), "build the plugins of pparse first");
    vec![dir, at("../pparse-models/rust/target/release")].into_iter().filter(|d| d.is_dir()).collect()
}

struct S {
    s: Session,
    stop: Arc<AtomicBool>,
    /// Stop at this many ticks; 0 for never.
    stop_at: Arc<AtomicU64>,
}

fn session() -> S {
    let (stop, stop_at): (Arc<AtomicBool>, Arc<AtomicU64>) = Default::default();
    let ticks = std::cell::Cell::new(0);
    let tick = { let (stop, stop_at) = (stop.clone(), stop_at.clone()); Rc::new(move |_| { ticks.set(ticks.get() + 1); if stop_at.load(SeqCst) == ticks.get() { stop.store(true, SeqCst); } }) };
    S { s: Session::new(discover(&plugins()), stop.clone(), tick), stop, stop_at }
}

fn open(file: &Path) -> S {
    let mut s = session();
    s.s.open_file(file, None).unwrap_or_else(|e| panic!("{}: {e:?}", file.display()));
    s
}

impl S {
    fn try_ask(&mut self, q: Json) -> Result<Json, String> {
        match self.s.answer("test", &q) {
            Ok(Answer::Json(v)) => Ok(v),
            Ok(Answer::Bytes(mut v, b)) => { v["bytes"] = json!(b.iter().map(|b| format!("{b:02x}")).collect::<String>()); Ok(v) }
            Err(e) => Err(format!("{e:?}")),
        }
    }
    fn ask(&mut self, q: Json) -> Json {
        self.try_ask(q.clone()).unwrap_or_else(|e| panic!("{q}: {e}"))
    }
    /// The row with these names, opened on the way.
    fn go(&mut self, names: &[&str]) -> Json {
        let mut row = self.ask(json!({"ask": "attach"}))["root"].clone();
        for n in names {
            self.ask(json!({"ask": "load", "node": row["node"]}));
            let rows = self.ask(json!({"ask": "rows", "node": row["node"]}));
            row = rows["rows"].as_array().unwrap().iter().find(|r| r["name"] == *n).unwrap_or_else(|| panic!("no {n} in {rows}")).clone();
        }
        row
    }
}

#[test]
fn the_sample_is_what_the_design_shows() {
    let mut s = open(&at("fixtures/run.tar.gz"));
    let tar = s.go(&["(content)"]);
    assert_eq!((&tar["depth"], &tar["formats"], &tar["range"]), (&json!(1), &json!(["tar"]), &json!([0, 10240])));
    // A member with its key; the value is in the row.
    let model = s.go(&["(content)", "config.json", "model_type"]);
    assert_eq!((&model["brief"], &model["range"], &model["children"]), (&json!("\"tiny\""), &json!([513, 19]), &json!(0)));

    // A click in the tree goes to the decoded side, and the map has all three layers.
    let npy = s.go(&["(content)", "stats.npz", "mean.npy"]);
    s.ask(json!({"ask": "load", "node": npy["node"]}));
    let data = s.go(&["(content)", "stats.npz", "mean.npy", "data"]);
    assert_eq!((&data["depth"], &data["range"], &data["brief"]), (&json!(2), &json!([128, 192]), &json!("F32 6×8")));
    s.s.news.clear();
    let sel = s.ask(json!({"ask": "select", "node": data["node"]}));
    assert_eq!((sel["link"].as_str(), sel["active"].as_u64(), sel["by"].as_str()), (Some("exact"), Some(2), Some("test")));
    let trail = sel["trail"].as_array().unwrap();
    assert_eq!(trail.iter().map(|t| t["range"].clone()).collect::<Vec<_>>(), [json!([10, 583]), json!([2598, 94]), json!([128, 192])]);
    assert_eq!(trail.iter().map(|t| t["codec"].clone()).collect::<Vec<_>>(), [Json::Null, json!("gzip"), json!("zip")]);
    let names: Vec<&str> = trail[1]["frames"].as_array().unwrap().iter().map(|f| f["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["(content)", "stats.npz", "mean.npy"]);
    assert_eq!(trail[1]["frames"][2]["encoded"], true);
    assert_eq!(s.s.news, [json!({"tell": "selection", "selection": sel})]);

    // To the left and back.
    let left = s.ask(json!({"ask": "step", "by": -1}));
    assert_eq!((left["link"].as_str(), left["active"].as_u64(), &left["node"]), (Some("encoded"), Some(1), &sel["node"]));
    assert!(left["count"].as_u64() > sel["count"].as_u64());
    assert_eq!(s.ask(json!({"ask": "step", "by": -5}))["active"], 0);
    let back = s.ask(json!({"ask": "step", "to": 9}));
    assert_eq!((&back["active"], &back["trail"], &back["link"]), (&sel["active"], &sel["trail"], &sel["link"]));

    // Bytes of a decoded layer.
    let b = s.ask(json!({"ask": "bytes", "layer": 3, "offset": 0, "length": 6}));
    assert_eq!((&b["bytes"], &b["end"], &b["short"]), (&json!("934e554d5059"), &json!(320), &json!(false)));
    let past = s.ask(json!({"ask": "bytes", "layer": 3, "offset": 300, "length": 100}));
    assert_eq!((past["bytes"].as_str().unwrap().len(), &past["short"]), (40, &json!(false)));
}

#[test]
fn a_byte_leads_to_its_nodes() {
    let mut s = open(&at("fixtures/run.tar.gz"));
    s.go(&["(content)", "config.json", "model_type"]);
    // The `t` of "tiny" is in the member, the narrowest row; one click further out is the file.
    let one = s.ask(json!({"ask": "select", "layer": 2, "offset": 527}));
    assert_eq!((&one["trail"][1]["range"], &one["at"], &one["link"]), (&json!([513, 19]), &json!(527), &json!("exact")));
    let out = s.ask(json!({"ask": "select", "layer": 2, "offset": 527, "outward": 1}));
    assert_eq!(out["trail"][1]["range"], json!([512, 33]));
    // A tar header: only the tar has it, and that is said.
    let c = s.ask(json!({"ask": "claims", "layer": 2, "offset": 1030}));
    assert_eq!((c["claims"].as_array().unwrap().len(), &c["next"]), (1, &json!(1536)));
    assert_eq!(s.ask(json!({"ask": "select", "layer": 2, "offset": 1030}))["link"], "frame");
    // The compressed bytes of the whole stream belong to the file.
    assert_eq!(s.ask(json!({"ask": "select", "layer": 1, "offset": 100}))["active"], 0);
    // Bytes that somebody marked.
    let r = s.ask(json!({"ask": "select", "layer": 2, "range": [1024, 20]}));
    assert_eq!((&r["link"], &r["trail"][1]["range"], &r["trail"][0]["range"]), (&json!("range"), &json!([1024, 20]), &json!([10, 583])));
}

#[test]
fn requests_that_make_no_sense_are_refused() {
    let mut s = open(&at("fixtures/run.tar.gz"));
    for q in [
        json!({}), json!({"ask": "nonsense"}), json!({"ask": "rows"}), json!({"ask": "rows", "node": [1]}), json!({"ask": "rows", "node": [99, 0]}), json!({"ask": "rows", "node": [1, 7]}),
        json!({"ask": "node", "node": [0, 0]}), json!({"ask": "bytes", "layer": 9, "offset": 0, "length": 1}), json!({"ask": "bytes", "layer": 1, "offset": -1, "length": 1}), json!({"ask": "bytes", "layer": 1}),
        json!({"ask": "select"}), json!({"ask": "select", "layer": 1, "range": 4}), json!({"ask": "step"}), json!({"ask": "open", "path": "/etc/passwd"}), json!({"ask": "keep", "data": "x".repeat(100_000)}),
    ] {
        assert!(s.try_ask(q.clone()).is_err(), "{q}");
    }
    let max = u64::MAX.to_string();
    for q in [
        json!({"ask": "bytes", "layer": 1, "offset": max, "length": max}), json!({"ask": "bytes", "layer": 2, "offset": max, "length": 10}), json!({"ask": "claims", "layer": 1, "offset": max}),
        json!({"ask": "select", "layer": 1, "offset": max}), json!({"ask": "select", "layer": 1, "range": [max, max]}), json!({"ask": "rows", "node": [1, 0], "start": max, "count": max}),
    ] {
        s.try_ask(q.clone()).unwrap_or_else(|e| panic!("{q}: {e}"));
    }
    s.ask(json!({"ask": "keep", "data": {"open": [1]}}));
    assert_eq!(s.ask(json!({"ask": "attach"}))["kept"]["open"], json!([1]));
}

/// Open the rows under the root until `most` were seen, and give what was seen.
fn walk(s: &mut S, most: usize) -> Vec<Json> {
    let mut seen = Vec::new();
    let mut todo = vec![s.ask(json!({"ask": "attach"}))["root"].clone()];
    while let Some(row) = todo.pop() {
        if seen.len() == most {
            break;
        }
        s.ask(json!({"ask": "load", "node": row["node"]}));
        let rows = s.ask(json!({"ask": "rows", "node": row["node"], "count": 50}));
        todo.extend(rows["rows"].as_array().unwrap().iter().rev().cloned());
        seen.push(s.ask(json!({"ask": "node", "node": row["node"]}))["row"].clone());
    }
    seen
}

fn check(name: &str, s: &mut S, most: usize) -> usize {
    let rows = walk(s, most);
    for row in &rows {
        assert!(!row["name"].as_str().unwrap().is_empty() || row["kind"] == "member", "{name}: a row without a name: {row}");
        // The way from the root leads to it by its positions.
        let path = s.ask(json!({"ask": "path", "node": row["node"]}))["path"].as_array().unwrap().clone();
        assert_eq!(path.last().unwrap()["node"], row["node"], "{name}");
        for two in path.windows(2) {
            let r = s.ask(json!({"ask": "rows", "node": two[0]["node"], "start": two[1]["position"], "count": 1}));
            assert_eq!(r["rows"][0]["node"], two[1]["node"], "{name}: {row}");
        }
        let sel = s.ask(json!({"ask": "select", "node": row["node"]}));
        assert_eq!(sel["node"], row["node"], "{name}");
        if row["range"].is_null() {
            assert_eq!(sel["link"], "none", "{name}: {row}");
            continue;
        }
        let place = sel["trail"].as_array().unwrap().last().unwrap().clone();
        assert_eq!((&sel["link"], &place["range"], &place["layer"], &place["depth"]), (&json!("exact"), &row["range"], &row["layer"], &row["depth"]), "{name}: {row}");
        let (offset, length) = (row["range"][0].as_u64().unwrap(), row["range"][1].as_u64().unwrap());
        if length > 0 {
            let claims = s.ask(json!({"ask": "claims", "layer": row["layer"], "offset": offset}))["claims"].as_array().unwrap().clone();
            assert!(claims.iter().any(|c| c["node"] == row["node"]) || claims.len() == 100, "{name}: {row} is not at its place");
        }
        s.ask(json!({"ask": "bytes", "layer": row["layer"], "offset": offset, "length": 64}));
    }
    rows.len()
}

const FIXTURES: [&str; 18] = [
    "deflated.zip", "methods.zip", "gnu.tar", "pax.tar", "multi.gz", "nested.json", "mixed.json", "duplicates.json", "matrix.npy", "compact.h5", "new-latest.h5", "every.xml", "list100k.pkl",
    "chunked.msgpack", "files.7z", "codecs.json.zlib", "elf/tiny.so", "pe/tiny32.dll",
];

#[test]
fn rules_that_hold_for_every_file() {
    let threads: Vec<_> = FIXTURES.into_iter().map(|name| std::thread::Builder::new().name(name.into()).stack_size(64 << 20).spawn(move || {
        let file = at("../pparse/fixtures").join(name);
        if !file.exists() {
            return None;
        }
        let mut s = open(&file);
        let n = check(name, &mut s, 150);
        // The same questions get the same answers, here after the parse was saved and opened again.
        let (dump, before) = (s.s.dump().unwrap(), walk(&mut s, 150));
        let mut again = session();
        again.s.reopen(&dump, file).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(walk(&mut again, 150), before, "{name}");
        Some(n)
    }).unwrap()).collect();
    let seen: Vec<Option<usize>> = threads.into_iter().map(|t| t.join().unwrap()).collect();
    assert!(seen.iter().flatten().count() >= 15, "fixtures are missing: {seen:?}");
}

#[test]
fn cut_and_damaged_files_can_be_looked_at() {
    let whole = std::fs::read(at("fixtures/run.tar.gz")).unwrap();
    let zip = std::fs::read(at("../pparse/fixtures/deflated.zip")).unwrap();
    let dir = std::env::temp_dir().join(format!("pparse-view-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut threads = Vec::new();
    for part in 0..8usize {
        let (whole, zip, dir) = (whole.clone(), zip.clone(), dir.clone());
        threads.push(std::thread::Builder::new().stack_size(64 << 20).spawn(move || {
            for (kind, data) in [("run.tar.gz", &whole), ("d.zip", &zip)] {
                for i in (part..64).step_by(8) {
                    let at = data.len() * i / 64;
                    let mut damaged = data.clone();
                    damaged[at] ^= 0x55;
                    for (how, bytes) in [("cut", data[..at].to_vec()), ("damaged", damaged)] {
                        let file = dir.join(format!("{how}-{i}-{kind}"));
                        std::fs::write(&file, bytes).unwrap();
                        let mut s = session();
                        // What is not known is opened as bytes. It may be refused, too, but only with a reason.
                        if s.s.open_file(&file, None).is_ok() {
                            check(&format!("{how} at {at}: {kind}"), &mut s, 60);
                        }
                    }
                }
            }
        }).unwrap());
    }
    let ok = threads.into_iter().map(|t| t.join()).collect::<Vec<_>>();
    std::fs::remove_dir_all(&dir).unwrap();
    ok.into_iter().for_each(|r| r.unwrap());
}

/// A plain gzip file that takes a while: text that repeats, compressed with stored blocks, so that no compressor is needed here.
fn long_gz(path: &Path, megabytes: usize) {
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 255];
    let block: Vec<u8> = (0..65535u32).map(|i| (i * i >> 5) as u8).collect();
    let mut crc = !0u32;
    let table: Vec<u32> = (0..256u32).map(|n| (0..8).fold(n, |c, _| if c & 1 == 1 { 0xedb8_8320 ^ c >> 1 } else { c >> 1 })).collect();
    let blocks = megabytes * 16;
    for i in 0..blocks {
        out.extend([(i + 1 == blocks) as u8, 0xff, 0xff, 0, 0]);
        out.extend(&block);
        block.iter().for_each(|b| crc = table[((crc ^ *b as u32) & 255) as usize] ^ crc >> 8);
    }
    out.extend((!crc).to_le_bytes());
    out.extend(((blocks * 65535) as u32).to_le_bytes());
    std::fs::write(path, out).unwrap();
}

#[test]
fn long_work_can_be_stopped_and_begun_again() {
    let file = std::env::temp_dir().join(format!("pparse-view-long-{}.gz", std::process::id()));
    long_gz(&file, 16);
    let mut s = session();
    s.stop_at.store(1, SeqCst);
    let first = s.s.open_file(&file, Some("gzip"));
    let stopped = matches!(first, Err(pparse_view::engine::Fail::Cancelled));
    assert!(stopped || first.is_ok());
    s.stop.store(false, SeqCst);
    s.stop_at.store(0, SeqCst);
    if stopped {
        s.s.open_file(&file, Some("gzip")).unwrap();
    }
    // A read that is stopped from the start: the layer is as good as before.
    let n = 16 * 16 * 65535u64;
    s.stop.store(true, SeqCst);
    assert_eq!(s.try_ask(json!({"ask": "bytes", "layer": 2, "offset": 5, "length": 8})), Err("Cancelled".into()));
    s.stop.store(false, SeqCst);
    let b = s.ask(json!({"ask": "bytes", "layer": 2, "offset": n - 8, "length": 100}));
    assert_eq!((b["bytes"].as_str().unwrap().len(), &b["end"], &b["short"]), (16, &json!(n), &json!(false)));
    std::fs::remove_file(&file).unwrap();
}

#[test]
fn a_load_that_was_stopped_leaves_the_node_closed_and_whole() {
    let mut s = open(&at("fixtures/run.tar.gz"));
    let tar = json!([3, 0]);
    s.stop.store(true, SeqCst);
    assert_eq!(s.try_ask(json!({"ask": "load", "node": tar})), Err("Cancelled".into()));
    s.stop.store(false, SeqCst);
    let closed = s.ask(json!({"ask": "node", "node": tar}))["row"].clone();
    assert_eq!((&closed["state"], &closed["error"], &closed["children"]), (&json!("closed"), &Json::Null, &json!(0)));
    let mut other = open(&at("fixtures/run.tar.gz"));
    assert_eq!(walk(&mut s, 100).iter().map(|r| r["name"].clone()).collect::<Vec<_>>(), walk(&mut other, 100).iter().map(|r| r["name"].clone()).collect::<Vec<_>>());
    assert_eq!(s.ask(json!({"ask": "bytes", "layer": 2, "offset": 512, "length": 4}))["bytes"], "7b226d6f");
}

#[test]
fn a_place_is_found_again_in_a_new_session() {
    let mut s = open(&at("fixtures/run.tar.gz"));
    let row = s.go(&["(content)", "stats.npz", "mean.npy", "data"]);
    let path = s.ask(json!({"ask": "path", "node": row["node"]}));
    let positions: Vec<Json> = path["path"].as_array().unwrap().iter().skip(1).map(|r| r["position"].clone()).collect();
    let mut new = open(&at("fixtures/run.tar.gz"));
    let sel = new.ask(json!({"ask": "go", "positions": positions}));
    assert_eq!((&sel["trail"][2]["range"], &sel["active"]), (&json!([128, 192]), &json!(2)));
    // A place that is not there leads to the last one that is.
    assert_eq!(new.ask(json!({"ask": "go", "positions": [0, 99]}))["trail"][1]["range"], json!([0, 10240]));
}
