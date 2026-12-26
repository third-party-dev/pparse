# Store tables and dump v1

The tables are defined in `cddl/store.cddl`, compiled with the Value and step
schemas. They cover plan section 6.1 and everything a step can write:

| Plan 6.1 table | Rows | Fed by |
|---|---|---|
| sources | `source-row` with verification, derivation, holes, checkpoints | the host; `derive` requests; codecs |
| nodes | `node-row`, including `kind` and the `required` flag | `add` ops; accepted `child` requests; the host |
| fixed | `fixed-row`, each fixed state once, by digest | `fixed-source` in `child` and `thunk`; profiles |
| thunks | `thunk-row` | `thunk` ops; unload |
| overlays | `overlay-row` | `overlay` ops |
| values | not a dump table (below) | |
| (errors) | `error-row` | `error` ops; `failed` status |
| (pending requests) | `request-row` | requests not yet answered |

**Values.** The in-memory store keeps values in an arena with interned
strings and bulk bytes as spans (plan 6.1). That arena is a representation,
not a fact: the dump writes each node's `state` and `value` inline, as
Values, so interning and arena layout never change the dump.

**Node kind.** `kind` is the `kind` of the `add` op, or of the `child` request or `thunk` op that
created the node; when that `kind` is null the node's kind is `"node"`. A kind never changes after the node
is created. Kinds `"object"`, `"member"` and `"array"` carry the tree convention `deref` reads
([step-contract.md](step-contract.md), "Reading trees").

## Dump format

A dump is a CBOR sequence (RFC 8742) of independently encoded `dump-record`
messages. It starts with exactly one header and ends with exactly one end
record. Records appear in this table order, each table sorted by its key:

| Table | Sort key |
|---|---|
| source | (id) |
| node | (id) |
| fixed | (digest bytes) |
| thunk | (node id) |
| overlay | (source, emission-order) |
| error | (node id, ordinal) |
| request | (node id, request id) |
| stopped | at most one record, and only of a parse that has stopped (below) |

The header holds the version, 1, and after it the UUID of the parse as 16 bytes if the store has one ([identity.md](identity.md)).
Two parses of one file give the same dump but for that.

A key appears at most once. The store keeps only the current generation of a
row, so ids are unique. Each record follows the CBOR profile, so the same
store gives the same bytes regardless of allocation addresses, column layout
or hash-table order.

On import, every `noderef` must name a row with the same generation, every
`fixed-digest` must have a `fixed` row (except the digest of `null`), and
every `request-row` must belong to a node that exists. Span bounds and source
availability are checked by the host when the spans are used.

## A parse that has stopped

A parse that needs bytes of a file which are still to come stops ([host-semantics.md](host-semantics.md), rule 21a). The rows of the
tables say what it found and what it waits for. What only the host knows is in one more record, `stopped`, just before `end`; with
it another process can go on, and gives the dump that a parse of the whole file would have given. The record is a list of nine:

| Item | Holds |
|---|---|
| config | the root, the load order, the depth or null, and the substeps of a step's budget |
| given | the inputs that the caller named, with their spans |
| files | for each source of the kind `file`: its id, how many of its bytes were there, and the SHA-256 of what is compared of them |
| plugins | the id and the version of every parser and codec that the store names and the host has, sorted by id |
| frames | the stack, the root first: the node, its depth, what it does after its queue (`again`, `wait`, `done`), and the children that are still to load |
| runs | for each node that is open: whether it waits, whether its live session was lost, whether it was restarted, its open children, the replies it was not given yet, the requests that are not answered yet, and an output that cannot be checked yet, or null |
| links | for each child that somebody waits for: the child, who asked, the id of the request, and whether the value was asked for |
| waits | nodes waited for by `node_value` and `deref` requests: the node, who asked, the id of the request |
| ready | the nodes that can take a step |

- **Lengths.** The end of a file in the source table is `final`, with the length that it will have. How much is there is only in `files`.
- **What is compared.** All of the bytes that were there if they are at most 1 MiB. Of more, 16 stretches of 64 KiB: stretch `i`
  starts at `i * (there - 65536) / 15`, rounded down. A change between them is not noticed.
- **Windows** are not in the dump: a reply that is `null` stands for the windows of a `bytes` request, which are read again. Decoded
  bytes are not in it either: a derived source is decoded again when it is read, from its nearest checkpoint.
- **Order.** `runs`, `links` and `waits` are sorted by node id.
- **Going on is refused** if the record does not fit the store (a reference that is not current, a file the source table does not have,
  a stack that does not match the nodes that are open), if a plugin of the list is not there or has another version, or if the file is
  shorter than it was, longer than it should be, or not the same in what is compared. Nothing is guessed, and nothing is parsed again.
- A dump of a parse that has not stopped does not have the record, and is the same as before there was one.

An example dump is in [store-dump-example.cbor-diag](store-dump-example.cbor-diag):
one record per line, validated by `tools/validate.py`.
