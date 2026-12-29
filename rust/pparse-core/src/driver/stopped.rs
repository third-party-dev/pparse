//! A parse that stops because its file is not all there yet, and goes on later, also in another process
//! (spec/store-dump.md, "A parse that has stopped"). The twin of the Python host's `stopped.py`.
//!
//! Nothing is guessed when bytes are missing: the answer that needed them is thrown away, and the whole parse stops where
//! it is, with its stack. So a parse that went on gives the same nodes, in the same order, as one that never stopped.

use super::*;
use alloc::collections::btree_map::Entry;

/// A file of at most this many bytes is compared whole.
const WHOLE: u64 = 1 << 20;
/// Of a larger one, this many stretches of this many bytes, evenly spread, the first and the last bytes among them.
const STRETCHES: u64 = 16;
const STRETCH: u64 = 1 << 16;

const DAMAGED: &str = "the dump is damaged";

type Res<T> = core::result::Result<T, String>;

fn damaged<T>() -> Res<T> {
    Err(String::from(DAMAGED))
}

/// What of the first `length` bytes of a file is compared, as offsets and lengths.
pub fn stretches(length: u64) -> Vec<(u64, u64)> {
    if length <= WHOLE {
        return Vec::from([(0, length)]);
    }
    (0..STRETCHES).map(|i| ((u128::from(i) * u128::from(length - STRETCH) / u128::from(STRETCHES - 1)) as u64, STRETCH)).collect()
}

fn list<'v, 'a>(v: &'v Value<'a>) -> Res<&'v [Value<'a>]> {
    if let Value::List(l) = v { Ok(l) } else { damaged() }
}

fn fixed_list<'v, 'a, const N: usize>(v: &'v Value<'a>) -> Res<&'v [Value<'a>; N]> {
    list(v)?.try_into().or_else(|_| damaged())
}

fn uint(v: &Value) -> Res<u64> {
    if let Value::Int(i) = v { u64::try_from(*i).or_else(|_| damaged()) } else { damaged() }
}

fn boolean(v: &Value) -> Res<bool> {
    if let Value::Bool(b) = v { Ok(*b) } else { damaged() }
}

fn text<'a>(v: &Value<'a>) -> Res<&'a str> {
    if let Value::Text(t) = v { Ok(t) } else { damaged() }
}

fn ref_v(r: NodeRef) -> Value<'static> {
    Value::NodeRef { id: r.id, generation: r.generation }
}

fn u(n: u64) -> Value<'static> {
    Value::Int(n.into())
}

fn current(store: &Store, v: &Value) -> Res<NodeRef> {
    let Value::NodeRef { id, generation } = v else { return damaged() };
    let r = NodeRef { id: *id, generation: *generation };
    if store.is_current(r) { Ok(r) } else { damaged() }
}

/// How the parse was made that a store has stopped.
pub struct Settings {
    pub root: NodeRef,
    pub order: Order,
    pub depth: Option<usize>,
    pub substeps: u64,
}

/// A file of a parse that has stopped.
pub struct StoppedFile {
    pub source: u64,
    pub unipath: String,
    /// How long it will be, and how much of it was there.
    pub length: u64,
    pub there: u64,
    /// The SHA-256 of each of its [`stretches`].
    pub digests: Vec<Digest>,
}

fn row(store: &Store) -> Res<&[u8]> {
    store.stopped.as_deref().ok_or_else(|| String::from("the parse that the dump is of has not stopped: there is nothing to go on with"))
}

pub fn settings(store: &Store) -> Res<Settings> {
    let v = dec(row(store)?);
    let [root, order, depth, substeps] = fixed_list(&fixed_list::<9>(&v)?[0])?;
    Ok(Settings {
        root: current(store, root)?,
        order: match text(order)? {
            "breadth" => Order::Breadth,
            "depth" => Order::Depth,
            _ => return damaged(),
        },
        depth: if *depth == Value::Null { None } else { Some(usize::try_from(uint(depth)?).or_else(|_| damaged())?) },
        substeps: uint(substeps)?,
    })
}

/// The files of a parse that has stopped, that of the parse first.
pub fn files(store: &Store) -> Res<Vec<StoppedFile>> {
    let v = dec(row(store)?);
    let mut out: Vec<StoppedFile> = Vec::new();
    for f in list(&fixed_list::<9>(&v)?[2])? {
        let [source, there, digests] = fixed_list(f)?;
        let (source, there) = (uint(source)?, uint(there)?);
        let row = store.source(source).or_else(|_| damaged())?;
        let EndState::Final(length) = row.end else { return damaged() };
        if row.kind != SourceKind::File || there > length || out.iter().any(|f| f.source == source) {
            return damaged();
        }
        let digests = list(digests)?.iter().map(|d| if let Value::Bytes(b) = d { (*b).try_into().or_else(|_| damaged()) } else { damaged() }).collect::<Res<_>>()?;
        out.push(StoppedFile { source, unipath: row.unipath.clone(), length, there, digests });
    }
    if out.is_empty() || out.len() != store.sources().filter(|s| s.kind == SourceKind::File).count() {
        return damaged();
    }
    Ok(out)
}

impl<P: Plugins, S: Sources, L: Policy> Driver<P, S, L> {
    /// Whether the parse has stopped because bytes of a file are not there yet ([`Sources::missing`]).
    pub fn stopped(&self) -> bool {
        self.stopped.is_some()
    }

    /// Bytes of a file are about to be used: note if they are not there yet.
    pub(super) fn look(&mut self, r: Extent) {
        self.short |= self.sources.missing(r);
    }

    /// More of the file is there: answer what the parse stopped at, and go on. Whether it went on to its end; the rest of
    /// the tree is loaded by [`Driver::load_all`].
    pub fn go_on(&mut self) -> core::result::Result<bool, DriverError> {
        let Some(stack) = self.stopped.take() else { return Ok(true) };
        let Some(node) = stack.last().map(|f| f.node) else { return Ok(true) };
        let todo = core::mem::take(&mut self.runs.entry(node.id).or_default().unserved);
        for id in todo {
            let encoded = self.store.requests(node)?.into_iter().find(|(i, _)| *i == id).map(|(_, e)| e.to_vec());
            if let Some(Ok(req)) = encoded.as_deref().map(|e| Request::decode(e, &Limits::DEFAULT)) {
                self.serve(node, &req);
            }
        }
        if !self.runs.entry(node.id).or_default().unserved.is_empty() {
            self.stopped = Some(stack);
            return Ok(false);
        }
        self.drive(stack)?;
        Ok(self.stopped.is_none())
    }

    /// Put into the store what a new process needs to go on, so that a dump has it. `depth` is that of the load policy.
    pub fn freeze(&mut self, root: NodeRef, depth: Option<usize>) {
        if self.stopped.is_none() {
            return;
        }
        let live: Vec<u64> = self.runs.iter().filter(|(_, r)| matches!(r.session, Session::Live(_))).map(|(id, _)| *id).collect();
        for id in live {
            if let Ok(node) = self.store.node_ref(id) {
                self.save_session(node);
            }
        }
        let refs = |l: &mut dyn Iterator<Item = &NodeRef>| Value::List(l.map(|r| ref_v(*r)).collect());
        let node_v = |id: u64| self.store.node_ref(id).map_or(Value::Null, ref_v);
        let frames = self.stopped.iter().flatten().map(|f| {
            let after = match f.after {
                After::Again => "again",
                After::Park => "wait",
                After::Done => "done",
            };
            Value::List(Vec::from([ref_v(f.node), u(f.depth as u64), Value::Text(after), refs(&mut f.queue.iter())]))
        });
        let mut runs = Vec::new();
        // The encoded replies, which the records below are read from again.
        let replies: Vec<Vec<Option<Vec<u8>>>> = self.runs.values().map(|r| r.inbox.iter().map(Inbound::encoded).collect()).collect();
        for ((id, run), replies) in self.runs.iter().zip(&replies) {
            if !matches!(run.state, RunState::Active | RunState::Waiting) {
                continue;
            }
            let mut inbox: Vec<Value> = Vec::new();
            for (i, e) in run.inbox.iter().zip(replies) {
                let item = e.as_deref().map_or_else(|| Value::List(Vec::from([u(i.id()), Value::Null])), dec);
                if e.is_some() || inbox.last() != Some(&item) {
                    inbox.push(item);
                }
            }
            runs.push(Value::List(Vec::from([
                node_v(*id),
                Value::Bool(run.state == RunState::Waiting),
                Value::Bool(run.session == Session::Lost),
                Value::Bool(run.restarted),
                refs(&mut run.open.iter()),
                Value::List(inbox),
                Value::List(run.unserved.iter().map(|i| u(*i)).collect()),
                run.output.as_deref().map_or(Value::Null, Value::Bytes),
            ])));
        }
        let links = self.links.iter().map(|(id, k)| Value::List(Vec::from([node_v(*id), ref_v(k.parent), u(k.request), Value::Bool(k.want_value)])));
        let wait = |id: &u64, asker: &NodeRef, request: u64| Value::List(Vec::from([node_v(*id), ref_v(*asker), u(request)]));
        let mut waits: Vec<Value> = self.value_waiters.iter().flat_map(|(id, l)| l.iter().map(move |(asker, r)| wait(id, asker, *r))).collect();
        waits.extend(self.deref_waiters.iter().flat_map(|(id, l)| l.iter().map(move |(asker, r)| wait(id, asker, r.id))));

        let mut used: BTreeSet<String> = self.derived.values().map(|r| String::from(r.codec())).chain(self.maps.of.values().map(|m| m.key.0.clone())).collect();
        for r in self.store.alive_ids().filter_map(|id| self.store.node_ref(id).ok()) {
            used.extend(self.store.node(r).ok().map(|n| String::from(n.parser.id)));
            used.extend(self.store.thunk(r).ok().flatten().map(|t| String::from(t.parser.id)));
        }
        let used: Vec<(String, String)> = used.into_iter().filter_map(|p| self.plugins.version(&p).map(|v| (p, v))).collect();
        let plugins = used.iter().map(|(p, v)| Value::List(Vec::from([Value::Text(p), Value::Text(v)])));

        let mut found: Vec<(u64, u64, Vec<Digest>)> = Vec::new();
        for (source, end) in self.store.sources().filter(|s| s.kind == SourceKind::File).map(|s| (s.id, s.end)) {
            let EndState::Final(n) = end else { continue };
            let there = self.sources.there(source).unwrap_or(n);
            let digests = stretches(there).into_iter().map(|(offset, length)| sha256(&self.sources.read_up_to(Extent { source, offset, length }))).collect();
            found.push((source, there, digests));
        }
        let files = found.iter().map(|(s, n, d)| Value::List(Vec::from([u(*s), u(*n), Value::List(d.iter().map(|d| Value::Bytes(d)).collect())])));
        let span = |e: &Extent| Value::Span { source: e.source, offset: e.offset, length: e.length };
        let given = self.given.iter().map(|(k, v)| Value::List(Vec::from([Value::Text(k), Value::List(v.iter().map(span).collect())])));
        let order = match self.config.order {
            Order::Breadth => "breadth",
            Order::Depth => "depth",
        };
        let config = Vec::from([ref_v(root), Value::Text(order), depth.map_or(Value::Null, |d| u(d as u64)), u(self.config.budget.substeps)]);
        let row = enc(&Value::List(Vec::from([
            Value::List(config),
            Value::List(given.collect()),
            Value::List(files.collect()),
            Value::List(plugins.collect()),
            Value::List(frames.collect()),
            Value::List(runs),
            Value::List(links.collect()),
            Value::List(waits),
            refs(&mut self.ready.iter()),
        ])));
        self.store.stopped = Some(row);
    }

    /// Take from the store what [`Driver::freeze`] put there. The sources of its files are there already. The root of the
    /// parse is given back; [`Driver::go_on`] goes on.
    pub fn thaw(&mut self) -> Res<NodeRef> {
        let root = settings(&self.store)?.root;
        let row = self.store.stopped.take().unwrap_or_default();
        let v = dec(&row);
        let [_, given, _, plugins, frames, runs, links, waits, ready] = fixed_list(&v)?;
        for p in list(plugins)? {
            let [name, version] = fixed_list(p)?;
            let (name, version) = (text(name)?, text(version)?);
            match self.plugins.version(name) {
                None => return Err(alloc::format!("the parse was made with the plugin {name}, which is not here")),
                Some(here) if here != version => return Err(alloc::format!("the parse was made with the plugin {name} {version}, and here it is {here}")),
                _ => {}
            }
        }
        for g in list(given)? {
            let [name, spans] = fixed_list(g)?;
            let spans = list(spans)?.iter().map(|s| if let Value::Span { source, offset, length } = s { Ok(Extent { source: *source, offset: *offset, length: *length }) } else { damaged() });
            let spans = spans.collect::<Res<_>>()?;
            self.given.insert(text(name)?.into(), spans);
        }
        if !self.adopt_sources() {
            return damaged();
        }
        for r in list(runs)? {
            self.thaw_run(r)?;
        }
        let mut stack: Vec<Frame> = Vec::new();
        for f in list(frames)? {
            let [node, depth, after, queue] = fixed_list(f)?;
            let node = current(&self.store, node)?;
            if self.run_state(node) != RunState::Active || stack.iter().any(|s| s.node == node) {
                return damaged();
            }
            let queue = list(queue)?.iter().map(|n| current(&self.store, n)).collect::<Res<_>>()?;
            let after = match text(after)? {
                "again" => After::Again,
                "wait" => After::Park,
                "done" => After::Done,
                _ => return damaged(),
            };
            stack.push(Frame { node, depth: usize::try_from(uint(depth)?).or_else(|_| damaged())?, step_pending: false, queue, after });
        }
        let active = self.runs.values().filter(|r| r.state == RunState::Active).count();
        let Some(top) = stack.last_mut().filter(|_| true) else { return damaged() };
        let run = self.runs.entry(top.node.id).or_default();
        // It stopped at the one or at the other.
        if run.output.is_none() == run.unserved.is_empty() || stack.len() != active {
            return damaged();
        }
        if let Some(top) = stack.last_mut() {
            top.step_pending = self.runs.get(&top.node.id).is_some_and(|r| r.output.is_some());
        }
        for k in list(links)? {
            let [child, parent, request, want_value] = fixed_list(k)?;
            let link = Link { parent: current(&self.store, parent)?, request: uint(request)?, want_value: boolean(want_value)? };
            self.links.insert(current(&self.store, child)?.id, link);
        }
        for w in list(waits)? {
            let [target, asker, id] = fixed_list(w)?;
            let (target, asker, id) = (current(&self.store, target)?, current(&self.store, asker)?, uint(id)?);
            let encoded = self.request_row(asker, id)?;
            match Request::decode(&encoded, &Limits::DEFAULT) {
                Ok(Request::NodeValue { .. }) => self.value_waiters.entry(target.id).or_default().push((asker, id)),
                Ok(Request::Deref { id, node, path, op, load }) => {
                    self.deref_waiters.entry(target.id).or_default().push((asker, DerefOwned::new(id, node, &path, op, load)))
                }
                _ => return damaged(),
            }
        }
        self.ready = list(ready)?.iter().map(|n| current(&self.store, n)).collect::<Res<_>>()?;
        self.stopped = Some(stack);
        Ok(root)
    }

    fn request_row(&self, node: NodeRef, id: u64) -> Res<Vec<u8>> {
        let rows = self.store.requests(node).or_else(|_| damaged())?;
        rows.into_iter().find(|(i, _)| *i == id).map(|(_, e)| e.to_vec()).map_or_else(damaged, Ok)
    }

    fn thaw_run(&mut self, r: &Value) -> Res<()> {
        let [node, waiting, lost, restarted, open, inbox, unserved, output] = fixed_list(r)?;
        let node = current(&self.store, node)?;
        let run = Run {
            state: if boolean(waiting)? { RunState::Waiting } else { RunState::Active },
            session: if boolean(lost)? { Session::Lost } else { Session::Stored },
            restarted: boolean(restarted)?,
            open: list(open)?.iter().map(|n| current(&self.store, n)).collect::<Res<_>>()?,
            unserved: list(unserved)?.iter().map(uint).collect::<Res<_>>()?,
            output: match output {
                Value::Null => None,
                Value::Bytes(b) => Some(b.to_vec()),
                _ => return damaged(),
            },
            ..Run::default()
        };
        match self.runs.entry(node.id) {
            Entry::Vacant(e) => e.insert(run),
            Entry::Occupied(_) => return damaged(),
        };
        for i in list(inbox)? {
            let [id, result] = fixed_list(i)?;
            if *result != Value::Null {
                let bytes = enc(i);
                let reply = msg::Reply::decode(&bytes, &Limits::DEFAULT).or_else(|_| damaged())?;
                self.runs.entry(node.id).or_default().inbox.push(Inbound::Reply { id: reply.id, reply: OwnedReply::of(&reply.result) });
                continue;
            }
            // Windows are not in the dump: they are read again.
            let id = uint(id)?;
            let encoded = self.request_row(node, id)?;
            let Ok(Request::Bytes { ranges, .. }) = Request::decode(&encoded, &Limits::DEFAULT) else { return damaged() };
            self.short = false;
            if !self.serve_bytes(node, id, &ranges) || self.short {
                return damaged();
            }
        }
        Ok(())
    }
}

impl Inbound {
    /// The encoded reply; `None` for a window.
    fn encoded(&self) -> Option<Vec<u8>> {
        let Inbound::Reply { id, reply } = self else { return None };
        let mut out = Vec::new();
        msg::Reply { id: *id, result: reply.result() }.encode(&mut out);
        Some(out)
    }
}

impl OwnedReply {
    fn of(r: &msg::ReplyResult) -> Self {
        use msg::ReplyResult as R;
        let error = |e: &msg::StepError| (e.code, String::from(e.message));
        match r {
            R::Child { node, value, consumed } => OwnedReply::Child { node: *node, value: value.as_ref().map(enc), consumed: *consumed },
            R::Value(v) => OwnedReply::Value(enc(v)),
            R::Source(s) => OwnedReply::Source(*s),
            R::Derived { length, consumed, error: e } => OwnedReply::Derived { length: *length, consumed: *consumed, error: e.as_ref().map(error) },
            R::Skipped(n) => OwnedReply::Skipped(*n),
            R::Scan(n) => OwnedReply::Scan(*n),
            R::Digest(d) => OwnedReply::Digest(d.to_vec()),
            R::Deref(d) => {
                let mut out = Vec::new();
                d.encode(&mut out);
                OwnedReply::Deref(out)
            }
            R::Sweep { .. } | R::Judge(_) | R::Stats { .. } | R::Contents { .. } => {
                let mut out = Vec::new();
                msg::Reply { id: 0, result: r.clone() }.encode(&mut out);
                OwnedReply::Hunt(out)
            }
            R::Error(e) => OwnedReply::Error(e.code, String::from(e.message)),
        }
    }
}
