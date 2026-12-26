use pparse_cbor::{Limits, diag};
use pparse_msg::*;

fn spec(name: &str) -> String {
    std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../spec/").to_string() + name).unwrap()
}

/// The `cbor-diag` blocks of step-contract.md, with D substituted.
fn step_examples() -> Vec<Vec<u8>> {
    let text = spec("step-contract.md");
    let mut v = Vec::new();
    let mut rest = text.as_str();
    while let Some(i) = rest.find("```cbor-diag\n") {
        rest = &rest[i + 13..];
        let end = rest.find("```").unwrap();
        let block = rest[..end].replace(", D]", ", h'0000000000000000000000000000000000000000000000000000000000000000']").replace(", D,", ", h'0000000000000000000000000000000000000000000000000000000000000000',");
        v.push(diag::parse(&block).unwrap_or_else(|e| panic!("{block}: {e:?}")));
        rest = &rest[end..];
    }
    v
}

#[test]
fn step_examples_round_trip() {
    let ex = step_examples();
    assert_eq!(ex.len(), 8);
    let l = Limits::default();
    let mut ops = 0;
    for (i, bytes) in ex.iter().enumerate() {
        let mut out = Vec::new();
        if i % 2 == 0 {
            Input::decode(bytes, &l).unwrap().encode(&mut out);
        } else {
            let o = Output::decode(bytes, &l).unwrap();
            ops += o.ops.len();
            o.encode(&mut out);
        }
        assert_eq!(&out, bytes, "example {i}");
    }
    assert_eq!(ops, 2);
}

#[test]
fn manifest_example_round_trips() {
    let bytes = diag::parse(&spec("manifest-example.cbor-diag")).unwrap();
    let m = Manifest::decode(&bytes, &Limits::default()).unwrap();
    assert_eq!(m.id, "flatbuffers");
    assert_eq!(m.profiles[0].identification.magic, vec![(4, &b"TFL3"[..])]);
    let mut out = Vec::new();
    m.encode(&mut out);
    assert_eq!(out, bytes);
}

#[test]
fn rich_messages_round_trip() {
    use pparse_cbor::Value;
    let d = [7u8; 32];
    let out = Output {
        live: false,
        state: Value::Int(3),
        ops: vec![
            Op::Set { node: NodeTarget::Local(1), path: vec![Value::Text("a")], value: Value::Null },
            Op::Thunk {
                local: 2,
                parent: NodeTarget::SelfNode,
                parser: "zip",
                fixed: FixedSource::Value(Value::Bool(true)),
                init_state: Value::Null,
                span: Span { source: 1, offset: 2, length: 3 },
                required: true,
                kind: Some("object"),
            },
            Op::Overlay {
                kind: OverlayKind::Masks,
                target: NodeTarget::Node(NodeRef { id: 3, generation: 0 }),
                by: NodeTarget::Local(2),
                detail: Value::Null,
            },
            Op::Error { node: NodeTarget::SelfNode, error: StepError { code: ErrorCode::Scope, message: "x" } },
            Op::At { local: 3, parent: NodeTarget::SelfNode, ordinal: 4 },
            Op::Open { local: 2 },
            Op::Close { node: NodeTarget::Local(3), length: 5 },
        ],
        requests: vec![
            Request::Child {
                id: 1,
                parser: "p",
                fixed: FixedSource::Inherit,
                init_state: Value::Null,
                span: Span { source: 1, offset: 0, length: 1 },
                required: false,
                want_value: true,
                kind: None,
            },
            Request::Deref {
                id: 7,
                node: NodeRef { id: 9, generation: 0 },
                path: vec![PathStep::Key("a"), PathStep::Index(2), PathStep::Up],
                op: DerefOp::Keys { from: 1, count: 4 },
                load: true,
            },
            Request::Identify { id: 10, name: "a/b.pt", range: Extent { source: 2, offset: 5, length: 6 } },
            Request::Deref { id: 8, node: NodeRef { id: 9, generation: 0 }, path: vec![], op: DerefOp::Len, load: false },
            Request::Deref { id: 9, node: NodeRef { id: 9, generation: 0 }, path: vec![], op: DerefOp::Content, load: true },
            Request::Derive { id: 2, codec: "deflate", params: Value::Null, inputs: vec![Span { source: 1, offset: 0, length: 9 }] },
            Request::NodeValue { id: 3, node: NodeRef { id: 1, generation: 1 } },
            Request::Skip { id: 4, range: Range { source: 1, offset: 0, length: 9 } },
            Request::Scan { id: 5, pattern: b"PK", range: Range { source: 1, offset: 0, length: 9 } },
            Request::Digest { id: 6, algorithm: Algorithm::Crc32c, range: Range { source: 1, offset: 0, length: 9 } },
        ],
        status: Status::Failed(StepError { code: ErrorCode::Limit, message: "too big" }),
    };
    let mut b = Vec::new();
    out.encode(&mut b);
    assert_eq!(Output::decode(&b, &Limits::default()).unwrap(), out);
    let output_hex = hex(&b);

    let input = Input {
        node: NodeRef { id: 1, generation: 2 },
        span: Span { source: 1, offset: 0, length: 4 },
        fixed: Fixed::Full { digest: &d, value: Value::Null },
        state: Value::Null,
        live: true,
        save: true,
        windows: vec![Window { request: 1, range: Range { source: 1, offset: 0, length: 2 }, data: b"ab" }],
        replies: vec![
            Reply { id: 1, result: ReplyResult::Scan(None) },
            Reply { id: 2, result: ReplyResult::Scan(Some(5)) },
            Reply { id: 3, result: ReplyResult::Digest(&[1, 2, 3, 4]) },
            Reply { id: 4, result: ReplyResult::Child { node: NodeRef { id: 9, generation: 0 }, value: None, consumed: 48 } },
            Reply { id: 5, result: ReplyResult::Child { node: NodeRef { id: 9, generation: 0 }, value: Some(Value::Int(1)), consumed: 0 } },
            Reply { id: 6, result: ReplyResult::Deref(DerefResult::Item(DerefItem::Scalar(Value::Text("F32")))) },
            Reply { id: 7, result: ReplyResult::Deref(DerefResult::Item(DerefItem::Object { len: 2, node: NodeRef { id: 9, generation: 0 }, complete: false, value: Value::Null })) },
            Reply { id: 8, result: ReplyResult::Deref(DerefResult::Item(DerefItem::Array { len: 0, node: NodeRef { id: 9, generation: 0 }, complete: true, value: Value::Text("tuple") })) },
            Reply { id: 9, result: ReplyResult::Deref(DerefResult::Item(DerefItem::Unloaded { node: NodeRef { id: 5, generation: 0 }, kind: "array" })) },
            Reply { id: 10, result: ReplyResult::Deref(DerefResult::Len { len: 12, complete: true }) },
            Reply { id: 11, result: ReplyResult::Deref(DerefResult::List(vec![DerefItem::Scalar(Value::Text("a")), DerefItem::Unloaded { node: NodeRef { id: 5, generation: 0 }, kind: "object" }])) },
            Reply { id: 12, result: ReplyResult::Deref(DerefResult::Missing) },
        ],
        ends: vec![SourceEnd { source: 1, end: EndState::Pending(4) }],
        budget: Budget { substeps: 1, ops: 2, bytes: 3 },
        inputs: Vec::new(),
    };
    let mut b = Vec::new();
    input.encode(&mut b);
    assert_eq!(Input::decode(&b, &Limits::default()).unwrap(), input);
    // Shared with the Python test (python/tests/test_msg.py): the same messages, the same bytes.
    let fixture = format!("{{\n  \"input\": \"{}\",\n  \"output\": \"{}\"\n}}\n", hex(&b), output_hex);
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../spec/vectors/messages.json");
    if std::env::var_os("PPARSE_WRITE_FIXTURES").is_some() {
        std::fs::write(path, &fixture).unwrap();
    }
    assert_eq!(std::fs::read_to_string(path).unwrap(), fixture);
}

#[test]
fn rejects_unknown_fields_and_wrong_types() {
    let l = Limits::default();
    let ok = diag::parse(r#"{"ops": [], "live": false, "state": 0, "status": ["wait"], "requests": []}"#).unwrap();
    assert!(Output::decode(&ok, &l).is_ok());
    let cases: &[(&str, Error)] = &[
        (r#"{"ops": [], "live": false, "state": 0, "status": ["wait"], "requests": [], "extra": 1}"#, Error::Field),
        (r#"{"ops": [], "live": false, "state": 0, "status": ["wait"]}"#, Error::Field),
        (r#"{"ops": [], "live": false, "other": 0, "status": ["wait"], "requests": []}"#, Error::Field),
        (r#"{"ops": 1, "live": false, "state": 0, "status": ["wait"], "requests": []}"#, Error::Cbor(pparse_cbor::Error::BadContent)),
        (r#"{"ops": [], "live": false, "state": 0, "status": ["sleep"], "requests": []}"#, Error::Variant),
        (r#"{"ops": [], "live": false, "state": 0, "status": ["done"], "requests": []}"#, Error::Type),
        (r#"{"ops": [], "live": false, "state": 0, "status": ["done", "x"], "requests": []}"#, Error::Cbor(pparse_cbor::Error::BadContent)),
        (r#"{"ops": [], "live": false, "state": 0, "status": ["failed", ["nope", "m"]], "requests": []}"#, Error::Variant),
        (r#"{"ops": [], "live": false, "state": {}, "status": ["wait"], "requests": []}"#, Error::Cbor(pparse_cbor::Error::NativeMap)),
        (r#"{"ops": [["overlay", "masks", ["self"], ["self"], null]], "live": false, "state": 0, "status": ["wait"], "requests": []}"#, Error::Value),
        (r#"[1]"#, Error::Type),
    ];
    for (src, want) in cases {
        let b = diag::parse(src).unwrap();
        assert_eq!(Output::decode(&b, &l).unwrap_err(), *want, "{src}");
    }
    // Non-canonical key order is rejected: hand-build ops after state.
    let mut b = vec![0xa5];
    for k in ["state", "live", "ops", "status", "requests"] {
        b.push(0x60 | k.len() as u8);
        b.extend_from_slice(k.as_bytes());
        b.extend_from_slice(match k { "state" => &[0u8][..], "live" => &[0xf4], "status" => &[0x81, 0x64, b'w', b'a', b'i', b't'], _ => &[0x80] });
    }
    assert_eq!(Output::decode(&b, &l).unwrap_err(), Error::Field);
}

#[test]
fn rejects_bad_manifest() {
    let l = Limits::default();
    let src = spec("manifest-example.cbor-diag");
    for (from, to) in [("\"flatbuffers\"", "\"Flat-Buffers\""), ("\"abi-version\": 1", "\"abi-version\": 2"), ("\"wasm\"", "\"jvm\"")] {
        let b = diag::parse(&src.replacen(from, to, 1)).unwrap();
        assert!(Manifest::decode(&b, &l).is_err(), "{to}");
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// What is left out when it has its default, and what comes back when it does not.
#[test]
fn codecs_with_several_inputs() {
    let d = [7u8; 32];
    let mut input = Input {
        node: NodeRef { id: 1, generation: 2 },
        span: Span { source: 1, offset: 0, length: 4 },
        fixed: Fixed::Digest(&d),
        state: pparse_cbor::Value::Null,
        live: false,
        save: false,
        windows: vec![],
        replies: vec![],
        ends: vec![SourceEnd { source: 1, end: EndState::Unknown }],
        budget: Budget { substeps: 1, ops: 2, bytes: 3 },
        inputs: vec![],
    };
    let mut sizes = vec![];
    for inputs in [vec![], vec![Span { source: 2, offset: 5, length: 6 }, Span { source: 3, offset: 0, length: 1 }]] {
        input.inputs = inputs;
        let mut b = Vec::new();
        input.encode(&mut b);
        assert_eq!(Input::decode(&b, &Limits::default()).unwrap(), input);
        sizes.push(b[0]);
    }
    assert_eq!(sizes, [0xaa, 0xab]);
}
