//! Descriptor sets that protoc wrote, against lists of what Google's own Python library finds in them (`data/*.txt`).

use pparse_protodesc::{Error, ROOT_FIELD, Schema};
use std::collections::BTreeSet;
use std::path::Path;

fn read(path: &str) -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join(path)).unwrap()
}

/// One block of lines for each message and enum.
fn listed(s: &Schema) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for m in &s.messages {
        let mut b = format!("message {}{}\n", m.name, if m.map_entry { " map" } else { "" });
        for f in &m.fields {
            b += &format!("  {} {} {}", f.number, f.name, f.kind as u8);
            b += if f.repeated { " repeated" } else { "" };
            b += if f.packed { " packed" } else { "" };
            if let Some(o) = f.oneof {
                b += &format!(" oneof={}", m.oneofs[o as usize]);
            }
            if !f.type_name.is_empty() {
                b += &format!(" {}", f.type_name);
            }
            b += "\n";
            assert_eq!(f.message.map(|i| &s.messages[i].name), Some(&f.type_name).filter(|_| matches!(f.kind as u8, 10 | 11)));
            assert_eq!(m.field(f.number), Some(f));
        }
        out.insert(b);
    }
    for e in &s.enums {
        out.insert(format!("enum {} {}\n", e.name, e.values.iter().map(|(n, v)| format!("{n}={v}")).collect::<Vec<_>>().join(" ")));
    }
    out
}

fn expected(path: &str) -> BTreeSet<String> {
    let (mut out, mut block) = (BTreeSet::new(), String::new());
    for l in String::from_utf8(read(path)).unwrap().lines() {
        if !l.starts_with(' ') && !block.is_empty() {
            out.insert(std::mem::take(&mut block));
        }
        block += &format!("{l}\n");
    }
    out.insert(block);
    out
}

#[test]
fn the_onnx_schema() {
    let s = Schema::parse(&read("../../fixtures/bundles/onnx.pb")).unwrap();
    assert_eq!(listed(&s), expected("tests/data/onnx.txt"));
    assert_eq!(s.messages[s.root.unwrap()].name, ".onnx.ModelProto");
}

#[test]
fn proto3_nested_types_maps_and_oneofs() {
    let s = Schema::parse(&read("tests/data/t.pb")).unwrap();
    assert_eq!(listed(&s), expected("tests/data/t.txt"));
    assert_eq!(s.root, None);
    assert!(s.message(".a.b.Outer.Inner.MEntry").is_some_and(|m| m.map_entry));
}

#[test]
fn damaged_sets() {
    let good = read("tests/data/t.pb");
    // Every prefix and every changed byte gives an answer, not a panic.
    for cut in 0..good.len() {
        let _ = Schema::parse(&good[..cut]);
        for x in [0, 0x7f, 0x80, 0xff] {
            let mut b = good.clone();
            b[cut] = x;
            let _ = Schema::parse(&b);
        }
    }
    let mut b = good.clone();
    let mut tag = (ROOT_FIELD << 3) | 2;
    while tag > 127 {
        b.push(tag as u8 & 127 | 128);
        tag >>= 7;
    }
    b.extend([tag as u8, 2, b'.', b'x']);
    assert_eq!(Schema::parse(&b), Err(Error::Missing));
}
