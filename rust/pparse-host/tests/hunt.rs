//! `pparse hunt`: `cargo test -p pparse-host --features hunt --test hunt`.
#![cfg(feature = "hunt")]

use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A folder with the plugins zip, json and hunt, built like this test. Once, since the tests run side by side.
fn plugins() -> PathBuf {
    static FOLDER: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    FOLDER.get_or_init(build).clone()
}

fn build() -> PathBuf {
    let ok = Command::new(env!("CARGO")).args(["build", "--offline", "-p", "pparse-plugin-zip", "-p", "pparse-plugin-json", "-p", "pparse-plugin-hunt"]).current_dir(root().join("rust")).status().unwrap().success();
    assert!(ok);
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("hunt-plugins");
    std::fs::create_dir_all(&folder).unwrap();
    let built = PathBuf::from(env!("CARGO_BIN_EXE_pparse")).parent().unwrap().to_path_buf();
    for name in ["zip", "json", "hunt"] {
        let file = format!("libpparse_plugin_{name}.so");
        std::fs::copy(built.join(&file), folder.join(&file)).unwrap();
    }
    folder
}

fn hunt(plugins: &Path, file: &Path) -> (i32, String, String) {
    hunt_with(plugins, file, &["--raw"])
}

fn hunt_with(plugins: &Path, file: &Path, options: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_pparse")).arg("hunt").args(options).arg(file).arg("--plugins").arg(plugins).output().unwrap();
    (out.status.code().unwrap(), String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap())
}

#[test]
fn an_archive_in_the_middle_of_other_bytes() {
    let plugins = plugins();
    let zip = std::fs::read(root().join("fixtures/deflated.zip")).unwrap();
    let file = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("hunt-buried.bin");
    // Over the border of two blocks.
    let before = (1 << 18) - 7;
    std::fs::write(&file, [&vec![0x55; before][..], &zip, &[0x55; 999]].concat()).unwrap();
    let (code, out, err) = hunt(&plugins, &file);
    assert_eq!((code, err.as_str()), (0, ""));
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], "# raw hits, not judged: offset, format, tag, checks");
    assert!(lines[1].starts_with(&format!("{before}\tzip\t")), "{out}");
    assert_eq!(*lines.last().unwrap(), format!("# {} hits in {} bytes", lines.len() - 2, before + zip.len() + 999));
    // The same hits as in the archive alone.
    std::fs::write(&file, &zip).unwrap();
    let alone = hunt(&plugins, &file).1;
    let places = |out: &str, less: usize| -> Vec<(usize, String)> {
        out.lines().filter(|l| !l.starts_with('#')).map(|l| l.split_once('\t').unwrap()).map(|(n, rest)| (n.parse::<usize>().unwrap() - less, rest.replace(['?', '-'], "*"))).collect()
    };
    assert_eq!(places(&out, before), places(&alone, 0));
}

#[test]
fn nothing_there() {
    let plugins = plugins();
    let file = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("hunt-empty.bin");
    std::fs::write(&file, b"").unwrap();
    assert_eq!(hunt(&plugins, &file), (0, "# raw hits, not judged: offset, format, tag, checks\n# 0 hits in 0 bytes\n".into(), String::new()));
    let (code, out, err) = hunt(&plugins, Path::new("/not/there"));
    assert_eq!((code, out.as_str()), (2, ""));
    assert!(err.starts_with("pparse: /not/there: "), "{err}");
}

/// With `--judge`, the plugin says where the archive begins and ends, natively and from its end record alone.
#[test]
fn judged() {
    let plugins = plugins();
    let zip = std::fs::read(root().join("fixtures/stored.zip")).unwrap();
    let file = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("hunt-judged.bin");
    std::fs::write(&file, [&[0x55; 901][..], &zip, b"..PK\x05\x06", &[0x55; 99]].concat()).unwrap();
    let (code, out, err) = hunt_with(&plugins, &file, &["--judge"]);
    assert_eq!((code, err.as_str()), (0, ""));
    assert!(out.starts_with("# judged hits: offset, format, tag, checks, verdict\n"));
    let ends: Vec<&str> = out.lines().filter(|l| l.contains("\tzip\tend\t")).map(|l| l.rsplit('\t').next().unwrap()).collect();
    assert_eq!(ends, [format!("candidate 901 {n} exact {n} end-record,directory,member", n = zip.len()).as_str(), "no"]);
    let parts = out.lines().filter(|l| l.contains("\tzip\tlocal\t") && l.contains(" exact ") && l.ends_with(" part header,next")).count();
    assert_eq!(parts, zip.windows(4).filter(|w| w == b"PK\x03\x04").count());
}

/// The recordings of a hunt, judge steps included, are replayed without the file.
#[test]
fn recorded_and_replayed() {
    let plugins = plugins();
    let tmp = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let (file, rec) = (tmp.join("hunt-recorded.bin"), tmp.join("hunt-recording"));
    let zip = std::fs::read(root().join("fixtures/stored.zip")).unwrap();
    std::fs::write(&file, [&[0x55; 901][..], &zip, &[0x55; 99], &zip[..60], &[0x55; 99]].concat()).unwrap();
    let _ = std::fs::remove_dir_all(&rec);
    let (code, out, err) = hunt_with(&plugins, &file, &["--record", rec.to_str().unwrap()]);
    assert_eq!((code, err.as_str()), (0, ""));
    assert_eq!(out, hunt_with(&plugins, &file, &[]).1);
    std::fs::remove_file(&file).unwrap();
    let replay = |id: &str, file: &Path| {
        let out = Command::new(env!("CARGO_BIN_EXE_pparse")).arg("replay").arg(file).args(["--plugin", id, "--plugins"]).arg(&plugins).output().unwrap();
        (out.status.success(), String::from_utf8(out.stdout).unwrap())
    };
    for id in ["hunt", "zip"] {
        let (good, said) = replay(id, &rec.join(format!("{id}.steps")));
        assert!(good, "{said}");
        // A context for each of the three judges and one for the parses.
        assert!(said.contains(if id == "zip" { "4 context(s)" } else { "1 context(s)" }), "{said}");
    }
    // An offset in the recording that is another one is noticed.
    let at = rec.join("hunt.steps");
    let mut data = std::fs::read(&at).unwrap();
    let place = data.windows(6).rposition(|w| w == b"\x65local").unwrap() + 6;
    data[place + 2] ^= 1;
    std::fs::write(&at, &data).unwrap();
    assert!(!replay("hunt", &at).0);
}
