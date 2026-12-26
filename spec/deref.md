# Design notes: `deref`, load on access and load order

Status: **accepted and folded in on 2026-12-18** (yannt-75aj.1). The normative text is
[step-contract.md](step-contract.md) ("Node kinds of children", "Reading trees: deref"),
[cddl/step.cddl](cddl/step.cddl) and [host-semantics.md](host-semantics.md) rules 30 to 44; where this note
and those disagree, they win. This note keeps the motivation and the decisions.

Motivation: a parser often parses a header with a child parser (safetensors over json, tflite metadata,
zip over an extra-field blob) and then needs to *read* a few parts of it to know where the data is. It
must not link the child parser's code, must not get the whole decoded header in one reply, and must not
run into parts that were never loaded. A plugin never calls another plugin and never reads the store: it
returns a request, and the host answers from committed rows.

## Changes made while folding in

1. **Determinism.** As proposed, answers about ancestors "so far" and about whether a thunk was loaded
   depend on budget, load order and policy, which would break budget independence (rule 12) and order
   independence. Resolved by:
   - **Background-only load order.** `order` (breadth by default) schedules only background loads, thunks
     and deferred nodes (rule 41). Requested children keep rule 6 in both orders, so no plugin's `Input`
     depends on the order.
   - **Stable answers** (rule 36). The answers guaranteed identical in every schedule are defined. A
     plugin's committed facts may depend only on those; otherwise it uses `load: true` or waits. The
     conformance runs catch violations. Hosts answer from current rows (no snapshots).
2. **`"member"` nodes are transparent to paths**, so `[null, "name"]` from a member's value reads a sibling
   key as intended; with members as real path nodes it could not.
3. **`["unloaded", ref, kind]`** carries the kind, which `kind` on `child`/`thunk` makes known before the
   node runs.
4. **`consumed` is always a number**: a `child` reply is only sent when the child finished (a failure is
   `["error", ...]`).
5. **Reply size cap is a contract constant** (1 MiB encoded), not `budget.bytes`, so it cannot differ
   between hosts or budgets.
6. **`len` of a leaf**: code points of text; bytes of bytes, encoded text and spans; other leaves are
   `unsupported`.
7. **Scope** (rule 31): any node under the given `ref`, plus the asking node's own tree (up, then down).
8. **Versioning**: ABI v1 is unreleased, so v1 is amended in place and the change is listed in
   [abi-v1.md](abi-v1.md); after release, message changes bump `abi_version`.
9. **Rules renumbered** to 30 to 44 (rule 40 is `child.kind`; load on access by the host API is rule 43).

## The proposal as discussed

## The request

```cddl
request /= deref-request
deref-request = ["deref", id: u64, ref: noderef, path: [* path-step], op: deref-op]
path-step = tstr / u64 / null    ; text: a key of an object; integer: an index of an array;
                                 ; null: up, to the parent node
deref-op  = "value" / "len" /
            ["keys", from: u64, count: u64] / ["values", from: u64, count: u64]

reply-result /= ["deref", deref-result]
deref-result = ["scalar", value]                  ; a leaf: the decoded value
             / ["array", len: u64, ref: noderef, complete: bool]
             / ["object", len: u64, ref: noderef, complete: bool]
                                                  ; a container: its length so far, itself, and whether
                                                  ; its parser has finished (`complete`)
             / ["len", u64, complete: bool]       ; answer of op "len": the length so far
             / ["list", [* deref-result]]         ; answer of keys and values (at most `count`)
             / ["unloaded", noderef]              ; the path ends at (or passes through) a node not loaded
             / ["missing"]                        ; no such key or index
```

| `op` | on a leaf | on an array | on an object |
|---|---|---|---|
| `value` | `["scalar", v]` | `["array", n, ref, c]` | `["object", n, ref, c]` |
| `len` | `["len", bytes-or-chars, true]` | `["len", n, c]` | `["len", n, c]` |
| `["keys", from, count]` | `error unsupported` | `error unsupported` | a list of `["scalar", key]` |
| `["values", from, count]` | `error unsupported` | a list of the items | a list of the values |

`keys(n, 1)` is Python's `keys()[n]` and `values(n, 1)` is `values()[n]`. Slices keep every reply
bounded, so a header with 100 000 tensors is read a page at a time. The items of a list reply are
described like `value` does: scalars decoded, containers as `["array", n, ref, c]` or `["object", n, ref, c]`, so the
plugin learns the type and size of each and chooses where to look next.

A leaf's value is any `Value`: a scalar, text, bytes, a span (a long string stays a span; the host never
reads its bytes) or a `noderef`. A `noderef` leaf is returned as it is and not followed. Every `noderef`
in a reply, including the `ref` of a container, is *given* to the asking node (rule 3), so the plugin can
use it as the `ref` of a later `deref` with a shorter path, or in `node_value`, `child` and overlay requests.

**Walking up.** The path step `null` moves to the parent, so a plugin that is deep in a parse can read its
context: `["deref", 1, self, [null, null], "value"]` describes the grandparent, and `[null, "name"]` reads a
sibling-level key. Parents are real nodes: the parent of a member's value is the `"member"` node, whose parent
is the object. Up steps and down steps can be mixed in one path. The parent of the root node of a parse is the
node that requested it (a `child` request's parent, or the node the scanner made it under), if there is one.
Ancestors are always incomplete while a descendant is being parsed, so their `complete` flag is false and
their lengths are "so far" (rule 33); that is the information a plugin wants from them anyway.

A path may be empty (the node itself). Several derefs can be returned in one step, as `bytes` ranges
are; each has its own id. The walk lives in the plugin's step state: ask, return, read the replies in
the next `Input`, ask again.

## Rules (to be added to host-semantics.md after rule 29)

30. **Deref is read-only** (`deref.read-only`). It answers from committed rows and the resolved view
    (rule 26). It never loads a node, runs a plugin, or changes the store.
31. **Scope** (`deref.scope`). `ref` must be one the node was given (rule 3), or the node itself. Everything
    under that node is reachable, and so are the ancestors of the *asking* node (up steps), as `node_value`
    already allows. Ancestors of a node the plugin was merely given are not reachable. Anything else is
    `["error", ["scope", ...]]`. An up step past the top of the tree is `["missing"]`.
32. **Unloaded** (`deref.unloaded`). A path that reaches a deferred node (a thunk, rule 10) answers
    `["unloaded", ref]` for that node. The plugin may ignore it, or ask for it to be loaded with a
    separate request. A deref does not load it.
33. **Incomplete containers** (`deref.incomplete`). A lookup walks into a container that is still being
    parsed. A key or index that is already committed resolves at once, whether or not the rest of the
    container exists. `len`, `keys`, `values` and the `n` of `["array"/"object", n, ref, c]` describe what
    is committed so far, and `complete` is false until the parser that builds the container has ended
    (`true` after a `done`, and also after a failure or truncation, where the length is final for now).
    A key that is not committed yet, in an incomplete container, is `["missing"]` with no promise: ask
    again after `complete`, or wait for the node with `child`/`node_value`. A leaf is answered only
    when complete: a scalar the parser is still reading is not committed.
34. **Resolved view** (`deref.resolved`). Keys and values follow the resolved view: of two members with
    the same key, a `supersedes` overlay hides the earlier one. `len` and `keys` count each key once.
    `["keys", ...]` lists keys in document order.
35. **Bounds** (`deref.bounds`). A reply larger than the decode limits is `["error", ["limit", ...]]`;
    ask for a smaller slice. A leaf that is a span (a long string) is returned as that span.
36. **Wrong shape** (`deref.type`). An op that does not apply (`keys` on an array, a text step on an
    array, an integer step on an object) is `["error", ["unsupported", ...]]`. An out-of-range index or
    absent key is `["missing"]`, not an error.

## Load on access

In the old pparse, reading an unloaded value ran the parse. A step is now a pure function and all state is in the
host, so a load is always something the **host** does. Two surfaces expose it, both built on the thunk the host
already keeps (plan 6.3, rules 10 and 25).

**1. User API (primary).** The host libraries (Rust and Python) give a node handle whose accessors load on demand:

- A handle is (store, node ref). Reading its value, its children, a path (`h["a"]["b"]`, `h[3]`), `len`, `keys`
  or `values` first resolves the access like `deref` does. If it reaches an unloaded node it loads that node
  (`Driver::load`, with the load policy's depth limit applied to the subtree) and then answers.
- A load that cannot finish because the source is short leaves the node waiting. The access then returns what
  is committed with `complete = false`, as rule 33 says, and does not block forever.
- Loading is synchronous for the caller. It runs the driver in the caller's thread, as the CLI does today. A
  handle may opt out (`peek`) and see `["unloaded", ref]` instead.
- Accessors that must not load (listing, XML export at `index` fidelity, the memory governor) use the same
  resolution with loading off.

**2. Plugin API.** `deref` gains a flag:

```cddl
deref-request = ["deref", id: u64, ref: noderef, path: [* path-step], op: deref-op, load: bool]
```

With `load: false` (the default) the rules above hold: an unloaded node answers `["unloaded", ref]`. With
`load: true` the host loads the unloaded node the path reaches, as if the plugin had sent `child` with
`want_value` for it, and then answers the deref. The load queues the node like any child: the plugin's
step finishes first, then the node loads (rules 5 and 6), then the plugin is stepped again with the reply.
The plugin still never loads anything itself, and the reply arrives in a later `Input`.

Rules (to be added after rule 36):

37. **Load on access** (`deref.load`). A `deref` with `load: true` that reaches a deferred node queues it as a
    required child of the asking node (no depth limit applies, rule 9) and answers when it is loaded. If it
    fails, the reply is `["error", ["scope"/..., ...]]` with the child's error and the parent is not failed
    (rule 19). Only nodes under the `ref` (or among the asking node's ancestors) can be loaded this way (rule 31).
38. **No hidden loads** (`deref.strict`). A step cannot cause a load except by returning such a request, and a
    reply never contains a value whose retrieval started a load the plugin did not ask for. The host's
    user-API loads happen outside any step. This is the new form of the old parser's `strict_loads` check.
39. **Cycles** (`deref.cycle`). A load that would require the asking node itself, or one of its own
    ancestors still being parsed, is answered with `["error", ["scope", ...]]`: a node cannot wait on itself.

## Load order: breadth first by default

Bias towards breadth first. A level of the tree is loaded before the next one, so the structure comes out even
and large leaves stay unloaded without changing it. Rule 6 (depth first) becomes the **sequential-format**
case, and the host's policy gets an order.

**Host policy.** `LoadPolicy` (the policy the scanner and `Driver::load` use) gains `order`:
`breadth` (the default) or `depth`. It is host policy, not fixed state: it changes the order nodes load in, never
what a parse produces (rule 12).

**What breadth first means.**
- The host keeps one queue of nodes to load, in level order. A node's queued children go to the back of its level's
  queue and load after every node of the current level has taken its step. Within a level, order is request
  order, then parent order.
- The depth limit and the `required` flag work as before (rule 9): the policy decides whether each queued child
  loads now; a `required` child loads regardless, and its own children follow the same order.
- Thunks (rule 8) are never loaded by the step that created them. They load when the policy reaches their level, or
  when someone asks (load on access).
- `depth` order is kept for policies that want it (the old behaviour; `test_load_order` cases run under it).

**Plugin convention.** A plugin chooses between two ways of making a child:

| Layout | What to emit | Why |
|---|---|---|
| Random access: every child's span is known from the data read so far (flatbuffers tables, gguf tensor infos, zip central directory, safetensors descriptors, protobuf messages with length prefixes) | `thunk` (or `add` with a span and no work) for each child, with `kind`, parser and init state | The host decides what to load. Large leaves stay unloaded. |
| Sequential: a child's end is only known by parsing it (json, tar members, gzip members) | `child` request, as today | Forced; the parent needs the child's `consumed` (above) to continue. |

A plugin emits `child` requests only when it needs the child's result or the format forces the order, and says
so in its format notes.

**json.** Sequential by nature: a parent must go through an object to find its next sibling. The default stays the
depth-first `child` form. An opt-in init-state flag selects a **shallow scan**: the parent's lexer counts brackets
over a nested container without building nodes, then emits a `thunk` (kind `object` or `array`, span from the
open to the close bracket) and continues. Nested containers load later, level by level, under breadth-first
order. Cost: a container is lexed once to be skipped and again when it loads, O(size x depth) in the worst
case, so it is an option and not the default. `deref` with `load: true` handles the rest.

**Interaction with deref.** In a breadth-first tree most nodes are unloaded at any moment, so `["unloaded", ref]`
is the common answer, and rule 33 (incomplete containers) matters mostly for sequential formats.

Rules (to be added to host-semantics.md; rule 6 is amended to say "depth first when the policy's order is
`depth`, and level order when it is `breadth`"):

40. **Level order** (`order.breadth`). With `order = breadth`, nodes load level by level: every queued node of
    depth d takes its steps (to a `done`, `wait` or `failed`) before any node of depth d+1 starts. Order within
    a level is the order the nodes were queued.
41. **Order independence** (`order.invariance`). The order is policy: the same parse under `breadth` and `depth`
    commits the same rows and values. Node ids and the order of rows may differ, so the dump is compared after
    sorting by path (rule 12 and the two-host tests run both orders).
42. **Waiting nodes** (`order.wait`). A node that returns `wait` leaves its level's turn; it resumes at the
    back of its level when its requests are answered, so one slow source never blocks the rest of its level.

## Changes to existing messages (decisions 4 and 5)

```cddl
; kind names the child's node kind before its first step (null: "node", as today).
child-request /= ["child", id: u64, parser: tstr, fixed: fixed-source, init-state: value,
                  span: span, required: bool, want-value: bool, kind: tstr / null]
thunk-op      /= ["thunk", local: u64, parent: node-target, parser: tstr, fixed: fixed-source,
                  init-state: value, span: span, required: bool, kind: tstr / null]
; the child reply gains consumed: the length the child's `done` reported (null if it did not finish).
reply-result  /= ["child", noderef, value / null, consumed: u64 / null]
```

`kind` lets a deferred node be typed (an unloaded object still answers `["unloaded", ref]` and is known to be an
object). `consumed` lets a parent that gave a child an open-ended span find where the child ended without the
child's value having to carry it. The existing `child` and `thunk` encodings change, so this is a spec version
change (ABI v1 → next minor); the conformance plugin and both hosts need the update together.

## What the host needs to know about a tree

The host is format-agnostic, so a parser has to say which nodes are objects, arrays and leaves, and
where an object's keys are.

- **Container type.** Proposed: the `child` request and the `thunk` op gain an optional `kind`
  (`tstr / null`), so a parent that asks json for an object can name it `"object"`, and the node row
  has that kind before the child's first step. A node that `add`s its own children names their kinds in
  the `add`. The host treats the kinds `"object"` and `"array"` as containers and every other node
  that has a non-null value as a leaf.
- **Keys.** An object's children are `"member"` nodes. A member's `value` is its key and its single child is
  the member's value (a leaf, or a container). See "Key placement" under Decisions; a separate `key` child
  node is the alternative.
- **Arrays.** The children of an `"array"` node are its items, in order.
- **Other formats.** A parser whose trees do not look like this (gguf tensor tables, tar members)
  does not have to pretend. A later `resolver` role (`derive` already names one) can supply a path
  convention for its nodes. This proposal covers the object/array convention only.

The json plugin follows it: container children get kinds `"object"`/`"array"`, members `"member"`,
and the node a scalar element or member value is `"null"`/`"bool"`/`"int"`/`"float"`/`"string"`
(leaves, unchanged).

## Decisions

0. **Default load order: breadth first** (decided). `order` is host policy; `depth` stays available.
1. **Op list: accepted** (`value`, `len`, `keys`, `values`). More can be added later.
2. **Containers answer `["array", n, ref, c]` / `["object", n, ref, c]`: accepted.** `ref` is the container's own
   node and `c` says whether `n` is final.
3. **Incomplete containers: decided** (rule 33). A lookup does not wait for the object to end; lengths are
   "so far", with `complete` telling whether that is final.
4. **`kind` on `child` and `thunk`: recommended, open for confirmation.** A `child` and a `thunk` gain an optional `kind`
   (`tstr / null`). The alternative, letting a node refine its own kind after its first step, cannot work for a
   node that is not loaded: a deferred container must still answer `["unloaded", ref]` and be known as an object
   or an array, and nothing has run for it. The parent knows what it asked for, so it names the kind.
5. **Key and value: loosely coupled, decided.** A member node holds its key; its single child is the value, which
   can be replaced or re-parsed without touching the key. See below for the cost of the extra `key` node.

### Key placement (decision 5), cost

Coupled one way or the other, the lookup reads the same rows; the difference is the number of rows. With a
separate `key` child a member costs three rows when the value is a scalar (member, key, value) and a lookup
by key reads the member and its `key` child. If the key is the member's own `value` there is no `key` child:
two rows, and a lookup reads only the member. That keeps the loose coupling you asked for (the value is still a
separate child) and saves a row per member and a read per probe. **Recommended: the key is the `value` of the
`"member"` node, with no `key` child.** The json plugin then needs another way to learn where a member ended,
because today it reads that from the member's value (its span). Smallest fix: the `child` reply carries the
child's final consumed length, `["child", noderef, value / null, consumed: u64]`. That is also useful to any
parent that makes a child over an open-ended span.
