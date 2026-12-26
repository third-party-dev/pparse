# FORMAT: tosa

Status: complete   Updated: 2026-12-23
(identify, tensors, graph, file map and coverage for 0.80 and 1.x files, binary and flatc JSON; checked on 3 public files from real producers)
Blocked: none
Producer(s): Arm's TOSA serialization library (`tosa_serialization_lib`, C++ and Python), used by MLIR TOSA tooling and by Arm's reference model; `flatc --json` rendering for the JSON form        Extensions: `.tosa` (FlatBuffers), `.json` (the same graph as `flatc` JSON)        Beads: yannt-71z (Backlog: TASK-93)

Resolution: TOSA (Tensor Operator Set Architecture) files are a **FlatBuffers** serialization of a TOSA graph
(`file_identifier "TOSA"`, `file_extension "tosa"`, root `TosaGraph`). A `.json` text rendering of the same
schema also exists and Netron accepts it. It is not MLIR (FORMAT-mlir.md names TOSA only as a sibling: the
MLIR `tosa` dialect is a different, textual or bytecode representation of the same operator set). Found
missing by the Netron gap list (TASK-81).

Priority note: Phase A: status=researched schema=official netron=yes samples=none blockers=none family=FlatBuffers effort=S

## Sources
| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| https://raw.githubusercontent.com/meta-pytorch/tosa_serialization_lib-mirror/main/schema/tosa.fbs (accessed 2026-12-09; 8781 bytes, sha256 b99bbc00fab5...) | official (mirror of https://git.mlplatform.org/tosa/serialization_lib.git/) | `file_identifier "TOSA"` (l.19), `file_extension "tosa"` (l.21), `DType` (l.26), `ResizeMode`, `NanPropagationMode`, `Op` (l.56), `union Attribute` (l.136), ~80 `*Attribute` tables, `Version`, `TosaTensor`, `TosaOperator`, `TosaBasicBlock`, `TosaRegion`, `TosaGraph` (root, l.75 from the end) | Apache-2.0 (Arm Limited, 2020-2025). The GitHub mirror's last push is 2025-01-15 (repo description says it mirrors the mlplatform.org repo), so it may lag the upstream; upstream was not fetched |
| `gitlab.arm.com/tosa/tosa-serialization` (upstream; `git ls-remote` and a blob-less clone, 2026-12-23): tag v0.80.1 (`schema/tosa.fbs`, sha256 5f5806b3c5bd...), tag v2025.07.1 (359145e7, 2025-07-14) and main b22167fd (2025-12-16, sha256 53b91df6f70a...) | official | the 0.80 schema and the released 1.x schema; main adds `TosaTensor.offset`/`size` (data outside the FlatBuffer for models over 2 GB). Its README now carries a deprecation notice pointing to "TOSA Tools" | Apache-2.0. The GitHub mirror's main (shipped before 2026-12-23) is a pre-1.0 draft: its `DType` still has UINT8 and UINT16, so every type after BOOL is off by one or two against released 1.0 files |
| Netron `source/tosa.js` (406 lines), `source/tosa-schema.js` (2282 lines), `source/tosa-metadata.json` (local checkout 280e6cc7, accessed 2026-12-09) | RE (third-party reader) | detection (`tosa.js:6-16`: FlatBuffers identifier `TOSA`, or JSON with `regions` and `version._major`), version handling (l.24-82), graph construction (l.110-140+) | MIT. Registered `['.tosa', '.json']` with signature `/^....TOSA/` at `view.js:7346` |
| FORMAT-mlir.md, FORMAT-tflite.md (this repo) | internal | name TOSA only as a sibling | |

Netron reader: yes (`source/tosa.js`, `source/tosa-schema.js`, which holds **two** schemas, `v0` and `v1`).

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| schema 0.80 (`major == 0`, Netron's "0.80") | serialization lib v0.80.x | - | conv_net_v0.80.tosa (public), fc_v0.80.tosa (lab) |
| schema 1.x (`major == 1`) | TOSA 1.0, 1.1 (draft) | renumbered `Op` (for example FULLY_CONNECTED 0.80 id = FFT2D 1.x id, CONST reads RESIZE), `DType` without UINT8/UINT16 (in the released schema), one attribute table per op instead of shared Pool/Conv/Axis tables, NanPropagationMode, FP8 types, variables | conv_net_v1.0.tosa, conv_net_v1.0.json, squeezenet_v1.1.tosa (public); select/conv2d (lab) |

The probe and the view choose the schema from `Version._major`: 0 gives `schema_v0.json`, anything else (and an
unreadable version) gives `schema.json`. A 0.x file older than 0.80 is read with the 0.80 schema and the probe
says so (Rank.MAGIC, "unverified"); Netron refuses those.

The version is the `Version` table at `TosaGraph.version` (required): `_major`, `_minor`, `_patch` (int32, default -1) and `_draft` (bool, default true). Netron reads it with a hand-written vtable walk to choose the schema, then decodes with that schema; other versions are rejected (`tosa.js:73-83`). pparse does the same (`lazy/flatbuffers.tosa_version`, `tosa_options`).

## Samples
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| tests/labs/tosa/select_2048x2048x3_i8.tosa | 0c15683b7a35... (rebuilt 2026-12-23 with the released schema) | 552 | 1.1.0 (draft) | `flatc -b` of select_2048x2048x3_i8.json | Apache-2.0 (Arm, example from the serialization_lib mirror) | `tests/labs/tosa/generate.sh`, flatc 23.5.26, schema = shipped `schema.fbs` (released 1.x) |
| tests/labs/tosa/conv2d_256x256x3_f32.tosa | f1e6a151ee68... (rebuilt 2026-12-23) | 1048 | 1.1.0 (draft) | `flatc -b` of conv2d_256x256x3_f32.json | Apache-2.0 | same; two inline constants (100 and 12 bytes), Conv2dAttribute |

Public samples from Netron's test list (github.com/user-attachments/files/25430429, 25430431, 25799955, 25430433; licence unknown, not committed; `TOSA_SAMPLE_DIR=DIR` runs `test_public_samples` over them):

| File | sha256 | Size | Version | Notes |
| --- | --- | --- | --- | --- |
| conv_net_v0.80.tosa | 1a29f0ccefc5... | 2,216 | 0.80.1 | 7 ops, 3 constants |
| conv_net_v1.0.tosa | c6fefe4eb13a... | 2,232 | 1.0.0 | same net |
| conv_net_v1.0.json | ed0495a81cda... | 23,700 | 1.0.0 | flatc JSON of the same net |
| squeezenet_v1.1.tosa | 4ee1e135b11b... | 4,224,648 | 1.1.0 draft | 104 ops, 46 constants (4.2 MB) |

`fc_v0.80.json` and its `fc_v0.80.tosa` (lab, written for the tests: CONST, CONST, FULLY_CONNECTED) cover the 0.80 schema without the public files.

The mirror repo has JSON test examples (`python/pytests/examples/test_conv2d_256x256x3_f32.json`, 9022 bytes; `test_select_2048x2048x3_i8.json`, 2856 bytes; listed in the repo tree, not downloaded). Both example JSON files were downloaded (2026-12-17), kept in `tests/labs/tosa/` and rendered to binary with `flatc -b` (command in `generate.sh`). No third-party-produced `.tosa` has been seen: all samples are flatc renderings, so producer-specific quirks are untested.

## Schema and family
- Schema: official `.fbs`, Apache-2.0, **shipped**: `data/fbs/tosa/schema.fbs` (upstream main b22167fd, 1.x) and `schema_v0.fbs` (tag v0.80.1), headers kept, `LICENSE.txt` beside them, `schema.json` and `schema_v0.json` rendered by `build.sh`.
- Netron reader: yes.
- Family (§4): FlatBuffers. Parser to copy: `lazy/flatbuffers` (tflite, mnn, rknn). The `Attribute` union has ~80 members; FORMAT-mslite.md noted the generic parser's union support needed testing with a union this large: **confirmed (E3)**, the unmodified generic parser decodes the `Attribute` union (Conv2dAttribute, SelectAttribute, ...) and `force_align` byte vectors on the samples. Implemented as a probe + options in `lazy/flatbuffers/__init__.py` (`TOSA_OPTIONS`, `tosa_version`) and `view/tosa.py`; no new parser package.

## Identification
- Magic / signature: FlatBuffers file identifier `TOSA` at bytes 4..8 (`tosa.fbs` l.19; Netron `/^....TOSA/`). **E3**: present at 4 in both samples, root offset 8 and 12.
- Cheap structural checks (<=4 KiB head): u32 root offset at 0 is within the file; `TOSA` at 4; root table's vtable is sane; `version` slot (id 0) present (it is `required`).
- Distinguish from: TFLite (`TFL3` at 4), Circle (`CIR0`), MSLite (`MSL2`), ESP-DL after its 16-byte header (no identifier).
- For the JSON form: a JSON object with `regions`, `blocks`, `version` and `_major` keys in the head or tail window. Parser `lazy/tosa_json` (delegates to the JSON parser, supersedes it, checks `version` is an object and `regions` a list); the `Tosa` view reads it when the file starts with `{`. Enums are names there (`"op": "CONV2D"`, `"type": "FP32"`), attributes a plain object named by `attribute_type`, constant data a list of byte values.
- Probe design (implemented, `lazy/flatbuffers.probe`): `TOSA` at 4 plus a readable `Version` table (`tosa_version`: root vtable slot 0 -> `Version` slots 0..2, int32 default -1) gives Rank.STRUCTURE with the version in the reason (`version 1.1.0`, `, schema 0.80` for 0.x) and the matching schema in `Match.options`; the identifier alone with an unreadable version gives Rank.MAGIC. There is no extension-only rule (`.tosa` without the identifier is not claimed). The JSON form: `lazy/tosa_json.probe`, Rank.STRUCTURE.

## File map
A single FlatBuffers buffer rooted at `TosaGraph` (**E3** on 7 files: root at 8/12, identifier at 4, schema walk consumes without errors). `Tosa.regions()` is `fbs.file_map` over the schema walk: FlatBuffers objects as `structure`, constant payloads (`TosaTensor.data`, `[ubyte] (force_align: 8)`) as `data`, uniform alignment fill as `padding`, the rest `opaque`. Coverage is 1.0 on all files except squeezenet_v1.1.tosa (30 opaque bytes at 4,224,220: `0c000000 10000000 00000000 02000000 ea070000 05000000 ".dev0"`, not reached by the schema walk; E0, perhaps a producer version table written by a newer serializer). The JSON form is one `structure` region. Main's `TosaTensor.offset`/`size` (data outside the FlatBuffer, offset from the file start, used when > 1) has no sample; such tensors are not read yet.

## Structures
From `tosa.fbs` (vtable id order; unconfirmed on bytes):

| Table | Fields |
| --- | --- |
| `TosaGraph` (root) | 0 version:Version (required), 1 regions:[TosaRegion] |
| `Version` | _major:int32=-1, _minor:int32=-1, _patch:int32=-1, _draft:bool=true |
| `TosaRegion` | name:string, blocks:[TosaBasicBlock] |
| `TosaBasicBlock` | name, operators:[TosaOperator], tensors:[TosaTensor], inputs:[string], outputs:[string] |
| `TosaOperator` | op:Op (uint32 enum), attribute:Attribute (union), inputs:[string], outputs:[string] |
| `TosaTensor` | name, shape:[int32], type:DType (uint32 enum), data:[ubyte] (force_align 8), variable:bool, is_unranked:bool, variable_name:string; main adds offset:ulong, size:ulong |

Operator attribute tables are one per op family (Conv2d, Pool, MatMul, Clamp, Rescale, Resize, CondIf, WhileLoop, Custom, ...). `CustomAttribute` carries `operator_name`, `domain_name`, `implementation_attrs:[ubyte]`.

## Tensors
- Metadata and data both live in `TosaBasicBlock.tensors`; a tensor with non-empty `data` is a constant (Netron's initializer test, `tosa.js:131-135`); `variable` marks stateful tensors.
- dtype (`DType`, uint32): 0.80: UNKNOWN 0, BOOL, UINT8, INT4, INT8, INT16, INT32, INT48, FP32, UINT16, FP16, BF16, SHAPE. Released 1.x: UNKNOWN 0, BOOL, INT4, INT8, INT16, INT32, INT48, FP32, FP16, BF16, SHAPE, FP8E4M3, FP8E5M2. The names come from the schema the file is read with, never from a table in code. Registry mapping (decision-2): BOOL, U8, I4, I8, I16, I32, I48 (needs adding to the registry), F32, U16, F16, BF16, SHAPE (not a numeric dtype), F8E4M3, F8E5M2.
- Confirmed (E3): `elements x dtype size == len(data)` for every constant of the 7 files (52 constants; 46 in squeezenet). With the stale mirror schema the released 1.0 files read FP32 as INT48, which is how the schema problem showed up. The view's `nbytes` returns `None` for INT4 (packing unknown), INT48, SHAPE and UNKNOWN; it does not guess.
- Shapes are int32 lists; `is_unranked` marks unranked tensors.

## Graph
- Hierarchy: `TosaGraph` -> `TosaRegion` -> `TosaBasicBlock` (a graph each in Netron, named `region/block`).
- Node: `TosaOperator.op` (`Op` enum, `tosa.fbs` l.56) plus union `attribute`.
- Edges: by **tensor name**: `inputs`/`outputs` string lists on operators and on the block; the name must resolve to a `TosaTensor` of the same block. **E3**: every name resolves on both samples; `Tosa.check_graph()` reports dangling names, inputs with no producer/constant/variable, and CondIf/While blocks not found. `Tosa.graph()` derives `producer -> tensor -> consumer` edges per block (key `blocks`, node ids are operator indices).
- Control flow: `CondIfAttribute{then_graph, else_graph}` and `WhileLoopAttribute{cond_graph, body_graph}` name other basic blocks by string; `YieldAttribute`; variables via `VariableAttribute`/`VariableWriteAttribute`/`VariableReadAttribute`.

## Provenance metadata
Only the `Version` table (major/minor/patch/draft). No producer string in the schema.

## Companion files and dependencies
None. JSON form needs the JSON parser (exists). No `pparse-cont:` task needed.

## Schemas
Shipped: `data/fbs/tosa/{schema.fbs,schema.json,schema_v0.fbs,schema_v0.json,build.sh,LICENSE.txt}`. `schema.fbs` is upstream main b22167fd (2025-12-16, the released 1.x schema plus `TosaTensor.offset`/`size`), `schema_v0.fbs` is tag v0.80.1; `build.sh` renders both with `flatc --binary --schema` and the reflection JSON. Until 2026-12-23 `schema.fbs` was the GitHub mirror's main (a pre-1.0 draft, sha256 b99bbc00fab5...), which misreads released 1.0 files.

## Inferences
| Claim | Evidence | Counter-evidence checked |
| --- | --- | --- |
| A TOSA binary is FlatBuffers with identifier `TOSA` at byte 4 and root `TosaGraph`. | E5-from-source: schema (`file_identifier`) and Netron agree; no sample read. | none |
| The generic flatbuffers state machine parses TOSA with the shipped schema. | E3: two samples, all counts/offsets consistent, constant lengths equal dtype x shape, names resolve, audit + XML round trip + resume-at-every-byte pass. | only flatc-produced samples |
| Version selects between two incompatible schemas. | E3: the 0.80 files decode with consistent names and lengths only with schema_v0; the 1.x schema reads their ops as RESIZE/FFT2D. | flatc with each schema on each sample |
| The released 1.x DType has no UINT8/UINT16. | E3: with it, every constant of the released 1.0/1.1 files has dtype x shape = data length; with the mirror draft none does. | v1.0.0-rc0 does not decode the 1.0 files at all |

## Open questions / next session
- Done 2026-12-23 (yannt-71z.1): 0.80 schema shipped and chosen by version; released 1.x schema replaces the mirror draft; flatc JSON form (`lazy/tosa_json`); file map and coverage; public samples from real producers checked.
- `TosaTensor.offset`/`size` (external data for models over 2 GB): no sample; read them when one appears.
- The 30 bytes in squeezenet_v1.1.tosa that the schema walk does not reach.
- squeezenet_v1.1.tosa names a graph output `output` that is not in its tensor list (flatc agrees); `check_graph` reports it.
- INT4/INT48 and SHAPE tensor data layouts.
- 0.x files older than 0.80 (no schema shipped; read with 0.80 and flagged).
- Upstream points to "TOSA Tools" as the successor of tosa-serialization; check it for later schema changes.

## Test vectors
| Sample | Version | Blocks | Operators | Tensors | Constants |
| --- | --- | --- | --- | --- | --- |
| select_2048x2048x3_i8.tosa | 1.1.0 | 1 (`main/main`) | 1 (SELECT) | 4 | 0 |
| conv2d_256x256x3_f32.tosa | 1.1.0 | 1 (`main/main`) | 3 (CONST, CONST, CONV2D) | 6 (2 consts, input, 2 zero points, result) | 2 (100 B, 12 B) |

| conv_net_v0.80.tosa | 0.80.1 | 1 | 7 | 9 | 3 (all lengths match) |
| conv_net_v1.0.tosa / .json | 1.0.0 | 1 | 7 | 9 | 3 |
| squeezenet_v1.1.tosa | 1.1.0 draft | 1 | 104 | 104 | 46 |
| fc_v0.80.tosa / .json | 0.80.1 | 1 | 3 | 4 | 2 |

Coverage: 1.0 on all of them except squeezenet_v1.1.tosa (0.99999, 30 opaque bytes); the JSON form is 1.0 (one structure region).
