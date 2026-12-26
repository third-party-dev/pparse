//! `pparse hunt`: `cargo test -p pparse-host --features hunt --test hunt`.
#![cfg(feature = "hunt")]

use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A folder with the plugins zip and json, built like this test.
fn plugins() -> PathBuf {
    let ok = Command::new(env!("CARGO")).args(["build", "--offline", "-p", "pparse-plugin-zip", "-p", "pparse-plugin-json"]).current_dir(root().join("rust")).status().unwrap().success();
    assert!(ok);
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("hunt-plugins");
    std::fs::create_dir_all(&folder).unwrap();
    let built = PathBuf::from(env!("CARGO_BIN_EXE_pparse")).parent().unwrap().to_path_buf();
    for name in ["zip", "json"] {
        let file = format!("libpparse_plugin_{name}.so");
        std::fs::copy(built.join(&file), folder.join(&file)).unwrap();
    }
    folder
}

fn hunt(plugins: &Path, file: &Path) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_pparse")).arg("hunt").arg(file).arg("--plugins").arg(plugins).output().unwrap();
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
