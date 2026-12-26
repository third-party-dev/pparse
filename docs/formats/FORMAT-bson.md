# FORMAT: bson (container)

Status: complete   Updated: 2026-12-07
(complete = every element type of BSON 1.1 is parsed and tested on generated data. No real file has been read)
Blocked: none
Producer(s): MongoDB drivers and tools, BSON.jl        Extensions: `.bson`        Backlog: TASK-18.3

BSON is a container, not a model format. Flux (TASK-37, [FORMAT-flux.md](FORMAT-flux.md)) is the first user; its
BSON.jl type tags are ordinary documents to this parser.

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| https://bsonspec.org/spec.html (v1.1, accessed 2026-12-07 through a fetch agent) | official (spec) | element types, binary subtypes, code_w_s | facts only |

## Samples
None real. `tests/unit/fixtures_bson.py` is a stdlib encoder.

## Identification
No magic. The probe reads the first int32 (document size) and walks the top-level element headers in the head.
- `STRUCTURE`: the walk passes, the document ends in 0x00 where that byte can be read, and its size is the file size, or the name ends `.bson` (concatenated documents).
- `EXTENSION`: the name alone.

## Structures
Little-endian. A file is one or more documents back to back.
`document = int32 size (all of it, >= 5), elements, 0x00`; `element = type byte, cstring key, value`.
`string = int32 length (with the NUL), bytes, 0x00`.

| Type | Name | Value bytes |
| --- | --- | --- |
| 0x01 | double | 8 |
| 0x02 | string | string |
| 0x03 / 0x04 | document / array | document (array keys "0", "1", ...) |
| 0x05 | binary | int32 length N, subtype byte, N bytes |
| 0x06 | undefined | none |
| 0x07 | ObjectId | 12 |
| 0x08 | bool | 1 (0 or 1) |
| 0x09 | datetime | int64 ms |
| 0x0A | null | none |
| 0x0B | regex | cstring pattern, cstring options |
| 0x0C | DBPointer | string, 12 |
| 0x0D / 0x0E | javascript / symbol | string |
| 0x0F | code_w_s | int32 total, string, document |
| 0x10 | int32 | 4 |
| 0x11 | timestamp | uint64 |
| 0x12 | int64 | 8 |
| 0x13 | decimal128 | 16 |
| 0xFF / 0x7F | min key / max key | none |

Binary subtype 2 (old) repeats an int32 length inside its N bytes; the parser leaves those 4 bytes in the data.

## Parser and view
Code: `lazy/bson/`, `view/bson.py` (`Bson`), `pparse bson view PATH`.

Tree:
- The root is a list of the top-level documents.
- double, int32, int64 (the width is not kept), string, bool, null and subtype 0 binary are plain values.
- A document or array is a node holding a dict or list. A repeated key, or an array key that is not the next index, turns it into a list of `[key, value]` lists (`ctx().pairs`).
- A binary of another subtype is a node holding `{"subtype": int, "data": node}`.
- Every other type is a node named by `ctx().kind`: raw bytes (ObjectId, decimal128), int (datetime, timestamp), `[pattern, options]`, `[namespace, id]`, str (javascript, symbol), `{"code", "scope"}` (code_w_s) or `None`.
- A key or string that is not valid UTF-8 stays bytes.
- A string or binary longer than `defer_bytes` (default 64 KiB; 0 defers every non-empty one) stays unloaded until `.value` is read.

Errors: data that ends early is `EndOfDataException` and can be resumed. A bad size, an element past its document, a
missing terminator or an unknown type is `UnsupportedFormatException`.

View: `documents`, `document`, `payloads()` (`path, kind, subtype, offset, length` for each payload with a node) and
`coverage()`.

Limits:
- No depth limit and no recursion.
- A file cut exactly between two documents loads as complete and does not resume when it grows.
- After an XML resume a payload node's `length()` can be too long; `ctx().size` and `payloads()` are right.

## Tensors, Graph, Provenance metadata
Not applicable to the container.

## Open questions
1. No real sample has been read.
