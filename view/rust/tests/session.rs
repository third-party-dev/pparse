//! The session on the sample of the design, and rules that hold for every file, on fixtures of pparse. Needs the release plugins of pparse
//! (tools/build.sh of pparse).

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
    let dir = at("../rust/target/release");
    assert!(dir.join("libpparse_plugin_tar.so").exists() || std::fs::read_dir(&dir).is_ok_and(|mut d| d.any(|f| f.is_ok_and(|f| f.file_name().to_string_lossy().contains("tar.")))), "build the plugins of pparse first");
    vec![dir, at("../../pparse-models/rust/target/release")].into_iter().filter(|d| d.is_dir()).collect()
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

/// A fixture of pparse. Programs are committed encoded there, as FILENAME.KEY.xor (pparse's tools/xor_fixtures.py): such a one is decoded into a
/// file that is only in memory, for as long as the second value lives.
fn fixture(name: &str) -> Option<(PathBuf, Option<std::fs::File>)> {
    use std::io::Write;
    use std::os::fd::{AsRawFd, FromRawFd};
    unsafe extern "C" {
        fn memfd_create(name: *const std::ffi::c_char, flags: std::ffi::c_uint) -> std::ffi::c_int;
    }
    let path = at("../fixtures").join(name);
    if path.exists() {
        return Some((path, None));
    }
    let start = format!("{}.", path.file_name()?.to_str()?);
    let encoded = std::fs::read_dir(path.parent()?).ok()?.flatten().find(|e| e.file_name().to_str().is_some_and(|n| n.starts_with(&start) && n.ends_with(".xor")))?;
    let key = encoded.file_name().to_str()?[start.len()..].strip_suffix(".xor")?.to_string();
    let key: Vec<u8> = (0..key.len() / 2).map(|i| u8::from_str_radix(&key[2 * i..2 * i + 2], 16).unwrap()).collect();
    let data: Vec<u8> = std::fs::read(encoded.path()).ok()?.iter().zip(key.iter().cycle()).map(|(b, k)| b ^ k).collect();
    // SAFETY: the name is a C string, and the descriptor is new and belongs to the file alone. 1 is MFD_CLOEXEC.
    let mut file = unsafe {
        let fd = memfd_create(c"fixture".as_ptr(), 1);
        assert!(fd >= 0, "{}", std::io::Error::last_os_error());
        std::fs::File::from_raw_fd(fd)
    };
    file.write_all(&data).unwrap();
    Some((format!("/proc/self/fd/{}", file.as_raw_fd()).into(), Some(file)))
}

const FIXTURES: [&str; 18] = [
    "deflated.zip", "methods.zip", "gnu.tar", "pax.tar", "multi.gz", "nested.json", "mixed.json", "duplicates.json", "matrix.npy", "compact.h5", "new-latest.h5", "every.xml", "list100k.pkl",
    "chunked.msgpack", "files.7z", "codecs.json.zlib", "elf/tiny.so", "pe/tiny32.dll",
];

#[test]
fn rules_that_hold_for_every_file() {
    let threads: Vec<_> = FIXTURES.into_iter().map(|name| std::thread::Builder::new().name(name.into()).stack_size(64 << 20).spawn(move || {
        let (file, _memory) = fixture(name)?;
        let mut s = open(&file);
        let n = check(name, &mut s, 150);
        // The same questions get the same answers, here after the parse was saved and opened again.
        let (dump, before) = (s.s.dump().unwrap(), walk(&mut s, 150));
        // Every row has a path, and with it pparse finds the same in a parse of its own.
        let mut wrong = Vec::new();
        let mut other = pparse_view::engine::Engine::open(&file, None, &discover(&plugins()), Default::default(), Rc::new(|_| {})).unwrap();
        for row in &before {
            let node = s.ask(json!({"ask": "node", "node": row["node"]}))["nodes"][0].clone();
            let path = s.ask(json!({"ask": "address", "node": row["node"]}))["path"].as_str().unwrap().to_string();
            match other.follow(&path) {
                Ok((what, span)) => {
                    let span = span.map(|e| json!([e.offset, e.length])).unwrap_or(Json::Null);
                    let kind = node["kind"].as_str().unwrap();
                    // A path of JSON names the value and not the member around it.
                    if !(span == node["range"] && what.starts_with(&format!("{kind} ")) || kind == "member" || node["parser"][0] == "json" && span == row["range"]) {
                        wrong.push(format!("{path}: {what} {span}, not {kind} {}", node["range"]));
                    }
                }
                Err(e) => wrong.push(format!("{path}: {e}")),
            }
        }
        assert!(wrong.is_empty(), "{name}: {} of {}: {:#?}", wrong.len(), before.len(), &wrong[..wrong.len().min(6)]);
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
    let zip = std::fs::read(at("../fixtures/deflated.zip")).unwrap();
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

#[test]
fn a_path_is_one_that_pparse_takes() {
    let mut s = open(&at("fixtures/run.tar.gz"));
    let file = std::path::absolute(at("fixtures/run.tar.gz")).unwrap().to_string_lossy().into_owned();
    for (names, path) in [
        (&["(content)", "stats.npz", "mean.npy", "data"][..], "#dat+gzip:/#ns+tar:/stats.npz#ns+zip:/mean.npy#ns+numpy:/data"),
        (&["(content)", "stats.npz"], "#dat+gzip:/#ns+tar:/stats.npz"),
        (&["(content)", "config.json", "model_type"], "#dat+gzip:/#ns+tar:/config.json#ns+json:/model_type"),
        (&["(content)"], "#dat+gzip:/"),
    ] {
        let row = s.go(names);
        assert_eq!(s.ask(json!({"ask": "address", "node": row["node"]}))["path"], format!("{file}{path}"));
    }
}

#[test]
fn bytes_are_saved_whole_or_not_at_all() {
    let mut s = open(&at("fixtures/run.tar.gz"));
    s.go(&["(content)", "stats.npz", "mean.npy", "data"]);
    let dir = std::env::temp_dir().join(format!("pparse-view-save-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let to = dir.join("x.bin");
    assert_eq!(s.ask(json!({"ask": "save", "layer": 3, "range": [0, 320], "path": to}))["saved"], 320);
    let data = std::fs::read(&to).unwrap();
    assert_eq!((data.len(), &data[..6]), (320, &b"\x93NUMPY"[..]));
    let short = dir.join("short.bin");
    let e = s.try_ask(json!({"ask": "save", "layer": 3, "range": [300, 100], "path": short})).unwrap_err();
    assert!(e.contains("only 20 of 100"), "{e}");
    assert!(s.try_ask(json!({"ask": "save", "layer": 1, "range": [0, 5], "path": at("fixtures/run.tar.gz")})).is_err());
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn nothing_is_folded_when_that_is_asked() {
    let mut s = open(&at("fixtures/run.tar.gz"));
    let row = s.go(&["(content)", "stats.npz", "mean.npy", "data"]);
    s.ask(json!({"ask": "select", "node": row["node"]}));
    let before = s.ask(json!({"ask": "path", "node": row["node"]}));
    s.ask(json!({"ask": "fold", "all": true}));
    let now = s.ask(json!({"ask": "path", "node": row["node"]}));
    assert!(now["path"].as_array().unwrap().len() > before["path"].as_array().unwrap().len());
    // What another session needs to go there does not depend on it, nor does what is selected.
    assert_eq!(now["positions"], before["positions"]);
    assert_eq!(s.ask(json!({"ask": "attach"}))["selection"]["trail"][2]["range"], json!([128, 192]));
    let again = s.ask(json!({"ask": "go", "positions": before["positions"]}));
    assert_eq!(again["trail"][2]["range"], json!([128, 192]));
    check("all nodes of the sample", &mut s, 100);
}

#[test]
fn a_search_finds_what_is_open_and_says_what_is_not() {
    let mut s = open(&at("fixtures/run.tar.gz"));
    s.go(&["(content)", "stats.npz"]);
    let find = |s: &mut S, text: &str, open: bool| s.ask(json!({"ask": "find", "text": text, "open": open}));
    let one = find(&mut s, "TINY", false);
    assert_eq!((&one["total"], one["closed"].as_u64().unwrap() > 0), (&json!(0), true));
    let all = find(&mut s, "TINY", true);
    assert_eq!((&all["total"], &all["closed"]), (&json!(1), &json!(0)));
    let row = s.ask(json!({"ask": "node", "node": all["found"][0]}))["row"].clone();
    assert_eq!((&row["name"], &row["brief"]), (&json!("model_type"), &json!("\"tiny\"")));
    // Names, formats, numbers; and how many come before the selection.
    assert!(find(&mut s, "stats", false)["total"].as_u64().unwrap() >= 1);
    assert_eq!(find(&mut s, "safetensors", false)["total"], 1);
    let shape = s.go(&["(content)", "stats.npz", "mean.npy", "data"]);
    s.ask(json!({"ask": "select", "node": shape["node"]}));
    let weights = find(&mut s, "weight", false);
    assert_eq!(weights["before"], weights["total"]);
    assert_eq!(find(&mut s, "no such thing", false)["total"], 0);
    assert!(s.try_ask(json!({"ask": "find", "text": ""})).is_err());
    // Stopped: what was opened by then stays, and nothing is broken.
    let mut s = open(&at("fixtures/run.tar.gz"));
    s.stop.store(true, SeqCst);
    assert_eq!(s.try_ask(json!({"ask": "find", "text": "tiny", "open": true})), Err("Cancelled".into()));
    s.stop.store(false, SeqCst);
    assert_eq!(find(&mut s, "tiny", true)["total"], 1);
}

/// A folder that is gone at the end.
struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("pparse-view-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn with_notes(file: &Path, data: &Path) -> S {
    let mut s = session();
    s.s = s.s.with_data(Some(data.to_path_buf()));
    s.s.open_file(file, None).unwrap_or_else(|e| panic!("{}: {e:?}", file.display()));
    s
}

fn notes(s: &mut S) -> Vec<Json> {
    s.ask(json!({"ask": "notes"}))["notes"].as_array().unwrap().clone()
}

/// Three notes on the sample: a node, the encoded side of it, and bytes that somebody marked and no node has.
fn three(s: &mut S) {
    let row = s.go(&["(content)", "stats.npz", "mean.npy", "data"]);
    s.ask(json!({"ask": "select", "node": row["node"]}));
    s.ask(json!({"ask": "note"}));
    s.ask(json!({"ask": "step", "by": -1}));
    s.ask(json!({"ask": "note", "title": "Compressed with an odd setting?", "text": "Compare it.", "tags": ["to-check"]}));
    s.ask(json!({"ask": "select", "layer": 2, "range": [1024, 20]}));
    s.ask(json!({"ask": "note", "title": "The header"}));
}

#[test]
fn a_note_keeps_its_place_and_a_copy_of_what_was_known() {
    let dir = Dir::new("notes");
    let mut s = with_notes(&at("fixtures/run.tar.gz"), &dir.0);
    three(&mut s);
    let all = notes(&mut s);
    // In the order of the file.
    assert_eq!(all.iter().map(|n| n["number"].as_u64().unwrap()).collect::<Vec<_>>(), [3, 1, 2]);
    let odd = &all[2];
    assert_eq!((&odd["here"]["layer"], &odd["here"]["range"], &odd["here"]["depth"]), (&json!(2), &json!([2598, 94]), &json!(1)));
    assert_eq!((&odd["context"]["name"], &odd["context"]["brief"]), (&json!("data"), &json!("F32 6×8")));
    assert_eq!(odd["context"]["path"], "run.tar.gz#dat+gzip:/#ns+tar:/stats.npz#ns+zip:/mean.npy#ns+numpy:/data");
    assert_eq!(odd["anchor"]["sha256"].as_str().unwrap().len(), 64);

    // Another session on the same file, elsewhere and with another name, has them. Nothing is opened for that, and going there opens it.
    let copy = dir.0.join("other name");
    std::fs::copy(at("fixtures/run.tar.gz"), &copy).unwrap();
    let mut new = with_notes(&copy, &dir.0);
    let there = notes(&mut new);
    assert_eq!(there.iter().map(|n| n["state"].as_str().unwrap()).collect::<Vec<_>>(), ["here", "closed", "closed"]);
    new.ask(json!({"ask": "visit", "note": odd["id"]}));
    let sel = new.ask(json!({"ask": "attach"}))["selection"].clone();
    assert_eq!((&sel["active"], &sel["link"], &sel["trail"][1]["range"], &sel["trail"][2]["range"]), (&json!(1), &json!("encoded"), &json!([2598, 94]), &json!([128, 192])));
    new.ask(json!({"ask": "visit", "note": all[0]["id"]}));
    let sel = new.ask(json!({"ask": "attach"}))["selection"].clone();
    assert_eq!((&sel["active"], &sel["link"], &sel["trail"][1]["range"]), (&json!(1), &json!("range"), &json!([1024, 20])));

    // Both sessions write, and neither loses what the other wrote.
    new.ask(json!({"ask": "note", "note": all[1]["id"], "title": "From the second"}));
    s.ask(json!({"ask": "note", "note": odd["id"], "title": "From the first"}));
    s.ask(json!({"ask": "unnote", "note": all[0]["id"]}));
    let last = notes(&mut with_notes(&copy, &dir.0));
    assert_eq!(last.iter().map(|n| n["title"].as_str().unwrap()).collect::<Vec<_>>(), ["From the second", "From the first"]);

    // Only the person can read them, and with the last note the file goes.
    let files = || std::fs::read_dir(&dir.0).unwrap().filter(|f| f.as_ref().unwrap().path().extension().is_some_and(|e| e == "json")).count();
    assert_eq!(files(), 1);
    #[cfg(unix)]
    for f in std::fs::read_dir(&dir.0).unwrap().map(|f| f.unwrap()).filter(|f| f.path().extension().is_some_and(|e| e == "json")) {
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&f.metadata().unwrap().permissions()) & 0o777, 0o600);
    }
    for n in last {
        new.ask(json!({"ask": "unnote", "note": n["id"]}));
    }
    assert_eq!(files(), 0);
}

#[test]
fn notes_that_cannot_be_read_are_left_alone() {
    let dir = Dir::new("damaged-notes");
    let mut s = with_notes(&at("fixtures/run.tar.gz"), &dir.0);
    s.ask(json!({"ask": "note"}));
    let file = std::fs::read_dir(&dir.0).unwrap().next().unwrap().unwrap().path();
    std::fs::write(&file, "{\"notes\": [").unwrap();
    let mut s = with_notes(&at("fixtures/run.tar.gz"), &dir.0);
    assert!(s.ask(json!({"ask": "notes"}))["unsaved"].as_str().unwrap().contains("could not be read"));
    s.ask(json!({"ask": "note"}));
    assert_eq!(notes(&mut s).len(), 1);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{\"notes\": [");
}

#[test]
fn a_note_of_another_parse_says_so() {
    let dir = Dir::new("changed");
    let mut s = with_notes(&at("fixtures/run.tar.gz"), &dir.0);
    three(&mut s);
    // As if a new version of a parser gave another place.
    let file = std::fs::read_dir(&dir.0).unwrap().next().unwrap().unwrap().path();
    let text = std::fs::read_to_string(&file).unwrap().replace("[128,192]", "[120,192]");
    std::fs::write(&file, text).unwrap();
    let mut s = with_notes(&at("fixtures/run.tar.gz"), &dir.0);
    s.go(&["(content)", "stats.npz", "mean.npy", "data"]);
    let all = notes(&mut s);
    assert_eq!(all.iter().map(|n| n["state"].as_str().unwrap()).collect::<Vec<_>>(), ["here", "changed", "changed"]);
    assert!(s.try_ask(json!({"ask": "visit", "note": all[1]["id"]})).unwrap_err().contains("something else"));
}

#[test]
fn an_export_is_the_same_parse_for_somebody_else() {
    let dir = Dir::new("handover");
    // The first analyst has the file in a folder with a name that nobody else is to know.
    let (home, sent, data) = (dir.0.join("home/secret-person/case-4711"), dir.0.join("sent"), dir.0.join("data"));
    for d in [&home, &sent, &data] {
        std::fs::create_dir_all(d).unwrap();
    }
    let file = home.join("run.tar.gz");
    std::fs::copy(at("fixtures/run.tar.gz"), &file).unwrap();
    let mut a = with_notes(&file, &data);
    three(&mut a);
    let b = a.ask(json!({"ask": "bytes", "layer": 3, "offset": 0, "length": 100}));
    let to = sent.join("run.pparse-session");
    let said = a.ask(json!({"ask": "export", "path": to, "hash": true, "bytes": true}));
    assert_eq!((&said["notes"], &said["bytes"]), (&json!(3), &json!(100)));
    let (first, first_notes) = (look(&mut a), notes(&mut a));

    // Neither the folder nor the person is in any part of it.
    let (parts, _) = pparse_view::export::read(&to).unwrap();
    let mut all = parts.about.to_string().into_bytes();
    all.extend(&parts.dump);
    all.extend(pparse_view::notes::write(&parts.notes));
    all.extend(parts.view.to_string().bytes());
    all.extend(std::fs::read(&to).unwrap());
    for word in ["secret-person", "case-4711", "home/", dir.0.file_name().unwrap().to_str().unwrap()] {
        assert!(!all.windows(word.len()).any(|w| w == word.as_bytes()), "{word} is in the export");
    }

    // Without the file: the same tree and notes, and the bytes that were sent along.
    let theirs = dir.0.join("data2");
    let mut b2 = with_notes(&to, &theirs);
    let attached = b2.ask(json!({"ask": "attach"}));
    assert_eq!((&attached["away"], &attached["file"], &attached["about"]["length"], &attached["about"]["others"]), (&json!(true), &json!("run.tar.gz"), &json!(593), &json!([])));
    assert_eq!(look(&mut b2), first);
    assert_eq!(notes(&mut b2), first_notes);
    assert_eq!(b2.ask(json!({"ask": "bytes", "layer": 3, "offset": 0, "length": 100}))["bytes"], b["bytes"]);
    let part = b2.ask(json!({"ask": "bytes", "layer": 3, "offset": 90, "length": 40}));
    assert_eq!((&part["holes"][0][0], &part["holes"][0][1]), (&json!(100), &json!(30)));
    b2.ask(json!({"ask": "visit", "note": first_notes[2]["id"]}));

    // Their changes are saved on their side, and the export stays as it was.
    let before = std::fs::read(&to).unwrap();
    b2.ask(json!({"ask": "note", "note": first_notes[0]["id"], "title": "Seen"}));
    assert_eq!(std::fs::read(&to).unwrap(), before);
    assert_eq!(notes(&mut with_notes(&to, &theirs))[0]["title"], "Seen");

    // Another file is refused, whatever it is called; the right one makes all of it work.
    let other = dir.0.join("run.tar.gz");
    let mut wrong = std::fs::read(&file).unwrap();
    wrong[300] ^= 1;
    std::fs::write(&other, &wrong).unwrap();
    assert!(b2.try_ask(json!({"ask": "file", "path": other})).unwrap_err().contains("another file"));
    assert_eq!(b2.ask(json!({"ask": "attach"}))["away"], true);
    b2.ask(json!({"ask": "file", "path": file}));
    assert_eq!(b2.ask(json!({"ask": "attach"}))["away"], false);
    assert_eq!(b2.ask(json!({"ask": "bytes", "layer": 3, "offset": 0, "length": 320}))["bytes"].as_str().unwrap().len(), 640);
    assert_eq!(walk(&mut b2, 200).len(), walk(&mut a, 200).len());

    // If it lies beside the export it is taken, but not if it is another one of the same name.
    std::fs::write(sent.join("run.tar.gz"), &wrong).unwrap();
    assert_eq!(with_notes(&to, &theirs).ask(json!({"ask": "attach"}))["away"], true);
    std::fs::copy(&file, sent.join("run.tar.gz")).unwrap();
    assert_eq!(with_notes(&to, &theirs).ask(json!({"ask": "attach"}))["away"], false);

    // The export of an import, still without the file.
    std::fs::remove_file(sent.join("run.tar.gz")).unwrap();
    let mut c = with_notes(&to, &theirs);
    let on = sent.join("on.pparse-session");
    c.ask(json!({"ask": "export", "path": on, "bytes": true}));
    let mut d = with_notes(&on, &dir.0.join("data3"));
    assert_eq!((look(&mut d), notes(&mut d)[0]["title"].clone()), (first, json!("Seen")));
    assert_eq!(d.ask(json!({"ask": "attach"}))["about"]["sha256"], said["sha256"]);
}

#[test]
fn a_damaged_export_does_no_harm() {
    let dir = Dir::new("hostile");
    let mut a = with_notes(&at("fixtures/run.tar.gz"), &dir.0.join("data"));
    three(&mut a);
    let good = dir.0.join("good.pparse-session");
    a.ask(json!({"ask": "export", "path": good}));
    let whole = std::fs::read(&good).unwrap();
    let (parts, _) = pparse_view::export::read(&good).unwrap();
    let open = |name: String, bytes: &[u8]| {
        let f = dir.0.join(format!("{name}.pparse-session"));
        std::fs::write(&f, bytes).unwrap();
        let mut s = session();
        if s.s.open_file(&f, None).is_ok() && s.ask(json!({"ask": "attach"}))["about"].is_object() {
            // What was opened answers.
            for n in notes(&mut s) {
                let _ = s.try_ask(json!({"ask": "visit", "note": n["id"]}));
            }
            walk_away(&mut s);
        }
        std::fs::remove_file(&f).unwrap();
    };
    let one = |i: usize| {
        if i < 40 {
            let at = whole.len() * i / 40;
            open(format!("cut{i}"), &whole[..at]);
            let mut d = whole.clone();
            d[at] ^= 0xff;
            open(format!("damaged{i}"), &d);
        }
        // Damage that the checksums of a zip do not show: made inside.
        let mut e = pparse_view::export::Export { about: parts.about.clone(), dump: parts.dump.clone(), notes: parts.notes.clone(), view: parts.view.clone(), seen: vec![(1, u64::MAX, vec![1; 10]), (99, 0, vec![2; 10])] };
        let at = e.dump.len() * i / 60;
        e.dump[at] ^= 1 << (i % 8);
        e.view = json!({"positions": [i, 0, u64::MAX], "active": u64::MAX});
        e.about["name"] = json!("../../../etc/passwd");
        for n in e.notes.values_mut() {
            n["anchor"]["trail"][0]["range"] = json!([u64::MAX, u64::MAX]);
            n["anchor"]["positions"] = json!([0, i]);
        }
        open(format!("inside{i}"), &pparse_view::export::to_vec(&e).unwrap());
    };
    std::thread::scope(|s| (0..6).for_each(|part| {
        let one = &one;
        std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(s, move || (part..60).step_by(6).for_each(one)).unwrap();
    }));
}

/// All rows that are open.
fn look(s: &mut S) -> Vec<Json> {
    let mut all = Vec::new();
    let mut todo = vec![s.ask(json!({"ask": "attach"}))["root"].clone()];
    while let Some(r) = todo.pop() {
        todo.extend(s.ask(json!({"ask": "rows", "node": r["node"]}))["rows"].as_array().unwrap().iter().rev().cloned());
        all.push(r);
    }
    all
}

/// Look at all rows and some bytes, whatever they are.
fn walk_away(s: &mut S) {
    let mut todo = vec![s.ask(json!({"ask": "attach"}))["root"].clone()];
    let mut seen = 0;
    while let Some(r) = todo.pop().filter(|_| seen < 200) {
        seen += 1;
        todo.extend(s.ask(json!({"ask": "rows", "node": r["node"]}))["rows"].as_array().unwrap().iter().cloned());
        let _ = s.try_ask(json!({"ask": "select", "node": r["node"]}));
        let _ = s.try_ask(json!({"ask": "bytes", "layer": r["layer"], "offset": 0, "length": 100}));
    }
}

#[test]
fn a_format_that_is_a_schema_opens_and_a_bundle_without_its_schema_is_said() {
    let mut dirs = plugins();
    let bundles = at("../../pparse-models/bundles");
    if !bundles.is_dir() {
        return eprintln!("SKIPPED: pparse-models is not beside pparse, and has the schema of ONNX");
    }
    dirs.push(bundles.clone());
    let new = |r| Session::new(r, Default::default(), Rc::new(|_| {}));
    let mut s = session();
    s.s = new(discover(&dirs));
    s.s.open_file(&at("../fixtures/plain.onnx"), None).unwrap();
    let a = s.ask(json!({"ask": "attach"}));
    assert_eq!((&a["skipped"], &a["unidentified"]), (&json!([]), &Json::Null));
    assert_eq!(a["root"]["formats"], json!(["onnx"]));
    let rows = |s: &mut S, n: &Json| s.ask(json!({"ask": "rows", "node": n}))["rows"].as_array().unwrap().clone();
    // What a list is of is known when it is opened.
    let list = rows(&mut s, &a["root"]["node"])[1]["node"].clone();
    s.ask(json!({"ask": "load", "node": list}));
    let top = rows(&mut s, &a["root"]["node"]);
    assert_eq!(top.iter().map(|r| r["name"].as_str().unwrap()).collect::<Vec<_>>(), ["object", "tensors"]);
    // The operators say what they are.
    let node = s.go(&["object", "graph", "node"]);
    let ops = rows(&mut s, &node["node"]);
    assert_eq!((&ops[0]["name"], &ops[0]["brief"]), (&json!("0"), &json!("MatMul  mul")));
    assert!(walk(&mut s, 200).len() > 20);

    // Only the description of the bundle, as in the packages up to 0.3.1.
    let dir = Dir::new("bundle");
    std::fs::copy(bundles.join("onnx.pparse-bundle"), dir.0.join("onnx.pparse-bundle")).unwrap();
    *dirs.last_mut().unwrap() = dir.0.clone();
    s.s = new(discover(&dirs));
    s.s.open_file(&at("../fixtures/plain.onnx"), None).unwrap();
    let a = s.ask(json!({"ask": "attach"}));
    assert_eq!(a["skipped"], json!(["onnx.pparse-bundle"]));
    assert!(a["unidentified"].as_str().unwrap().contains("1 plugin or bundle could not be loaded, as onnx.pparse-bundle"), "{a}");
}

#[test]
fn clicks_on_one_byte_go_outward_and_begin_again_at_the_leaf() {
    let mut s = open(&at("fixtures/run.tar.gz"));
    walk(&mut s, 200);
    let mut seen: Vec<(Json, Json)> = Vec::new();
    for outward in 0..40 {
        let a = s.ask(json!({"ask": "select", "layer": 2, "offset": 528, "outward": outward}));
        seen.push((a["node"].clone(), a["link"].clone()));
    }
    let round = (1..20).find(|n| seen[*n].0 == seen[0].0).expect("it never comes back");
    assert!(round > 1);
    assert!((0..40).all(|i| seen[i] == seen[i % round]), "{seen:?}");
}

/// Go on until it is found or not there, as the views do.
fn until(s: &mut S, mut q: Json) -> Json {
    loop {
        let a = s.ask(q.clone());
        if a["next"].is_null() {
            return a;
        }
        q["from"] = a["next"].clone();
    }
}

#[test]
fn bytes_are_found_forward_and_back_in_every_layer() {
    let mut s = open(&at("fixtures/run.tar.gz"));
    walk(&mut s, 200);
    let tar = std::fs::read(at("fixtures/run.tar.gz")).unwrap();
    let all = s.ask(json!({"ask": "save", "layer": 2, "range": [0, 10240], "path": std::env::temp_dir().join(format!("ppv-l1-{}", std::process::id()))}));
    assert_eq!(all["saved"], 10240);
    let path = std::env::temp_dir().join(format!("ppv-l1-{}", std::process::id()));
    let l1 = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    for (layer, data) in [(1, &tar), (2, &l1)] {
        for (what, bytes) in [("ustar", &b"ustar"[..]), ("00 00 00", &[0, 0, 0]), ("0x1f8b", &[0x1f, 0x8b]), ("weight", b"weight")] {
            let want: Vec<usize> = (0..data.len()).filter(|i| data[*i..].starts_with(bytes)).take(700).collect();
            let (mut got, mut from) = (Vec::new(), 0u64);
            while let Some(o) = until(&mut s, json!({"ask": "search", "layer": layer, "what": what, "from": from}))["at"].as_u64().filter(|_| got.len() < 700) {
                got.push(o as usize);
                from = o + 1;
            }
            assert_eq!(got, want, "{what} in {layer}");
            let last = (0..data.len()).rev().find(|i| data[*i..].starts_with(bytes));
            let a = until(&mut s, json!({"ask": "search", "layer": layer, "what": what, "back": true}));
            assert_eq!((a["at"].as_u64().map(|o| o as usize), &a["missing"]), (last, &json!(false)));
            if let Some(l) = last {
                let before = (0..l).rev().find(|i| data[*i..].starts_with(bytes));
                assert_eq!(until(&mut s, json!({"ask": "search", "layer": layer, "what": what, "back": true, "from": l}))["at"].as_u64().map(|o| o as usize), before);
            }
        }
    }
    assert!(s.try_ask(json!({"ask": "search", "layer": 1, "what": "?? ??"})).is_err());
}

#[test]
fn the_overview_has_all_rows_and_the_gaps_between_them() {
    let mut s = open(&at("fixtures/run.tar.gz"));
    walk(&mut s, 200);
    let o = s.ask(json!({"ask": "overview", "layer": 1, "width": 1000}));
    // The header of gzip has no row. All after it is given to the decoder, the trailer too.
    assert_eq!((&o["gaps"], &o["closed"]), (&json!([[0, 10]]), &json!(0)));
    assert_eq!((&o["lanes"][1][0]["range"], &o["lanes"][1][0]["into"]), (&json!([10, 583]), &json!(2)));
    let o = s.ask(json!({"ask": "overview", "layer": 2, "width": 1000}));
    let names: Vec<&str> = o["lanes"][1].as_array().unwrap().iter().map(|b| b["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["config.json", "model.safetensors", "stats.npz"]);
    // Headers of tar, padding, and the end of the archive.
    let gaps = o["gaps"].as_array().unwrap();
    assert_eq!((&gaps[0], gaps.last().unwrap()[0].as_u64().unwrap() + gaps.last().unwrap()[1].as_u64().unwrap()), (&json!([0, 513]), 10240));
    // Gaps and what is explained make up the whole layer, seen from near, too.
    let near = s.ask(json!({"ask": "overview", "layer": 2, "offset": 512, "length": 200, "width": 1000}));
    assert!(near["lanes"].as_array().unwrap().iter().flat_map(|l| l.as_array().unwrap()).all(|b| b["many"].is_null()));

    // From one to the next, and back the same way.
    let next = |s: &mut S, from: u64, back: bool, more: Json| {
        let mut q = json!({"ask": "gap", "layer": 2, "from": from, "back": back});
        q.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        until(s, q)
    };
    let walk_ = |s: &mut S, back: bool, more: Json| {
        let (mut all, mut from) = (Vec::new(), if back { 10240 } else { 0 });
        loop {
            let a = next(s, from, back, more.clone());
            let Some((o, l)) = a["range"].as_array().map(|r| (r[0].as_u64().unwrap(), r[1].as_u64().unwrap())) else { return all };
            all.push((o, l));
            from = if back { o } else { o + l };
        }
    };
    let all = walk_(&mut s, false, json!({}));
    assert_eq!(all.iter().map(|g| g.1).sum::<u64>(), o["unexplained"]["bytes"].as_u64().unwrap());
    let mut back = walk_(&mut s, true, json!({}));
    back.reverse();
    assert_eq!(all, back);
    // The end of the archive has nothing but zeros, and headers have more.
    let some = walk_(&mut s, false, json!({"zeros": false, "least": 16}));
    assert!(some.contains(&(0, 512)) && some.contains(&(2692, 76)) && some.iter().all(|g| g.0 + g.1 < 10240) && some.len() < all.len(), "{some:?}");
    assert_eq!(next(&mut s, 0, false, json!({}))["around"], "(content)");
}

#[test]
fn what_no_parser_knows_is_unexplained_and_rules_hold_for_all_files() {
    let dir = Dir::new("noise");
    let file = dir.0.join("noise");
    std::fs::write(&file, [1u8; 5000]).unwrap();
    let mut s = open(&file);
    let o = s.ask(json!({"ask": "overview", "layer": 1}));
    assert_eq!((&o["gaps"], &o["unexplained"]), (&json!([[0, 5000]]), &json!({"count": 1, "bytes": 5000})));
    let mut n = 0;
    for f in std::fs::read_dir(at("../fixtures")).unwrap().map(|f| f.unwrap().path()).filter(|p| p.is_file()) {
        let mut s = session();
        if s.s.open_file(&f, None).is_err() || std::fs::metadata(&f).unwrap().len() == 0 {
            continue;
        }
        walk(&mut s, 60);
        n += 1;
        for l in s.ask(json!({"ask": "layers"}))["layers"].as_array().unwrap().iter().take(20) {
            let o = s.ask(json!({"ask": "overview", "layer": l["layer"], "width": 300}));
            let all = o["known"].as_u64().unwrap();
            for lane in o["lanes"].as_array().unwrap().iter().chain([&json!(o["gaps"].as_array().unwrap().iter().map(|g| json!({"range": g})).collect::<Vec<_>>())]) {
                let mut at = 0;
                for b in lane.as_array().unwrap() {
                    let (o, len) = (b["range"][0].as_u64().unwrap(), b["range"][1].as_u64().unwrap());
                    assert!(o >= at && len > 0, "{}: {b}", f.display());
                    at = o + len;
                }
                assert!(o["end"].is_null() || at <= all || lane[0]["name"].is_string(), "{}: {at} of {all}", f.display());
            }
        }
    }
    assert!(n > 20, "{n}");
}

/// The values of a tar entry are found in the header before it, and a byte of the header leads back to the value.
#[test]
fn fields_lead_to_bytes_and_bytes_to_fields() {
    let mut s = open(&at("fixtures/run.tar.gz"));
    let entry = s.go(&["(content)", "model.safetensors"])["node"].clone();
    let tensor = s.go(&["(content)", "model.safetensors", "layer1.weight"])["node"].clone();
    let before = s.s.dump();
    let f = s.ask(json!({"ask": "fields", "node": entry}));
    let size = f["fields"].as_array().unwrap().iter().find(|f| f["path"] == "size").unwrap_or_else(|| panic!("{f}")).clone();
    assert_eq!((&size["range"], &size["value"], &size["key"], &size["layer"]), (&json!([1148, 12]), &json!("312"), &json!("size"), &json!(2)));
    let sel = s.ask(json!({"ask": "select", "node": entry, "field": size["i"]}));
    assert_eq!((&sel["link"], &sel["node"], &sel["field"]["name"], &sel["trail"][1]["range"]), (&json!("field"), &entry, &json!("size"), &json!([1148, 12])));
    // The way back: the header lies before the entry, in no node but the archive. Its last 12 bytes are nothing's.
    for (layer, at, name, of) in [(2, 1148, "size", "model.safetensors"), (2, 1159, "size", "model.safetensors"), (2, 1024, "name", "model.safetensors"), (2, 0, "name", "config.json"), (1, 1, "magic", "run.tar.gz")] {
        let b = s.ask(json!({"ask": "field", "layer": layer, "offset": at}));
        assert_eq!((&b["field"]["name"], &b["name"]), (&json!(name), &json!(of)), "{at} {b}");
    }
    for at in [511, 5000] {
        assert_eq!(s.ask(json!({"ask": "field", "layer": 2, "offset": at}))["field"], Json::Null, "{at}");
    }
    let t = s.ask(json!({"ask": "fields", "node": tensor}));
    if !plugins().iter().any(|d| d.join("libpparse_plugin_safetensors.so").exists()) {
        println!("SKIPPED: the fields of a tensor, without the safetensors plugin");
    } else if t["fields"].as_array().unwrap().is_empty() {
        // The name is there twice: as a member of the header, and as the tensor.
        let row = s.go(&["(content)", "model.safetensors"]);
        let rows = s.ask(json!({"ask": "rows", "node": row["node"]}));
        let shapes: Vec<Json> = rows["rows"].as_array().unwrap().iter().flat_map(|r| s.ask(json!({"ask": "fields", "node": r["node"]}))["fields"].as_array().unwrap().clone()).filter(|f| f["path"] == "shape").collect();
        assert_eq!(shapes.iter().map(|f| &f["range"]).collect::<Vec<_>>(), [&json!([1584, 5]), &json!([1651, 3])]);
    } else {
        assert!(t["fields"].as_array().unwrap().iter().any(|f| f["path"] == "shape" && f["range"] == json!([1584, 5])), "{t}");
    }
    assert!(s.s.dump() == before, "nothing of it is in the parse");
    // Turned off, there are none, and the selection goes back to the node.
    s.ask(json!({"ask": "select", "node": entry, "field": size["i"]}));
    s.s.news.clear();
    s.ask(json!({"ask": "fields", "on": false}));
    assert!(s.s.news.iter().any(|n| n["selection"]["link"] == "exact") && s.s.news.iter().any(|n| n["on"] == false));
    assert_eq!(s.ask(json!({"ask": "fields", "node": entry}))["fields"], json!([]));
    assert_eq!(s.ask(json!({"ask": "field", "layer": 2, "offset": 1148}))["field"], Json::Null);
    assert!(s.try_ask(json!({"ask": "select", "node": entry, "field": 0})).is_err());
}

/// Whatever a file says, the places of its values are in the bytes of a layer, and a byte leads to a field that has it.
#[test]
fn fields_hold_for_every_archive() {
    let mut seen = 0;
    for f in std::fs::read_dir(at("../fixtures")).unwrap() {
        let path = f.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if ![".zip", ".npz", ".tar", ".gz", ".tgz"].iter().any(|e| name.ends_with(e)) {
            continue;
        }
        let mut s = open(&path);
        for r in walk(&mut s, 60) {
            let all = s.ask(json!({"ask": "fields", "node": r["node"]}));
            for f in all["fields"].as_array().unwrap().iter().take(60) {
                let b = s.ask(json!({"ask": "bytes", "layer": f["layer"], "offset": f["range"][0], "length": f["range"][1].as_u64().unwrap().min(65536)}));
                assert_eq!(b["bytes"].as_str().unwrap().len() as u64 / 2, f["range"][1].as_u64().unwrap().min(65536), "{name} {f}");
                seen += 1;
            }
        }
    }
    assert!(seen > 100, "{seen}");
}

/// Up the tree, and not to the rows of other branches that have the byte, too: in ONNX the list of tensors has the range of the whole file.
#[test]
fn clicks_on_one_byte_go_to_the_parents_only() {
    // The schema of ONNX is in a bundle of pparse-models.
    let bundles = at("../../pparse-models/bundles");
    for (file, layer) in [("plain.onnx", 1), ("sample-p4.pkl", 1), ("metadata.tflite", 1), ("run.tar.gz", 2)] {
        if file == "plain.onnx" && !bundles.is_dir() {
            eprintln!("SKIPPED: ONNX, as pparse-models is not beside pparse");
            continue;
        }
        let own = at("fixtures").join(file);
        let mut s = session();
        s.s = Session::new(discover(&[plugins(), vec![bundles.clone()]].concat()), s.stop.clone(), Rc::new(|_| {}));
        s.s.open_file(&if own.exists() { own } else { at("../fixtures").join(file) }, None).unwrap();
        walk(&mut s, 200);
        let end = s.ask(json!({"ask": "bytes", "layer": layer, "offset": 0, "length": 1}))["end"].as_u64().unwrap();
        let mut others = 0;
        for offset in (0..end).step_by((end / 40).max(1) as usize) {
            let first = s.ask(json!({"ask": "select", "layer": layer, "offset": offset}))["node"].clone();
            if first.is_null() {
                continue;
            }
            let up: Vec<Json> = s.ask(json!({"ask": "path", "node": first}))["path"].as_array().unwrap().iter().rev().map(|r| r["node"].clone()).collect();
            let claims = s.ask(json!({"ask": "claims", "layer": layer, "offset": offset}))["claims"].as_array().unwrap().clone();
            others += claims.iter().filter(|c| !up.contains(&c["node"])).count();
            let mut at_ = 0;
            for outward in 1..20 {
                let node = s.ask(json!({"ask": "select", "layer": layer, "offset": offset, "outward": outward}))["node"].clone();
                let next = up.iter().position(|u| *u == node).unwrap_or_else(|| panic!("{file} at {offset}: {node} is not above {first}"));
                assert!(next > at_ || next == 0, "{file} at {offset}: from {at_} to {next}");
                at_ = next;
            }
        }
        if file != "run.tar.gz" {
            assert!(others > 0, "{file} has no such rows any more: take another one");
        }
    }
}


#[test]
fn breadcrumbs_and_selection_share_the_existing_address() {
    let mut s = open(&at("fixtures/run.tar.gz"));
    let row = s.go(&["(content)", "config.json", "model_type"]);
    let address = s.ask(json!({"ask": "address", "node": row["node"]}))["path"].clone();
    let selection = s.ask(json!({"ask": "select", "node": row["node"]}));
    assert_eq!(selection["address"], address);
    let crumbs = s.ask(json!({"ask": "breadcrumb", "node": row["node"]}));
    let parts = crumbs["parts"].as_array().unwrap();
    assert!(!parts.is_empty());
    assert_eq!(parts.last().unwrap()["unipath"], address);
    for part in parts {
        assert_eq!(part["virtual"], false);
        assert_eq!(s.ask(json!({"ask": "address", "node": part["node"]}))["path"], part["unipath"]);
    }
}

#[test]
fn explorer_pages_the_existing_parse_and_keeps_raw_rows_reachable() {
    let mut s = open(&at("fixtures/run.tar.gz"));
    let roots = s.ask(json!({"ask": "explore"}));
    assert_eq!(roots["total"], 1);
    let root = roots["entries"][0]["id"].clone();
    let children = s.ask(json!({"ask": "explore", "node": root}));
    assert!(children["total"].as_u64().unwrap() > 0);
    let empty = s.ask(json!({"ask": "explore", "node": root, "count": 0}));
    assert_eq!(empty["entries"], json!([]));
    assert_eq!(empty["total"], children["total"]);
    assert!(s.try_ask(json!({"ask": "explore", "fold": "unknown"})).is_err());
    assert!(s.try_ask(json!({"ask": "explore", "count": -1})).is_err());
    let mut stale = root;
    stale[0][1] = json!(999);
    assert!(s.try_ask(json!({"ask": "explore", "node": stale})).is_err());
}

#[test]
fn explorer_mixed_format_has_a_complete_parse_branch_and_a_namespace() {
    let mut s = open(&at("../fixtures/compact.h5"));
    let root = s.ask(json!({"ask": "explore"}))["entries"][0]["id"].clone();
    let page = s.ask(json!({"ask": "explore", "node": root}));
    let entries = page["entries"].as_array().unwrap();
    assert_eq!(entries.iter().map(|entry| entry["kind"].as_str().unwrap()).collect::<Vec<_>>(), ["node-tree", "mount"]);
    let raw = entries[0]["id"].clone();
    let namespace = entries[1]["id"].clone();
    assert!(entries[0]["unipath"].is_null());
    let breadcrumb = s.ask(json!({"ask": "breadcrumb", "node": raw}));
    assert_eq!(breadcrumb["parts"].as_array().unwrap().last().unwrap()["virtual"], true);
    let parse = s.ask(json!({"ask": "explore", "node": raw}));
    assert!(parse["total"].as_u64().unwrap() > 0);
    let folded = s.ask(json!({"ask": "explore", "node": namespace, "fold": "none"}));
    assert!(folded["total"].as_u64().unwrap() > 0);
    for object in folded["entries"].as_array().unwrap() {
        assert_eq!(object["kind"], "object");
        let located = s.ask(json!({"ask": "locate", "unipath": object["unipath"], "fold": "none"}));
        assert_eq!(located["path"].as_array().unwrap().last().unwrap()["row"], object["row"]);
    }
}

fn empty_tar(names: &[String]) -> Vec<u8> {
    let mut archive = Vec::new();
    for name in names {
        let mut header = [0u8; 512];
        header[..name.len()].copy_from_slice(name.as_bytes());
        header[100..108].copy_from_slice(b"0000644\0");
        header[108..116].copy_from_slice(b"0000000\0");
        header[116..124].copy_from_slice(b"0000000\0");
        header[124..136].copy_from_slice(b"00000000000\0");
        header[136..148].copy_from_slice(b"00000000000\0");
        header[148..156].fill(b' ');
        header[156] = b'0';
        header[257..263].copy_from_slice(b"ustar\0");
        header[263..265].copy_from_slice(b"00");
        let sum: u64 = header.iter().map(|byte| u64::from(*byte)).sum();
        header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        archive.extend_from_slice(&header);
    }
    archive.resize(archive.len() + 1024, 0);
    archive
}

#[test]
fn explorer_duplicate_tar_names_keep_file_order_and_addresses() {
    let dir = Dir::new("explorer-duplicates");
    let file = dir.0.join("names.tar");
    let archive = empty_tar(&["layer1", "layer1.weight", "layer1"].map(str::to_string));
    std::fs::write(&file, archive).unwrap();
    let mut s = open(&file);
    let root = s.ask(json!({"ask": "explore"}))["entries"][0]["id"].clone();
    let page = s.ask(json!({"ask": "explore", "node": root, "fold": "none"}));
    let namespace = page["entries"].as_array().unwrap().iter().find(|entry| entry["kind"] == "mount").map(|entry| entry["id"].clone()).unwrap_or(root);
    let page = s.ask(json!({"ask": "explore", "node": namespace, "fold": "none"}));
    let duplicates: Vec<_> = page["entries"].as_array().unwrap().iter().filter(|entry| entry["full"] == "layer1").collect();
    assert_eq!(duplicates.len(), 2);
    assert_eq!(duplicates[0]["occurrence"], json!({"index": 1, "total": 2, "current": false}));
    assert_eq!(duplicates[1]["occurrence"], json!({"index": 2, "total": 2, "current": true}));
    assert!(duplicates[0]["unipath"].as_str().unwrap().ends_with("?id.occurrence=1"));
    assert!(duplicates[1]["unipath"].as_str().unwrap().ends_with("#ns+tar:/layer1"));
}

#[test]
fn explorer_object_addresses_round_trip_on_format_fixtures() {
    for relative in ["../fixtures/ustar.tar", "../fixtures/deflated.zip", "../fixtures/model.safetensors",
        "../fixtures/compact.h5", "../../pparse-models/fixtures/plain.gguf"] {
        let file = at(relative);
        let profile = if relative.ends_with(".safetensors") { Some("safetensors") } else if relative.ends_with(".gguf") { Some("gguf") } else { None };
        if profile.is_some_and(|name| discover(&plugins()).profile(name).is_none()) {
            println!("SKIPPED: {relative} needs model plugins, run ./do build in pparse-models");
            continue;
        }
        if !file.is_file() { println!("SKIPPED: missing {}", file.display()); continue; }
        let mut s = open(&file);
        walk(&mut s, 150);
        let mut other = pparse_view::engine::Engine::open(&file, None, &discover(&plugins()), Default::default(), Rc::new(|_| {})).unwrap();
        let mut pending = std::collections::VecDeque::from([Json::Null]);
        let mut visited = std::collections::HashSet::new();
        let mut count = 0;
        let mut objects = 0;
        while let Some(parent) = pending.pop_front() {
            let mut start = 0;
            loop {
                let page = s.ask(json!({"ask": "explore", "node": parent, "start": start, "count": 1000}));
                let entries = page["entries"].as_array().unwrap();
                for entry in entries {
                    if !visited.insert(entry["id"].to_string()) { continue; }
                    count += 1;
                    assert!(count < 10000, "{relative}: projection is unexpectedly large");
                    if entry["kind"] == "object" {
                        objects += 1;
                        let address = entry["unipath"].as_str().expect("an object has an address");
                        let located = s.ask(json!({"ask": "locate", "unipath": address}));
                        let last = located["path"].as_array().unwrap().last().unwrap();
                        assert_eq!(last["row"], entry["row"], "{relative}: {address}");
                        let (_, span) = other.follow(address).unwrap_or_else(|error| panic!("{relative}: {address}: {error}"));
                        let details = s.ask(json!({"ask": "node", "node": entry["row"]}))["nodes"][0].clone();
                        let expected = details["range"].clone();
                        assert_eq!(span.map(|extent| json!([extent.offset, extent.length])).unwrap_or(Json::Null), expected, "{relative}: {address}");
                        if let Some(span) = span {
                            let mut offset = 0;
                            while offset < span.length {
                                let length = (span.length - offset).min(64 << 10);
                                let bytes = other.read(pparse_core::Extent { offset: span.offset + offset, length, ..span }).unwrap();
                                let expected = s.ask(json!({"ask": "bytes", "layer": details["layer"], "offset": span.offset + offset, "length": length}));
                                let hex = bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
                                assert_eq!(expected["bytes"], hex, "{relative}: {address}");
                                offset += length;
                            }
                        }
                    }
                    if entry["children"] != 0 { pending.push_back(entry["id"].clone()); }
                }
                start += entries.len() as u64;
                if start >= page["total"].as_u64().unwrap() { break; }
            }
        }
        assert!(objects > 0, "{relative}: fixture should expose named objects");
    }
}

#[test]
fn explorer_locate_opens_only_the_existing_nested_parse_route() {
    let file = at("fixtures/run.tar.gz");
    let mut known = open(&file);
    let tensor = known.go(&["(content)", "stats.npz", "mean.npy", "data"]);
    let address = known.ask(json!({"ask": "address", "node": tensor["node"]}))["path"].clone();
    let mut fresh = open(&file);
    let located = fresh.ask(json!({"ask": "locate", "unipath": address}));
    let last = located["path"].as_array().unwrap().last().unwrap();
    assert_eq!(last["unipath"], address);
    let selected = fresh.ask(json!({"ask": "select", "node": last["row"]}));
    assert_eq!(selected["trail"].as_array().unwrap().last().unwrap()["range"], json!([128, 192]));
}


#[test]
fn explorer_cli_emits_json_pages_and_validates_depth() {
    let file = at("../fixtures/compact.h5");
    let program = env!("CARGO_BIN_EXE_pparse-view");
    let output = std::process::Command::new(program)
        .env("PPARSE_PLUGINS", std::env::join_paths(plugins()).unwrap())
        .args(["explore", file.to_str().unwrap(), "--json", "--depth", "2", "--fold", "none"])
        .output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let entries: Vec<Json> = String::from_utf8(output.stdout).unwrap().lines()
        .map(|line| serde_json::from_str(line).unwrap()).collect();
    assert!(entries.iter().all(|entry| entry["depth"].as_u64().unwrap() <= 2));
    assert!(entries.iter().any(|entry| entry["entry"]["kind"] == "node-tree"));
    assert!(entries.iter().any(|entry| entry["entry"]["kind"] == "object"));
    let bad = std::process::Command::new(program).args(["explore", file.to_str().unwrap(), "--depth", "65"]).output().unwrap();
    assert!(!bad.status.success());
}


#[test]
fn explorer_locates_a_late_folder_without_expanding_its_siblings() {
    let dir = Dir::new("explorer-many-folds");
    let file = dir.0.join("folders.tar");
    let names: Vec<_> = (0..6000).map(|i| format!("layer{i:05}/data")).collect();
    std::fs::write(&file, empty_tar(&names)).unwrap();
    let mut s = open(&file);
    let file = std::path::absolute(&file).unwrap();
    let address = format!("{}#ns+tar:/layer05999/data", file.display());
    let located = s.ask(json!({"ask": "locate", "unipath": address, "fold": "/"}));
    assert_eq!(located["path"].as_array().unwrap().last().unwrap()["unipath"], address);
}
