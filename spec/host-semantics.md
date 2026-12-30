# Host semantics v1

Each numbered rule names its conformance case. A step receives an immutable
input and produces an output under the schemas in `cddl/` and the meanings in
[step-contract.md](step-contract.md).

## Driver, scope and budgets

1. **Atomic commit** (`driver.atomic`). Validate the entire output (schema,
   scope, budget, request ids) before committing operations, state and
   requests as one transaction. A trap, crash or invalid output commits
   nothing. Retry uses the same input on a fresh context (for a node with
   live state, see rule 47).
2. **Wait** (`driver.wait`). A `wait` output has at least one outstanding
   request; otherwise it is invalid. Its operations and state are committed
   like those of any other output.
3. **Ownership** (`scope.own-subtree`). A step creates nodes only under
   `["self"]`, under nodes it added in the same output (`["local", n]`) or
   under descendants of its node. `set` and `error` target only those
   nodes. References to outside nodes (in `overlay.target`, `node_value`,
   `fixed-source` `node`, `deref`) must have been given to the node in its fixed
   state, initial state, state it committed from those, or a host reply
   (including every noderef in a `deref` result). The node's own reference is
   always given. The host rejects other references as invalid output (error
   code `scope`).
4. **No nested loads** (`driver.no-nested-load`). Plugins request children,
   source operations, node values or derefs and return. Only the host runs
   loads.
5. **Step before children** (`order.step-before-child`). Complete and commit
   the current step before loading any child it requested.
6. **Queue order** (`order.depth-first`). After each committed step, load the
   children that step requested, in request order, depth first: a child and
   everything it queues finish before the next child starts, and the parent's
   next step runs after all of them. Use an explicit work stack, never call
   recursion. This holds under both load orders (rule 41): the load order only
   decides how *background* loads (thunks and deferred nodes) are scheduled, so
   no plugin's `Input` depends on it.
7. **Children of a finished node** (`order.done-with-queue`). Children
   requested in a `done` output still load, after which the node is
   complete. (pparse-1: `ASCEND` with a queue, `script-ascend-with-queue`.)
8. **Children left unloaded** (`order.thunk-unloaded`). A `thunk` op
   creates an unloaded node and is never loaded by the step that created it.
   A parser that ends a node while leaving children unloaded emits thunks,
   not child requests. (pparse-1: `EndOfNodeException` with a queue,
   `script-end-of-node-with-queue`.)
9. **Limits and required children** (`order.required-depth`). The host's
   load policy (depth limit, a policy callback) decides for each queued
   child whether it loads now. A `required` child loads even when the policy
   rejects it; its actual depth is counted and the callback is still told.
   Its descendants are judged by their own `required` flags.
10. **Deferred nodes** (`order.deferred`). An optional child skipped by policy
    is stored as a thunk and can load later without replaying its ancestors.
    A `want_value` request for a deferred child is answered when it loads.
11. **Budget** (`budget.bound`). An output with more ops than `budget.ops`,
    or a step that was given more window bytes than `budget.bytes`, is
    invalid. `budget.substeps` is a plugin-counted unit of progress (one
    token, one record) that the host cannot verify; a plugin does at most
    that many before returning. An invalid output commits nothing and the
    node is marked failed with code `limit`.
11a. **Progress** (`budget.progress`). A step that adds nothing (no operation
    and no `child` request) and is then given exactly what it was given
    before would, by rule 13, do the same again forever. With the state in
    the store, the host fails the node with code `limit` at the second such
    step, committing nothing of it. With a live state, which may change where
    the host does not see it, the host allows 100,000 such steps in a row,
    and no more than 4 GiB (unless configured) of window bytes given to them:
    each may be given up to `budget.bytes`, and they add nothing.
    (Codecs have their own bound: 100,000 steps in a row with no output.)
12. **Budget independence** (`budget.one`). For a valid parse, budget one
    and larger budgets lead to the same final committed facts and values.
    Intermediate step boundaries may differ.
13. **Determinism** (`driver.replay`). Equal fixed state and equal input
    produce byte-identical output. Plugins do not access clocks, randomness,
    external I/O or hidden persistent state.
14. **Fixed identity** (`fixed.identity`). A parse identity includes plugin
    id, version and the digest of fixed state. Fixed state is immutable.
15. **Fixed delivery** (`fixed.delivery`). Deliver full fixed state on the
    first step in a fresh context, then its digest. Reject a mismatched
    digest. A host may reuse contexts only for the same plugin and digest.
16. **Child fixed state** (`fixed.inherit`). `["inherit"]` is valid only for
    a child of the same parser. `["span", s]` is delivered as the span's
    bytes and `["node", r]` as the node's value, after the decode limits and
    the scope check. The delivered Value is stored once in the fixed table.
17. **Context invariance** (`fixed.context-invariance`). Reusing a context,
    allocating a new context or switching between equivalent instances
    yields the same output. Outstanding requests belong to the node, not the
    context. Transient memory is reset between calls; fixed state is kept
    below its watermark.
18. **Status** (`driver.status`).
    - `again`: commit; run the node again after its queued children.
    - `wait`: commit the requests; run the node again when every window and
      reply it waits on can be delivered, or when the source end changes.
    - `done(consumed)`: commit; set the node's span length to `consumed`
      (it must not exceed the span); mark it loaded; then load its queued
      children (rule 7).
    - `failed(error)`: commit ops and state, record the error as an error
      row, mark the node failed, drop its outstanding non-child requests.
      Children requested in that output are stored as thunks and not loaded.
19. **Failed children** (`driver.child-failed`). A failed child, required
    or not, does not fail its parent. If the parent asked `want_value`, its
    reply is `["error", error]`; otherwise the parent is not told.
20. **Load-order oracle** (`order.pparse1`). The cases in pparse-1's
    `test_load_order.py` and `test_load_limits.py` hold with these mappings:
    a pparse-1 state step is a v1 step; `new_node(queue=...)` is a `child`
    request; `required=` is `required`; `ASCEND` is `done`; `AGAIN` is
    `again`; `EndOfDataException` is `wait` with a `bytes` request;
    `EndOfNodeException` with a queue is `done` plus `thunk` ops. Under these
    mappings the expected visit orders in those tests (for example
    `[0, 3, 6, 9, 0]` for `script-several-queued` and
    `[0, 2, 4, 7, 9, 7, 17, 0, 22, 24, 0]` for `script-nested-queues`) follow
    from rules 5 to 9, with the load order `depth` (rule 41). Fixture adapters translate the legacy tree into the v1
    store before comparison.

## Truncation, reload and overlays

21. **Source ends** (`end.states`). Unknown end has no known length.
    Pending length reports bytes available now and may grow. Final length
    reports the complete available extent. A short read of a pending source
    leaves the node waiting.
21a. **Bytes still to come** (`source.stopped`). A file can be given with the
    length it will have when not all of it is there. Its end is final from
    the start. An answer that needs a byte that is not there yet is thrown
    away, whatever it would be (a window, a match, a checksum, a guess at a
    format), and the whole parse stops: no other node takes a step, so the
    ids of nodes do not depend on when the bytes came. An output with a
    fixed state in such bytes is kept, and checked when they are there.
    When there is more, the host answers the requests that are left, in
    their order, and goes on. The result is that of a parse of the whole
    file. A stopped parse can be saved and go on in another process
    ([store-dump.md](store-dump.md)).
22. **Final short read** (`end.truncated`). When a final source ends before
    a requested range, deliver the short window. If the node then returns
    `wait` on a range that can never be satisfied, keep its committed rows,
    last state and outstanding requests, and mark it truncated.
23. **Spans** (`end.span`). The host marks spans crossing a final end
    truncated without another plugin call. Keep their requested extent.
    It checks when a node is made (an `add`, `thunk` or `missing` op, or a
    `child` request) and when an open node is closed.
24. **Growth and generation** (`resume.growth`). When a source grows,
    retain unaffected rows and resume truncated or waiting nodes from their
    last committed state and outstanding requests. When replacing a row,
    increment its generation and reject stale references. Commit
    replacements atomically.
25. **Unload and reload** (`thunk.reload`). Unloading removes a subtree
    while retaining its thunk, fixed identity, initial state and span.
    Reload reconstructs the subtree without replaying ancestors. Replaced
    rows receive new generations.
26. **Overlays** (`overlay.order`). Overlays on a target apply in order:
    first by `source-order` (position in an explicit source chain), then by
    `emission-order` within a source. Supersedes selects its replacement,
    masks hides its target, and patches invokes the resolver named in its
    detail. Resolved views are derived and are not stored as facts.
27. **Conflicts** (`overlay.conflict`). Two overlays on the same target from
    different sources conflict when either source has a null `source-order`
    (they are not in one chain), unless they agree (same kind and same
    replacement). The resolved view reports the conflict and shows the
    target unresolved. Within one source, the later emission wins.
28. **Derived data** (`source.derived`). A derived source keeps its
    derivation (codec, parameters, input spans). Checkpoints describe a
    decoder state at an output boundary. After damage, a codec may report a
    hole and resume at a verified boundary. Consumers cannot treat a hole as
    zero bytes. A window ends before a hole, and is empty if it begins in
    one, whether the end of the source is known or not: these bytes never
    come, so nobody waits for them. A host keeps only a part of what it
    decoded, whether a source is at its end or not, and decodes again what is
    needed again. How much it keeps changes no answer.
29. **Prefix recovery** (`source.prefix`). At every truncated input point,
    decoded output equals the corresponding prefix of complete decoding.
    Resume uses the last valid checkpoint and preserves the committed prefix.

## Reading trees and load order

30. **Deref is read-only** (`deref.read-only`). A `deref` with `load: false`
    is answered when the step commits, from committed rows and the resolved
    view (rule 26), by the tree convention of
    [step-contract.md](step-contract.md) ("Reading trees"). It never runs a
    plugin, loads a node or changes the store.
31. **Deref scope** (`deref.scope`). `ref` must be given (rule 3). A path may
    reach any node under `ref` and any node in the asking node's own tree (up
    steps through its ancestors, then down). An up step that leaves both is
    `["error", ["scope", ...]]`; an up step past the top of the tree is
    `["missing"]`.
32. **Paths** (`deref.paths`). Text steps select object members by key,
    integer steps select array items by position, `null` steps go to the
    parent; `"member"` nodes are transparent. A text or integer step on a leaf,
    and `keys` and `values` of one, start from the leaf's content, which `"content"` describes: the node
    reached through only children, up to a container or the last node made by
    a thunk or `child` request; a leaf with no such node has no content
    (`["missing"]`). An unloaded node on the way counts as in rule 33. A missing key or an index out of
    range is `["missing"]`; a step or operation that does not fit the node is
    `["error", ["unsupported", ...]]` (`deref.type`). Results follow
    step-contract.md exactly; an encoded result over 1 MiB is
    `["error", ["limit", ...]]` (`deref.bounds`).
33. **Unloaded** (`deref.unloaded`). A path that reaches a thunk (rules 8 and
    10) stops there with `["unloaded", ref, kind]` when `load` is false.
34. **Incomplete containers** (`deref.incomplete`). A path walks into a
    container that is still being parsed. A committed key or index resolves at
    once. Lengths, `keys` and `values` describe what is committed so far, and
    `complete` is false until the node that builds the container has finished
    (it is true after `done`, and also after `failed` or truncation, where the
    length is final for now). A member whose value child is not committed yet
    counts as absent. Rows are committed atomically per step, so a leaf is
    never seen half-parsed.
35. **Resolved view** (`deref.resolved`). Keys and values follow the
    resolved view: of members with the same key, a `supersedes` overlay hides
    the earlier one; without an overlay the last one in document order is
    used (as `id.occurrence=last`). `len` and `keys` count each key once and
    list keys in document order of the members that remain.
36. **Stable answers** (`deref.stable`). Some answers can differ between two
    runs of the same parse with another budget (rule 12), load order (rule 41)
    or load policy, because they depend on how far other nodes have got. An
    answer is **stable** when everything it reports comes from:
    - rows committed by the asking node's own steps;
    - the subtree of a node whose completion was reported to the asking node
      (a `child` reply, or a `deref` with `load: true`), in which a thunk
      always reads as `["unloaded", ref, kind]` even if something has loaded it
      since; or
    - rows an ancestor committed before the step that created the next node of
      the asking node's lineage, if the ancestor does not change them later.

    Everything else (an ancestor's or a sibling's lengths so far, whether an
    optional node has been loaded) is **unstable**. A plugin's committed facts
    must depend only on stable answers: to use the contents of a node it does
    not know to be complete, it asks with `load: true` or waits for the node. The
    conformance runs (budget one and large, both load orders, depth limits,
    fresh and reused contexts) compare dumps and catch a plugin that does not.
37. **Load on access** (`deref.load`). A `deref` with `load: true` whose path
    reaches a thunk queues that node as a required child of the asking node
    (rules 5, 6 and 9: it loads before the asker's next step, whatever the
    depth limit) and answers the deref when it has loaded. A path that crosses
    several thunks loads them one after another, top down. A node that is
    already loaded is not loaded again. If the load fails, the reply is
    `["error", error]` with the node's error and the asker is not failed
    (rule 19).
38. **No hidden loads** (`deref.strict`). A step causes a load only by
    returning a `child` request or a `deref` with `load: true`. The host's own
    load-on-access (rule 43) happens outside any step.
39. **Cycles** (`deref.cycle`). A `load: true` that would wait on the asking
    node itself or one of its ancestors is `["error", ["scope", ...]]`: a node
    cannot wait on itself.
40. **Child kind and consumed** (`child.kind`). A node created by a `child`
    request or a `thunk` op has the request's `kind` (`"node"` when null) from
    the start. A `child` reply carries the `consumed` length of the child's
    `done`; the child's span already has that length (rule 18).
41. **Background loads** (`order.background`). `load(root)` loads the root and,
    within the load policy (depth limit, policy callback, `required` flags,
    rule 9), the unloaded nodes under it: thunks and deferred children. Each
    background load runs its own requested children by rule 6. The policy's
    `order` decides which unloaded node is loaded next:
    - `breadth` (the default): the one with the smallest depth below the root,
      then the first in tree order (parent's position, then ordinal);
    - `depth`: the first in tree order (pre-order), the pparse-1 behaviour that
      `order.pparse1` (rule 20) uses.

    The order is host policy, never fixed state.
42. **Order independence** (`order.invariance`). For a valid parse whose
    plugins follow rule 36, `breadth` and `depth` commit the same rows and
    values. Node ids, and so the order of rows in a dump, may differ:
    conformance compares dumps after renumbering nodes by tree position.
43. **Host load on access** (`api.load-on-access`). The host libraries' node
    handle resolves value, child, path, `len`, `keys` and `values` accesses as
    `deref` does and, when an access reaches an unloaded node, loads it (rule
    41 for its subtree, with the policy's depth limit) before answering. A load
    that cannot finish because the source is short leaves the node waiting, and
    the access answers what is committed, with `complete` false; it never
    blocks. A `peek` handle never loads and reports `["unloaded", ref, kind]`.
44. **Waiting background nodes** (`order.wait`). A background node that
    returns `wait` is parked and the next unloaded node is loaded; when its
    requests can be answered it is queued again at its place in the order
    (rule 41). One slow source never blocks the rest.

## Live state and open nodes

45. **Live state** (`state.live`). After an output with `live: true` the
    context holds the node's state. The host stores no state, sends the
    node's next input to the same context, with `live: true` and a null
    `state`, and does not drop the context while it can avoid it. An output
    that is live and also carries a state, or ends the node, is invalid. The
    same holds for the output of a codec, with the derived source in place
    of the node.
46. **Saving** (`state.save`). Before a node pauses (it is parked waiting),
    the host sends an input with `save: true` and stores the state of the
    answer; the session is then over. An answer that is live, has ops or
    requests, or a status other than `again`, or a state with references the
    node was not given, saves nothing and the state counts as lost. A host
    that gives every step a fresh context saves after every live output, and
    the result is the same (rules 12 and 17). A node that the host fails gets
    a `save` input too, whose answer is ignored, so the plugin frees the state.
    So does a codec that the host stops. The budget of such an input has 0
    `bytes`, which tells the plugin that nobody reads the state.
47. **Lost live state** (`state.lost`). When the context that holds a node's
    live state traps or is gone, the same input cannot be tried again. The
    host unloads the node (rule 25) and runs it again from its initial state,
    once; its reference stays valid. A second loss fails the node with code
    `internal` and keeps what the second run committed. A codec goes on from
    its last checkpoint, or from the start, once. A host may keep only a few
    live codecs and save the others (rule 46); one that cannot be saved
    starts again when it is read.
48. **References in a session** (`state.refs`). References given to a node by
    a reply (rule 3) stay given while its state is live. A saved state gives
    the references it contains.
49. **Open nodes** (`open.close`). `open` names a node with a span added in
    the same output and marks it not loaded; `close` names a node the same
    run opened, sets its final length (not above the one it has) and marks it
    loaded. `done` with a node open is invalid. `at` names a child of an
    existing node in the node's subtree; a missing ordinal is an invalid
    output (`scope`). Loading an open node does nothing: it has no steps.
50. **Cut open nodes** (`open.cut`). When a node fails, the nodes it has open
    are marked failed. When it is marked truncated (rule 22), so are they,
    and both marks go when the source grows. They keep the span and children
    they have.
51. **Missing parsers** (`thunk.missing`). A `thunk` op whose parser, or whose
    profile, the host does not have adds a failed node with the error
    `unsupported`; the step and the node that sent it go on. A `child`
    request for such a parser is answered with that error and makes no node;
    the node that sent it gets the error too, with the name of the parser.
52. **Identify** (`identify.pure`). An `identify` request is answered at once,
    from the bytes that exist now. Its probes are not recorded and leave no
    trace in the store.
53. **Nesting of derived sources** (`source.depth`). A host limits how many
    derived sources are made from one another (16 unless configured): data
    can decode to itself. With several inputs the deepest one counts. A `derive` whose input is already that deep makes
    no source and is answered with the error `limit`. A container keeps the
    entry, without its data, and goes on.
54. **Nesting of parsers** (`parser.depth`). A host limits how many parsers
    begin in one another (16 below the root unless configured): a damaged
    file system can have a file that is the file system itself, as a plain
    range, so rule 53 does not end it. A node counts when it was made with
    the initial state `null`: there a parser begins with a content. A node
    with another initial state is a part that a parser left for later, and
    does not count, however deep it is. A `thunk` op with the state `null`
    from a node that already has that many (itself and its ancestors, without
    the root) adds a failed node with the error `limit`; the step and the node
    that sent it go on. A `child` request is answered with that error and
    makes no node; the node that sent it gets the error too. A missing parser
    (rule 51) is named first. A hunt does not apply this rule: it limits the
    levels of contents (hunting.md).

## Worked example: an appended tar (`overlay.tar-append`)

A tar archive holds `a` and `b`. It is later appended to with a new `a` and a
deletion record for `b` (a format-specific record, like a layer whiteout).
The tar parser emits, in file order:

| Op order | Op |
|---|---|
| 0 | `add` member `a` (node 2), data at 512 |
| 1 | `add` member `b` (node 3), data at 1536 |
| 2 | `add` member `a` (node 4), data at 3584 |
| 3 | `overlay supersedes`, target node 2, by node 4 |
| 4 | `add` deletion `b` (node 5) |
| 5 | `overlay masks`, target node 3, by node 5 |

The stored rows keep all four members and both overlays (their
`emission-order` counts overlays within the source: 0 and 1)
([store-dump-example.cbor-diag](store-dump-example.cbor-diag) is this store
as a dump). The resolved view is:

| Name | Resolved to | Why |
|---|---|---|
| `a` | node 4 (data at 3584) | node 2 superseded by node 4 |
| `b` | absent | node 3 masked by node 5 |

If a second, unchained source also superseded node 2 with a different node,
the view would report a conflict for `a` instead of choosing one (rule 27).

## Conformance cases for rules 30 to 50

Each case exists in the Rust host (`rust/pparse-core/tests/deref.rs`) and the Python host
(`python/tests/test_deref.py`) under the same name, and in the two-host harness
(`python/tests/test_two_host.py`, both load orders) through the conformance plugin's `J`, `M` and `Q`
records (`child` of kind `object`, a member, a deref).

| Rule | Case |
|---|---|
| 30 `deref.read-only`, 32 `deref.paths` | `rule_30_to_32_scalars_containers_and_paths`, `rule_32_a_path_goes_through_an_entry_to_its_content` |
| 31 `deref.scope` | `rule_31_up_steps_walk_the_tree_and_members_are_transparent`, `rule_31_scope_errors` |
| 33 `deref.unloaded`, 37 `deref.load` | `rule_33_unloaded_and_rule_37_load_on_access` |
| 34 `deref.incomplete` | `rule_34_an_incomplete_container_answers_what_is_committed` |
| 35 `deref.resolved` | `rule_35_a_superseded_member_is_hidden_and_the_last_duplicate_wins` |
| 36 `deref.stable` | `rule_36_a_thunk_loaded_in_the_background_still_reads_unloaded` |
| 38 `deref.strict` | `rule_38_a_step_causes_a_load_only_through_a_child_request_or_a_load_deref` |
| 39 `deref.cycle` | no case: the walk exempts the asker's ancestors from the unloaded rule, so no plugin output reaches it; the check is in `run_deref` |
| 40 `child.kind` | `child_kind_and_consumed_reach_the_asker` |
| 41 `order.background`, 42 `order.invariance` | `rule_41_and_42_breadth_and_depth_load_the_same_rows_in_a_different_order` |
| 43 `api.load-on-access` | `rule_43_host_reads_load_on_access_and_peek_does_not`, `peek_never_loads_a_deferred_leaf` (Python) |
| 44 `order.wait` | `rule_44_a_background_node_that_waits_is_parked_and_the_next_one_loads` |
| 3, 4 (deref refs) | `rule_3_a_deref_of_a_reference_not_given_fails_the_step` |

Rules 45 to 50 have their cases, with the same names, in `rust/pparse-core/tests/driver.rs` and
`python/tests/test_driver.py` (`rule_45_...` to `rule_50_...`). The json plugin uses all of them; its runs with
budget one, fresh contexts and both hosts compare whole trees.
Rules 51 to 54 have theirs in `python/tests/test_identify.py`, against both hosts.
