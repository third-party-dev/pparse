//! The fields step: where the value of a node was read (spec/fields.md). Nothing of it goes into the store.

use super::*;
use pparse_msg::fields::{Asked, Field, MOST_FIELDS, at};

/// How many steps it may take, and how many bytes it may read and search in all of them.
pub const FIELDS_STEPS: usize = 16;
pub const FIELDS_BYTES: u64 = 1 << 20;
pub const FIELDS_SCAN: u64 = 256 << 20;

/// Some bytes, and what they gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldOwned {
    pub name: String,
    /// Where it is in the node's value; `None` for bytes that are in no value.
    pub path: Option<Vec<PathOwned>>,
    pub span: Extent,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathOwned {
    Key(String),
    Item(u64),
}

/// Why there are no fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoFields {
    /// No parser made the node, or its plugin does not say.
    Unsupported,
    Unloaded,
    /// The plugin cannot say.
    Unknown,
    Limit,
    Trap,
    /// The plugin broke a rule.
    Invalid,
}

impl NoFields {
    pub fn name(self) -> &'static str {
        match self {
            NoFields::Unsupported => "unsupported",
            NoFields::Unloaded => "unloaded",
            NoFields::Unknown => "unknown",
            NoFields::Limit => "limit",
            NoFields::Trap => "trap",
            NoFields::Invalid => "invalid",
        }
    }
}

fn inside(r: &Extent, space: &Extent) -> bool {
    r.source == space.source && r.offset >= space.offset && r.offset.checked_add(r.length).is_some_and(|end| end <= space.offset + space.length)
}

impl<P: Plugins, S: Sources, L: Policy> Driver<P, S, L> {
    /// The node whose parser made this one, and how far it is above it.
    pub fn owner(&self, node: NodeRef) -> Option<(NodeRef, u64)> {
        let (mut n, mut depth) = (node, 0);
        loop {
            if self.store.thunk(n).ok()?.is_some() {
                return Some((n, depth));
            }
            n = self.store.parent(n).ok()??;
            depth += 1;
        }
    }

    /// Where the value of a node was read.
    pub fn fields(&mut self, node: NodeRef) -> core::result::Result<Vec<FieldOwned>, NoFields> {
        let (owner, depth) = self.owner(node).ok_or(NoFields::Unsupported)?;
        let row = self.store.node(owner).map_err(|_| NoFields::Unsupported)?;
        let parser = String::from(row.parser.id);
        if !self.plugins.fields(&parser) {
            return Err(NoFields::Unsupported);
        }
        let space = row.span.ok_or(NoFields::Unsupported)?;
        let digest = row.parser.fixed;
        if !matches!(self.run_state(owner), RunState::Done | RunState::Failed) {
            return Err(NoFields::Unloaded);
        }
        let fixed = enc(&self.store.fixed_get(&digest).ok_or(NoFields::Unsupported)?);
        let mut ctx = self.plugins.probe_context(&parser).ok_or(NoFields::Unsupported)?;
        let n = self.store.node(node).map_err(|_| NoFields::Unsupported)?;
        let value = enc(&n.value);
        let mut state = enc(&Asked { depth, kind: n.kind, span: n.span, value: n.value, note: Vec::new() }.state());
        let end = match self.store.source(space.source).map(|s| s.end) {
            Ok(EndState::Final(n)) => msg::EndState::Final(n),
            Ok(EndState::Pending(n)) => msg::EndState::Pending(n),
            _ => msg::EndState::Unknown,
        };
        let mut windows: Vec<(u64, Extent, Vec<u8>)> = Vec::new();
        let mut found: Vec<(u64, Option<u64>)> = Vec::new();
        let (mut read, mut searched) = (0u64, 0u64);
        for step in 0..FIELDS_STEPS {
            let input = msg::Input {
                node: msg::NodeRef { id: 1, generation: 0 },
                span: space,
                fixed: if step == 0 { msg::Fixed::Full { digest: &digest, value: dec(&fixed) } } else { msg::Fixed::Digest(&digest) },
                state: dec(&state),
                live: false,
                save: false,
                windows: windows.iter().map(|(id, range, data)| msg::Window { request: *id, range: *range, data }).collect(),
                replies: found.iter().map(|(id, o)| msg::Reply { id: *id, result: msg::ReplyResult::Scan(*o) }).collect(),
                ends: alloc::vec![msg::SourceEnd { source: space.source, end }],
                budget: msg::Budget { substeps: u64::MAX, ops: 1 << 20, bytes: 1 << 24 },
                inputs: Vec::new(),
            };
            let mut data = Vec::new();
            input.encode(&mut data);
            let reply = ctx.step(&data).map_err(|_| NoFields::Trap)?;
            let out = msg::Output::decode(&reply, &Limits::DEFAULT).map_err(|_| NoFields::Invalid)?;
            if out.live || !out.ops.is_empty() {
                return Err(NoFields::Invalid);
            }
            match out.status {
                Status::Done(_) if out.requests.is_empty() => return checked(&out.state, &dec(&value), &space),
                Status::Wait => {}
                _ => return Err(NoFields::Invalid),
            }
            (windows, found) = (Vec::new(), Vec::new());
            // All are looked at before one is served.
            for r in &out.requests {
                let (ranges, sum, most) = match r {
                    Request::Bytes { ranges, .. } => (&ranges[..], &mut read, FIELDS_BYTES),
                    Request::Scan { range, .. } => (core::slice::from_ref(range), &mut searched, FIELDS_SCAN),
                    _ => return Err(NoFields::Invalid),
                };
                for r in ranges {
                    if !inside(r, &space) {
                        return Err(NoFields::Invalid);
                    }
                    *sum = sum.saturating_add(r.length);
                    if *sum > most {
                        return Err(NoFields::Limit);
                    }
                }
            }
            for r in &out.requests {
                match r {
                    Request::Bytes { id, ranges } => {
                        for r in ranges {
                            let data = self.read_range(*r);
                            windows.push((*id, *r, data));
                        }
                    }
                    Request::Scan { id, pattern, range } => {
                        let at = self.scan(pattern, *range);
                        found.push((*id, at));
                    }
                    _ => {}
                }
            }
            state = enc(&out.state);
        }
        Err(NoFields::Limit)
    }
}

/// What the plugin answered, if it fits the node.
fn checked(answer: &Value, value: &Value, space: &Extent) -> core::result::Result<Vec<FieldOwned>, NoFields> {
    let items = match answer {
        Value::Null => return Err(NoFields::Unknown),
        Value::List(items) => items,
        _ => return Err(NoFields::Invalid),
    };
    if items.len() > MOST_FIELDS {
        return Err(NoFields::Limit);
    }
    let one = |v: &Value| {
        let f = Field::read(v)?;
        let good = inside(&f.span, space) && f.path.as_ref().is_none_or(|p| at(value, p).is_some());
        let path = |p: Vec<Value>| p.iter().map(|s| match s {
            Value::Int(i) => PathOwned::Item(*i as u64),
            Value::Text(t) => PathOwned::Key(String::from(*t)),
            _ => PathOwned::Item(0),
        }).collect();
        good.then(|| FieldOwned { name: String::from(f.name), path: f.path.map(path), span: f.span })
    };
    items.iter().map(one).collect::<Option<_>>().ok_or(NoFields::Invalid)
}
