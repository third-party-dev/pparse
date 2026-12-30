# Step messages v1

Compile `cddl/value.cddl` and `cddl/step.cddl` together. `Input` and
`Output` are message maps (see [cbor-profile.md](cbor-profile.md), "Messages").

## Node, source and offsets

`node` is the node the step runs for. Operations name it as `["self"]`.
`span` is the node's span; its `source` is the node's source. Every offset in
a message is absolute within the named source, never relative to the node.
Source ids are the host's store ids; a plugin learns them only from `span`,
from `ends`, from `source` replies to `derive` and from spans in its state,
fixed state or replies.

`ends` gives what the host knows about the end of each source: first the
node's source, then every other source that a window in this input reads.
`unknown` means no known length, `pending(n)` means `n` bytes are available
now and more may come, `final(n)` means the source is complete at `n` bytes.

## Where state lives: live state

A node's step state is a Value, and there are two places for it between steps.

- **In the message.** The output carries `state`, the host stores it with the node and gives it back in the
  next input. `live` is false. This is all a plugin needs, in any language, and suits a small state.
- **In the plugin's context.** The output has `live: true` and `state: null`: the plugin keeps the state in
  its own memory, under the node's reference, and the host stores nothing. The next input has `live: true`
  and `state: null`. Nothing is encoded, copied or decoded between steps, whatever the size of the state.

The state of a node's first step is the `init_state` of the request that made it, or null. One form is reserved:
`["probe", name]` starts a probe, which asks whether a file is in the plugin's format and has no node
([identification.md](identification.md), "The probe step"). `["map", offset, length]` asks where bytes of a mapped source are ("Maps"). So is `["judge", tag, offset]`, which asks the same about a place in a hunt ([hunting.md](hunting.md)).
`["fields", depth, kind, span, value]` asks where a node's value was read ([fields.md](fields.md)).

An output decides for itself, so a plugin may return live outputs for some nodes only. `done` and `failed`
end the state: such an output is never live, and its `state` is null unless there is something to keep.

A live state still has to be a Value when the node pauses. The host then sends an input with `live: true` and
`save: true` (no windows, no replies). The plugin answers with the state, `live: false`, no ops, no requests
and status `again`, and forgets it; the host stores it, and the node goes on later from that state, perhaps
in another context or process. The host asks for this when a node has to wait for something that is not there
yet, not between steps that follow each other. A plugin that returns live outputs must therefore be able to
write its state and read it back, and gives the same results however often it is saved.

A host that no longer needs the state sends the same input with a budget of 0 `bytes`, and ignores the answer. A plugin may then
answer with null: a codec has a window of many megabytes, which would be copied for nothing.

Parsed data does not belong in either state. It goes to the host with ops as soon as it is known, lives once
in the store, and is read by reference with `deref`. The state is only what is needed to go on: a position, a
stack, a partial token.

`python/thirdparty/pparse/examples/paragraphs.py` is a small plugin that does this, in another process.

A codec may return live outputs too. Its checkpoints carry a state of their own, so they do not need the one in the plugin.

## Containers that grow over several steps

One parser run can build a tree of any depth itself, without a child request for each container. A node
added with a span and then named by `["open", local]` stays unfinished: later steps add children to it, and
`["close", node, length]` finishes it and gives its final length (at most the length it was added with). A
container that begins and ends within one output needs neither; its `add` has the final span.

`["at", local, parent, ordinal]` gives a node from an earlier step a local name in this output, by its
position under its parent (ordinals count from 0 in creation order), so a plugin needs no noderefs in its
state. `parent` may be a local that an earlier `at` named, which leads down a chain of containers.

`done` with a node still open is an invalid output. If the node fails, the nodes it has open are marked
failed too: they hold what was read, and they were cut.

## Setting values

`set(node, path, value)` replaces the value at `path` inside the node's value. Each path item steps
into the value: a key into a map (a missing key is added at the last step) or an integer into a
list (an index equal to the length appends at the last step). A node's value starts as null, and a
key step into null starts a map. Any other path is an invalid output.

## Requests and replies

A request id is chosen by the plugin and is unique among the outstanding
requests **of the node** (not of the context, because contexts are
interchangeable). The host stores outstanding requests with the node, so they
survive context replacement, unload and saved state. An id may be reused
once its reply or window has been delivered. The host rejects duplicate,
unknown or out-of-scope ids as an invalid output.

| Request | Answer in the next `Input` |
|---|---|
| `bytes(id, ranges)` | one `window` per range, tagged with `id`; it may be shorter than asked (see `ends`) |
| `child(id, parser, fixed, init_state, span, required, want_value, kind)` | `["child", noderef, value or null, consumed]` when the child finishes; the value only if `want_value`; `consumed` is the length its `done` reported, so a parent that gave an open-ended span learns where the child ended |
| `derive(id, codec, params, inputs)` | `["source", id-of-derived-source]`; `codec` is a codec, a resolver, `join` or `fill` (see "Codecs"), or a map (see "Maps"); a byte-level patch passes `[target span, patch span]` |
| `node_value(id, ref)` | `["value", v]`, or `["error", ["scope", ...]]` for a reference the node was not given. A node asking for its own value, or an ancestor's, gets the value committed so far; any other node answers when it finishes |
| `skip(id, range)` | `["skipped", available]`: how many bytes of the range exist now, without reading them |
| `scan(id, pattern, range)` | `["scan", offset]` (absolute) of the first match inside `range`, or `["scan", null]` |
| `digest(id, algorithm, range)` | `["digest", bytes]`: 4 bytes big-endian for crc32 and crc32c, 32 for sha256 |
| `identify(id, name, range)` | `["value", [[parser, profile or null], ...]]`: what opens the range, by the rules a file is identified with ([identification.md](identification.md), "Inside containers"). `name` is the entry's name or path, empty if it has none |
| `child_at(id, ordinal)` | `["value", noderef]` of the asking node's own child with that ordinal (0, 1, 2, ... in creation order), or `["error", ["scope", ...]]`. Lets a plugin name a node it added in an earlier step, for an overlay or a `deref` |
| `deref(id, ref, path, op, load)` | `["deref", result]`: part of a committed tree (see "Reading trees" below). Answered at once from the store, except that `load: true` on an unloaded node answers after that node has loaded |

Four more, `sweep`, `judge`, `stats` and `contents`, are only for a hunt ([hunting.md](hunting.md)). In any other parse they are an invalid output.

Any request may instead be answered with `["error", error]`, for example a
child that failed or a range past a final end.

## Codecs

A codec is a plugin with role `codec`, run by the host as steps over a derived source; it has no node, and `node` in its
input only tells the streams of one codec apart. A codec whose state is large, such as a window of megabytes, keeps it live.
`derive(id, codec, params, inputs)` returns at once with `["source", id]`; the host decodes only
when someone reads the derived source (`bytes`, `skip`, `scan`, `digest`, a span as fixed state), until the
output covers the read, and keeps the output in a bounded window. The source's end is `unknown` until the
codec finishes, then `final(n)` (also when it failed: the output so far is the prefix).
A host keeps the error of a codec that failed with its source, and gives it to whoever finds the source's bytes
short (the `get --bytes` command says it after how many bytes there are). When a codec's input is itself a derived
source that failed, the reads of that input come back short and the codec's own end is only a consequence: the run
ends with the error of the input instead.

The unipath of a derived source is `<input source>#dat+<codec>:/`; a `name` text entry in a map of params
replaces `<codec>` (a gzip member's data is `dat+gzip:/`, its codec being deflate). Codecs ignore `name`.

A codec takes one input span, or as many as its manifest says (`inputs`). An input can be a derived source itself, so a decoder
that needs what another one made (an update of a model that is coded with the levels of the update before) gets it as an input. The
host refuses a `derive` with more spans than that. The first input is the one that is decoded: `consumed`, checkpoints and the unipath
are about it. The derivation in the store has all of them.

Each codec step gets the ordinary `Input`: `fixed` is the derive `params`, `span` is the input span
(from the point decoding resumed), `inputs` has the whole spans of the others and is left out if there are none, `state` is the codec's state (`null` at the start), `windows` answer its
`bytes` requests (the only request a codec may make; a range is clamped to the input that it begins in, and nothing else can be read). The step
output may carry two codec-only operations:

- `["emit", data, null / [input_offset, state]]` appends `data` to the output. With a checkpoint, `state` is the
  decoder state valid after `data` and `input_offset` the absolute input offset at which decoding resumes
  with that state; the host stores it as a checkpoint row at the current output offset.
- `["hole", length, error]` appends `length` bytes of output that could not be produced. They are not zero
  bytes: reads end before a hole, are empty inside it, and later output stays addressable.

Any other operation from a codec, or `emit` and `hole` from a parser, is an invalid output. `done(consumed)`
ends the stream: `consumed` is the number of input bytes used from the start of the span. `failed` ends it
with the error; the output so far stays.

When a read is behind the kept window, the host resumes from the checkpoint with the greatest output offset
at or before the read (state delivered as `state`, span starting at its `input_offset`), or from the start
without one. `derived(id, source)` decodes to the end if needed and replies
`["derived", length, consumed, error]`: `consumed` is the input bytes the codec used (null if it did not
finish cleanly), `error` the error that stopped it. A container that wraps a codec (gzip) uses it to find
what follows the compressed data.

`join` is a codec that every host has itself, not a plugin. It takes one or more input spans, and null as params. The derived source
is the bytes of the spans one after the other; its end is `final` at once, with the sum of their lengths, and a read goes to the
spans that it touches and no others. A read ends early where a span does, or at a hole in one. Its unipath is that of the first
span with `#dat+join:/`, and its nesting is one more than the deepest input's (host-semantics rule 53).

`fill` is the other codec that every host has itself. It takes no input, and `[value, length]` as params: 1 to 65536 bytes, and a length that
is a multiple of theirs. The derived source is the value over and over, and its end is `final` at once. A read makes the bytes that it
is about and no others, so the length costs nothing. Its unipath is `dat+fill:/`; as with other codecs, the params are in its derivation.

## Maps

A disk image holds a disk of a terabyte in pieces of some kilobytes, in any order, and most of it is nowhere, since nothing was ever written there. A codec would have to make all of it from the beginning, and `join` would need the list of all pieces.
A **mapped source** is read where somebody reads it: the host asks a plugin where these bytes are.

`derive(id, plugin, params, inputs)` makes one if `params` is a map with the entry `map`, a number: the length of the source, whose end is `final` at once. The plugin has the role `map` in its manifest, and can be a parser, too. The first input is what the source is made from, and the
others (as many as the manifest's `inputs` allows) are what it is built on, such as the image under it. The other entries of `params` are for the plugin; `name` is for the unipath, as with a codec.

**The map step** is a question like a probe: nothing carries over but what is said here. `node` is as for a codec, `fixed` are the params, `span` is the first input and `inputs` has the others. The first state is `["map", offset, length]`: where are the bytes from `offset` on, of which `length` are wanted now?

- `wait` with `bytes` requests asks for bytes of the inputs, clamped as for a codec (if several inputs have the place where a range begins, or end there, to the one that goes on the furthest), and the state goes on as the plugin leaves it. A question has at most 8 steps and asks for at most 1 MiB in all of them.
- `done` ends it. Its state is a list of 1 to 4,096 **pieces**. The first begins at `offset`, and each one where the one before it ends:

| Piece | The bytes are |
|---|---|
| `[n, ["span", span]]` | these `n` bytes of an input |
| `[n, ["fill", value]]` | the byte `value`, `n` times |
| `[n, ["codec", codec, params, span, skip]]` | what the codec makes of a span of an input, without the first `skip` bytes. `skip + n` is at most 16 MiB |
| `[n, ["missing", error]]` | not there, for the reason that `error` gives. They are a hole as in rule 28, and never zeros |

- `failed` says why the question has no answer. The source can't be read at `offset` then.

A plugin should answer for more than what is wanted if the tables that it read say more, and joins pieces that belong together: one of 512 MiB costs no more than one of 64 KiB. The pieces may end before the wanted length, and what is behind the end of the source is cut off.

**An answer depends only on the params and the inputs**, and those to two questions must agree where both say something, since the host asks again for what it has let go. A table that points outside of its file is a `missing` piece with `malformed`, or `truncated` if the file is cut there.

What the host does:

- It keeps the answers with the newest 65,536 pieces, and 1,024 decoded blocks with at most 32 MiB. If more of a kept block is wanted than was decoded, it is decoded from the beginning, up to 4 times what was kept or what is wanted, whichever is more, but not beyond 16 MiB. That changes no answer. In a hunt, all that is decoded counts, so each host does this in the same way.
- A read ends before a piece that can't be read. A piece outside of an input, or anything else that isn't allowed here, is the error `internal`, "malformed map output"; a trap is "map trapped"; too many steps or bytes are `limit`, "the map asks for too much". `why` a read is short is said as for a codec.
- A codec of a piece is run as in "Codecs", with one input, up to the bytes that are needed. A codec that ends before them gives its error, or `truncated`.
- `scan` and `sweep` step over long runs of one value ([hunting.md](hunting.md), "sweep").
- No piece and no block is in a store dump: it has the derivation, as for each derived source. The nesting is one more than the deepest input's (rule 53).

## What the user gives beside the file

Some files cannot be read alone. A host has parameters for what the user knows and the file does not say (`--earlier`, `--shapes`, `--volumes` on the
command line, `give` in the libraries); it never guesses them. Each has a name and one or more unipaths, which the host resolves to spans.
A parser names those that it understands in its manifest (`takes`). A parser that has no fixed state of its own, or a `thunk`, `child` or
profile whose fixed state is empty, then gets `{name: [span, ...], ...}` as its fixed state, with the names in alphabetical order, and
reads those spans with `bytes`. A parser that takes none of them gets null as before, and a command where nobody took what was given ends
with an error.

| Name | Meaning |
|---|---|
| `earlier` | the updates that came before this file, in any order |
| `shapes` | a model whose tensors have the shapes that the file leaves out |
| `volumes` | the other files that a disk image needs, or the other physical volumes of its group, in any order |

The fixed state is in the store and the derivations name their inputs, so a dump says which other files were read.

## Node kinds of children

`add` names its node's kind. `child` and `thunk` carry `kind` too (`null` means `"node"`), so the node row
has its kind before its first step and an unloaded node is typed: a parent that asks json for an object
names the child `"object"`. A step can't change a node's kind later.

## Reading trees: deref

A plugin reads another node's tree, or its own, with `deref`; it never links another parser's code to
interpret data that a child parser has already parsed. The host answers from committed rows; no plugin
runs, except that `load: true` loads an unloaded node first (host-semantics rules 30 to 40).

**Tree convention.** The host is format-agnostic and reads trees through node kinds:

| Kind | Role | Children | Value |
|---|---|---|---|
| `"object"` | a container of keyed members | `"member"` nodes, in document order | anything, usually null |
| `"member"` | one key and its value | exactly one: the member's value | the key (normally text) |
| `"array"` | a container of items | the items, in order | anything, usually null |
| any other kind | a leaf | not reachable by path steps | the leaf's value (any Value, including a span or a noderef) |

A `"member"` node is transparent to paths: a key step on an object lands on the member's single child, an up
step from that child lands on the object, and a `deref` whose `ref` is a member addresses its child. A
member whose child is not committed yet is treated as absent; a member whose child is unloaded leads to
`["unloaded", ...]`.

**Path steps.** A text step selects the member of an object whose key equals it; an integer selects an
array item by position; `null` moves to the parent. A path may be empty (the node itself) and may mix up and
down steps. Keys that are not text (for example `EncodedText` from invalid UTF-8) are reached by position
through `keys` and `values`.

**Content.** What a parser makes of an entry's bytes goes under that entry, never beside its container: an
archive's entry (a leaf) has a `data` node, and the document parsed from it is a thunk or child below that.
The content of a leaf is found by going to its only child, and on in the same way, up to a container or the last
node on the way that a parser made; a leaf with nothing parsed under it has none. A text or integer step on a
leaf, and `keys` and `values` of one, start from its content, so `[3, "key"]` on an archive reads `key` of the document in entry 3.

**Operations and results.**

| `op` | on a leaf | on an array | on an object |
|---|---|---|---|
| `"value"` | `["scalar", v]` | `["array", n, ref, complete, v]` | `["object", n, ref, complete, v]` |
| `"content"` | as `"value"`, of what was parsed from the leaf (below), or `["missing"]` | as `"value"` | as `"value"` |
| `"len"` | `["len", n, true]`: code points of text, bytes of bytes, encoded text or a span; other leaves are `unsupported` | `["len", n, complete]` | `["len", n, complete]` |
| `["keys", from, count]` | of its content, else `unsupported` | `unsupported` | `["list", [["scalar", key]...]]` |
| `["values", from, count]` | of its content, else `unsupported` | `["list", [result...]]` | `["list", [result...]]` |

- Items of a list are described as `"value"` describes them, so the plugin learns each item's type and
  size and chooses where to look next. `keys(n, 1)` is Python's `keys()[n]`; `values(n, 1)` is `values()[n]`.
  A slice past the end returns the items that exist (possibly none).
- `n` is the number of items or keys committed so far; `complete` is true once the node that builds the
  container has finished (also after it failed or was truncated, where the length is final for now).
- `v` of a container is the value of its node: what its parser says about the container itself (the
  pickle parser says `"tuple"` or `"call"`, for example). It is not part of any path. Parsers keep it small,
  since every description of the container carries it.
- `["unloaded", ref, kind]`: the path reaches a node that is not loaded. With `load: false` the host
  stops there; the plugin can ignore it or ask again with `load: true`.
- `["missing"]`: no such key or index (yet, if the container is incomplete), or an up step past the top.
- A step that does not fit the node (a text step on an array, an integer step on an object, any step into a
  leaf) or an operation marked `unsupported` above is `["error", ["unsupported", ...]]`.
- Every `noderef` in a result (a container's `ref`, an unloaded node, a leaf that holds a noderef) is given to
  the asking node (host-semantics rule 3) and can be the `ref` of a later `deref`, with a shorter path. A
  noderef leaf is returned, not followed.
- An encoded `["deref", ...]` reply is at most 1 MiB; a bigger one is `["error", ["limit", ...]]` (ask for a
  smaller slice). This is a constant of the contract, not a host policy, so the answer is the same on every
  host.

A parent that asks for a child it will read by `deref` can leave out `want_value`, but then it is not told
when the child fails (host-semantics rule 19); the value of a container is small, so ask for it.

Several derefs can go in one output, each with its own id. The walk lives in the plugin's step state:
ask, return, read the replies in the next `Input`, ask again.

## Fixed state

The fixed-state digest is SHA-256 over the canonical CBOR encoding of the
fixed-state Value. Empty fixed state is `null`, whose digest is
SHA-256(`f6`) =
`h'b0b2988b6bbe724bacda5e9e524736de0bc7dae41c46b4213c50e1d35d4e5f13'`.
The examples below use a placeholder `D` instead of a real digest.

The first step on a fresh context carries `["full", digest, value]`; later
steps carry `["digest", digest]`. The plugin fails a step whose digest does
not match the fixed state it holds (status `failed`, code `internal`).

`fixed-source` in `child` and `thunk` says where a child's fixed state comes
from:

- `["inherit"]`: the parent's fixed state. Allowed only when the child's
  parser is the parent's parser; otherwise the host rejects the output.
- `["empty"]`: `null`. In a `child` request, the parser can then also be the name of a profile, since the names of formats are unique
  (hunting.md): the child gets the profile's parser and what the profile opens with, as if both had been asked for.
- `["profile", name]`: what a profile of the child's parser opens with, by the name an `identify` reply gave.
- `["value", v]`: `v` itself.
- `["span", s]`: the host reads the span, checks the decode limits and
  delivers a **byte string** with its bytes (a `.bfbs` or a
  `FileDescriptorSet` read in place by the plugin). A descriptor set does not say
  which message a file is, so pparse's bundles add its full name to the set as
  field 536870911, the last field number there is; other readers skip it.
- `["node", r]`: the host delivers the referenced node's value; the
  reference must be one the plugin was given.

The plugin never receives a span or node reference it has to dereference to
get its fixed state; the delivered Value is always self-contained.

## Status

- `again`: progress was made; call again. Requests are allowed.
- `wait`: no progress is possible until requests are answered. At least one
  request must be outstanding. Ops and a new state are allowed, so a step can
  report what it read from one window and ask for the next.
- `done(consumed)`: the node is complete. `consumed` is the number of bytes
  from the start of the node's span the node used; the host shortens the
  node's span to it. Requests are allowed: queued children still load.
- `failed(error)`: the node cannot continue. Ops and state are committed,
  the node is marked failed with the error, and requests other than `child`
  are dropped (see host-semantics rule 18).

## Example

With `D` standing for a 32-byte digest, the first input on a fresh context is

```cbor-diag
{"node": 40004([7, 0]), "span": 40002([1, 0, 8]),
 "fixed": ["full", D, null], "live": false, "save": false, "state": 0, "windows": [],
 "replies": [], "ends": [[1, ["final", 8]]], "budget": [1, 1, 8]}
```

The plugin asks for the first four bytes and keeps its state unchanged.

```cbor-diag
{"live": false, "state": 0, "ops": [], "requests": [["bytes", 1, [[1, 0, 4]]]],
 "status": ["wait"]}
```

The next input carries the window:

```cbor-diag
{"node": 40004([7, 0]), "span": 40002([1, 0, 8]),
 "fixed": ["digest", D], "live": false, "save": false, "state": 0,
 "windows": [[1, [1, 0, 4], h'01020304']],
 "replies": [], "ends": [[1, ["final", 8]]], "budget": [1, 1, 8]}
```

The plugin records the four bytes as a child node and finishes, having
consumed them:

```cbor-diag
{"live": false, "state": 1,
 "ops": [["add", 0, ["self"], "magic", 40002([1, 0, 4]), h'01020304']],
 "requests": [], "status": ["done", 4]}
```

Each diagnostic example uses
`D = h'0000000000000000000000000000000000000000000000000000000000000000'`.

A parent (node 7) asked json for its header, `["child", 1, "json", ["empty"], null, 40002([1, 8, 56]),
true, false, "object"]`. The child (node 9) finished after 48 bytes; the next input says so:

```cbor-diag
{"node": 40004([7, 0]), "span": 40002([1, 0, 64]),
 "fixed": ["digest", D], "live": false, "save": false, "state": 4, "windows": [],
 "replies": [[1, ["child", 40004([9, 0]), null, 48]]],
 "ends": [[1, ["final", 64]]], "budget": [1, 16, 4096]}
```

The parent moves on and reads one tensor's dtype from the json tree:

```cbor-diag
{"live": false, "state": 5, "ops": [],
 "requests": [["deref", 2, 40004([9, 0]), ["layer.weight", "dtype"], "value", false]],
 "status": ["again"]}
```

The host answers from the committed rows of node 9 without running a plugin:

```cbor-diag
{"node": 40004([7, 0]), "span": 40002([1, 0, 64]),
 "fixed": ["digest", D], "live": false, "save": false, "state": 5, "windows": [],
 "replies": [[2, ["deref", ["scalar", "F32"]]]],
 "ends": [[1, ["final", 64]]], "budget": [1, 16, 4096]}
```

The parent records the tensor as an unloaded leaf with its data span and finishes:

```cbor-diag
{"live": false, "state": 6,
 "ops": [["add", 0, ["self"], "tensor", 40002([1, 56, 8]),
          40003([["name", "layer.weight"], ["dtype", "F32"]])]],
 "requests": [], "status": ["done", 64]}
```
