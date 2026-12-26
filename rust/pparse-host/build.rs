//! Embedded discovery (yannt-heup): with `PPARSE_EMBED=DIR` at build time, every `.wasm`, `.pparse-bundle` and bundle data file
//! under DIR is built into the host and found without `--plugins`. Without it the list is empty.

use std::path::{Path, PathBuf};

fn walk(dir: &Path, base: &Path, out: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let path = e.path();
        if path.is_dir() {
            walk(&path, base, out);
        } else if path.extension().is_some_and(|x| !["so", "dll", "dylib", "pparse-rpc"].iter().any(|n| x == *n)) {
            let name = path.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/");
            out.push((name, path.canonicalize().unwrap()));
        }
    }
}

fn main() {
    // Static linking (yannt-24fe, plan 8.8): with the static-plugins feature, PPARSE_STATIC=a.o:b.o links those plugin objects
    // (tools/static/link.sh) into the binary. Objects named on the link line are always linked whole, unlike archive members.
    println!("cargo:rerun-if-env-changed=PPARSE_STATIC");
    if let Some(list) = std::env::var_os("PPARSE_STATIC").filter(|l| !l.is_empty()) {
        for obj in std::env::split_paths(&list) {
            let obj = obj.canonicalize().unwrap_or_else(|e| panic!("PPARSE_STATIC {}: {e}", obj.display()));
            println!("cargo:rerun-if-changed={}", obj.display());
            println!("cargo:rustc-link-arg-bins={}", obj.display());
        }
    }
    println!("cargo:rerun-if-env-changed=PPARSE_EMBED");
    let mut files = Vec::new();
    if let Some(dir) = std::env::var_os("PPARSE_EMBED").filter(|d| !d.is_empty()) {
        let dir = PathBuf::from(dir);
        println!("cargo:rerun-if-changed={}", dir.display());
        walk(&dir, &dir, &mut files);
        for (_, p) in &files {
            println!("cargo:rerun-if-changed={}", p.display());
        }
    }
    let mut code = String::from("/// Files built into the host (`PPARSE_EMBED` at build time).\npub static EMBEDDED: &[(&str, &[u8])] = &[\n");
    for (name, path) in &files {
        code.push_str(&format!("    ({name:?}, include_bytes!({:?})),\n", path.display().to_string()));
    }
    code.push_str("];\n");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("embedded.rs");
    std::fs::write(out, code).unwrap();
}
