//! An ONNX model is read lazily through the `pparse` binary (yannt-j6y7): finding the tensors of a model whose
//! initializers are large reads their headers, not their elements.
use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The protobuf plugin, built and alone in a folder.
fn plugins() -> PathBuf {
    let ok = Command::new(env!("CARGO"))
        .args(["build", "--offline", "-p", "pparse-plugin-protobuf"])
        .current_dir(root().join("rust"))
        .status()
        .unwrap()
        .success();
    assert!(ok, "build the protobuf plugin");
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("onnx-native");
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::copy(root().join("rust/target/debug/libpparse_plugin_protobuf.so"), d.join("protobuf.so")).unwrap();
    d
}

fn varint(mut n: u64, out: &mut Vec<u8>) {
    while n >= 0x80 {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

/// A length-delimited field: its tag and length, the bytes to follow written by the caller.
fn len_field(number: u64, length: u64, out: &mut Vec<u8>) {
    varint(number << 3 | 2, out);
    varint(length, out);
}

/// `n` float initializers of `size` bytes each, in a model of ir_version 8. The elements are zeros the file
/// leaves as holes, so the model is large on paper and small on disk.
fn model(path: &Path, n: u64, size: u64) {
    use std::io::{Seek, SeekFrom, Write};
    let tensor_head = |i: u64| {
        let mut t = Vec::new();
        varint(1 << 3, &mut t); // dims
        varint(size / 4, &mut t);
        varint(2 << 3, &mut t); // data_type FLOAT
        varint(1, &mut t);
        let name = format!("t{i}");
        len_field(8, name.len() as u64, &mut t);
        t.extend_from_slice(name.as_bytes());
        len_field(9, size, &mut t); // raw_data, its bytes follow
        t
    };
    let tensor_len = |i: u64| tensor_head(i).len() as u64 + size;
    let mut graph_len = 0;
    for i in 0..n {
        let mut f = Vec::new();
        len_field(5, tensor_len(i), &mut f);
        graph_len += f.len() as u64 + tensor_len(i);
    }
    let mut f = std::fs::File::create(path).unwrap();
    let mut head = Vec::new();
    varint(1 << 3, &mut head); // ir_version
    varint(8, &mut head);
    len_field(7, graph_len, &mut head); // graph
    f.write_all(&head).unwrap();
    for i in 0..n {
        let mut b = Vec::new();
        len_field(5, tensor_len(i), &mut b); // initializer
        b.extend_from_slice(&tensor_head(i));
        f.write_all(&b).unwrap();
        f.seek(SeekFrom::Current(size as i64)).unwrap();
    }
    let end = f.stream_position().unwrap();
    f.set_len(end).unwrap();
}

#[test]
fn the_tensors_of_a_model_are_found_without_reading_their_elements() {
    let dir = plugins();
    let (n, size) = (64u64, 1u64 << 20);
    let p = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("onnx-lazy.onnx");
    model(&p, n, size);
    let total = std::fs::metadata(&p).unwrap().len();
    let o = Command::new(env!("CARGO_BIN_EXE_pparse"))
        .args(["get", &format!("{}#ns+onnx:/t{}", p.display(), n - 1), "--plugins", dir.to_str().unwrap()])
        .args(["--plugins", root().join("fixtures/bundles").to_str().unwrap(), "--stats"])
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&p);
    let (out, err) = (String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    assert_eq!(o.status.code(), Some(0), "{err}");
    assert!(out.contains(&format!("[\"name\", \"t{}\"]", n - 1)) && out.contains("[\"shape\", [262144]]"), "{out}");
    let read: u64 = err.split_whitespace().find_map(|w| w.strip_prefix("bytes_read=")).and_then(|v| v.parse().ok()).unwrap();
    eprintln!("{n} tensors of {size} bytes ({total} bytes in all): {read} bytes read to find the last");
    // A small block for each jump over the elements of a tensor, and a little more at the start: never the elements.
    assert!(read < n * (16 << 10) + (256 << 10), "read {read} of {total}");
}
