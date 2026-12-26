# FORMAT: flexbuffers (container)

Status: parsed   Updated: 2026-12-08
(parsed = `thirdparty.pparse.lazy.flexbuffers` reads every assigned type and agrees with the reference Python reader on the generated samples of `tests/labs/flexbuffers`. No buffer from a real model file has been read)
Blocked: none
Producer(s): any FlexBuffers builder (C++ `flexbuffers::Builder`, Python `flatbuffers.flexbuffers`, Java, Rust, Dart, Swift, JS); in model files the TFLite and Circle converters        Extensions: none        Backlog: TASK-18.12

FlexBuffers is the schema-less binary encoding of the FlatBuffers project. It is a container, not a model
format: it has no tensor, graph or provenance tier of its own. In model files it appears embedded, as the
`custom_options` byte vector of TFLite and Circle operators (`custom_options_format = FLEXBUFFERS`) and as
`ENN_NPUOptions` in ENNC ([FORMAT-tflite.md](FORMAT-tflite.md), [FORMAT-circle.md](FORMAT-circle.md),
[FORMAT-nnc.md](FORMAT-nnc.md)). Decoding those attributes is the work of the format tasks (TASK-77, TASK-27,
TASK-52), not of this container.

The data is written **leaves first**. The root is the last bytes of the buffer and every child lies before its
parent, reached through an unsigned backwards offset. A reader therefore needs the end of the buffer before it
can start.

## Sources
| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| https://raw.githubusercontent.com/google/flatbuffers/master/include/flatbuffers/flexbuffers.h (accessed 2026-12-08, read in full through a fetch agent) | official (reference implementation) | `Type` and `BitWidth` enums, `PackedType`, `Reference`, `GetRoot`, `Builder`, `Verifier` | Apache-2.0. Facts only |
| https://flatbuffers.dev/internals/ , FlexBuffers section (accessed 2026-12-08) | official (docs) | byte examples for a scalar root and a vector, "the width is always determined by the parent", little endian | The `/flexbuffers/` usage page was not read |
| https://raw.githubusercontent.com/lutzroeder/netron/main/source/flexbuffers.js (accessed 2026-12-08) | RE (third-party reader) | root detection, every type code it reads | MIT. Differs from C++ on type 15, see Structures |
| `flatbuffers` 23.5.26 Python package, module `flatbuffers.flexbuffers` (installed locally) | official (builder), used as oracle | the nine generated buffers under Test vectors | Lab and oracle use only; never imported by pparse or its unit tests |

## Versions
The data has no version field. One layout is known. Type 15 (`FBT_VECTOR_STRING_DEPRECATED`) is deprecated
but still readable; types 27 to 35 are unassigned.

## Samples
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| nine generated buffers (3 to 344 B) | not kept | - | - | generated 2026-12-08 | n/a | `flatbuffers.flexbuffers.Dumps(...)` and `Builder`, see Test vectors |
| real `custom_options` from a TFLite or Circle model | - | - | - | none found yet | - | `tests/data/models/yolo/yolov5su_float32.tflite` not checked for custom ops |

## Schema and family
- Schema: none. The format is self-describing; the type table below is the whole "schema".
- Netron reader: yes, `source/flexbuffers.js` (used by `tflite.js` and `circle.js` for `custom_options`).
- Family (SKILL §4): none of the catalog rows. Closest templates: `lazy/msgpack` for the value layout
  (plain scalars, container nodes, deferred payloads, pairs form) and `lazy/flatbuffers` for children that
  are found by offset and so need not be loaded.

## Identification
- Magic / signature: **none**. No magic, file identifier, version or extension (E5: none in the header or docs).
- Cheap structural checks, all on the last bytes: size >= 3; last byte (root byte width) in {1, 2, 4, 8};
  the byte before it is a packed type with an assigned type code; root width + 2 <= size. These hold for
  about 1 file in 100 of random data, so they are not evidence on their own.
- Stronger check: walk every reference from the root with the offset rules of Hostile input below. In all
  nine generated buffers the located spans cover the buffer except for runs of fewer than 8 bytes.
- Distinguish from: everything. Any format whose last byte is 1, 2, 4 or 8 passes the cheap checks.
- Probe design (TASK-18.12 decision D9): no operation may need the whole file, so the probe looks only at the
  tail of the scanner's bounded sample with a fixed budget of references. `Rank.STRUCTURE` when the footer is
  valid, the root is a map or a vector, and no offset rule is broken within the budget. No `EXTENSION` rank
  (no extension exists). Otherwise no match. The normal entry is `Parser.from_reader` over the byte vector
  of the embedding format.

## File map
Regions of the buffer `{"a": 1, "b": [1, 2, 3], "s": "hi"}` (33 bytes, test vector `map`):
| Offset | Length | Name | Type/Encoding | Evidence | Parsed? |
| --- | --- | --- | --- | --- | --- |
| 0 | 2 | key `a` | NUL-terminated | E3 (keys vector offset resolves here) | yes (key Node) |
| 2 | 2 | key `b` | NUL-terminated | E3 | yes |
| 4 | 7 | vector `[1,2,3]` | size, 3 elements, 3 type bytes, width 1 | E3 (map value offset resolves to 5) | yes |
| 11 | 2 | key `s` | NUL-terminated | E3 | yes |
| 13 | 4 | string `hi` | size, 2 bytes, NUL | E3 | yes |
| 17 | 4 | keys vector | size 3, three offsets, width 1 | E3 (size equals the map size) | yes |
| 21 | 9 | map | keys offset, keys width, size, 3 values, 3 type bytes | E3 | yes |
| 30 | 3 | root | offset to 24, packed type 0x24 (map, width 1), root width 1 | E3 | yes |

Every byte is located. Buffers with mixed widths have short runs that no reference reaches (test vector
`misc`: bytes 1..3 and 323, all zero in that sample). The builder's `Align` writes zero bytes there, but a
reader cannot tell them from data: the view reports them as `opaque` regions.

## Structures
All integers are little endian. `W` is a byte width: 1, 2, 4 or 8.

**Packed type** (1 byte): `bit_width | (type << 2)`. Byte width = `1 << (packed & 3)`.

**Root**: the last byte is the root byte width `Wr`; the byte before it is the root's packed type; the
`Wr` bytes before that are the root slot, at `size - 2 - Wr`.

**Slot**: an inline value or an offset, stored in the width of its *parent* (root width, vector width or
map width). An offset is unsigned and points backwards from its own location: `target = slot_location - value`.
The width in the packed type is the width *at the target*: of the size prefix and elements of a vector, map,
string or blob, and of an indirect scalar. For an inline type it is not used for reading.

**Types**
| Code | Name | Inline? | Layout at the slot / at the target `T` (width `W` from the packed type) |
| --- | --- | --- | --- |
| 0 | NULL | yes | slot value ignored |
| 1 | INT | yes | signed integer of the parent width |
| 2 | UINT | yes | unsigned integer of the parent width |
| 3 | FLOAT | yes | float of the parent width: 4 = binary32, 8 = binary64. Widths 1 and 2 have no defined float encoding (C++ reads them as integers, Netron throws) |
| 4 | KEY | no | bytes at `T` up to a NUL; no size; width in the packed type is always 1 |
| 5 | STRING | no | size at `T - W`; `size` bytes at `T`; one NUL after them, not counted |
| 6, 7, 8 | INDIRECT_INT, _UINT, _FLOAT | no | one scalar of width `W` at `T` |
| 9 | MAP | no | keys offset at `T - 3W` (relative to its own location), keys byte width at `T - 2W` (a byte count), size at `T - W`, `size` value slots at `T`, `size` packed-type bytes at `T + size*W`. The keys are a typed vector of KEY with its own size prefix in the keys width. Builders sort keys by `strcmp` |
| 10 | VECTOR | no | size at `T - W`, `size` slots at `T`, `size` packed-type bytes at `T + size*W` |
| 11, 12, 13 | VECTOR_INT, _UINT, _FLOAT | no | size at `T - W`, `size` scalars of width `W` at `T`; no type bytes |
| 14 | VECTOR_KEY | no | size at `T - W`, `size` offsets of width `W`, each to a key |
| 15 | VECTOR_STRING_DEPRECATED | no | as 14. The element has no width for a string's size prefix, so C++ reads the elements as keys (to the first NUL); Netron reads a 1-byte size. Follow C++ |
| 16..24 | VECTOR_INT2, UINT2, FLOAT2, INT3, UINT3, FLOAT3, INT4, UINT4, FLOAT4 | no | no size; `n` scalars of width `W` at `T`. `n = (code - 16) // 3 + 2`, element type = `(code - 16) % 3 + 1` |
| 25 | BLOB | no | size at `T - W`, `size` bytes at `T`, no terminator |
| 26 | BOOL | yes | parent width, non-zero is true |
| 27..35 | unassigned | | |
| 36 | VECTOR_BOOL | no | size at `T - W`, `size` values of width `W` |
| >= 37 | invalid (`FBT_MAX_TYPE` = 37) | | |

Typed vector code = element code + 10 (so 36 for BOOL).

**Sharing.** Builders pool keys by default (`BUILDER_FLAG_SHARE_KEYS`) and strings on request; `ReuseValue`
shares any value. Several parents then hold offsets to the same target (E3: test vector `maps`, two keys
vectors point at the key at offset 0). The data is a graph without cycles, not a tree.

**Alignment.** The C++ builder aligns a value to its width before writing it; its `Verifier` checks the
alignment of targets by default. Netron does not. A reader does not need alignment.

### Hostile input
The reference reader trusts the buffer; its `Verifier` is optional. Rules for pparse, each derived from the
write order (a child is complete before its parent starts):
- A target must lie inside the buffer, and its prefix must not start before offset 0.
- A child's target must be lower than the target of the container that holds the slot. A builder always
  satisfies this; it rules out cycles and bounds the depth by the buffer size. For the root slot the target
  may equal the slot: an empty root value has offset 0, and so does the keys offset of an empty map.
- `size * W` (plus `size` type bytes, plus the prefix) must fit between the target and the end of the buffer
  before any slot is read or any node is made.
- A key must end (NUL) before the end of the buffer.
- Sharing lets a few bytes describe a huge tree (a vector whose two slots point at the previous vector,
  repeated `n` times, unfolds to `2^n` values). The number of container nodes of one parse is capped; the
  C++ `Verifier` uses `max_vectors = buffer length` and `max_depth = 64` for the same purpose.

## Tensors, Graph, Provenance metadata
None: a container.

## Companion files and dependencies
None. Embedded in FlatBuffers files (TFLite, Circle, ENNC); `lazy/flatbuffers` exists.

## Schemas
None shipped.

## Inferences
| Claim | Evidence | Counter-evidence checked |
| --- | --- | --- |
| Root trailer, packed type, backwards offsets, vector/map/string/blob/key layouts | E3: every offset in the nine generated buffers resolves to the start of the expected structure, and sizes equal the element counts | Agrees with `flexbuffers.h` and with Netron |
| Width of a slot comes from the parent, width at the target from the packed type | E3: `mixed` (root width 1, vector width 4) and `misc` (string size prefix width 2 inside a width-2 vector, typed vector width 1) | - |
| A child's target is lower than its parent's | E2: true in all nine buffers; follows from the builder's write order | Not stated in any source; a hand-made buffer could break it and the C++ reader would still read it |
| Unlocated runs are shorter than 8 bytes | E1: two runs in `misc` (3 bytes and 1 byte), none elsewhere | Not a rule of the format; `ReuseValue` or a custom writer can leave any bytes unreferenced |

## Open questions / next session
1. No real `custom_options` buffer has been read. Find a TFLite or Circle model with a custom or flex op and
   parse its options (belongs to phase 4 of the plan, or to TASK-77).
2. Float slots of width 1 or 2: no writer is known to emit them. The parser keeps the raw bytes in an
   invalid node and decodes nothing.
3. Whether any writer emits children after their parent. None known; the parser rejects such a reference.
4. The Windows hole query (`lib/sparse.py`) has never run on Windows. Its control code values were not found
   on Microsoft's documentation pages. The same pages say ReFS does not support the query, in which case
   pparse treats the whole file as stored.

## Test vectors
Generated on 2026-12-08 with `flatbuffers.flexbuffers` 23.5.26 (hex, whole buffer):
| Name | Value | Bytes |
| --- | --- | --- |
| `int13` | `13` | `0d 04 01` |
| `f32` | `0.5` | `00 00 00 3f 0e 04` |
| `dbl` | `0.1` | `9a 99 99 99 99 99 b9 3f 0f 08` |
| `blob` | `b"\x01\x02\x03"` | `03 01 02 03 03 64 01` |
| `vec` | `[1, 2, 3]` | `03 01 02 03 04 04 04 06 28 01` |
| `big` | `[1, 70000]` | `02 00 00 00 01 00 00 00 70 11 01 00 06 06 0a 2a 01` |
| `mixed` | `[1, "hi", 2.5, True, None]` | `02 68 69 00 05 00 00 00 01 00 00 00 0b 00 00 00 00 00 20 40 01 00 00 00 00 00 00 00 06 14 0e 6a 02 19 2a 01` |
| `map` | `{"a": 1, "b": [1, 2, 3], "s": "hi"}` | `61 00 62 00 03 01 02 03 04 04 04 73 00 02 68 69 00 03 12 11 09 03 01 03 01 14 0c 04 28 14 06 24 01` |
| `maps` | `[{"k": 1}, {"k": 2}]` (key shared) | `6b 00 01 03 01 01 01 01 04 01 0a 01 01 01 02 04 02 0a 04 24 24 04 28 01` |
| `misc` | vector of IndirectInt(5), IndirectFloat(1.5), typed vector `[1,2,3]`, fixed vector `[1.0, 2.0]`, a 300-character string | 344 bytes; root `0f 29 01`; elements at 326, targets 0, 4, 9, 12, 22; types `18 22 2c 4a 15`; unlocated bytes 1..3 and 323 |

## Parser
Code: `lazy/flexbuffers` (value layout and options in its docstring), `view/flexbuffers.py`
(`pparse flexbuffers view PATH`; `to_python()`, `regions()`, `coverage()`, `issues()`).

- The end of the data is the end of the extraction's range; while that is pending the root waits.
- Reads: a trailer, a prefix, one slot and its type byte, one key, or one payload. Never the buffer.
- Missing data (a sparse-file hole, found with `Data.data_extent`): only the nodes that point into it stay
  unloaded; loading one raises `EndOfDataException` until the bytes are stored. A map with a missing key is
  a list of `[key, value]` pairs with an unloaded key node, and becomes a dict when its keys have loaded.
  A complete file that was stored sparse has holes where whole blocks are zero; payloads there report as
  missing.
- Limits: `max_nodes` (1,000,000) nodes and 16 times as many container elements, both also at most 64 per
  byte of data; beyond a byte budget (16 per byte of data plus 64 MiB) payloads are no longer read eagerly.

Coverage: 33 of 33 bytes on test vector `map`; 340 of 344 on `misc` (opaque: bytes 1..3 and 323).
