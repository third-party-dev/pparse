use pparse_cbor::{Value, diag};
use pparse_core::*;

const EXAMPLE: &str = include_str!("../../../spec/store-dump-example.cbor-diag");

fn null_parser() -> ParserIdentity<'static> {
    ParserIdentity { id: "tar", version: "1.0", fixed: null_digest() }
}

fn t(s: &str) -> Value<'_> {
    Value::Text(s)
}

fn sample() -> (Store, NodeRef, u64) {
    let mut s = Store::new();
    let src = s.source_add("file:///data/a.tar", SourceKind::File, EndState::Final(5120));
    let root = s.node_add(None, "tar", Some(Extent { source: src, offset: 0, length: 5120 }), &null_parser(), &Value::Null).unwrap();
    (s, root, src)
}

fn ex(offset: u64, length: u64) -> Extent {
    Extent { source: 1, offset, length }
}

#[test]
fn add_children_and_walk() {
    let (mut s, root, _) = sample();
    let a = s.node_add(Some(root), "member", Some(ex(0, 10)), &null_parser(), &t("a")).unwrap();
    let b = s.node_add(Some(root), "member", Some(ex(10, 10)), &null_parser(), &t("b")).unwrap();
    let a1 = s.node_add(Some(a), "leaf", None, &null_parser(), &Value::Int(1)).unwrap();
    assert_eq!(s.children(root).unwrap().collect::<Vec<_>>(), [a, b]);
    assert_eq!(s.node(b).unwrap().ordinal, 1);
    assert_eq!(s.parent(a1).unwrap(), Some(a));
    let mut seen = Vec::new();
    s.walk(root, |n, d| {
        seen.push((n.id, d));
        true
    })
    .unwrap();
    assert_eq!(seen, [(1, 0), (2, 1), (4, 2), (3, 1)]);
    assert_eq!(s.lookup(root, &[0, 0]).unwrap(), Some(a1));
    assert_eq!(s.lookup(root, &[5]).unwrap(), None);
    assert_eq!(s.roots(), [root]);
    // a skipped subtree is not entered
    let mut seen = Vec::new();
    s.walk(root, |n, _| {
        seen.push(n.id);
        n.id != a.id
    })
    .unwrap();
    assert_eq!(seen, [1, 2, 3]);
}

#[test]
fn set_refines_values() {
    let (mut s, root, _) = sample();
    let n = s.node_add(Some(root), "m", None, &null_parser(), &Value::Map(vec![(t("a"), Value::Int(1))])).unwrap();
    s.set_value(n, &[t("b")], &Value::Int(2)).unwrap(); // add a key
    s.set_value(n, &[t("a")], &Value::Int(9)).unwrap(); // replace a key
    s.set_value(n, &[t("l")], &Value::List(vec![])).unwrap();
    s.set_value(n, &[t("l"), Value::Int(0)], &t("x")).unwrap(); // append at len
    s.set_value(n, &[t("l"), Value::Int(0)], &t("y")).unwrap(); // replace
    assert_eq!(
        s.node(n).unwrap().value,
        Value::Map(vec![
            (t("a"), Value::Int(9)),
            (t("b"), Value::Int(2)),
            (t("l"), Value::List(vec![t("y")]))
        ])
    );
    assert_eq!(s.set_value(n, &[t("zz"), t("q")], &Value::Null), Err(Error::BadPath));
    assert_eq!(s.set_value(n, &[t("l"), Value::Int(5)], &Value::Null), Err(Error::BadPath));
    s.set_value(n, &[], &Value::Bool(true)).unwrap();
    assert_eq!(s.node(n).unwrap().value, Value::Bool(true));
    s.set_state(n, &Value::Int(7)).unwrap();
    s.set_kind(n, "member").unwrap();
    s.set_truncated(n, true).unwrap();
    let v = s.node(n).unwrap();
    assert_eq!((v.state, v.kind, v.truncated, v.failed, v.loaded), (Value::Int(7), "member", true, false, true));
}

#[test]
fn values_are_interned() {
    let (mut s, root, _) = sample();
    let before = s.values().len();
    for _ in 0..10 {
        s.node_add(Some(root), "m", None, &null_parser(), &t("same string")).unwrap();
    }
    assert_eq!(s.values().len(), before + 1);
}

#[test]
fn fixed_states_are_stored_once() {
    let (mut s, _, _) = sample();
    let v = Value::Map(vec![(t("order"), t("le"))]);
    let d1 = s.fixed_put(&v).unwrap();
    let d2 = s.fixed_put(&v).unwrap();
    assert_eq!(d1, d2);
    assert_eq!(s.fixed_states().count(), 1);
    assert_eq!(s.fixed_get(&d1), Some(v));
    assert_eq!(s.fixed_put(&Value::Null).unwrap(), null_digest());
    assert_eq!(s.fixed_states().count(), 1);
    assert_eq!(s.fixed_get(&null_digest()), Some(Value::Null));
    // a parser identity must name a stored fixed state
    let unknown = ParserIdentity { id: "p", version: "1", fixed: [7; 32] };
    assert_eq!(s.node_add(None, "n", None, &unknown, &Value::Null), Err(Error::NoSuchFixed));
}

#[test]
fn thunk_unload_reload_and_generations() {
    let (mut s, root, src) = sample();
    let init = Value::Map(vec![(t("depth"), Value::Int(2))]);
    let th = s.thunk_add(Some(root), &null_parser(), &init, ex(512, 100), true).unwrap();
    let v = s.node(th).unwrap();
    assert!(!v.loaded && v.required && v.state == init && v.kind == "node");
    assert_eq!(s.thunk(th).unwrap().unwrap().init_state, init);

    // "load" it: children, a request, an error, an overlay between children
    s.set_loaded(th, true).unwrap();
    s.set_state(th, &Value::Int(99)).unwrap();
    let c1 = s.node_add(Some(th), "c", None, &null_parser(), &Value::Int(1)).unwrap();
    let c2 = s.node_add(Some(th), "c", None, &null_parser(), &Value::Int(2)).unwrap();
    let g1 = s.node_add(Some(c1), "g", None, &null_parser(), &Value::Null).unwrap();
    s.overlay_add(OverlayKind::Supersedes, c1, c2, &Value::Null, src, None).unwrap();
    s.error_add(c2, "malformed", "bad").unwrap();
    let req = Value::List(vec![t("bytes"), Value::Int(4), Value::List(vec![])]);
    s.request_add(c2, &req).unwrap();
    s.request_add(th, &Value::List(vec![t("skip"), Value::Int(1)])).unwrap();
    s.request_add(root, &Value::List(vec![t("child"), Value::Int(1)])).unwrap();
    let nodes = s.node_count();

    s.unload(th).unwrap();
    // descendants are gone and stale, the thunk node is back to its initial state
    for gone in [c1, c2, g1] {
        assert_eq!(s.node(gone).map(|_| ()), Err(Error::Stale));
    }
    assert_eq!(s.node_count(), nodes - 3);
    let v = s.node(th).unwrap();
    assert!(!v.loaded && v.required && v.state == init && v.value == Value::Null);
    assert_eq!(s.children(th).unwrap().count(), 0);
    assert_eq!(s.overlays().count(), 0);
    assert!(s.requests(th).unwrap().is_empty());
    assert_eq!(s.requests(root).unwrap().len(), 1, "ancestor requests survive");

    // reload: new children get new ids; the old references stay stale
    s.set_loaded(th, true).unwrap();
    let c1b = s.node_add(Some(th), "c", None, &null_parser(), &Value::Int(1)).unwrap();
    assert_ne!(c1b.id, c1.id);
    assert_eq!(s.node(c1b).unwrap().ordinal, 0);
    assert!(!s.is_current(c1));
    assert_eq!(s.node_ref(c1.id), Err(Error::Stale));

    // a node no thunk made cannot be unloaded
    assert_eq!(s.unload(root), Err(Error::NoThunk));
}

/// A store compacted at any moment goes on like one that never was, and holds less.
#[test]
fn compact_gives_memory_back_and_changes_nothing_else() {
    let (mut plain, root, src) = sample();
    let init = Value::Map(vec![(t("depth"), Value::Int(2))]);
    let th = plain.thunk_add(Some(root), &null_parser(), &init, ex(512, 100), true).unwrap();
    let after = plain.node_add(Some(root), "after", None, &null_parser(), &t("still here")).unwrap();
    let small = plain.footprint();
    let mut compacted = plain.clone();
    let mut stale = Vec::new();
    for round in 0..5 {
        let mut made = Vec::new();
        for s in [&mut plain, &mut compacted] {
            s.set_loaded(th, true).unwrap();
            for k in 0..200 {
                let text = format!("value {round} {k}");
                let c = s.node_add(Some(th), "c", Some(ex(k, 1)), &null_parser(), &t(&text)).unwrap();
                let g = s.node_add(Some(c), "g", None, &null_parser(), &Value::Int(k as i128)).unwrap();
                s.set_state(c, &Value::Bytes(&[round; 2000])).unwrap(); // outside the arena
                s.set_state(g, &t(&text)).unwrap();
                made.push(c);
            }
            s.overlay_add(OverlayKind::Supersedes, after, th, &Value::Int(round.into()), src, None).unwrap();
            s.error_add(after, "malformed", "bad").unwrap();
        }
        assert_eq!(made[..200], made[200..], "the same ids");
        compacted.compact(); // with everything alive, too
        assert_eq!(plain.dump(), compacted.dump());
        for r in &made[..200] {
            assert_eq!(plain.node(*r), compacted.node(*r));
            assert_eq!(compacted.lookup(root, &[compacted.node(th).unwrap().ordinal, compacted.node(*r).unwrap().ordinal]).unwrap(), Some(*r));
        }
        plain.unload(th).unwrap();
        compacted.unload(th).unwrap();
        compacted.compact();
        assert_eq!(plain.dump(), compacted.dump());
        stale.extend_from_slice(&made[..200]);
        for r in &stale {
            assert_eq!(compacted.node(*r).map(|_| ()), Err(Error::Stale));
        }
        assert_eq!(compacted.node_ref(1_000_000), Err(Error::NoSuchNode));
        assert_eq!((plain.roots(), plain.node_count()), (compacted.roots(), compacted.node_count()));
    }
    assert!(compacted.footprint() < small + 1000, "{} {small}", compacted.footprint());
    assert!(plain.footprint() > 20 * small);
    // One that was read from a dump has gaps in its ids.
    plain.node_add(Some(root), "last", None, &null_parser(), &Value::Null).unwrap();
    let mut read = Store::import(&plain.dump()).unwrap();
    let before = read.footprint();
    read.compact();
    assert!(read.footprint() < before);
    assert_eq!(read.dump(), plain.dump());
}

#[test]
fn replace_bumps_generation() {
    let (mut s, root, src) = sample();
    let a = s.node_add(Some(root), "a", None, &null_parser(), &Value::Int(1)).unwrap();
    let b = s.node_add(Some(root), "b", None, &null_parser(), &Value::Int(2)).unwrap();
    let c = s.node_add(Some(a), "c", None, &null_parser(), &Value::Int(3)).unwrap();
    s.overlay_add(OverlayKind::Masks, b, a, &Value::Null, src, Some(0)).unwrap();
    let a2 = s.replace_node(a, "a2", None, &null_parser(), &Value::Int(10)).unwrap();
    assert_eq!((a2.id, a2.generation), (a.id, 1));
    assert_eq!(s.node(a), Err(Error::Stale));
    assert_eq!(s.node(c), Err(Error::Stale));
    assert_eq!(s.node(a2).unwrap().value, Value::Int(10));
    assert_eq!(s.node(a2).unwrap().parent, Some(root));
    assert_eq!(s.overlays().count(), 0, "overlays naming the replaced row go with it");
    assert_eq!(s.children(root).unwrap().collect::<Vec<_>>(), [a2, b]);
    // setting through a stale reference fails
    assert_eq!(s.set_value(a, &[], &Value::Null), Err(Error::Stale));
    assert_eq!(s.node_add(Some(a), "x", None, &null_parser(), &Value::Null), Err(Error::Stale));
    assert_eq!(s.node_ref(999), Err(Error::NoSuchNode));
}

#[test]
fn overlays_errors_and_requests_are_ordered() {
    let (mut s, root, src) = sample();
    let a = s.node_add(Some(root), "a", None, &null_parser(), &Value::Null).unwrap();
    let b = s.node_add(Some(root), "b", None, &null_parser(), &Value::Null).unwrap();
    let src2 = s.source_add("file:///other", SourceKind::File, EndState::Unknown);
    assert_eq!(s.overlay_add(OverlayKind::Supersedes, a, b, &Value::Null, src, None).unwrap(), 0);
    assert_eq!(s.overlay_add(OverlayKind::Masks, b, a, &Value::Null, src, None).unwrap(), 1);
    assert_eq!(s.overlay_add(OverlayKind::Patches, a, b, &t("resolver"), src2, Some(0)).unwrap(), 0);
    let order: Vec<_> = s.overlays().map(|o| (o.source, o.emission_order)).collect();
    assert_eq!(order, [(src, 0), (src, 1), (src2, 0)]);
    assert_eq!(s.overlay_add(OverlayKind::Masks, a, b, &Value::Null, 99, None), Err(Error::NoSuchSource));

    assert_eq!(s.error_add(a, "truncated", "x").unwrap(), 0);
    assert_eq!(s.error_add(a, "limit", "y").unwrap(), 1);
    assert_eq!(s.errors(a).unwrap().len(), 2);

    let r = |id| Value::List(vec![t("skip"), Value::Int(id)]);
    s.request_add(a, &r(5)).unwrap();
    assert_eq!(s.request_add(a, &r(5)), Err(Error::Duplicate));
    s.request_add(b, &r(5)).unwrap(); // ids are per node
    assert!(s.request_remove(a, 5).unwrap());
    assert!(!s.request_remove(a, 5).unwrap());
    assert_eq!(s.request_add(a, &Value::Null), Err(Error::Dump));
}

#[test]
fn source_rows() {
    let mut s = Store::new();
    let id = s.source_add("dat+gzip:/x", SourceKind::Derived, EndState::Pending(10));
    s.source_set_end(id, EndState::Final(20)).unwrap();
    let params = s.intern(&Value::Null).unwrap();
    s.source_set_derivation(id, Some(Derivation { codec: "gzip".into(), params, inputs: vec![ex(0, 20)] })).unwrap();
    s.source_set_verification(
        id,
        Some(Verification { size: 20, algorithm: Algorithm::Crc32c, samples: vec![(0, 4, vec![1, 2, 3, 4])] }),
    )
    .unwrap();
    s.source_add_hole(id, Hole { offset: 5, length: 3, error: StoredError { code: "malformed".into(), message: "m".into() } })
        .unwrap();
    s.source_add_checkpoint(id, Checkpoint { input_offset: 1, output_offset: 2, state: vec![9] }).unwrap();
    let row = s.source(id).unwrap();
    assert_eq!(row.end, EndState::Final(20));
    assert_eq!((row.holes.len(), row.checkpoints.len()), (1, 1));
    assert_eq!(s.source_set_end(9, EndState::Unknown), Err(Error::NoSuchSource));
    let d = s.dump();
    assert_eq!(Store::import(&d).unwrap().dump(), d);
}

fn build_example() -> Vec<u8> {
    EXAMPLE.lines().filter(|l| !l.trim().is_empty()).flat_map(|l| diag::parse(l).unwrap()).collect()
}

#[test]
fn imports_and_reproduces_the_spec_example() {
    let bytes = build_example();
    let s = Store::import(&bytes).unwrap();
    assert_eq!(s.dump(), bytes, "import then dump is the identity on the spec example");
    assert_eq!(s.node_count(), 5);
    assert_eq!(s.overlays().count(), 2);
    let a = s.node_ref(2).unwrap();
    assert_eq!(s.node(a).unwrap().kind, "member");
    assert_eq!(s.children(s.node_ref(1).unwrap()).unwrap().count(), 4);
}

/// The tar example of host-semantics.md, built through the API, dumps to the spec bytes.
#[test]
fn builds_the_spec_example() {
    let mut s = Store::new();
    let src = s.source_add("file:///data/appended.tar", SourceKind::File, EndState::Final(5120));
    let tar = ParserIdentity { id: "tar", version: "1.0", fixed: null_digest() };
    let root = s.node_add(None, "tar", Some(Extent { source: src, offset: 0, length: 5120 }), &tar, &Value::Null).unwrap();
    s.set_value(root, &[], &Value::Map(vec![(t("members"), Value::Int(4))])).unwrap();
    let member = |s: &mut Store, name: &str, off: u64, data: u64, len: u64| {
        let n = s.node_add(Some(root), "member", Some(ex(off, len)), &tar, &Value::Null).unwrap();
        let v = Value::Map(vec![
            (t("name"), t(name)),
            (t("data"), Value::Span { source: 1, offset: data, length: 3 }),
        ]);
        s.set_value(n, &[], &v).unwrap();
        n
    };
    let a = member(&mut s, "a", 0, 512, 1024);
    let b = member(&mut s, "b", 1024, 1536, 1024);
    let a2 = member(&mut s, "a", 3072, 3584, 1024);
    s.overlay_add(OverlayKind::Supersedes, a, a2, &Value::Null, src, None).unwrap();
    let del = s.node_add(Some(root), "deletion", Some(ex(4096, 512)), &tar, &Value::Null).unwrap();
    s.set_value(del, &[], &Value::Map(vec![(t("name"), t("b"))])).unwrap();
    s.overlay_add(OverlayKind::Masks, b, del, &Value::Null, src, None).unwrap();
    assert_eq!(s.dump(), build_example());
}

/// Arena layout and interning order are representation, not facts: a store whose arena holds
/// unrelated values (so every ValueId differs) dumps the same bytes.
#[test]
fn dump_ignores_arena_layout() {
    let build = |noise: bool| {
        let mut s = Store::new();
        if noise {
            for i in 0..50 {
                s.intern(&Value::Int(1000 + i)).unwrap();
            }
        }
        let root = s.node_add(None, "tar", Some(ex(0, 9)), &null_parser(), &t("v")).unwrap();
        s.node_add(Some(root), "m", None, &null_parser(), &t("same")).unwrap();
        s
    };
    let (plain, noisy) = (build(false), build(true));
    assert!(noisy.values().len() > plain.values().len());
    assert_eq!(plain.dump(), noisy.dump());
    assert_eq!(plain.dump(), plain.dump());
    assert_eq!(plain.dump(), plain.snapshot().dump());
}

#[test]
fn snapshot_is_independent() {
    let (mut s, root, _) = sample();
    let snap = s.snapshot();
    s.node_add(Some(root), "m", None, &null_parser(), &Value::Null).unwrap();
    assert_eq!(snap.node_count(), 1);
    assert_eq!(s.node_count(), 2);
    assert_ne!(snap.dump(), s.dump());
}

#[test]
fn full_store_round_trips() {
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
    // a removed row leaves a gap in the ids
    let gone = s.node_add(Some(root), "gone", None, &p, &Value::Null).unwrap();
    let g = s.thunk_add(Some(root), &p, &Value::Null, ex(0, 1), false).unwrap();
    s.node_add(Some(g), "kid", None, &p, &Value::Null).unwrap();
    s.unload(g).unwrap();
    let _ = gone;

    let bytes = s.dump();
    let back = Store::import(&bytes).unwrap();
    assert_eq!(back.dump(), bytes);
    assert_eq!(back.node_count(), s.node_count());
    // behaves like the original afterwards
    let mut back = back;
    let c = back.node_ref(c.id).unwrap();
    back.node_add(Some(c), "later", None, &p, &Value::Null).unwrap();
    assert_eq!(back.children(c).unwrap().count(), 1);
}

#[test]
fn import_rejects_bad_dumps() {
    let good = build_example();
    assert!(Store::import(&good).is_ok());
    assert!(Store::import(&[]).is_err());
    // truncated: no end record
    let lines: Vec<Vec<u8>> =
        EXAMPLE.lines().filter(|l| !l.trim().is_empty()).map(|l| diag::parse(l).unwrap()).collect();
    let join = |ls: &[Vec<u8>]| ls.concat();
    assert!(Store::import(&join(&lines[..lines.len() - 1])).is_err());
    // out of order and duplicate keys
    let mut swapped = lines.clone();
    swapped.swap(2, 3);
    assert!(Store::import(&join(&swapped)).is_err());
    let mut dup = lines.clone();
    dup.insert(3, lines[2].clone());
    assert!(Store::import(&join(&dup)).is_err());
    // an overlay naming a row with another generation
    let bad = EXAMPLE.replace("[\"supersedes\", 40004([2, 0])", "[\"supersedes\", 40004([2, 5])");
    let bad: Vec<u8> = bad.lines().filter(|l| !l.trim().is_empty()).flat_map(|l| diag::parse(l).unwrap()).collect();
    assert_eq!(Store::import(&bad).err(), Some(Error::Dump));
    // trailing garbage
    let mut junk = good.clone();
    junk.push(0xff);
    assert!(Store::import(&junk).is_err());
    // a node whose parser digest has no fixed row
    let nofixed = EXAMPLE.replace("h'b0b2988b6bbe724bacda5e9e524736de0bc7dae41c46b4213c50e1d35d4e5f13'", "h'0101010101010101010101010101010101010101010101010101010101010101'");
    let nofixed: Vec<u8> = nofixed.lines().filter(|l| !l.trim().is_empty()).flat_map(|l| diag::parse(l).unwrap()).collect();
    assert!(Store::import(&nofixed).is_err());
}

#[test]
fn a_key_step_into_a_null_value_starts_a_map() {
    use pparse_core::edit_value;
    let key = || Value::Text("count");
    // null -> {"count": 3}, and deeper paths still need the parents to exist.
    assert_eq!(edit_value(Value::Null, &[key()], &Value::Int(3)).unwrap(), Value::Map(vec![(key(), Value::Int(3))]));
    assert!(edit_value(Value::Null, &[key(), key()], &Value::Int(3)).is_err());
    // An integer step cannot say list or map.
    assert!(edit_value(Value::Null, &[Value::Int(0)], &Value::Int(3)).is_err());
    // Other values are not promoted.
    assert!(edit_value(Value::Int(1), &[key()], &Value::Int(3)).is_err());
}
