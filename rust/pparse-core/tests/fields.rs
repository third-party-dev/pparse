//! What the host makes of the answers to the fields step (spec/fields.md, spec/vectors/fields.json); the Python twin is test_fields.py.

use pparse_cbor::{Limits, Value, diag};
use pparse_core::{Config, Context, Driver, Extent, NoFields, NodeRef, PathOwned, Plugins, SourceKind, EndState, Sources, Store, Trap, Unlimited};
use pparse_msg::fields::Asked;
use pparse_msg::*;
use std::cell::RefCell;
use std::rc::Rc;

const LENGTH: u64 = 2 << 20;

#[derive(Clone)]
struct Scripted {
    outputs: Rc<RefCell<Vec<Option<Vec<u8>>>>>,
    /// The windows and the replies of each step.
    seen: Rc<RefCell<Vec<(Vec<(u64, u64, usize)>, Vec<Option<u64>>)>>>,
    has: bool,
}

impl Plugins for Scripted {
    fn version(&self, _: &str) -> Option<String> {
        Some("1".into())
    }
    fn context(&mut self, _: &str) -> Option<Box<dyn Context>> {
        Some(Box::new(self.clone()))
    }
    fn fields(&self, _: &str) -> bool {
        self.has
    }
}

impl Context for Scripted {
    fn step(&mut self, input: &[u8]) -> Result<Vec<u8>, Trap> {
        let i = Input::decode(input, &Limits::DEFAULT).unwrap();
        if i.state == Value::Text("parse") {
            let mut out = Vec::new();
            let span = Some(Span { source: 1, offset: 150, length: 20 });
            let value = value();
            let ops = vec![Op::Add { local: 0, parent: NodeTarget::SelfNode, kind: "entry", span, value: pparse_cbor::decode_value(&value, &Limits::DEFAULT).unwrap() }];
            Output { live: false, state: Value::Null, ops, requests: vec![], status: Status::Done(LENGTH) }.encode(&mut out);
            return Ok(out);
        }
        assert_eq!(i.span, Span { source: 1, offset: 100, length: LENGTH });
        assert!(!i.live && !i.save);
        if self.seen.borrow().is_empty() {
            let asked = Asked::read(&i.state).unwrap();
            assert_eq!((asked.depth, asked.kind, asked.span), (1, "entry", Some(Span { source: 1, offset: 150, length: 20 })));
            assert_eq!(pparse_cbor::decode_value(&value(), &Limits::DEFAULT).unwrap(), asked.value);
            assert!(matches!(i.fixed, Fixed::Full { .. }));
        }
        let found = i.replies.iter().map(|r| if let ReplyResult::Scan(o) = r.result { o } else { panic!() }).collect();
        self.seen.borrow_mut().push((i.windows.iter().map(|w| (w.request, w.range.offset, w.data.len())).collect(), found));
        let mut o = self.outputs.borrow_mut();
        let out = if o.len() > 1 { o.remove(0) } else { o[0].clone() };
        out.ok_or(Trap)
    }
}

fn value() -> Vec<u8> {
    diag::parse(r#"40003([["size", 5], ["list", [7, 40003([["a", "b"]])]], ["size", [1]]])"#).unwrap()
}

struct Bytes;

impl Sources for Bytes {
    fn read(&mut self, r: Extent) -> Option<Vec<u8>> {
        Some((r.offset..r.offset + r.length).map(|i| (i % 251) as u8).collect())
    }
}

/// The strings and nulls in a line of the file, keys left out.
fn line(s: &str) -> Vec<Option<String>> {
    let (mut out, mut c) = (Vec::new(), s.chars().peekable());
    while let Some(x) = c.next() {
        if x == 'n' {
            out.push(None);
            c.nth(2);
        } else if x == '"' {
            let mut t = String::new();
            loop {
                match c.next().unwrap() {
                    '"' => break,
                    '\\' => t.push(match c.next().unwrap() { 'n' => '\n', x => x }),
                    x => t.push(x),
                }
            }
            if c.peek() != Some(&':') {
                out.push(Some(t));
            }
        }
    }
    out
}

fn driver(outputs: Vec<Option<Vec<u8>>>, has: bool) -> (Driver<Scripted, Bytes, Unlimited>, NodeRef, Scripted) {
    let plugin = Scripted { outputs: Rc::new(RefCell::new(outputs)), seen: Default::default(), has };
    let mut store = Store::new();
    store.source_add("x", SourceKind::File, EndState::Final(100 + LENGTH));
    let mut d = Driver::new(store, plugin.clone(), Bytes, Unlimited, Config::default());
    let root = d.add_root("p", &Value::Null, &Value::Text("parse"), Extent { source: 1, offset: 100, length: LENGTH }).unwrap();
    (d, root, plugin)
}

fn ask(outputs: Vec<Option<Vec<u8>>>) -> (String, Scripted) {
    let (mut d, root, plugin) = driver(outputs, true);
    d.load(root).unwrap();
    let node = d.store.child_at(root, 0).unwrap().unwrap();
    let before = d.store.dump();
    let answer = match d.fields(node) {
        Err(e) => e.name().to_string(),
        Ok(all) => all.iter().map(|f| {
            let path = f.path.as_ref().map_or(Value::Null, |p| Value::List(p.iter().map(|s| match s {
                PathOwned::Key(k) => Value::Text(k),
                PathOwned::Item(i) => Value::Int((*i).into()),
            }).collect()));
            format!("{} {} {} {}", f.span.offset, f.span.length, diag::print(&Value::Text(&f.name)), diag::print(&path))
        }).collect::<Vec<_>>().join("\n"),
    };
    let after = d.store.dump();
    assert!(before == after, "a question leaves nothing in the store");
    (answer, plugin)
}

#[test]
fn vectors() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../spec/vectors/fields.json")).unwrap();
    let mut n = 0;
    for l in text.lines().filter(|l| l.starts_with('{')) {
        let mut parts = line(l);
        let answer = parts.pop().unwrap().unwrap();
        let name = parts.remove(0).unwrap();
        let hex = |s: String| (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect();
        let (got, plugin) = ask(parts.into_iter().map(|p| p.map(hex)).collect());
        assert!(got == answer, "{name}: {}", &got[..got.len().min(200)]);
        if name == "read" {
            assert_eq!(plugin.seen.borrow()[1], (vec![(1, 100, 4), (1, 99 + LENGTH, 1)], vec![Some(104)]));
        }
        n += 1;
    }
    assert_eq!(n, 43);
}

#[test]
fn who_is_not_asked() {
    let (mut d, root, plugin) = driver(vec![None], true);
    assert_eq!(d.fields(root), Err(NoFields::Unloaded));
    assert_eq!(d.fields(NodeRef { id: 9, generation: 0 }), Err(NoFields::Unsupported));
    let (mut d, root, _) = driver(vec![None], false);
    d.load(root).unwrap();
    assert_eq!(d.fields(root), Err(NoFields::Unsupported));
    assert!(plugin.seen.borrow().is_empty());
}
