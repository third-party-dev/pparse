//! `deref`: reading a committed tree for a plugin or for the host (spec/step-contract.md,
//! "Reading trees"; host-semantics rules 30 to 40 and 43).
//!
//! The walk reads rows only. When a path reaches an unloaded node and `load` is set, the walk
//! reports the node and the caller loads it (as a required child of the asker) and walks again.

use super::*;
use alloc::rc::Rc;
use msg::{DerefItem, DerefOp, DerefResult, PathStep};

/// The resolved view of one object (rule 35): the members a reader sees.
struct ObjectView {
    stamp: Stamp,
    /// Member and value node of each visible member, in document order.
    members: Vec<(NodeRef, NodeRef)>,
    /// Positions in `members`, by encoded key.
    by_key: Vec<u32>,
}

/// What a view was made from. `added` only counts while the object can still get members.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    node: NodeRef,
    children: usize,
    reshaped: u64,
    added: Option<usize>,
}

/// The views of the large objects read last, so paging and lookups do not build them again.
#[derive(Default)]
pub struct Views {
    objects: BTreeMap<u64, Rc<ObjectView>>,
    /// The nodes hidden by a `supersedes` overlay, and the `Store::reshaped` they were taken at.
    hidden: Option<(u64, Rc<BTreeSet<NodeRef>>)>,
}

/// Objects with fewer children than this are looked at afresh.
const VIEW_MIN: usize = 32;
/// At most this many views are kept.
const VIEWS: usize = 16;

/// An encoded `deref` reply is at most this long (a constant of the contract).
const REPLY_CAP: usize = 1 << 20;

#[derive(Clone, Debug)]
enum Step {
    Key(String),
    Index(u64),
    Up,
}

/// A deref request kept while it waits for a node to load.
#[derive(Clone, Debug)]
pub struct DerefOwned {
    pub id: u64,
    root: NodeRef,
    path: Vec<Step>,
    op: DerefOp,
    pub load: bool,
}

impl DerefOwned {
    pub(super) fn new(id: u64, root: NodeRef, path: &[PathStep], op: DerefOp, load: bool) -> Self {
        let path = path
            .iter()
            .map(|s| match s {
                PathStep::Key(k) => Step::Key(String::from(*k)),
                PathStep::Index(i) => Step::Index(*i),
                PathStep::Up => Step::Up,
            })
            .collect();
        DerefOwned { id, root, path, op, load }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Role {
    Object,
    Member,
    Array,
    Leaf,
}

/// What was parsed from a node.
enum Content {
    At(NodeRef),
    /// This node has to load first.
    Unloaded(NodeRef),
    None,
}

enum Walk {
    Reply(OwnedReply),
    Load(NodeRef),
}

fn error(code: ErrorCode, message: &str) -> Walk {
    Walk::Reply(OwnedReply::Error(code, String::from(message)))
}

fn answer(r: DerefResult) -> Walk {
    let mut out = Vec::new();
    r.encode(&mut out);
    if out.len() > REPLY_CAP {
        return error(ErrorCode::Limit, "deref reply over 1 MiB: ask for a smaller slice");
    }
    Walk::Reply(OwnedReply::Deref(out))
}

impl<P: Plugins, S: Sources, L: Policy> Driver<P, S, L> {
    pub(super) fn role(&self, n: NodeRef) -> Role {
        match self.store.kind_of(n) {
            Ok("object") => Role::Object,
            Ok("member") => Role::Member,
            Ok("array") => Role::Array,
            _ => Role::Leaf,
        }
    }

    /// The node a member stands for is its value child; every other node stands for itself.
    pub(super) fn value_node(&self, n: NodeRef) -> Option<NodeRef> {
        if self.role(n) == Role::Member { self.store.children(n).ok()?.next() } else { Some(n) }
    }

    fn top(&self, mut n: NodeRef) -> NodeRef {
        while let Ok(Some(p)) = self.store.parent(n) {
            n = p;
        }
        n
    }

    /// May a path that started at `root` for `asker` be at `n`? (rule 31)
    fn in_scope(&self, n: NodeRef, root: NodeRef, asker: Option<NodeRef>) -> bool {
        self.in_subtree(n, root) || asker.is_none_or(|a| self.top(n) == self.top(a))
    }

    /// Can the rows under `n` be read? A node made by a thunk or child request that the plugin
    /// did not require, and that no deref has opened, reads as unloaded even if something loaded
    /// it, so an answer does not depend on the load order (rule 36). Ancestors of the asker and
    /// the node the path started at are running or finished and read normally.
    fn readable(&self, n: NodeRef, start: NodeRef, asker: Option<NodeRef>) -> bool {
        let Ok(v) = self.store.node(n) else { return false };
        if !matches!(self.store.thunk(n), Ok(Some(_))) {
            return true;
        }
        let exempt = n == start || asker.is_some_and(|a| self.in_subtree(a, n));
        if !v.required && !exempt {
            return false;
        }
        self.state_of(n) != RunState::Idle
    }

    /// The container is complete once the node that builds it has ended (rule 34).
    fn complete(&self, n: NodeRef) -> bool {
        let mut cur = n;
        loop {
            if matches!(self.store.thunk(cur), Ok(Some(_))) {
                let truncated = self.store.node(cur).map(|v| v.truncated).unwrap_or(false);
                return truncated || matches!(self.state_of(cur), RunState::Done | RunState::Failed);
            }
            match self.store.parent(cur) {
                Ok(Some(p)) => cur = p,
                _ => return true,
            }
        }
    }

    fn hidden(&self) -> Rc<BTreeSet<NodeRef>> {
        let now = self.store.reshaped();
        let mut views = self.views.borrow_mut();
        if let Some((at, set)) = &views.hidden {
            if *at == now {
                return set.clone();
            }
        }
        let set: BTreeSet<NodeRef> = self.store.overlays().filter(|o| o.kind == OverlayKind::Supersedes).map(|o| o.target).collect();
        let set = Rc::new(set);
        views.hidden = Some((now, set.clone()));
        set
    }

    /// The resolved view of an object (rule 35): members that an overlay does not hide, and of two
    /// with the same key the last. Views of large objects are kept until they can have changed.
    fn view(&self, obj: NodeRef) -> Rc<ObjectView> {
        let children = self.store.child_count(obj).unwrap_or(0);
        let stamp = Stamp {
            node: obj,
            children,
            reshaped: self.store.reshaped(),
            added: (!self.complete(obj)).then(|| self.store.added()),
        };
        if let Some(v) = self.views.borrow().objects.get(&obj.id).filter(|v| v.stamp == stamp) {
            return v.clone();
        }
        let hidden = self.hidden();
        let mut members = Vec::new();
        for i in 0..children {
            let Ok(Some(m)) = self.store.child_at(obj, i) else { break };
            if self.role(m) != Role::Member {
                continue;
            }
            let Ok(Some(v)) = self.store.child_at(m, 0) else { continue };
            if hidden.is_empty() || !(hidden.contains(&m) || hidden.contains(&v)) {
                members.push((m, v));
            }
        }
        let key = |i: u32| self.store.value_bytes(members[i as usize].0).unwrap_or(&[]);
        let mut by_key: Vec<u32> = (0..members.len() as u32).collect();
        by_key.sort_by(|a, b| key(*a).cmp(key(*b)));
        // The sort is stable, so the last of a run of equal keys is the last member.
        let mut dropped: Vec<u32> = by_key.windows(2).filter(|w| key(w[0]) == key(w[1])).map(|w| w[0]).collect();
        if !dropped.is_empty() {
            dropped.sort_unstable();
            by_key.retain(|i| dropped.binary_search(i).is_err());
            for i in &mut by_key {
                *i -= dropped.partition_point(|d| *d < *i) as u32;
            }
            let mut at = 0u32;
            members.retain(|_| {
                at += 1;
                dropped.binary_search(&(at - 1)).is_err()
            });
        }
        let view = Rc::new(ObjectView { stamp, members, by_key });
        if children >= VIEW_MIN {
            let objects = &mut self.views.borrow_mut().objects;
            if objects.len() >= VIEWS && !objects.contains_key(&obj.id) {
                objects.clear();
            }
            objects.insert(obj.id, view.clone());
        }
        view
    }

    /// The value of the member with this key in the resolved view.
    pub(super) fn member(&self, obj: NodeRef, key: &str) -> Option<NodeRef> {
        self.member_at(obj, &Value::Text(key))
    }

    /// The same for a key of any type.
    pub(super) fn member_at(&self, obj: NodeRef, key: &Value) -> Option<NodeRef> {
        let view = self.view(obj);
        let want = enc(key);
        let at = view.by_key.binary_search_by(|i| self.store.value_bytes(view.members[*i as usize].0).unwrap_or(&[]).cmp(&want)).ok()?;
        Some(view.members[view.by_key[at] as usize].1)
    }

    fn len(&self, n: NodeRef) -> u64 {
        match self.role(n) {
            Role::Object => self.view(n).members.len() as u64,
            _ => self.store.child_count(n).unwrap_or(0) as u64,
        }
    }

    fn describe(&self, n: NodeRef, start: NodeRef, asker: Option<NodeRef>) -> DerefItem<'_> {
        let Ok(v) = self.store.node(n) else { return DerefItem::Scalar(Value::Null) };
        if !self.readable(n, start, asker) {
            return DerefItem::Unloaded { node: n, kind: v.kind };
        }
        match self.role(n) {
            Role::Object => DerefItem::Object { len: self.len(n), node: n, complete: self.complete(n), value: v.value },
            Role::Array => DerefItem::Array { len: self.len(n), node: n, complete: self.complete(n), value: v.value },
            _ => DerefItem::Scalar(v.value),
        }
    }

    /// What was parsed from `n` (rule 32). A container is its own content. A leaf leads through its
    /// only child, and so on, to a container or to the last node a parser made; an entry with
    /// nothing but raw data has none.
    fn content(&self, mut n: NodeRef, start: NodeRef, asker: Option<NodeRef>) -> Content {
        let mut parsed = false;
        loop {
            if !self.readable(n, start, asker) {
                return Content::Unloaded(n);
            }
            if self.role(n) != Role::Leaf {
                return self.value_node(n).map_or(Content::None, Content::At);
            }
            parsed |= matches!(self.store.thunk(n), Ok(Some(_)));
            match self.store.child_at(n, 0) {
                Ok(Some(c)) if self.store.child_count(n) == Ok(1) => n = c,
                _ if parsed => return Content::At(n),
                _ => return Content::None,
            }
        }
    }

    /// Walk the path and answer the operation, or name the unloaded node a `load` must wait for.
    fn deref_walk(&self, asker: Option<NodeRef>, req: &DerefOwned) -> Walk {
        let root = req.root;
        let missing = || answer(DerefResult::Missing);
        let unreached = |n: NodeRef| {
            if req.load {
                Walk::Load(n)
            } else {
                let kind = self.store.node(n).map(|v| v.kind).unwrap_or("node");
                answer(DerefResult::Item(DerefItem::Unloaded { node: n, kind }))
            }
        };
        let Some(mut cur) = self.value_node(root) else { return missing() };
        for step in &req.path {
            if !self.readable(cur, root, asker) {
                return unreached(cur);
            }
            if !matches!(step, Step::Up) && self.role(cur) == Role::Leaf {
                // A step into an entry goes on in what was parsed from it.
                match self.content(cur, root, asker) {
                    Content::At(n) => cur = n,
                    Content::Unloaded(n) => return unreached(n),
                    Content::None => {}
                }
            }
            cur = match (step, self.role(cur)) {
                (Step::Up, _) => {
                    let Ok(Some(mut p)) = self.store.parent(cur) else { return missing() };
                    if self.role(p) == Role::Member {
                        let Ok(Some(q)) = self.store.parent(p) else { return missing() };
                        p = q;
                    }
                    if !self.in_scope(p, root, asker) {
                        return error(ErrorCode::Scope, "up step leaves the node's scope");
                    }
                    p
                }
                (Step::Key(k), Role::Object) => match self.member(cur, k) {
                    Some(v) => v,
                    None => return missing(),
                },
                (Step::Index(i), Role::Array) => match usize::try_from(*i).ok().and_then(|i| self.store.child_at(cur, i).ok().flatten()) {
                    Some(n) => n,
                    None => return missing(),
                },
                _ => return error(ErrorCode::Unsupported, "step does not fit the node"),
            };
        }
        if !self.readable(cur, root, asker) {
            return unreached(cur);
        }
        if matches!(req.op, DerefOp::Keys { .. } | DerefOp::Values { .. }) && self.role(cur) == Role::Leaf {
            match self.content(cur, root, asker) {
                Content::At(n) => cur = n,
                Content::Unloaded(n) => return unreached(n),
                Content::None => {}
            }
        }
        let role = self.role(cur);
        let leaf = |v: &Value| -> Option<u64> {
            match v {
                Value::Text(s) => Some(s.chars().count() as u64),
                Value::Bytes(b) | Value::EncodedText { raw: b, .. } => Some(b.len() as u64),
                Value::Span { length, .. } => Some(*length),
                _ => None,
            }
        };
        match req.op {
            DerefOp::Value => answer(DerefResult::Item(self.describe(cur, root, asker))),
            DerefOp::Content => match self.content(cur, root, asker) {
                Content::At(n) => answer(DerefResult::Item(self.describe(n, root, asker))),
                Content::Unloaded(n) => unreached(n),
                Content::None => missing(),
            },
            DerefOp::Len => match role {
                Role::Object | Role::Array => answer(DerefResult::Len { len: self.len(cur), complete: self.complete(cur) }),
                _ => match self.store.node(cur).ok().and_then(|v| leaf(&v.value)) {
                    Some(n) => answer(DerefResult::Len { len: n, complete: true }),
                    None => error(ErrorCode::Unsupported, "len of a leaf that has no length"),
                },
            },
            DerefOp::Keys { from, count } => match role {
                Role::Object => {
                    let view = self.view(cur);
                    let page = view.members.iter().skip(from as usize).take(count as usize);
                    let items = page.map(|(m, _)| DerefItem::Scalar(self.store.value_of(*m).unwrap_or(Value::Null))).collect();
                    answer(DerefResult::List(items))
                }
                _ => error(ErrorCode::Unsupported, "keys of a node that is not an object"),
            },
            DerefOp::Values { from, count } => {
                let nodes: Vec<NodeRef> = match role {
                    Role::Object => self.view(cur).members.iter().skip(from as usize).take(count as usize).map(|(_, v)| *v).collect(),
                    Role::Array => {
                        let end = from.saturating_add(count).min(self.len(cur));
                        (from..end).filter_map(|i| self.store.child_at(cur, i as usize).ok().flatten()).collect()
                    }
                    _ => return error(ErrorCode::Unsupported, "values of a leaf"),
                };
                let items = nodes.into_iter().map(|n| self.describe(n, root, asker)).collect();
                answer(DerefResult::List(items))
            }
        }
    }

    /// Answer a deref now, or register it to be answered when the node it needs has loaded
    /// (`None`). `load` makes the unloaded node a required child of the asker (rule 37).
    pub(super) fn run_deref(&mut self, asker: NodeRef, req: &DerefOwned) -> Option<OwnedReply> {
        loop {
            match self.deref_walk(Some(asker), req) {
                Walk::Reply(r) => return Some(r),
                Walk::Load(x) => {
                    if self.in_subtree(asker, x) {
                        return Some(OwnedReply::Error(ErrorCode::Scope, String::from("a node cannot wait for itself or an ancestor")));
                    }
                    let _ = self.store.set_required(x, true);
                    match self.state_of(x) {
                        RunState::Idle => {
                            self.deref_waiters.entry(x.id).or_default().push((asker, req.clone()));
                            self.pending_loads.push(x);
                            return None;
                        }
                        RunState::Active | RunState::Waiting => {
                            self.deref_waiters.entry(x.id).or_default().push((asker, req.clone()));
                            return None;
                        }
                        RunState::Failed => {
                            let (code, message) = self.node_error(x);
                            return Some(OwnedReply::Error(code, message));
                        }
                        RunState::Done => {}
                    }
                }
            }
        }
    }

    fn node_error(&self, n: NodeRef) -> (ErrorCode, String) {
        let first = self.store.errors(n).ok().and_then(|e| e.first().map(|(_, e)| (e.code.clone(), e.message.clone())));
        match first {
            Some((code, message)) => (ErrorCode::from_name(&code).unwrap_or(ErrorCode::Internal), message),
            None => (ErrorCode::Internal, String::from("node failed")),
        }
    }

    /// The host's own read of a tree (rule 43), with no asker: a path may go anywhere. With `load`
    /// an unloaded node on the path is loaded first, under the load policy; a node that cannot
    /// finish (it waits for bytes) is not waited for, and the answer is what is committed.
    /// Returns an encoded `msg::DerefResult` (decode it with `msg::DerefResult::decode`), or the
    /// error the read failed with.
    pub fn read(
        &mut self,
        root: NodeRef,
        path: &[PathStep],
        op: DerefOp,
        load: bool,
    ) -> core::result::Result<Vec<u8>, (ErrorCode, String)> {
        self.store.node(root).map_err(|_| (ErrorCode::Internal, String::from("stale node")))?;
        let mut req = DerefOwned::new(0, root, path, op, load);
        loop {
            match self.deref_walk(None, &req) {
                Walk::Reply(OwnedReply::Deref(b)) => return Ok(b),
                Walk::Reply(OwnedReply::Error(c, m)) => return Err((c, m)),
                Walk::Reply(_) => return Err((ErrorCode::Internal, String::from("unexpected reply"))),
                Walk::Load(x) => {
                    let _ = self.store.set_required(x, true);
                    if self.state_of(x) == RunState::Idle {
                        self.load(x).map_err(|_| (ErrorCode::Internal, String::from("load failed")))?;
                    }
                    match self.state_of(x) {
                        RunState::Failed => return Err(self.node_error(x)),
                        RunState::Done => {}
                        // Waiting or busy: answer what is committed.
                        _ => req.load = false,
                    }
                }
            }
        }
    }
}
