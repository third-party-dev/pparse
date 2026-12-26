use pparse_cbor::{Value, diag};
use pparse_core::*;
use pparse_xml::{Error, Fidelity, read_dump, read_store, write_dump_bytes, write_store};

const EXAMPLE: &str = include_str!("../../../spec/store-dump-example.cbor-diag");

fn example() -> Vec<u8> {
    EXAMPLE.lines().filter(|l| !l.trim().is_empty()).flat_map(|l| diag::parse(l).unwrap()).collect()
}

fn xml_of(dump: &[u8], f: Fidelity) -> String {
    let mut out = Vec::new();
    write_dump_bytes(dump, f, &mut out).unwrap();
    String::from_utf8(out).unwrap()
}

fn parser() -> ParserIdentity<'static> {
    ParserIdentity { id: "p", version: "1.0", fixed: null_digest() }
}

/// A store with a row of every table and a node value of every Value form.
fn rich() -> Store {
    let mut s = Store::new();
    let src = s.source_add("file:///a b/\"x\"&<.bin", SourceKind::File, EndState::Final(100));
    let d = s.source_add("file:///a#dat+gzip:/", SourceKind::Derived, EndState::Pending(7));
    s.source_add("file:///u", SourceKind::File, EndState::Unknown);
    s.source_set_verification(src, Some(Verification { size: 100, algorithm: Algorithm::Crc32, samples: vec![(0, 4, vec![1, 2, 3, 4]), (96, 4, vec![0xde, 0xad, 0xbe, 0xef])] })).unwrap();
    let params = s.intern(&Value::Map(vec![(Value::Text("name"), Value::Text("gzip")), (Value::Text("name"), Value::Int(1))])).unwrap();
    s.source_set_derivation(d, Some(Derivation { codec: "deflate".into(), params, inputs: vec![Extent { source: src, offset: 10, length: 20 }] })).unwrap();
    s.source_add_hole(d, Hole { offset: 3, length: 4, error: StoredError { code: "malformed".into(), message: "bad <block> & \"co\"".into() } }).unwrap();
    s.source_add_checkpoint(d, Checkpoint { input_offset: 5, output_offset: 9, state: vec![0, 255, 7] }).unwrap();
    s.source_add_checkpoint(d, Checkpoint { input_offset: 6, output_offset: 10, state: vec![] }).unwrap();
    let big = [1u8, 0, 0, 0, 0, 0, 0, 0, 0];
    let all = Value::List(vec![
        Value::Null,
        Value::Bool(true),
        Value::Bool(false),
        Value::Int(0),
        Value::Int(-7),
        Value::Int(u64::MAX as i128),
        Value::Int(-(1i128 << 64)),
        Value::BigInt { negative: false, magnitude: &big },
        Value::BigInt { negative: true, magnitude: &big },
        Value::Float16(0x7e00),
        Value::Float32(0x3fc0_0000),
        Value::Float64(0x7ff8_0000_0000_0000),
        Value::Text(""),
        Value::Text("hello <&> \"q\" \r\n\t"),
        Value::Text("nul\u{0}ctl\u{1f}\u{ffff}"),
        Value::EncodedText { encoding: "latin-1", raw: &[0xe9, 0x00] },
        Value::EncodedText { encoding: "utf-16", raw: &[] },
        Value::Bytes(&[]),
        Value::Bytes(&[0, 255]),
        Value::Span { source: 1, offset: 4, length: 8 },
        Value::List(vec![]),
        Value::Map(vec![]),
        Value::Map(vec![(Value::Text("k"), Value::Int(1)), (Value::Text("k"), Value::Int(2)), (Value::Int(3), Value::List(vec![Value::Null]))]),
        Value::NodeRef { id: 12, generation: 1 },
    ]);
    let root = s.node_add(None, "root", Some(Extent { source: src, offset: 0, length: 100 }), &parser(), &all).unwrap();
    let a = s.node_add(Some(root), "member", None, &parser(), &Value::Text("long text ".repeat(20).as_str())).unwrap();
    let b = s.node_add(Some(root), "leaf", Some(Extent { source: src, offset: 1, length: 2 }), &parser(), &Value::Bytes(&[9; 65])).unwrap();
    s.set_state(root, &Value::List(vec![Value::Text("s"), Value::Int(1), Value::Text(&"x".repeat(100))])).unwrap();
    s.set_truncated(a, true).unwrap();
    s.set_failed(b, true).unwrap();
    s.thunk_add(Some(root), &parser(), &Value::List(vec![Value::Text("init"), Value::Bytes(&[7; 100])]), Extent { source: src, offset: 50, length: 10 }, true).unwrap();
    s.fixed_put(&Value::Map(vec![(Value::Text("opt"), Value::Int(3))])).unwrap();
    s.overlay_add(OverlayKind::Supersedes, a, b, &Value::Int(5), src, Some(2)).unwrap();
    s.overlay_add(OverlayKind::Masks, a, b, &Value::Null, src, None).unwrap();
    s.error_add(a, "malformed", "multi\nline <message>").unwrap();
    s.error_add(a, "truncated", "").unwrap();
    s.request_add(b, &Value::List(vec![Value::Text("bytes"), Value::Int(1)])).unwrap();
    s
}

#[test]
fn the_spec_example_round_trips_at_resume() {
    let dump = example();
    let xml = xml_of(&dump, Fidelity::Resume);
    assert!(xml.starts_with("<pparse version=\"2\" fidelity=\"resume\">\n<sources>\n<source id=\"1\""));
    assert!(xml.ends_with("</pparse>\n"));
    assert_eq!(read_dump(xml.as_bytes()).unwrap(), dump);
    let store = read_store(xml.as_bytes()).unwrap();
    assert_eq!(store.dump(), dump);
}

#[test]
fn every_table_and_value_form_round_trips() {
    let store = rich();
    let dump = store.dump();
    let mut xml = Vec::new();
    write_store(&store, Fidelity::Resume, &mut xml).unwrap();
    // the two writers (from the store, from the dump bytes) agree
    assert_eq!(String::from_utf8(xml.clone()).unwrap(), xml_of(&dump, Fidelity::Resume));
    assert_eq!(read_dump(&xml[..]).unwrap(), dump);
    assert_eq!(read_store(&xml[..]).unwrap().dump(), dump);
}

#[test]
fn value_forms_are_the_spec_s() {
    let xml = xml_of(&rich().dump(), Fidelity::Resume);
    for want in [
        "<null/>",
        "<bool value=\"true\"/>",
        "<int>-7</int>",
        "<int>18446744073709551615</int>",
        "<int>-18446744073709551616</int>",
        "<bigint>18446744073709551616</bigint>",
        "<bigint>-18446744073709551617</bigint>",
        "<float width=\"16\" bits=\"7e00\"/>",
        "<float width=\"32\" bits=\"3fc00000\"/>",
        "<float width=\"64\" bits=\"7ff8000000000000\"/>",
        "<text/>",
        "<text>hello &lt;&amp;&gt; &quot;q&quot; &#13;\n\t</text>",
        "<text form=\"base64\">bnVsAGN0bB/vv78=</text>",
        "<encoded-text encoding=\"latin-1\">6QA=</encoded-text>",
        "<encoded-text encoding=\"utf-16\"/>",
        "<bytes/>",
        "<bytes>AP8=</bytes>",
        "<span source=\"1\" offset=\"4\" length=\"8\"/>",
        "<list/>",
        "<map/>",
        "<map><pair><text>k</text><int>1</int></pair><pair><text>k</text><int>2</int></pair>",
        "<noderef id=\"12\" generation=\"1\"/>",
        "unipath=\"file:///a b/&quot;x&quot;&amp;&lt;.bin\"",
        "<verification size=\"100\" algorithm=\"crc32\"><sample offset=\"0\" length=\"4\" digest=\"01020304\"/>",
        "<derivation codec=\"deflate\"><params><map>",
        "<hole offset=\"3\" length=\"4\"><error code=\"malformed\">bad &lt;block&gt; &amp; &quot;co&quot;</error></hole>",
        "<checkpoint input-offset=\"5\" output-offset=\"9\">AP8H</checkpoint>",
        "<checkpoint input-offset=\"6\" output-offset=\"10\"/>",
        "<overlay kind=\"supersedes\" source=\"1\" source-order=\"2\" emission-order=\"0\">",
        "<overlay kind=\"masks\" source=\"1\" emission-order=\"1\">",
        "<end state=\"unknown\"/>",
        "<end state=\"pending\" length=\"7\"/>",
        "<error ordinal=\"0\"><node><noderef id=\"2\" generation=\"0\"/></node><error code=\"malformed\">multi\nline &lt;message&gt;</error></error>",
        "<error ordinal=\"1\"><node><noderef id=\"2\" generation=\"0\"/></node><error code=\"truncated\"/></error>",
        "<request><node><noderef id=\"3\" generation=\"0\"/></node><request><list><text>bytes</text><int>1</int></list></request></request>",
    ] {
        assert!(xml.contains(want), "missing {want}\n{xml}");
    }
}

#[test]
fn index_and_values_omit_what_the_spec_says() {
    let dump = rich().dump();
    let index = xml_of(&dump, Fidelity::Index);
    let values = xml_of(&dump, Fidelity::Values);
    let resume = xml_of(&dump, Fidelity::Resume);
    assert!(index.starts_with("<pparse version=\"2\" fidelity=\"index\">"));
    // index: the root's big value and state are omitted, the 20-character... text value is cheap only up to 64 bytes
    assert!(index.contains("<state omitted=\"true\"/>"));
    assert!(index.contains("<value omitted=\"true\"/>"));
    assert!(index.contains("<contents omitted=\"true\"/>"));
    assert!(index.contains("<checkpoints omitted=\"true\"/>"));
    assert!(index.contains("<requests omitted=\"true\"/>"));
    assert!(!index.contains("<request>"));
    // values: every value, still no state, no contents, no requests
    assert!(!values.contains("<value omitted"));
    assert!(values.contains("<state omitted=\"true\"/>"));
    assert!(values.contains("<requests omitted=\"true\"/>"));
    // cheap values stay at index (null, small ints, short text)
    assert!(index.contains("<state><null/></state>"));
    assert!(index.len() < values.len() && values.len() < resume.len());
    // below resume, a document cannot be read back
    for x in [&index, &values] {
        assert!(matches!(read_dump(x.as_bytes()), Err(Error::NotResumable)));
    }
}

#[test]
fn the_reader_rejects_bad_documents() {
    let good = xml_of(&example(), Fidelity::Resume);
    let bad = |s: &str| read_dump(s.as_bytes()).is_err();
    assert!(!bad(&good));
    assert!(bad(&good.replace("version=\"2\"", "version=\"3\"")));
    assert!(bad(&good.replace("</sources>", "</nodes>")));
    assert!(bad(&good.replace("<end state=\"final\" length=\"5120\"/>", "<end state=\"final\"/>")));
    assert!(bad(&good.replace("<int>4</int>", "<int>04</int>")));
    assert!(bad(&good.replace("<int>4</int>", "<int>+4</int>")));
    assert!(bad(&good.replace("<int>4</int>", "<int>99999999999999999999</int>")));
    assert!(bad(&good.replace("loaded=\"true\"", "loaded=\"yes\"")));
    assert!(bad(&good.replace("<node id=\"2\"", "<node bogus=\"1\" id=\"2\"")));
    assert!(bad(&format!("{good}<extra/>")));
    assert!(bad(&good[..good.len() / 2]));
    assert!(bad("<!DOCTYPE pparse []><pparse/>"));
    assert!(bad(""));
}

#[test]
fn the_reader_takes_comments_declarations_and_other_quotes() {
    let good = xml_of(&example(), Fidelity::Resume);
    let dressed = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!-- a comment -->\n{}", good.replace("<node id=\"2\" generation=\"0\"", "<node id='2' generation='0'"));
    assert_eq!(read_dump(dressed.as_bytes()).unwrap(), example());
}

#[test]
fn names_that_xml_cannot_carry_are_refused() {
    let mut s = Store::new();
    s.source_add("file:///bad\u{1}name", SourceKind::File, EndState::Unknown);
    let mut out = Vec::new();
    assert!(matches!(write_store(&s, Fidelity::Resume, &mut out), Err(Error::Unrepresentable(_))));
}
