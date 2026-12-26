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

An example dump is in [store-dump-example.cbor-diag](store-dump-example.cbor-diag):
one record per line, validated by `tools/validate.py`.
