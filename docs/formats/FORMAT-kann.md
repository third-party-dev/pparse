# FORMAT: kann

Status: graph   Updated: 2026-12-22
(identified = magic confirmed on two samples' first/last 4 KiB; structures from sources only)
Blocked: none (FlatBuffers parser exists in `lazy/flatbuffers`; schema is an official `.fbs`, needs a license check before shipping)
Producer(s): Kalray KaNN toolchain (the "KaNN" SDK in AccessCore Embedded / ACE; generator is a Python wheel). Exact command that emits `.kgraph` not found in the sources read.   Extensions: `.kgraph` (real samples), `.kann`, `.bin` (Netron registration only)        Backlog: TASK-40

Resolution: "kann" in TASK-40 and `ident/extensions.py:339-350` is the
**Kalray KaNN graph file** (`.kgraph`): a FlatBuffers file with file
identifier `KaNN`, read by Netron's `source/kann.js`. It is **not** the
attractivechaos/kann C library model file (`.kan`, magic `KAN\1`), which is a
different, unrelated format that Netron does not read and that is not in the
`exts` list. The ident entry is wrong in three places: (1) its link
`https://github.com/ericjang/kann` returns HTTP 404 (accessed 2026-12-04),
(2) its maintainer "Eric Jang / OSS" and purpose "minimalist C++ neural network
library" describe neither project (attractivechaos/kann is a C library; KaNN is Kalray's), and (3) its note "Custom JSON/Text for model
definitions" is wrong, the file is binary FlatBuffers. The extension list
`['.kann', '.bin', '.kgraph']` and the comment `[/^....KaNN/]` are copied from
Netron's registration (`source/view.js:7344`:
`this.register('./kann', ['.kann', '.bin', '.kgraph'], [], [/^....KaNN/])`),
which is the real origin. It is a distinct file format, not a duplicate of
another task. The `.kan` library format is recorded under "Related format"
below so Phase B does not need to rediscover it.

## Sources
Access date for all web sources: 2026-12-04. Netron = local checkout at commit dd82f5d (2026-12-03).

| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| `netron/source/kann.js` (198 lines) | RE reader, validated by Netron CI samples | Match = FlatBuffers identifier `KaNN` (`kann.js:7-8`); graph/node/param/attribute decoding (`kann.js:36-190`); quantization = `scale` + `zero_point` params (`kann.js:117-121`) | Netron license: MIT (not re-checked here). Netron has a reader: yes |
| `netron/source/kann-schema.js` (101 lines) | Generated from the official `.fbs` by `tools/flatc.js` (`netron/tools/kann:14-20`) | Tables Model, Graph, Arc, Node, Param, Attribute, Data (`kann-schema.js:4-86`), `file_identifier 'KaNN'` (`kann-schema.js:6`) | Netron bundles a schema: yes |
| `netron/source/kann-metadata.json` | RE | 21 op types in 6 categories (Activation, Layer, Normalization, Pool, Shape, Transform), e.g. ConvolutionCV2, DepthwiseConvolution, Resize, LRN, LayerNorm | Netron-curated, not a complete op list |
| https://raw.githubusercontent.com/kalray/kann-models-zoo/main/utils/third-party/kann.fbs (fetched; 920 bytes) | Official `.fbs` | Same tables as the Netron schema, identical field order; `root_type Model; file_identifier 'KaNN';` | Lives in a repo licensed Apache-2.0 (repo LICENSE), but the file itself carries no license header. Reliability: official |
| https://github.com/kalray/kann-models-zoo (README) | Official | Repo scope: networks "ready to compile & run" on Kalray MPPA; KaNN = SDK in ACE with a wheel-based generator and a runtime; current badges ACE 6.1.0 / KaNN 5.6.0; TF/TFLite unsupported from ACE 6.0.0 | README does not mention `.kgraph` or FlatBuffers (WebFetch summary) |
| `netron/test/models.json` (entries near line 2436-2470) | Sample list | Public `.kgraph` samples: googlenet-fp16, mobilenet-v2-fp16, resnet50-v1.5-mlperf-quantized-fp16, squeezenet-v1-fp16, yolov3-fp16 | Netron issue https://github.com/lutzroeder/netron/issues/1408 |
| `ident/extensions.py:339-350` | Seed (wrong, see Resolution) | exts, comment of Netron regex | Do not trust maintainer/link/notes |
| https://github.com/attractivechaos/kann, `kann.c`, `kautodiff.c` (raw, fetched) | Official source of the *other* "kann" | `.kan` library format (see Related format) | MIT licence (LICENSE.txt, "The MIT License", Dana-Farber / Broad) |

Not found / not searched: any prose spec of the `.kgraph` file other than the `.fbs`; Kalray SDK documentation (likely behind registration; not read).

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| none recorded in the schema (no version field in any table) | KaNN 5.6.0 / ACE 6.1.0 are the current toolchain per the zoo README; which version produced the samples is unknown | unknown | see Samples |

The `.fbs` has no history in the sources read. Whether the repo's `kann.fbs`
changed over time (git log of `utils/third-party/kann.fbs`) was not checked.

## Samples
Public, from the Apache-2.0 kann-models-zoo repo (licence applies to the repo; per-file licence not stated). Nothing local in `tests/data` or `tests/labs` (searched by name for `*.kgraph`, `*.kann`, `*.kan`, `*.knn`, `*kann*`). Only first/last 4 KiB read, not stored in PKG.

| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| squeezenet-v1-fp16.kgraph | not computed (partial read) | 226384 B (Content-Length) | unknown | https://raw.githubusercontent.com/kalray/kann-models-zoo/refs/heads/main/utils/kann-graph/squeezenet-v1-fp16.kgraph | repo Apache-2.0 | KaNN generator, command unknown |
| mobilenet-v2-fp16.kgraph | not computed | 617408 B | unknown | same dir | same | same |
| googlenet-fp16.kgraph | not read | 545840 B | unknown | same dir | same | same |
| resnet50-v1.5-mlperf-quantized-fp16.kgraph | not read | 1779288 B | unknown | same dir | same | same (quantized: has `scale`/`zero_point` per `netron/test/models.json` assert) |
| yolov3-fp16.kgraph | not read | not checked | unknown | same dir | same | same |

Smallest is squeezenet at 226 KiB. Total of the four sizes checked is 3.1 MB. Generating one's own sample needs the Kalray KaNN toolchain (Python wheel under ACE), not checked for public availability.

## Schema and family
- Schema: **official**, FlatBuffers `.fbs` (`kann.fbs`), repo licence Apache-2.0 but the file has no header; shippable: probably yes (facts-only re-statement is fine regardless; copying the file into `data/fbs/kann/` should be checked with the user or by asking Kalray). Seven tables, namespace `kann`.
- Netron reader: yes (`source/kann.js`, `source/kann-schema.js`, `source/kann-metadata.json`).
- Family (§4 catalog): FlatBuffers. Parser to copy: `lazy/flatbuffers` with schema JSON under `data/fbs/<name>/` (rknn/mnn pattern, rendered with `flatc --binary --schema` then `reflection.fbs`, `data/fbs/README.md`). The `probe()` in `lazy/flatbuffers/__init__.py:222-234` currently knows `TFL3` and `.mnn` only; adding `KaNN` at head[4:8] would be the same shape as the TFL3 check.

## Identification
- Magic / signature: ASCII `KaNN` at **offset 4** (FlatBuffers file identifier), per `.fbs` (`file_identifier 'KaNN'`) and `kann.js:7-8`. Offset 0 is the u32 LE root-table offset. Confirmed on two samples, E3 (see Inferences).
- Cheap structural checks (<=4 KiB head): u32 LE at 0 (root table offset) is 8 or 12 in both samples and `< file size`; bytes 4..8 = `KaNN`. Root table starts with an i32 `soffset` to its vtable (vtable = root - soffset); in both samples the soffset is negative (vtable stored after the table, at 157522 and 465078, outside the first/last 4 KiB). Tail check: in both samples the last bytes are a NUL-terminated string (`Subview @<decimal id>`), not a magic; nothing checkable at the tail beyond that.
- Distinguish from: all other FlatBuffers files by identifier (TFL3, MNN names, `CIR0`, `ET12`, `ENNC`, `MSL0`/`MSL1` etc., `netron/source/view.js:7655-7660`). `.bin` is far too generic to be a signal; `.kann` appears only in the Netron registration. The `.kan` library format has `KAN\1` at offset 0 and is not FlatBuffers.
- Probe design: Rank.STRUCTURE on `head[4:8] == b"KaNN"` plus root offset sanity (`8 <= root < size`, as the MNN probe does); Rank.EXTENSION fallback for `.kgraph`. Weak signals: `.kann`, `.kgraph`. Do not use `.bin` alone.

## File map
Not covered in breadth pass beyond what the head/tail check showed (all unconfirmed beyond these):

| Offset | Length | Name | Type/Encoding | Evidence | Parsed? |
| --- | --- | --- | --- | --- | --- |
| 0 | 4 | root table offset (u32 LE) | FlatBuffers | E3 (8 and 12 in the two samples) | no |
| 4 | 4 | file identifier `KaNN` | ASCII | E3 | no |
| 8 | ... | tables, strings, vectors (flatc layout; mobilenet has 4 zero bytes at 8..12 before the root table at 12) | FlatBuffers | E1 | no |
| last bytes | | ends with NUL-terminated string `Subview @<id>` (the id looks like a Python `id()`, so the file is written by Python tooling; E1, weak) | | E1 | no |

Observed strings in the head include op/arc type strings such as `string[]`, `attributes`, `[0 (by 1)]`, `[0,1,..,999]` and names like `clus_04`; these are descriptive Attribute/Data `type` strings, not magic.

## Structures
Table fields are from `kann.fbs` (official) and `kann-schema.js:4-86` (same vtable slots: field index n at vtable offset 4+2n). Unconfirmed against bytes except the root.

| Table | Fields (in order) |
| --- | --- |
| Model | `graph: [Graph]` (root) |
| Graph | `arcs: [Arc]`, `nodes: [Node]`, `inputs: [string]`, `outputs: [string]` |
| Arc | `name`, `type` (strings), `attributes: [Attribute]` |
| Node | `name`, `type`, `inputs: [string]`, `outputs: [string]`, `attributes: [Attribute]`, `tensor: Param`, `relu: bool`, `params: [Param]` |
| Param | `name`, `type` (strings), `shape: [int]`, `value`, `scale`, `zero_point` (each a `Data`) |
| Attribute | `name`, `type`, `value: Data`, `attributes: [Attribute]` (recursive) |
| Data | `type`, `value_string`, `value_float: float64`, `value_int: int64`, `value_uint: uint64`, `list_string`, `list_float: [float64]`, `list_int: [int64]`, `list_uint: [uint64]` |

## Tensors
Unconfirmed, from `kann.js` / schema only.
- Tensors are `Node.params` (a `Param` per tensor): name, `type` string, `shape` (`[int]` = int32), and optional `value` as a `Data` table (`kann.js:113-121`). Data is *inline in the FlatBuffer* as `Data.list_*` vectors or scalars selected by the `Data.type` string (`kann.js:68-86`). There is no separate aligned blob region in the schema, so "offset+length" means the vector's position in the buffer. Whether weights are stored as `float64` lists (the only float vector is `[float64]`) or as something smaller was not checked; the fp16 sample sizes (0.2-1.8 MB) suggest compact storage but this is unverified.
- `Node.tensor` is in the schema but Netron does not read it (`kann.js` never touches `node.tensor`): meaning unknown.
- dtype: free-form strings. `Data.type` values Netron handles: `int`, `int8/16/32/64`, `uint`, `uint8/16/32/64`, `float`, `float16/32/64`, `string`, and the same with a `[]` suffix (`kann.js:68-86`). `Param.type` is displayed as-is and not decoded. Mapping to the decision-2 dtype registry will be string-based; the exact `Param.type` strings used in real files were not enumerated.
- Quantization: linear, `Param.scale` + `Param.zero_point` (both `Data`), only when both present (`kann.js:117-121`); per-tensor vs per-channel unknown.

## Graph
Unconfirmed.
- `Model.graph` is a **vector of graphs** (Netron exposes them as `modules`, `kann.js:43`), so multiple/sub-graphs are possible; how they relate is unknown.
- Edges are **by name**: `Graph.arcs` lists named values (name, type string, attributes); `Node.inputs`/`outputs` and `Graph.inputs`/`outputs` are arrays of arc names (`kann.js:51-60`). Constants/weights are node-local `params`, not graph initializers.
- `Node.type` is a string op name (Netron metadata lists 21 known ops). `Node.relu` is a fused ReLU flag that Netron expands into a synthetic `ReLU` node (`kann.js:128-131`). Attributes are recursive `Attribute` trees (`type == 'attributes'` nests, `kann.js:~95-100`).
- Control flow: none visible in the schema.

## Provenance metadata
Not in the schema (no producer/version field in any table). Node names such as `Subview @140303754632048` suggest Python object ids leaking into names; weak signal only. Not covered in breadth pass otherwise.

## Companion files and dependencies
None known. The `.kgraph` appears self-contained (weights as `Data` inside). Sources do not mention companion files for `.kgraph`; the zoo pairs networks with ONNX/YAML inputs, which are inputs to the generator, not companions of the `.kgraph`. No pparse-cont needed: FlatBuffers is already parsed by `lazy/flatbuffers`.

## Schemas
None shipped yet. Candidate: `kann.fbs` (official, 920 bytes) -> `data/fbs/kann/schema.json` via the README recipe in `src/thirdparty/pparse/data/fbs/README.md`.

## Inferences
| Claim | Evidence | Counter-evidence checked |
| --- | --- | --- |
| squeezenet-v1-fp16.kgraph and mobilenet-v2-fp16.kgraph are FlatBuffers files with identifier `KaNN` at offset 4 and root table offset 8 / 12 | E3: identifier matches the official `.fbs` and Netron; root offset is plausible (< size, 4-aligned); same 48-byte-region layout in both. Fingerprint check 2026-12-04, first 4 KiB. | Only the identifier and root offset were checked; vtable (at 157522 / 465078) is outside both windows, so no field was decoded. |
| The files end with a NUL-terminated string | E1: last 48 bytes of both tails end `...Subview @<digits>\0\0\0\0`. | Not a signature; do not use for identification. |

Negative findings: none (no mismatch). The `ericjang/kann` URL is a 404 (E-level n/a, source check).

## Open questions / next session
1. Decode the root table with the shipped schema (needs the whole buffer; vtable is far from the head) and confirm field names/order against real bytes: Graph count, node count, `Data.type` strings, how weights are stored (list type, endianness is FlatBuffers LE).
2. Enumerate `Param.type` / `Data.type` strings across the five public samples and the full op-type list (Netron metadata has only 21).
3. Why `Model.graph` is a vector and what multiple graphs mean; role of `Node.tensor` and `Arc.attributes`.
4. Check the licence of `kann.fbs` (no header) before shipping it; consider asking the user.
5. Is there a format version anywhere (attributes on a top-level node?) and which toolchain version wrote the samples.
6. Per-channel quantization: is `scale` a list?
7. Find how Kalray's toolchain exports `.kgraph` (command, option); not in the public README.
8. Whether `.kann` and `.bin` ever occur for this format in the wild (only the Netron registration says so).

## Related format (not TASK-40's file): attractivechaos/kann `.kan`
Out of scope for TASK-40 per the Resolution; recorded only for completeness. Source: `kann.c` and `kautodiff.c` raw files from https://github.com/attractivechaos/kann (accessed 2026-12-04; MIT). Unconfirmed on samples (none local, none fetched).
- Signature: `KANN_MAGIC "KAN\1"` at offset 0 (`kann.c:477`, written at `kann_save_fp`, `kann.c:479-486`; checked by `kann_load_fp`, `kann.c:496-518`).
- Layout from the source: magic (4 B), `kad_save` graph (`kautodiff.c:644-652`: int32 node count, then per node `ext_label` i32, `ext_flag` i32, `flag` u8, `n_child` i32, then for internal nodes `op` u16, `n_child` x i32 child indices, `pre` i32, `ptr_size` i32 plus ptr bytes, for leaves `n_d` u8 and `n_d` x i32 dims; `kautodiff.c:593-612`), then `x` (trainable vars) as raw `float` array, then `c` (constants) as raw `float` array (`kann.c:479-486`). Native-endian `fwrite` of C types, so no explicit endianness (a portability caveat). Extension seen in README examples: `.kan`.
- If this format is ever wanted, it needs its own task; it is a hand-written layout with a good source (effort S/M) and is a "Magic + header + raw data" shape with no catalog row.

## Test vectors
Not covered in breadth pass (no full decode). Head check data only: squeezenet-v1-fp16: root=8, identifier `KaNN`, size 226384; mobilenet-v2-fp16: root=12, identifier `KaNN`, size 617408.

Priority note: Phase A: status=identified schema=official netron=yes samples=public blockers=none family=FlatBuffers effort=S

## Implementation (2026-12-22)

Code: `data/fbs/kann/` (official `kann.fbs`, Apache-2.0, unchanged, plus rendered `schema.json`), probe and
`KANN_OPTIONS` in `lazy/flatbuffers`, `view/kann.py` (+ `view/fbs.py` helpers); CLI `pparse kann view`.
Oracle: `flatc --json` decoding (`tests/labs/kann/make_samples.py`), which also builds `tests/data/kann/tiny.kgraph`.

- Three zoo graphs (squeezenet-v1, mobilenet-v2, resnet50-v1.5 quantized) decode; node names/types and param
  names/types/shapes match `flatc` (run with `KANN_SAMPLE_DIR`). Samples not committed.
- **Finding:** those files have no weights. Every `Param` has `name`, `type`, `shape` and no `value`, so
  "weights inline as Data vectors" above is only what the schema allows. The view reads `value`, `scale` and
  `zero_point` when present (checked on the synthetic fixture only).
- **Finding:** `Graph.inputs/outputs` are empty in the zoo files; the view takes unproduced arcs as inputs.
- `ident/extensions.py` entry replaced (it described an unrelated project).

Coverage: the schema describes the whole buffer; no byte-level coverage number is computed.
