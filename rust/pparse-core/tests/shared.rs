//! Store scenarios shared with the Python store: each builds a store through the API and its dump
//! must equal `fixtures/store/<name>.dump` byte for byte. `python/tests/test_store.py` builds the
//! same stores. Regenerate with `PPARSE_WRITE_FIXTURES=1 cargo test -p pparse-core --test shared`.

use pparse_cbor::Value;
use pparse_core::*;
use std::path::PathBuf;

fn t(s: &str) -> Value<'_> {
    Value::Text(s)
}

fn ex(offset: u64, length: u64) -> Extent {
    Extent { source: 1, offset, length }
}

fn tar() -> ParserIdentity<'static> {
    ParserIdentity { id: "tar", version: "1.0", fixed: null_digest() }
}

fn spec_example() -> Store {
    let mut s = Store::new();
    let src = s.source_add("file:///data/appended.tar", SourceKind::File, EndState::Final(5120));
    let root = s.node_add(None, "tar", Some(Extent { source: src, offset: 0, length: 5120 }), &tar(), &Value::Null).unwrap();
    s.set_value(root, &[], &Value::Map(vec![(t("members"), Value::Int(4))])).unwrap();
    let member = |s: &mut Store, name: &str, off: u64, data: u64, len: u64| {
        let n = s.node_add(Some(root), "member", Some(ex(off, len)), &tar(), &Value::Null).unwrap();
        let v = Value::Map(vec![(t("name"), t(name)), (t("data"), Value::Span { source: 1, offset: data, length: 3 })]);
        s.set_value(n, &[], &v).unwrap();
        n
    };
    let a = member(&mut s, "a", 0, 512, 1024);
    let b = member(&mut s, "b", 1024, 1536, 1024);
    let a2 = member(&mut s, "a", 3072, 3584, 1024);
    s.overlay_add(OverlayKind::Supersedes, a, a2, &Value::Null, src, None).unwrap();
    let del = s.node_add(Some(root), "deletion", Some(ex(4096, 512)), &tar(), &Value::Null).unwrap();
    s.set_value(del, &[], &Value::Map(vec![(t("name"), t("b"))])).unwrap();
    s.overlay_add(OverlayKind::Masks, b, del, &Value::Null, src, None).unwrap();
    s
}

fn sample() -> (Store, NodeRef, u64) {
    let mut s = Store::new();
    let src = s.source_add("file:///data/a.tar", SourceKind::File, EndState::Final(5120));
    let root = s.node_add(None, "tar", Some(Extent { source: src, offset: 0, length: 5120 }), &tar(), &Value::Null).unwrap();
    (s, root, src)
}

fn full_store() -> Store {
    let (mut s, root, src) = sample();
    let fixed = Value::Map(vec![(t("endian"), t("le"))]);
    let d = s.fixed_put(&fixed).unwrap();
    let p = ParserIdentity { id: "gguf", version: "3", fixed: d };
    let th = s.thunk_add(Some(root), &p, &Value::Int(4), ex(100, 50), true).unwrap();
    let c = s.node_add(Some(root), "c", Some(ex(0, 4)), &p, &Value::Float64(f64::to_bits(1.5))).unwrap();
    s.set_state(c, &Value::List(vec![Value::Int(-1), Value::Bytes(&[1, 2])])).unwrap();
    s.set_failed(c, true).unwrap();
    s.set_truncated(c, true).unwrap();
    s.overlay_add(OverlayKind::Patches, c, th, &t("resolver"), src, Some(3)).unwrap();
    s.error_add(c, "truncated", "ran out").unwrap();
    s.request_add(th, &Value::List(vec![t("scan"), Value::Int(8), Value::Bytes(b"PK"), Value::Null])).unwrap();
    let x = s.source_add("dat+gzip:/a", SourceKind::Derived, EndState::Unknown);
    s.source_add_checkpoint(x, Checkpoint { input_offset: 0, output_offset: 0, state: vec![] }).unwrap();
    let _gone = s.node_add(Some(root), "gone", None, &p, &Value::Null).unwrap();
    let g = s.thunk_add(Some(root), &p, &Value::Null, ex(0, 1), false).unwrap();
    s.node_add(Some(g), "kid", None, &p, &Value::Null).unwrap();
    s.unload(g).unwrap();
    s
}

fn source_rows() -> Store {
    let mut s = Store::new();
    let id = s.source_add("dat+gzip:/x", SourceKind::Derived, EndState::Pending(10));
    s.source_set_end(id, EndState::Final(20)).unwrap();
    let params = s.intern(&Value::Map(vec![(t("level"), Value::Int(6))])).unwrap();
    s.source_set_derivation(id, Some(Derivation { codec: "gzip".into(), params, inputs: vec![ex(0, 20), ex(30, 5)] })).unwrap();
    s.source_set_verification(id, Some(Verification { size: 20, algorithm: Algorithm::Crc32c, samples: vec![(0, 4, vec![1, 2, 3, 4]), (8, 4, vec![5, 6, 7, 8])] }))
        .unwrap();
    s.source_add_hole(id, Hole { offset: 5, length: 3, error: StoredError { code: "malformed".into(), message: "m".into() } }).unwrap();
    s.source_add_hole(id, Hole { offset: 9, length: 1, error: StoredError { code: "truncated".into(), message: "".into() } }).unwrap();
    s.source_add_checkpoint(id, Checkpoint { input_offset: 1, output_offset: 2, state: vec![9] }).unwrap();
    s.source_add("https://example.org/a.bin", SourceKind::Http, EndState::Unknown);
    s.source_add("splice:/a+b", SourceKind::Spliced, EndState::Final(7));
    s.source_add("slice:/a[0:4]", SourceKind::Slice, EndState::Final(4));
    s
}

fn overlays_errors_requests() -> Store {
    let (mut s, root, src) = sample();
    let a = s.node_add(Some(root), "a", None, &tar(), &Value::Null).unwrap();
    let b = s.node_add(Some(root), "b", None, &tar(), &Value::Null).unwrap();
    let src2 = s.source_add("file:///other", SourceKind::File, EndState::Unknown);
    s.overlay_add(OverlayKind::Supersedes, a, b, &Value::Null, src, None).unwrap();
    s.overlay_add(OverlayKind::Masks, b, a, &Value::Null, src, None).unwrap();
    s.overlay_add(OverlayKind::Patches, a, b, &t("resolver"), src2, Some(0)).unwrap();
    s.error_add(a, "truncated", "x").unwrap();
    s.error_add(a, "limit", "y").unwrap();
    s.error_add(b, "malformed", "z").unwrap();
    let r = |id| Value::List(vec![t("skip"), Value::Int(id)]);
    s.request_add(b, &r(5)).unwrap();
    s.request_add(a, &r(9)).unwrap();
    s.request_add(a, &r(5)).unwrap();
    s.request_add(a, &r(7)).unwrap();
    s.request_remove(a, 7).unwrap();
    s
}

/// Numbers after rows are deleted, and after a dump is loaded: one more than the highest left.
fn renumbered() -> Store {
    let (mut s, root, src) = sample();
    let src2 = s.source_add("file:///other", SourceKind::File, EndState::Unknown);
    let keep = s.node_add(Some(root), "keep", None, &tar(), &Value::Null).unwrap();
    for round in 0..3 {
        let th = s.thunk_add(Some(root), &tar(), &Value::Null, ex(512, 100), false).unwrap();
        let kids: Vec<NodeRef> = (0..4).map(|i| s.node_add(Some(th), "c", None, &tar(), &Value::Int(i)).unwrap()).collect();
        for (i, k) in kids.into_iter().enumerate() {
            s.overlay_add(OverlayKind::Supersedes, keep, k, &Value::Null, src, None).unwrap();
            s.overlay_add(OverlayKind::Masks, k, keep, &Value::Null, if i % 2 == 1 { src2 } else { src }, None).unwrap();
            s.error_add(keep, "limit", "e").unwrap();
            s.error_add(k, "limit", "e").unwrap();
        }
        s.overlay_add(OverlayKind::Masks, keep, root, &Value::Null, src, None).unwrap();
        if round != 1 {
            s.unload(th).unwrap();
        }
        s = Store::import(&s.dump()).unwrap();
    }
    s.overlay_add(OverlayKind::Masks, keep, root, &Value::Null, src2, None).unwrap();
    s.request_add(keep, &Value::List(vec![Value::Text("skip"), Value::Int(3)])).unwrap();
    s
}

fn unload_reload() -> Store {
    let (mut s, root, src) = sample();
    let init = Value::Map(vec![(t("depth"), Value::Int(2))]);
    let th = s.thunk_add(Some(root), &tar(), &init, ex(512, 100), true).unwrap();
    s.set_loaded(th, true).unwrap();
    s.set_state(th, &Value::Int(99)).unwrap();
    let c1 = s.node_add(Some(th), "c", None, &tar(), &Value::Int(1)).unwrap();
    let c2 = s.node_add(Some(th), "c", None, &tar(), &Value::Int(2)).unwrap();
    s.node_add(Some(c1), "g", None, &tar(), &Value::Null).unwrap();
    s.overlay_add(OverlayKind::Supersedes, c1, c2, &Value::Null, src, None).unwrap();
    s.error_add(c2, "malformed", "bad").unwrap();
    s.request_add(c2, &Value::List(vec![t("bytes"), Value::Int(4), Value::List(vec![])])).unwrap();
    s.request_add(root, &Value::List(vec![t("child"), Value::Int(1)])).unwrap();
    s.unload(th).unwrap();
    s.set_loaded(th, true).unwrap();
    s.node_add(Some(th), "c", None, &tar(), &Value::Int(1)).unwrap();
    s
}

fn replace_node() -> Store {
    let (mut s, root, src) = sample();
    let a = s.node_add(Some(root), "a", None, &tar(), &Value::Int(1)).unwrap();
    let b = s.node_add(Some(root), "b", None, &tar(), &Value::Int(2)).unwrap();
    s.node_add(Some(a), "c", None, &tar(), &Value::Int(3)).unwrap();
    s.overlay_add(OverlayKind::Masks, b, a, &Value::Null, src, Some(0)).unwrap();
    s.error_add(b, "limit", "kept").unwrap();
    s.replace_node(a, "a2", Some(ex(1, 2)), &tar(), &Value::Int(10)).unwrap();
    s.node_add(Some(root), "d", None, &tar(), &Value::Null).unwrap();
    s
}

fn refined_values() -> Store {
    let (mut s, root, _) = sample();
    let n = s.node_add(Some(root), "m", None, &tar(), &Value::Map(vec![(t("a"), Value::Int(1))])).unwrap();
    s.set_value(n, &[t("b")], &Value::Int(2)).unwrap();
    s.set_value(n, &[t("a")], &Value::Int(9)).unwrap();
    s.set_value(n, &[t("l")], &Value::List(vec![])).unwrap();
    s.set_value(n, &[t("l"), Value::Int(0)], &t("x")).unwrap();
    s.set_value(n, &[t("l"), Value::Int(0)], &t("y")).unwrap();
    let k = s.node_add(Some(root), "k", None, &tar(), &Value::Null).unwrap();
    s.set_value(k, &[t("count")], &Value::Int(3)).unwrap();
    let e = s.node_add(Some(root), "e", Some(ex(0, 1)), &tar(), &Value::Bool(true)).unwrap();
    s.set_state(e, &Value::Int(7)).unwrap();
    s.set_kind(e, "member").unwrap();
    s.set_truncated(e, true).unwrap();
    s.set_span(e, None).unwrap();
    // every Value type, including a big integer, a text encoding and a non-text map key
    let v = Value::List(vec![
        Value::Null,
        Value::Bool(false),
        Value::Int(-70000),
        Value::BigInt { negative: false, magnitude: &[1, 0, 0, 0, 0, 0, 0, 0, 0] },
        Value::Float16(0x3c00),
        Value::Float32(0x3fc00000),
        Value::Float64(f64::to_bits(-0.5)),
        t("héllo"),
        Value::EncodedText { encoding: "latin-1", raw: &[0xe9] },
        Value::Bytes(&[0, 255]),
        Value::Span { source: 1, offset: 2, length: 3 },
        Value::NodeRef { id: 1, generation: 0 },
        Value::Map(vec![(Value::Int(1), t("one")), (t("a"), Value::Int(1)), (t("a"), Value::Int(2))]),
    ]);
    s.node_add(Some(root), "all", None, &tar(), &v).unwrap();
    s
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/store").join(format!("{name}.dump"))
}

#[test]
fn dumps_match_the_shared_fixtures() {
    let cases: Vec<(&str, Store)> = vec![
        ("spec-example", spec_example()),
        ("full-store", full_store()),
        ("source-rows", source_rows()),
        ("overlays-errors-requests", overlays_errors_requests()),
        ("unload-reload", unload_reload()),
        ("renumbered", renumbered()),
        ("replace-node", replace_node()),
        ("refined-values", refined_values()),
    ];
    for (name, store) in cases {
        let bytes = store.dump();
        let path = fixture(name);
        if std::env::var_os("PPARSE_WRITE_FIXTURES").is_some() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &bytes).unwrap();
        }
        let want = std::fs::read(&path).unwrap_or_else(|e| panic!("{name}: {e} (PPARSE_WRITE_FIXTURES=1 writes it)"));
        assert_eq!(bytes, want, "{name}");
        assert_eq!(Store::import(&want).unwrap().dump(), want, "{name}: import then dump");
    }
}
