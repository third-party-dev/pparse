//! The scanner skeleton: identification from manifests with competing ranks, supersedes, probes,
//! profiles, and opening a match through the driver under its load policy.

use pparse_cbor::{Limits, Value};
use pparse_core::*;
use pparse_msg::{
    Budget, Extent, Identification, Input, Kind, LoadPolicy, Manifest, NodeTarget, Op, Output, Profile, Rank, Role, Status,
};

fn ident(extensions: &[&'static str], magic: Vec<(u64, &'static [u8])>, rank: Rank, supersedes: &[&'static str], load: LoadPolicy) -> Identification<'static> {
    Identification {
        extensions: extensions.to_vec(),
        magic,
        rank,
        supersedes: supersedes.to_vec(),
        load_policy: load,
        claims: vec![],
        container: None,
        ..Default::default()
    }
}

fn manifest(id: &'static str, identification: Identification<'static>, profiles: Vec<Profile<'static>>) -> Manifest<'static> {
    Manifest {
        id,
        version: "1",
        kind: Kind::Native,
        abi_version: 1,
        architecture: None,
        roles: vec![Role::Parser],
        identification,
        profiles,
        unipath_drivers: vec![],
        value_layout_cddl: None,
        runtime_requirements: vec![],
        inputs: 1,
        takes: vec![],
    }
}

/// Two fake manifests with competing ranks, plus a third that supersedes the first.
fn scanner() -> Scanner {
    let mut s = Scanner::new();
    // alpha: knows magic "ALPH" at 0, and the .dat extension.
    s.add_manifest(&manifest("alpha", ident(&[".dat"], vec![(0, b"ALPH")], Rank::Magic, &[], LoadPolicy::Identify), vec![]));
    // beta: name only.
    s.add_manifest(&manifest("beta", ident(&[".dat", ".BETA"], vec![], Rank::Extension, &[], LoadPolicy::Lazy), vec![]));
    // gamma: same magic, can confirm structure, replaces alpha.
    s.add_manifest(&manifest("gamma", ident(&[], vec![(0, b"ALPH")], Rank::Structure, &["alpha"], LoadPolicy::Depth(2)), vec![]));
    s
}

fn names(m: &[Match]) -> Vec<&str> {
    m.iter().map(|m| m.name.as_str()).collect()
}

fn sample<'a>(name: &'a str, head: &'a [u8]) -> Sample<'a> {
    Sample { name, head }
}

struct Verdicts(Vec<(&'static str, Option<bool>)>);

impl Prober for Verdicts {
    fn probe(&mut self, e: &Entry, _: &Sample) -> Option<bool> {
        self.0.iter().find(|(n, _)| *n == e.name).and_then(|(_, v)| *v)
    }
}

#[test]
fn equal_ranks_all_win() {
    let s = scanner();
    // Only the name matches: alpha and beta tie at extension confidence.
    let m = s.identify(&sample("a.dat", b"zzzz"), &mut NoProbe);
    assert_eq!(names(&m), ["alpha", "beta"]);
    assert!(m.iter().all(|m| m.confidence == Confidence::Extension));
    // Extensions ignore case and compound names work.
    assert_eq!(names(&s.identify(&sample("MODEL.Beta", b""), &mut NoProbe)), ["beta"]);
    assert!(s.identify(&sample("a.txt", b"ALP"), &mut NoProbe).is_empty());
}

#[test]
fn a_higher_rank_beats_a_name_and_supersedes_removes_the_replaced() {
    let s = scanner();
    // Magic: alpha and gamma reach magic confidence, beta only the name; gamma supersedes alpha.
    let m = s.identify(&sample("a.dat", b"ALPHxxxx"), &mut NoProbe);
    assert_eq!(names(&m), ["gamma"]);
    assert_eq!(m[0].confidence, Confidence::Magic);
    // The plain candidate list keeps everything, best first.
    let all = s.candidates(&sample("a.dat", b"ALPHxxxx"), &mut NoProbe);
    assert_eq!(names(&all), ["alpha", "gamma", "beta"]);
    // Magic without the right name still identifies.
    assert_eq!(names(&s.identify(&sample("noname", b"ALPH"), &mut NoProbe)), ["gamma"]);
}

#[test]
fn a_probe_raises_or_removes_a_structure_entry() {
    let s = scanner();
    let yes = s.identify(&sample("a.dat", b"ALPH"), &mut Verdicts(vec![("gamma", Some(true))]));
    assert_eq!(names(&yes), ["gamma"]);
    assert_eq!(yes[0].confidence, Confidence::Structure);
    // The probe rejects gamma: alpha is no longer superseded by a winner.
    let no = s.identify(&sample("a.dat", b"ALPH"), &mut Verdicts(vec![("gamma", Some(false))]));
    assert_eq!(names(&no), ["alpha"]);
    // Entries that are not rank structure are never probed.
    struct Panics;
    impl Prober for Panics {
        fn probe(&mut self, e: &Entry, _: &Sample) -> Option<bool> {
            assert_eq!(e.name, "gamma");
            None
        }
    }
    s.identify(&sample("a.dat", b"ALPH"), &mut Panics);
}

#[test]
fn a_rank_caps_what_a_hit_counts_for() {
    let mut s = Scanner::new();
    // Declares a signature but only claims extension-level knowledge.
    s.add_manifest(&manifest("modest", ident(&[], vec![(0, b"MODE")], Rank::Extension, &[], LoadPolicy::Identify), vec![]));
    s.add_manifest(&manifest("other", ident(&[".x"], vec![], Rank::Extension, &[], LoadPolicy::Identify), vec![]));
    let m = s.identify(&sample("f.x", b"MODE"), &mut NoProbe);
    assert_eq!(names(&m), ["modest", "other"]);
    assert!(m.iter().all(|m| m.confidence == Confidence::Extension));
}

#[test]
fn magic_at_an_offset_needs_the_sample_to_reach_it() {
    let mut s = Scanner::new();
    s.add_manifest(&manifest("tfl", ident(&[], vec![(4, b"TFL3"), (0, b"OLD!")], Rank::Magic, &[], LoadPolicy::Identify), vec![]));
    assert_eq!(s.sample_len(), 8);
    assert_eq!(names(&s.identify(&sample("m", b"\0\0\0\0TFL3"), &mut NoProbe)), ["tfl"]);
    // Any one signature is enough.
    assert_eq!(names(&s.identify(&sample("m", b"OLD!"), &mut NoProbe)), ["tfl"]);
    // A sample too short to reach the signature cannot match it.
    assert!(s.identify(&sample("m", b"\0\0\0\0TF"), &mut NoProbe).is_empty());
    assert_eq!(Scanner::new().sample_len(), 0);
}

#[test]
fn profiles_are_entries_with_their_own_identification_and_fixed_state() {
    let mut s = Scanner::new();
    let generic = ident(&[], vec![], Rank::Extension, &[], LoadPolicy::Identify);
    let profiles = vec![
        Profile { name: "tflite", fixed: Value::Text("schema-1"), bundle_file: None, identification: ident(&[".tflite"], vec![(4, b"TFL3")], Rank::Magic, &[], LoadPolicy::Depth(1)) },
        Profile { name: "onnx", fixed: Value::Null, bundle_file: Some("onnx.pb"), identification: ident(&[".onnx"], vec![], Rank::Extension, &[], LoadPolicy::Full) },
    ];
    s.add_manifest(&manifest("flatbuffers", generic, profiles));
    s.add_bundle_profile("flatbuffers", "mnn", "mnn.bfbs", &ident(&[".mnn"], vec![], Rank::Extension, &[], LoadPolicy::Lazy));

    let m = s.identify(&sample("m.tflite", b"\0\0\0\0TFL3"), &mut NoProbe);
    assert_eq!(names(&m), ["tflite"]);
    assert_eq!(m[0].plugin, "flatbuffers");
    assert_eq!(m[0].load_policy, LoadPolicy::Depth(1));
    let mut want = Vec::new();
    pparse_cbor::encode_value(&mut want, &Value::Text("schema-1"));
    assert_eq!(m[0].fixed, FixedChoice::Value(want));

    let o = s.identify(&sample("m.onnx", b""), &mut NoProbe);
    assert_eq!((names(&o), &o[0].fixed), (vec!["onnx"], &FixedChoice::BundleFile("onnx.pb".to_string())));
    let n = s.identify(&sample("m.mnn", b""), &mut NoProbe);
    assert_eq!((names(&n), &n[0].fixed), (vec!["mnn"], &FixedChoice::BundleFile("mnn.bfbs".to_string())));
    // The generic plugin has nothing to match on.
    assert!(s.identify(&sample("m.bin", b"TFL3"), &mut NoProbe).is_empty());
}

// ---------- opening a match through the driver ----------

/// A plugin "p" that adds a `fixed` node holding its fixed state, one `leaf` child on request
/// of the first step, and finishes.
struct Echo;

impl Context for Echo {
    fn step(&mut self, input: &[u8]) -> std::result::Result<Vec<u8>, Trap> {
        let i = Input::decode(input, &Limits::DEFAULT).map_err(|_| Trap)?;
        let fixed = match &i.fixed {
            pparse_msg::Fixed::Full { value, .. } => value.clone(),
            _ => Value::Null,
        };
        let out = Output {
            live: false,
            state: Value::Null,
            ops: vec![Op::Add { local: 0, parent: NodeTarget::SelfNode, kind: "fixed", span: None, value: fixed }],
            requests: vec![],
            status: Status::Done(i.span.length),
        };
        let mut b = Vec::new();
        out.encode(&mut b);
        Ok(b)
    }
}

struct Plugs;

impl Plugins for Plugs {
    fn version(&self, parser: &str) -> Option<String> {
        (parser == "p").then(|| "1".to_string())
    }
    fn context(&mut self, parser: &str) -> Option<Box<dyn Context>> {
        (parser == "p").then(|| Box::new(Echo) as Box<dyn Context>)
    }
}

fn driver() -> Driver<Plugs, NoSources, ScanPolicy> {
    let mut store = Store::new();
    store.source_add("file:///t", SourceKind::File, EndState::Final(10));
    Driver::new(store, Plugs, NoSources, ScanPolicy::default(), Config { budget: Budget { substeps: 100, ops: 100, bytes: 1 << 16 }, ..Config::default() })
}

fn open(load: LoadPolicy, fixed: FixedChoice) -> (Driver<Plugs, NoSources, ScanPolicy>, NodeRef, RunState) {
    let m = Match { name: "p".into(), plugin: "p".into(), confidence: Confidence::Magic, fixed, load_policy: load, supersedes: vec![] };
    let mut d = driver();
    let (root, state) = Scanner::new()
        .open(&mut d, &m, Extent { source: 1, offset: 0, length: 10 }, &mut |name| (name == "schema.bin").then(|| b"BYTES".to_vec()))
        .unwrap();
    (d, root, state)
}

fn child_values(d: &Driver<Plugs, NoSources, ScanPolicy>, root: NodeRef) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    d.store
        .walk(root, |n, _| {
            let v = d.store.node(n).unwrap();
            if v.kind == "fixed" {
                let mut b = Vec::new();
                pparse_cbor::encode_value(&mut b, &v.value);
                out.push(b);
            }
            true
        })
        .unwrap();
    out
}

#[test]
fn the_load_policy_decides_how_far_a_match_is_opened() {
    // identify and lazy: the root exists as a thunk and nothing ran.
    for policy in [LoadPolicy::Identify, LoadPolicy::Lazy] {
        let (d, root, state) = open(policy, FixedChoice::None);
        assert_eq!(state, RunState::Idle);
        assert!(child_values(&d, root).is_empty());
    }
    // depth and full run the root.
    for policy in [LoadPolicy::Depth(1), LoadPolicy::Full] {
        let (d, root, state) = open(policy, FixedChoice::None);
        assert_eq!(state, RunState::Done);
        assert_eq!(child_values(&d, root), [vec![0xf6]]);
    }
}

#[test]
fn the_fixed_state_comes_from_the_match() {
    let mut inline = Vec::new();
    pparse_cbor::encode_value(&mut inline, &Value::Text("inline"));
    let (d, root, _) = open(LoadPolicy::Full, FixedChoice::Value(inline.clone()));
    assert_eq!(child_values(&d, root), [inline]);

    // A bundle file is read by the host and becomes a byte string.
    let (d, root, _) = open(LoadPolicy::Full, FixedChoice::BundleFile("schema.bin".into()));
    let mut want = Vec::new();
    pparse_cbor::encode_value(&mut want, &Value::Bytes(b"BYTES"));
    assert_eq!(child_values(&d, root), [want]);

    // A file the host cannot supply stops the open instead of opening without its schema.
    let m = Match { name: "p".into(), plugin: "p".into(), confidence: Confidence::Magic, fixed: FixedChoice::BundleFile("missing".into()), load_policy: LoadPolicy::Full, supersedes: vec![] };
    let mut d = driver();
    assert!(Scanner::new().open(&mut d, &m, Extent { source: 1, offset: 0, length: 10 }, &mut |_| None).is_err());
}

#[test]
fn an_unknown_plugin_is_an_error() {
    let m = Match { name: "q".into(), plugin: "q".into(), confidence: Confidence::Magic, fixed: FixedChoice::None, load_policy: LoadPolicy::Full, supersedes: vec![] };
    let mut d = driver();
    assert!(matches!(Scanner::new().open(&mut d, &m, Extent { source: 1, offset: 0, length: 10 }, &mut |_| None), Err(DriverError::UnknownParser)));
}
