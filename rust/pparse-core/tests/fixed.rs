//! Fixed state (plan 4.4) with the real plugin SDK: contexts from `pparse_sdk::Context` run
//! under the driver, so digest checking is the SDK's own.

use pparse_cbor::{Limits, Value};
use pparse_core::*;
use pparse_msg::{
    Budget, ErrorCode, Fixed, FixedSource, Identification, Input, Kind, LoadPolicy, Manifest, NodeTarget, Op, Output, Profile, Rank, Request, Role,
    SourceEnd, Span, Status, StepError,
};
use pparse_sdk::Plugin;
use std::rc::Rc;
use std::result::Result;

/// A plugin generic over a "schema": its fixed state. Every node records the schema it was
/// given as a `schema` child; the state says whether to also request three children.
struct Schema {
    schema: Vec<u8>,
}

impl Plugin for Schema {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "schema",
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
    fn new() -> Self {
        Schema { schema: Vec::new() }
    }
    fn fixed(&mut self, value: &Value<'_>) -> Result<(), StepError<'static>> {
        self.schema = match value {
            Value::Text(s) => s.as_bytes().to_vec(),
            Value::Bytes(b) => b.to_vec(),
            Value::Null => Vec::new(),
            _ => return Err(StepError { code: ErrorCode::Malformed, message: "unexpected schema" }),
        };
        Ok(())
    }
    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        let ops = vec![Op::Add { local: 0, parent: NodeTarget::SelfNode, kind: "schema", span: None, value: Value::Bytes(&self.schema) }];
        let mut requests = Vec::new();
        if input.state == Value::Int(1) {
            let mk = |id: u64, fixed: FixedSource<'a>| Request::Child {
                id,
                parser: "schema",
                fixed,
                init_state: Value::Int(0),
                span: Span { source: 1, offset: id * 10, length: 5 },
                required: true,
                want_value: false,
                kind: None,
            };
            requests.push(mk(1, FixedSource::Inherit));
            requests.push(mk(2, FixedSource::Value(Value::Text("B"))));
            requests.push(mk(3, FixedSource::Span(Span { source: 1, offset: 4, length: 3 })));
        }
        if input.state == Value::Int(2) {
            // A profile by its name, one with a fixed state besides, and a name that nothing has.
            for (id, parser, fixed) in [(1, "painted", FixedSource::Empty), (2, "painted", FixedSource::Inherit), (3, "other", FixedSource::Empty)] {
                let span = Span { source: 1, offset: id * 10, length: 5 };
                requests.push(Request::Child { id, parser, fixed, init_state: Value::Int(0), span, required: id == 1, want_value: false, kind: None });
            }
        }
        Output { live: false, state: Value::Int(0), ops, requests, status: Status::Done(input.span.length) }
    }
}

/// A native context over the SDK, as a loader would drive it.
struct Sdk {
    ctx: pparse_sdk::Context<Schema>,
    /// Corrupt the digest of every step after the first.
    corrupt: bool,
    calls: usize,
}

impl Context for Sdk {
    fn step(&mut self, input: &[u8]) -> Result<Vec<u8>, Trap> {
        self.calls += 1;
        let mut bytes = input.to_vec();
        if self.corrupt && self.calls > 1 {
            let i = Input::decode(input, &Limits::DEFAULT).unwrap();
            let Fixed::Digest(d) = &i.fixed else { panic!("later steps carry only the digest") };
            let mut wrong = d.to_vec();
            wrong[0] ^= 1;
            let j = Input { fixed: Fixed::Digest(&wrong), ..i.clone() };
            bytes.clear();
            j.encode(&mut bytes);
        }
        let off = self.ctx.alloc(bytes.len() as u32);
        if off == 0 {
            return Err(Trap);
        }
        self.ctx.input_mut(off, bytes.len() as u32).ok_or(Trap)?.copy_from_slice(&bytes);
        let packed = self.ctx.step(off, bytes.len() as u32);
        if packed == 0 {
            return Err(Trap);
        }
        let (o, l) = ((packed >> 32) as u32, (packed & 0xffff_ffff) as u32);
        self.ctx.arena().slice(o, l).map(|s| s.to_vec()).ok_or(Trap)
    }
}

#[derive(Clone, Copy, Default)]
struct SdkPlugins {
    corrupt: bool,
}

impl Plugins for SdkPlugins {
    fn version(&self, parser: &str) -> Option<String> {
        (parser == "schema").then(|| "1".into())
    }
    fn scanner(&self) -> Option<Rc<Scanner>> {
        let mut m = Schema::manifest();
        m.profiles = vec![Profile { name: "painted", identification: Identification::default(), fixed: Value::Text("C"), bundle_file: None }];
        let mut t = Scanner::new();
        t.add_manifest(&m);
        Some(Rc::new(t))
    }
    fn context(&mut self, parser: &str) -> Option<Box<dyn Context>> {
        (parser == "schema").then(|| Box::new(Sdk { ctx: pparse_sdk::Context::new(), corrupt: self.corrupt, calls: 0 }) as Box<dyn Context>)
    }
}

struct Mem(Vec<u8>);

impl Sources for Mem {
    fn read(&mut self, r: Extent) -> Option<Vec<u8>> {
        let (s, e) = (r.offset as usize, (r.offset + r.length) as usize);
        (r.source == 1 && e <= self.0.len()).then(|| self.0[s..e].to_vec())
    }
}

const DOC: [u8; 100] = {
    let mut d = [0u8; 100];
    let mut i = 0;
    while i < 100 {
        d[i] = i as u8;
        i += 1;
    }
    d
};

fn driver(plugins: SdkPlugins, config: Config) -> Driver<SdkPlugins, Mem, Unlimited> {
    let mut store = Store::new();
    store.source_add("file:///doc", SourceKind::File, EndState::Final(100));
    Driver::new(store, plugins, Mem(DOC.to_vec()), Unlimited, config)
}

fn root_span() -> Extent {
    Extent { source: 1, offset: 0, length: 100 }
}

/// The schema each node recorded, in tree order.
fn schemas(d: &Driver<SdkPlugins, Mem, Unlimited>, root: NodeRef) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    d.store
        .walk(root, |n, _| {
            let v = d.store.node(n).unwrap();
            if v.kind == "schema" {
                if let Value::Bytes(b) = v.value {
                    out.push(b.to_vec());
                }
            }
            true
        })
        .unwrap();
    out
}

#[test]
fn children_inherit_override_or_read_the_schema_from_the_data() {
    let mut d = driver(SdkPlugins::default(), Config::default());
    let root = d.add_root("schema", &Value::Text("A"), &Value::Int(1), root_span()).unwrap();
    assert_eq!(d.load(root).unwrap(), RunState::Done);
    // root, then its three children in request order: inherit, override, schema read from bytes 4..7.
    assert_eq!(schemas(&d, root), [b"A".to_vec(), b"A".to_vec(), b"B".to_vec(), vec![4, 5, 6]]);
    // Each fixed state is stored once, by digest; the inherited one is the root's.
    let kids: Vec<_> = d.store.children(root).unwrap().filter(|k| d.store.node(*k).unwrap().kind != "schema").collect();
    let ids: Vec<_> = kids.iter().map(|k| d.store.node(*k).unwrap().parser.fixed).collect();
    assert_eq!(ids[0], d.store.node(root).unwrap().parser.fixed);
    assert_ne!(ids[1], ids[0]);
    assert_eq!(d.store.fixed_states().count(), 3, "A, B and the span's bytes");
}

#[test]
fn fresh_and_reused_contexts_give_identical_stores() {
    let run = |reuse| {
        let mut d = driver(SdkPlugins::default(), Config { reuse_contexts: reuse, ..Config::default() });
        let root = d.add_root("schema", &Value::Text("A"), &Value::Int(1), root_span()).unwrap();
        assert_eq!(d.load(root).unwrap(), RunState::Done);
        d.store.dump()
    };
    assert_eq!(run(true), run(false));
}

#[test]
fn a_step_whose_digest_does_not_match_is_refused_by_the_plugin() {
    // Every step after the first on a context carries a wrong digest; the SDK refuses it and the
    // node fails with `internal`, committing nothing of that step.
    let mut d = driver(SdkPlugins { corrupt: true }, Config::default());
    // A node that needs two steps on one context: the root, then a retry is not needed; make the
    // root wait once so its second step carries only the digest.
    let root = d.add_root("schema", &Value::Text("A"), &Value::Int(1), root_span()).unwrap();
    let first = d.load(root).unwrap();
    // The root's single step carries the full state and succeeds; its first child reuses the
    // context (same digest) and so gets the corrupted digest.
    assert_eq!(first, RunState::Done);
    let kids: Vec<_> = d.store.children(root).unwrap().filter(|k| d.store.node(*k).unwrap().kind != "schema").collect();
    assert_eq!(d.run_state(kids[0]), RunState::Failed, "inherited fixed state: same context, wrong digest");
    let errs = d.store.errors(kids[0]).unwrap();
    assert_eq!(errs[0].1.code, "internal");
    assert!(errs[0].1.message.contains("digest"));
    assert_eq!(d.store.children(kids[0]).unwrap().count(), 0, "nothing of the refused step was committed");
    // The children with other fixed states run on fresh contexts and are fine.
    assert_eq!(d.run_state(kids[1]), RunState::Done);
    assert_eq!(d.run_state(kids[2]), RunState::Done);
}

#[test]
fn a_full_delivery_with_the_wrong_digest_is_refused() {
    let mut ctx = pparse_sdk::Context::<Schema>::new();
    let mut bytes = Vec::new();
    let wrong = [9u8; 32];
    Input {
        node: NodeRef { id: 1, generation: 0 },
        span: Span { source: 1, offset: 0, length: 4 },
        fixed: Fixed::Full { digest: &wrong, value: Value::Text("A") },
        state: Value::Null,
        live: false,
        save: false,
        windows: vec![],
        replies: vec![],
        ends: vec![SourceEnd { source: 1, end: pparse_msg::EndState::Final(4) }],
        budget: Budget { substeps: 1, ops: 1, bytes: 1 },
        inputs: Vec::new(),
    }
    .encode(&mut bytes);
    let off = ctx.alloc(bytes.len() as u32);
    ctx.input_mut(off, bytes.len() as u32).unwrap().copy_from_slice(&bytes);
    let packed = ctx.step(off, bytes.len() as u32);
    let out = ctx.arena().slice((packed >> 32) as u32, (packed & 0xffff_ffff) as u32).unwrap().to_vec();
    let out = Output::decode(&out, &Limits::DEFAULT).unwrap();
    assert!(matches!(out.status, Status::Failed(StepError { code: ErrorCode::Internal, .. })));
}

#[test]
fn an_import_with_a_fixed_row_that_does_not_match_its_digest_is_rejected() {
    let mut d = driver(SdkPlugins::default(), Config::default());
    let root = d.add_root("schema", &Value::Text("A"), &Value::Int(1), root_span()).unwrap();
    d.load(root).unwrap();
    let good = d.store.dump();
    assert!(Store::import(&good).is_ok());
    // The fixed row is ["fixed", [digest, "A"]]: find the digest directly followed by the text
    // "A" (61 41) and change the text behind its digest.
    let mut bad = good.clone();
    let digest = fixed_digest(&Value::Text("A"));
    let at = (0..bad.len() - 34)
        .find(|&p| bad[p..p + 32] == digest && bad[p + 32..p + 34] == [0x61, 0x41])
        .expect("fixed row");
    bad[at + 33] = b'Z';
    assert_eq!(Store::import(&bad).err(), Some(Error::Dump));
}

#[test]
fn the_host_caps_the_size_of_fixed_state() {
    let cfg = Config { max_fixed_bytes: 8, ..Config::default() };
    let mut d = driver(SdkPlugins::default(), cfg);
    assert_eq!(
        d.add_root("schema", &Value::Bytes(&[0; 20]), &Value::Int(0), root_span()),
        Err(DriverError::FixedTooLarge)
    );
    // The root's fixed state fits; its `["value", ..]` child state does not.
    let root = d.add_root("schema", &Value::Text("A"), &Value::Int(1), root_span()).unwrap();
    d.load(root).unwrap();
    let kids: Vec<_> = d.store.children(root).unwrap().filter(|k| d.store.node(*k).unwrap().kind != "schema").collect();
    // "B" and the 3-byte span are under the cap of 8: all fine. Now a span over the cap fails the step.
    assert!(kids.iter().all(|k| d.run_state(*k) == RunState::Done));

    struct Big;
    impl Plugins for Big {
        fn version(&self, _: &str) -> Option<String> {
            Some("1".into())
        }
        fn context(&mut self, _: &str) -> Option<Box<dyn Context>> {
            struct C;
            impl Context for C {
                fn step(&mut self, _: &[u8]) -> Result<Vec<u8>, Trap> {
                    let o = Output {
                        live: false,
                        state: Value::Null,
                        ops: vec![],
                        requests: vec![Request::Child {
                            id: 1,
                            parser: "p",
                            fixed: FixedSource::Span(Span { source: 1, offset: 0, length: 50 }),
                            init_state: Value::Null,
                            span: Span { source: 1, offset: 0, length: 1 },
                            required: true,
                            want_value: false,
                            kind: None,
                        }],
                        status: Status::Done(0),
                    };
                    let mut b = Vec::new();
                    o.encode(&mut b);
                    Ok(b)
                }
            }
            Some(Box::new(C))
        }
    }
    let mut store = Store::new();
    store.source_add("file:///doc", SourceKind::File, EndState::Final(100));
    let mut d = Driver::new(store, Big, Mem(DOC.to_vec()), Unlimited, cfg);
    let root = d.add_root("p", &Value::Null, &Value::Null, root_span()).unwrap();
    assert_eq!(d.load(root).unwrap(), RunState::Failed);
    assert_eq!(d.store.errors(root).unwrap()[0].1.code, "limit");
    assert_eq!(d.store.node_count(), 1, "the oversized child was not created");
}

#[test]
fn a_child_can_name_a_profile() {
    let mut d = driver(SdkPlugins::default(), Config::default());
    let root = d.add_root("schema", &Value::Text("A"), &Value::Int(2), root_span()).unwrap();
    assert_eq!(d.load(root).unwrap(), RunState::Done);
    assert_eq!(schemas(&d, root), [b"A".to_vec(), b"C".to_vec()]);
    let child = d.store.children(root).unwrap().find(|c| d.store.node(*c).unwrap().kind != "schema").unwrap();
    assert_eq!(d.store.node(child).unwrap().parser.id, "schema");
}
