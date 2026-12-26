//! Drives a plugin through the exported C table, as a native host would.
#![allow(unsafe_code)]

use pparse_sdk::cbor::{Limits, Value, encode_value};
use pparse_sdk::glue::TableV1;
use pparse_sdk::msg::*;
use pparse_sdk::{Plugin, export_plugin};

struct Echo {
    fixed_len: usize,
}

impl Plugin for Echo {
    fn manifest() -> Manifest<'static> {
        pparse_plugin_example_manifest()
    }
    fn new() -> Self {
        Echo { fixed_len: 0 }
    }
    fn fixed(&mut self, value: &Value<'_>) -> Result<(), StepError<'static>> {
        match value {
            Value::Bytes(b) => {
                self.fixed_len = b.len();
                Ok(())
            }
            _ => Err(StepError { code: ErrorCode::Malformed, message: "fixed state must be bytes" }),
        }
    }
    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        Output { live: false, state: Value::Int(self.fixed_len as i128), ops: vec![], requests: vec![], status: Status::Done(input.span.length) }
    }
}

fn pparse_plugin_example_manifest() -> Manifest<'static> {
    Manifest {
        id: "echo",
        version: "1",
        kind: Kind::Native,
        abi_version: 1,
        architecture: None,
        roles: vec![Role::Parser],
        identification: Identification {
            extensions: vec![],
            magic: vec![],
            rank: Rank::Extension,
            supersedes: vec![],
            load_policy: LoadPolicy::Identify,
            claims: vec![],
            container: None,
            ..Default::default()
        },
        profiles: vec![],
        unipath_drivers: vec![],
        value_layout_cddl: None,
        runtime_requirements: vec![],
        inputs: 1,
        takes: vec![],
    }
}

export_plugin!(pparse_plugin_v1_echo, Echo);

unsafe extern "C" {
    fn pparse_plugin_v1_echo() -> *const TableV1;
}

fn input(fixed: Fixed<'_>) -> Vec<u8> {
    let i = Input {
        node: NodeRef { id: 1, generation: 0 },
        span: Span { source: 1, offset: 0, length: 8 },
        fixed,
        state: Value::Null,
        live: false,
        save: false,
        windows: vec![],
        replies: vec![],
        ends: vec![SourceEnd { source: 1, end: EndState::Final(8) }],
        budget: Budget { substeps: 1, ops: 1, bytes: 8 },
        inputs: Vec::new(),
    };
    let mut b = Vec::new();
    i.encode(&mut b);
    b
}

fn digest_of(v: &Value) -> [u8; 32] {
    let mut b = Vec::new();
    encode_value(&mut b, v);
    pparse_digest::sha256(&b)
}

/// alloc + write + step through the table; returns the Output bytes.
fn run(t: &TableV1, ctx: u32, msg: &[u8]) -> Option<Vec<u8>> {
    let off = (t.alloc)(ctx, msg.len() as u32);
    assert_ne!(off, 0);
    let base = (t.arena_base)(ctx);
    unsafe { std::ptr::copy_nonoverlapping(msg.as_ptr(), base.add(off as usize), msg.len()) };
    let packed = (t.step)(ctx, off, msg.len() as u32);
    if packed == 0 {
        return None;
    }
    let base = (t.arena_base)(ctx); // the arena may have moved
    let (o, l) = ((packed >> 32) as usize, (packed & 0xffff_ffff) as usize);
    Some(unsafe { std::slice::from_raw_parts(base.add(o), l) }.to_vec())
}

#[test]
fn table_manifest_and_steps() {
    let t = unsafe { &*pparse_plugin_v1_echo() };
    assert_eq!(t.abi_version, 1);
    let ctx = (t.new_context)();
    assert_ne!(ctx, 0);

    let packed = (t.manifest)(ctx);
    let base = (t.arena_base)(ctx);
    let m = unsafe { std::slice::from_raw_parts(base.add((packed >> 32) as usize), (packed & 0xffff_ffff) as usize) };
    assert_eq!(Manifest::decode(m, &Limits::default()).unwrap().id, "echo");

    let fixed = Value::Bytes(b"schema!");
    let d = digest_of(&fixed);
    let out = run(t, ctx, &input(Fixed::Full { digest: &d, value: fixed.clone() })).unwrap();
    let o = Output::decode(&out, &Limits::default()).unwrap();
    assert_eq!(o.status, Status::Done(8));
    assert_eq!(o.state, Value::Int(7)); // the plugin saw the fixed state

    // Later steps name it by digest; the fixed state survives the arena reset.
    let out = run(t, ctx, &input(Fixed::Digest(&d))).unwrap();
    assert_eq!(Output::decode(&out, &Limits::default()).unwrap().status, Status::Done(8));

    // A different digest fails the step with `internal`.
    let out = run(t, ctx, &input(Fixed::Digest(&[9; 32]))).unwrap();
    match Output::decode(&out, &Limits::default()).unwrap().status {
        Status::Failed(e) => assert_eq!(e.code, ErrorCode::Internal),
        s => panic!("{s:?}"),
    }

    // Garbage input is a failure (0), not a crash.
    assert!(run(t, ctx, b"\xff\xff").is_none());
    (t.free_context)(ctx);
}

#[test]
fn bad_fixed_state_and_digest() {
    let t = unsafe { &*pparse_plugin_v1_echo() };
    let ctx = (t.new_context)();
    // Digest that does not match the value.
    let out = run(t, ctx, &input(Fixed::Full { digest: &[1; 32], value: Value::Bytes(b"x") })).unwrap();
    assert!(matches!(Output::decode(&out, &Limits::default()).unwrap().status, Status::Failed(_)));
    // The plugin rejects a fixed state of the wrong type.
    let v = Value::Int(3);
    let d = digest_of(&v);
    let out = run(t, ctx, &input(Fixed::Full { digest: &d, value: v })).unwrap();
    match Output::decode(&out, &Limits::default()).unwrap().status {
        Status::Failed(e) => assert_eq!(e.code, ErrorCode::Malformed),
        s => panic!("{s:?}"),
    }
    (t.free_context)(ctx);
}

#[test]
fn contexts_are_independent() {
    let t = unsafe { &*pparse_plugin_v1_echo() };
    let (a, b) = ((t.new_context)(), (t.new_context)());
    assert_ne!(a, b);
    let fixed = Value::Bytes(b"abc");
    let d = digest_of(&fixed);
    run(t, a, &input(Fixed::Full { digest: &d, value: fixed })).unwrap();
    // b never received the fixed state.
    let out = run(t, b, &input(Fixed::Digest(&d))).unwrap();
    assert!(matches!(Output::decode(&out, &Limits::default()).unwrap().status, Status::Failed(_)));
    (t.free_context)(a);
    (t.free_context)(b);
}
