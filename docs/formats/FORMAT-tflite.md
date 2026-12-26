# FORMAT: tflite

Status: complete   Updated: 2026-12-23
(complete = tensors, graph, provenance and file map implemented and checked against `flatc` oracles on 5 local samples and a generated fixture; open questions below are outside the parser's reach)
Blocked: none
Producer(s): TensorFlow Lite converter (`tf.lite.TFLiteConverter`, `tflite_convert`), LiteRT (Google's rename of TFLite) tooling incl. `ai-edge-torch` (PyTorch to tflite), Keras export, `tf2onnx`-inverse tools, Ultralytics `export(format="tflite")` (probable producer of the local sample, unconfirmed), MediaPipe/TFLite Support metadata writers, `flatc` + `schema.fbs`        Extensions: .tflite (also .lite, .tfl per Netron)        Beads: yannt-43z (Backlog: TASK-77)

Resolution: TFLite is a real, distinct format (not a placeholder). pparse already has
a parser: `lazy/flatbuffers` (probe `head[4:8] == b"TFL3"`, `lazy/flatbuffers/__init__.py:224-225`) +
a bundled schema (`data/fbs/tflite/schema.fbs` + rendered `schema.json`) + a hand-written
view `view/tflite.py`. This document records what the sources say beyond that parser (see
"What this doc adds beyond the existing parser"). The `tflite` entry in `ident/extensions.py:764-778`
copies Netron's extension list (`.tflite .lite .tfl .bin .pb .tmfile .h5 .model .json .txt .dat .nb .ckpt .onnx`,
Netron `view.js:7283`); most of those extensions belong to other formats (Tengine `.tmfile`, ONNX, PaddleLite `.nb`...)
and must not be treated as TFLite signals; only the `TFL3` identifier at bytes 4-7 is a strong signal.
Siblings with their own docs: [circle](FORMAT-circle.md) (Samsung fork of the same schema,
identifier `CIR0`) and [mediapipe](FORMAT-mediapipe.md) (`.task` zip bundles of tflite + TFLite Metadata `M001`
convention).

## Sources
| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| https://raw.githubusercontent.com/tensorflow/tensorflow/master/tensorflow/compiler/mlir/lite/schema/schema.fbs (accessed 2026-12-04; 48,042 bytes; sha256 daaef02b...0129; last commit touching the file 5442ef59..., 2026-09-24 per GitHub API) | official | the schema (canonical copy now lives under `compiler/mlir/lite/schema/`; the former path `tensorflow/lite/schema/schema.fbs` returns 404 on master, `tensorflow/lite/schema/schema_generated.h` just forwards to `tensorflow/compiler/mlir/lite/schema/schema_generated.h`). `file_identifier "TFL3"` (l.33), `file_extension "tflite"` (l.35), `root_type Model` (l.1792), revision history (l.15-28), `TensorType` (l.41-68), `Tensor` (l.293), `BuiltinOperator` (l.346-565), `Operator` (l.1615), `SubGraph` (l.1665), `Buffer` (l.1690), `ExternalBuffer` (l.1707), `Model` (l.1753) | line numbers from the local copy in the scratchpad. Apache-2.0 header (l.1-13), Copyright 2017 The TensorFlow Authors |
| https://raw.githubusercontent.com/tensorflow/tensorflow/master/tensorflow/lite/schema/BUILD (accessed 2026-12-04) | official | shows the archived schema versions `schema_v0.fbs`..`schema_v3.fbs` under `compiler/mlir/lite/schema` (l.69-72) used by `upgrade_schema.py` | only the BUILD file read; `upgrade_schema.py` (12,850 bytes) not read |
| `PKG/src/thirdparty/pparse/data/fbs/tflite/schema.fbs` (local, sha256 cf3a0e48...9d23, 33,300 bytes) and `schema.json` (114,828 bytes) | official (an older copy of the upstream file) | the schema pparse ships today: stops at revision "3b", `TensorType` through `INT4 = 17`, `BuiltinOperator` through `RIGHT_SHIFT = 161`, no `Buffer.offset/size` | see "Schema and family" for the gap |
| Netron `source/tflite.js`, `source/tflite-schema.js`, `source/tflite-metadata.json` (local checkout dd82f5d, accessed 2026-12-04) | RE (third-party reader, schema generated from the upstream `.fbs`, current: includes INT2/UINT4/FLOAT8, `external_buffer`, `MultiAxisQuantization`) | detection (`tflite.js:8-27`), graph/tensor construction, signature display, `Buffer.offset/size` external reading (`tflite.js:114-118`, `tflite.js:456-460`), trailing zip attachments (`tflite.js:54-65`), `TFLITE_METADATA`/`min_runtime_version` metadata (`tflite.js:108-158`) | Netron MIT (Lutz Roeder). Registered at `view.js:7283` for `.tflite .lite .tfl .bin .pb .tmfile .h5 .model .json .txt .dat .nb .ckpt .onnx` with content regex `/^....TFL3/`. Netron does **not** read `ExternalBuffer`/`external_buffers` data (schema classes exist, `tflite-schema.js:277`, `:3414`; no use in `tflite.js`) |
| `PKG/docs/notes/tflite-notes.md`, `PKG/docs/notes/flatbuffer-notes.md`, `PKG/src/thirdparty/pparse/lazy/flatbuffers/`, `PKG/src/thirdparty/pparse/view/tflite.py` (read, allowed for this format) | internal | how pparse parses TFLite today; `flatc --json` recipe | see "What this doc adds" |
| `PKG/docs/formats/FORMAT-circle.md`, `FORMAT-mediapipe.md` | internal | sibling schemas/wrappers | linked, not duplicated |

Netron reader: yes (`source/tflite.js`, `source/tflite-schema.js`, `source/tflite-metadata.json`).

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| `Model.version:uint` (root table slot 4) carries the schema version; the file identifier `TFL3` "corresponds to" version 3 (`schema.fbs` l.32-33; revision history l.15-28). Netron's fallback accepts a `.tflite` with an empty identifier if `Model.version == 3` (`tflite.js:15-20`) | revision history: 0 initial; 1 subgraphs; 2 NN API op names; 3 buffer data moved from `Tensor` to `Model.buffers`; 3a new `builtin_code` field; 3b `SignatureDef` fields renamed; **3c** constant tensor and custom-op buffers may live outside the FlatBuffer (`Buffer.offset/size`, `Operator.large_custom_options_*`; the `Model > 2 GB` case); **3d** `ExternalBuffer`/`ExternalBufferGroup` tables and `Tensor.external_buffer` for "immutable data stored in external files" (l.24-28) | enum values only ever appended ("All new members ... must be added at the end", l.37-38). `TensorType`: INT4=17, BFLOAT16=18, INT2=19, UINT4=20, FLOAT8_E4M3FN=21, FLOAT8_E5M2=22 on master | local: version 3 (see Inferences) |

Which TF/LiteRT release introduced each TensorType/op/field is not stated in the schema file and was not researched: open question. The converter's `min_runtime_version` metadata entry (a buffer with a string, e.g. present in the local sample) tells which runtime is required (`tflite.js:123-126`; entry name seen in the local sample head).

## Samples
Oracle JSON (derived facts, committed) lives in `tests/labs/tflite/<name>.oracle.json` with the full sha256 of each sample; the samples themselves are local and not committed. Real-sample tests find them by size + sha256 under `tests/data/models` or `$PPARSE_TFLITE_SAMPLES`.

| File | sha256 (prefix; full in oracle) | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| `multi_add.tflite` (TensorFlow repo `tensorflow/python/compiler/mlir/`) | a16dc366dced9e88 | 652 | TFL3, `Model.version` 3 | local upstream checkout | Apache-2.0 (TensorFlow repo) | converter test data; 7 FLOAT32 tensors, 3 ADD, no description, no metadata, only the sentinel buffer (every tensor uses default `buffer`=0) |
| `mobilenet_v1_1.0_224.tflite` (RKNN-Toolkit2 `examples/tflite/mobilenet_v1`) | a6e60eb9b50ca82a | 16,900,760 | 3 | local upstream checkout | per MobileNet model card (Apache-2.0) | TOCO converter (`description` "TOCO Converted."); 88 FLOAT32 tensors, 31 ops, 89 buffers |
| `mobilenet_v1_1.0_224_quant.tflite` (RKNN-Toolkit2 `examples/tflite/mobilenet_v1_qat`) | ecc3a67c47c5a609 | 4,276,352 | 3 | local upstream checkout | per MobileNet model card | TOCO; 89 tensors (60 UINT8 with per-tensor scale/zero_point/min/max, 29 INT32 bias), 90 buffers |
| `yolov5su_float32.tflite` (local `imports/models`) | 2fb37ea1123be05c | 36,832,425 | 3 | Ultralytics export | AGPL-3.0 likely (unconfirmed) | MLIR converter ("MLIR Converted."); 448 tensors, 274 ops, 13 operator codes, 451 buffers; metadata `min_runtime_version` ("2.3.0") and `CONVERSION_METADATA`; `signature_defs` present but empty; appended zip with `metadata.json` |
| `yolov5su_float16.tflite` (local `imports/models/yolov5-om/yolov5su_saved_model`) | 4b3131f28432fd90 | 18,464,625 | 3 | Ultralytics export | as above | MLIR converter; 603 tensors (155 FLOAT16 weights + 155 DEQUANTIZE ops), 429 ops, 14 operator codes, 607 buffers; extra metadata `reduced_precision_support`; appended zip |
| `tiny_tflite()` in `tests/unit/fixtures_tflite.py` | generated | 1,874 | 3 | stdlib writer | n/a | 3 subgraphs, ADD/IF/CUSTOM (+ a `builtin_options_2` StablehloConcatenateOptions with a negative `long`), per-channel INT8 quantization, INT4, BOOL, external `Buffer.offset/size`, stored zip with file-absolute offsets, signature, `min_runtime_version`; its bytes were read back by `flatc --json` as intended (E5 for the fixture itself) |

- Small samples can be generated license-clean with `flatc -b` from a hand-written JSON `Model` against the upstream `schema.fbs`, or with the TFLite converter on a tiny Keras model.

## Schema and family
- Schema: official, FlatBuffers `.fbs`, Apache-2.0 (header l.1-13), shippable (already shipped under `data/fbs/tflite/`; **stale**, see below).
- Netron reader: yes (`source/tflite.js`).
- Family (§4 catalog): FlatBuffers (file identifier at offset 4). Existing parser to copy/extend: `lazy/flatbuffers` + `view/tflite.py`.

## Identification
- Magic / signature: FlatBuffers file identifier `TFL3` at bytes 4-7 (schema l.33; Netron `tflite.js:12`, `view.js:7283` regex `/^....TFL3/`). **Confirmed on the local sample** (`1c 00 00 00 54 46 4c 33`, E2, see Inferences).
- Cheap structural checks (<=4 KiB head): u32 LE root offset at 0 (28 in the sample) with 8 <= root < file size; soffset at root to a vtable; `Model` vtable slots: version 4, operator_codes 6, subgraphs 8, description 10, buffers 12, metadata_buffer 14, metadata 16, signature_defs 18, external_buffer_groups 20, external_buffers 22 (derived from the `Model` field order, `schema.fbs` l.1753-1790; slots 20/22 only on current schema). Tail check: the appended zip, see "File map".
- Distinguish from: Circle (`CIR0`, [FORMAT-circle.md](FORMAT-circle.md)); MNN/RKNN/ArmNN flatbuffers (no or different identifier; the existing probe uses `.mnn` extension + plausible root offset); the nested TFLite Metadata flatbuffer (`M001`, a different schema, see [FORMAT-mediapipe.md](FORMAT-mediapipe.md)); zip files that contain a `.tflite` (MediaPipe `.task`, `PK` at 0).
- Probe design (implemented, `lazy/flatbuffers/__init__.py` `probe`/`tflite_version`): Rank.STRUCTURE on `TFL3` at 4, with `Model.version` in the reason when the head shows it (root offset, vtable, slot 0; E3 on all 5 samples: 3); Rank.MAGIC on `.tflite`, `.lite` or `.tfl` with no identifier but `Model.version == 3` (Netron's fallback, `tflite.js:15-20`); Rank.EXTENSION on `.tflite` alone. `.lite`/`.tfl` never match by name only (`.lite` is also a Keras name). `TFLITE_OPTIONS["ext_list"]` is still `[".tflite"]` (it only feeds `match_extension`).

## File map
FlatBuffers is not footer-indexed: tables, vectors and strings are reached through offsets, and the file has no end marker. `TFLite.file_map()` (view) reports, in file order and tiling the whole file (tested): `structure` (root offset + identifier, then `flatbuffers objects`: merged runs of vtables, tables, strings and vectors, each from its own extent), `data` (inline `Buffer.data`, one region each), `external` (`Buffer.offset/size`), `embedded` (appended zip), and for every byte no object or region names, `padding` (one fill byte; alignment between objects) or `opaque`. Since 2026-12-23 (yannt-t9l) the walker records each object's extent (`lazy/flatbuffers/state.py` `extents()`): a table runs from its start to the end of its last present field (the vtable's object size is only an upper bound: builders pad it, and taken as the extent it overlapped the next object in 263 places on efficientnet_lite0 and 19 on blaze_face_short_range), a string includes its length word and terminating NUL, a vector its count word, a vtable its declared size; shared vtables are counted once and large deferred byte vectors keep the extent recorded when they were found, without being read. Bytes after the last object are no longer folded into `structure`. Source-stated outline:

| Offset | Length | Name | Type/Encoding | Evidence | Parsed? |
| --- | --- | --- | --- | --- | --- |
| 0 | 4 | root table offset (u32 LE) | flatbuffers | E2 on local sample (value 28) | yes |
| 4 | 4 | file identifier `TFL3` | ASCII | E2 | yes (probe) |
| 8.. | variable | vtables, tables, vectors, strings, inline `Buffer.data` (16-byte `force_align`, `schema.fbs` l.1691) | flatbuffers | schema | yes (schema-driven) |
| `Buffer.offset` | `Buffer.size` | external buffer data "outside of flatbuffers", offset relative to the beginning of the file, "only valid if > 1" (l.1688-1699; Netron tests `!== 0n`, `tflite.js:114,456`) | raw bytes | schema + Netron, unconfirmed on bytes | **no**: bundled schema lacks these fields |
| `Operator.large_custom_options_offset` | `..._size` | custom-op options outside flatbuffers (l.1647-1652, same convention) | raw bytes | schema, unconfirmed | no |
| `ExternalBuffer.offset` | `ExternalBuffer.length` | slice of an **external file** named by its `ExternalBufferGroup.name` (l.1702-1714); `packing:string` unspecified | raw bytes in a companion file | schema only | no |
| end of file (in a zip EOCD found within the last ~64 KiB) | to EOF | optional **appended zip** ("associated files": labels, `metadata.json`, ...) with file-absolute member offsets | `embedded:zip` | E2 on local sample (EOCD at file offset 36,832,403, 1 entry, central dir offset 36,832,344 = absolute; method 8) ; Netron `tflite.js:54-65`; MediaPipe `metadata_extractor.cc` / `zip_utils.cc` (see FORMAT-mediapipe.md) | no (`lazy/zip` exists; not wired to tflite) |

The appended zip is the TFLite Metadata "associated files" convention: the MediaPipe populator appends zip members to the tflite buffer and the extractor opens the whole buffer as a zip, tolerating failure (FORMAT-mediapipe.md Sources). MediaPipe's reader requires stored (uncompressed) members (`zip_utils.cc:60-75`, via FORMAT-mediapipe.md); the local sample's member is deflated, so real writers differ.

## Structures
Confirmed on bytes (E5 against `flatc --json` on 5 samples + fixture: every field below that the samples use reads back identically; `Model`, `SubGraph`, `Tensor`, `Buffer`, `Operator`, `OperatorCode`, `QuantizationParameters`, `Metadata`, `SignatureDef`, option tables of the ops present). Not exercised by any sample: `Buffer.offset/size` (only by the fixture), `ExternalBuffer`, `builtin_options_2`, sparsity, `variant_tensors`, StableHLO. Schema facts (from `schema.fbs`, master):
- `Model` (root): `version:uint`, `operator_codes:[OperatorCode]`, `subgraphs:[SubGraph]` (0th is main), `description:string`, `buffers:[Buffer]` (0th must be an empty sentinel), `metadata_buffer:[int]` (deprecated), `metadata:[Metadata{name, buffer}]`, `signature_defs:[SignatureDef]`, `external_buffer_groups:[ExternalBufferGroup]`, `external_buffers:[ExternalBuffer]` (l.1753-1790).
- `SubGraph`: `tensors`, `inputs`, `outputs` (tensor indices), `operators` (execution order), `name`, `debug_metadata_index` (l.1665-1688).
- `Tensor`: `shape:[int]`, `type:TensorType`, `buffer:uint`, `name`, `quantization`, `is_variable`, `sparsity`, `shape_signature:[int]` (-1 = unknown dim), `has_rank`, `variant_tensors:[VariantSubType]`, `external_buffer:uint` (l.293-343; Netron slot 24 for `external_buffer`, `tflite-schema.js:277`).
- `Operator`: `opcode_index`, `inputs`/`outputs` (-1 = absent optional input), `builtin_options` (union), `custom_options:[ubyte]` + `custom_options_format` (FLEXBUFFERS), `mutating_variable_inputs`, `intermediates`, `large_custom_options_offset/size`, `builtin_options_2` (second union, because of the Java 128-member union limit), `debug_metadata_index` (l.1615-1662).
- `OperatorCode`: `deprecated_builtin_code:byte`, `custom_code`, `version:int=1`, `builtin_code:int32`; use `builtin_code` when the byte field equals `PLACEHOLDER_FOR_GREATER_OP_CODES` (127) (l.1578-1594; `BuiltinOperator` l.480).
- `SignatureDef`: `inputs`/`outputs:[TensorMap{name, tensor_index}]`, `signature_key`, `subgraph_index` (l.1726-1751).
- `SparsityParameters` (TACO-like `traversal_order`, `block_map`, `dim_metadata` with `DENSE`/`SPARSE_CSR`, l.176-283), `QuantizationParameters` (see Tensors).

## Tensors
- Where metadata lives: `SubGraph.tensors[i]` (name, shape, `shape_signature`, `type`, `quantization`, `sparsity`, `is_variable`). Layout is row-major with operator-defined meaning ("builtin ops use [batch, height, width, channels]" i.e. NHWC; index `[i,j,k]` of shape `[4,3,2]` maps to `data_buffer[i*3*2 + j*2 + k]`, l.293-309).
- Where data lives: `Model.buffers[Tensor.buffer]` (0 = no data: activations, graph inputs/outputs); inline `Buffer.data` (16-byte aligned), or file-absolute `Buffer.offset/size` (3c), or an `ExternalBuffer` in another file (3d, `Tensor.external_buffer != 0`; 0 means the embedded `buffer` is used, l.334-340). Little-endian target assumed ("opaque container with the assumption that the target device is little-endian", l.303-305). String tensors: int32 count, int32 offset table, UTF-8 payloads (Netron `tflite.js:466-495`, unconfirmed against a schema statement).
- Quantization (`QuantizationParameters`, l.158-): affine `f = scale * (q - zero_point)` with `scale:[float]`, `zero_point:[long]` (length 1 = per tensor, N = per channel), `quantized_dimension:int`, `min`/`max` (informational), and `details:QuantizationDetails` union (`CustomQuantization`, `BlockwiseQuantization{scales, zero_points, block_size, block_shape}` where scales/zero_points are **tensor indices** into the same subgraph, `MultiAxisQuantization{scales, zero_points, block_size, quantized_dimensions}` superseded by Blockwise; when `details` is not NONE the other fields are ignored) (l.77-157, 158-175). Blockwise `block_shape` is marked "not supported yet" in the schema (l.98). Netron only reads the linear fields (`tflite.js:430-441`).
- Sparsity: `SparsityParameters` per tensor, with the dense shape recorded in `shape`; the stored data is the compressed traversal (l.176-283, not studied).
- **dtype mapping (`TensorType : byte`, l.41-68) to decision-2 registry names**, all ids >= 0 (no negative ids, unlike Circle):

  | id | TFLite name | registry candidate | note |
  | --- | --- | --- | --- |
  | 0 | FLOAT32 | F32 | default when `type` is absent (field default 0; `view/tflite.py:57` also defaults to 0) |
  | 1 | FLOAT16 | F16 | |
  | 2 | INT32 | I32 | |
  | 3 | UINT8 | U8 (+quant) | |
  | 4 | INT64 | I64 | |
  | 5 | STRING | no fixed width | string-tensor layout above |
  | 6 | BOOL | BOOL | 1 byte per element assumed (unconfirmed) |
  | 7 | INT16 | I16 | |
  | 8 | COMPLEX64 | C64 (registry entry unknown) | |
  | 9 | INT8 | I8 (+quant) | |
  | 10 | FLOAT64 | F64 | |
  | 11 | COMPLEX128 | C128 (registry entry unknown) | |
  | 12 | UINT64 | U64 | |
  | 13 | RESOURCE | opaque | "experimental", l.50-52 |
  | 14 | VARIANT | opaque; nested type in `variant_tensors` | experimental |
  | 15 | UINT32 | U32 | |
  | 16 | UINT16 | U16 | |
  | 17 | INT4 | I4 | **sub-byte**; packing (two per byte, nibble order) is not stated in the schema: open question |
  | 18 | BFLOAT16 | BF16 | |
  | 19 | INT2 | I2 | **sub-byte** (four per byte?), unstated |
  | 20 | UINT4 | U4 | sub-byte |
  | 21 | FLOAT8_E4M3FN | F8_E4M3FN (the "FN" = finite, no inf variant) | Netron names it `float8e4m3fn` (`tflite.js:519`) |
  | 22 | FLOAT8_E5M2 | F8_E5M2 | Netron `float8e5m2` (`tflite.js:520`) |

  Netron lower-cases the enum name, special-casing BOOL (`boolean`), COMPLEX64/128 (`complex<float32/64>`), and the two FLOAT8 types (`tflite.js:516-520`).
- Resolved (2026-12-14): `view/tflite.py` now takes TensorType names from the schema enum and maps all 23 ids through `TENSOR_TYPES` (a unit test fails if a refreshed schema adds an id without an entry); RESOURCE and VARIANT have no dtype (`get_type()` raises `KeyError`), STRING has no fixed width (`nbytes` is `None`).
- Compare Circle ([FORMAT-circle.md](FORMAT-circle.md)): Circle's `TensorType` shares 0-18 and has different ids beyond (negative `UINT4 = -1`, GGML, MX); the **same numeric id means different dtypes in TFLite (UINT4 = 20) and Circle**, so the dtype tables must be per-format.

## Graph
- Shape: `Model.subgraphs` is a **list** of subgraphs; index 0 is the main/primary graph (l.1762-1764). A subgraph is `tensors` + `inputs`/`outputs` (tensor-index lists) + `operators` (a topologically ordered list: "All operators, in execution order", l.1678). Edges are tensor indices: an `Operator.inputs/outputs` entry indexes `SubGraph.tensors` of the **same subgraph** (-1 = omitted optional input). Constants are tensors with a non-empty buffer (Netron `tflite.js:208`).
- Node record: `opcode_index` -> `Model.operator_codes[i]` -> `BuiltinOperator` (int32, range ADD = 0 to STABLEHLO_CASE = 209 on master, l.346-565; id 127 `PLACEHOLDER_FOR_GREATER_OP_CODES`, ids below 127 also fit the legacy byte field) or `CUSTOM` (32) with `custom_code` string; attributes come from the typed `builtin_options` union (`BuiltinOptions`, l.569-) or the second `builtin_options_2` union (l.701-), or FlexBuffers `custom_options`. `DELEGATE` (51) is a placeholder for ops handled by another backend (l.401-404). Op-name display metadata: Netron's `tflite-metadata.json`.
- **Control flow and subgraph references (input to the Graph view)**: subgraph references are plain integers in the op's options, not names:
  | Op (id) | Options table (field(s) -> subgraph index) | Meaning |
  | --- | --- | --- |
  | CALL (31) | `CallOptions.subgraph:uint` (l.1144-1147) | invoke another subgraph with this op's inputs/outputs |
  | IF (118) | `IfOptions.then_subgraph_index`, `else_subgraph_index` (l.1436-1439) | first input is the condition; branches are subgraphs |
  | WHILE (119) | `WhileOptions.cond_subgraph_index`, `body_subgraph_index` (l.1445-1448) | loop; cond and body are subgraphs |
  | CALL_ONCE (129) | `CallOnceOptions.init_subgraph_index` (l.1441-1443) | run an initialisation subgraph once (stateful init, e.g. variable/hash-table setup) |
  | STABLEHLO_WHILE (200), STABLEHLO_CASE (209), STABLEHLO_COMPOSITE (206) | `StablehloWhileOptions.cond_/body_subgraph_index` (l.763-766), `StablehloCaseOptions.branch_subgraph_indices:[int]` (l.869-871), `StableHLOCompositeOptions.decomposition_subgraph_index` (l.1600-1606) | StableHLO control flow / composites; the schema marks several StableHLO ops "No runtime support" (l.555, 561) |
  Semantics of the operand layout of IF/WHILE (which inputs map to which subgraph inputs) is **not stated in the schema** and was not researched: open question. For the Graph view this means: the graph is a forest of subgraphs linked by index-bearing ops, so a `Graph` model needs (a) a per-subgraph node list and (b) "subgraph reference" edges from the calling node, found by option type, not by tensor edges. Tensor indices are per-subgraph (a tensor index in subgraph 2 is unrelated to the same number in subgraph 0).
- Signatures: `Model.signature_defs[]` map `signature_key` + named inputs/outputs (`TensorMap{name, tensor_index}`) onto a subgraph (`subgraph_index`) (l.1726-1751); Netron groups signatures by subgraph (`tflite.js:166`). Signature entry points are how multi-entry models (e.g. `serving_default`, `train`, `infer`) expose their graphs.
- Graph inputs/outputs: `SubGraph.inputs/outputs`. Names from `Tensor.name`.

## Provenance metadata
- `Model.description:string` (e.g. converter text); `Model.metadata:[Metadata{name, buffer}]` with entries seen in the sample: `CONVERSION_METADATA` (a buffer holding a small flatbuffer from `conversion_metadata.fbs`, defined next to the schema in `tensorflow/compiler/mlir/lite/schema/`, no file identifier; decoded: `Environment{tensorflow_version, api_version, model_type, model_hash}`, `ConversionOptions{model_optimization_modes, allow_custom_ops, enable_select_tf_ops, force_select_tf_ops, sparsity_block_sizes}`) and `min_runtime_version` (a string buffer; Netron `tflite.js:123-126`). `TFLITE_METADATA` (identifier `M001`) holds the TFLite Support metadata flatbuffer: author, license, per-input/output descriptions, associated files (Netron `tflite.js:128-150`; schema in [FORMAT-mediapipe.md](FORMAT-mediapipe.md)); decoded. `SubGraph.name`, `Tensor.name`.
- Decoding (`TFLite.metadata()["entries"][name]`): an entry whose buffer has `M001` at 4 is read with `metadata_schema.fbs`, an entry named `CONVERSION_METADATA` with `conversion_metadata.fbs`, both through the generic FlatBuffers parser over the buffer bytes (`view/fbs.decode`). `decoded` is plain data: enums by name, a union as `{"type": member, ...fields}` under the union's name, a union tag written without its table kept as `X_type: member` (MediaPipe's efficientnet_lite0 does this for `FeatureProperties`). A buffer that does not decode gives `problems` and whatever decoded. `raw` keeps the bytes. Checked (E5): the decoded tree equals `flatc --json --raw-binary` on blaze_face_short_range, efficientnet_lite0 and the lab vector; CONVERSION_METADATA of both local yolov5su files reads TF 2.19.0, TF_CONCRETE_FUNCTIONS, PTQ_FLOAT16 on the FP16 one.
- Appended zip members (e.g. Ultralytics `metadata.json`, label files) are provenance too (see File map).

## Companion files and dependencies
- Weights are normally inline. External weights: `Buffer.offset/size` in the same file (> 2 GB models) and, in schema revision 3d, `ExternalBuffer` entries referring to separate files by `ExternalBufferGroup.name` (name/URI semantics unspecified).
- Embedded: appended zip (`lazy/zip` incl. zip64 exists, no new container type; EOCD must be located from the end of file and member offsets are file-absolute), nested `TFLITE_METADATA` flatbuffer (`M001`, decoded with its own schema; stays inside the tflite node, not a child extraction), FlexBuffers `custom_options` (a separate self-describing encoding; parsed by `lazy/flexbuffers`, see FORMAT-flexbuffers.md. The flatbuffers parser does not hand `custom_options` to it yet, TASK-77).
- Wrapped by: MediaPipe `.task` zip bundles (see FORMAT-mediapipe.md), Samsung `nnpackage` (Circle variants).
- No missing container types for core TFLite: FlatBuffers and zip parsers exist. No pparse-cont task is needed.

## Schemas
Shipped 2026-12-23: `data/fbs/tflite_metadata/{metadata_schema.fbs, conversion_metadata.fbs, *.json, build.sh, LICENSE.txt}`: `metadata_schema.fbs` from github.com/tensorflow/tflite-support master 4e319052 (`tensorflow_lite_support/metadata/`; the MediaPipe copy differs only in comments), `conversion_metadata.fbs` from tensorflow master f3fae04b (`tensorflow/compiler/mlir/lite/schema/`), Apache-2.0, unchanged. Options `TFLITE_METADATA_OPTIONS`, `CONVERSION_METADATA_OPTIONS` in `lazy/flatbuffers`.

Shipped: `data/fbs/tflite/schema.fbs` (upstream `tensorflow/compiler/mlir/lite/schema/schema.fbs` master, sha256 daaef02b...0129, Apache-2.0 header kept; refreshed 2026-12-14) and `schema.json` rendered by `data/fbs/tflite/build.sh` (`flatc --binary --schema`, then `flatc --json` with `reflection.fbs`; flatc 23.5.26). The walker handles `ulong`/`long` scalars, both options unions (`builtin_options`, `builtin_options_2`) and `[long]`/`[bool]` vectors, checked on the samples and the fixture; the `QuantizationDetails` union (`details`), `[uint]` and `[ushort]` vectors are reachable by the same code but no sample or fixture uses them.

## What this doc adds beyond the existing parser
The existing parser (`lazy/flatbuffers` + `view/tflite.py`) already does: probe by `TFL3`/`.tflite`, schema-driven lazy walk with the bundled schema, a flat name->tensor dict for **subgraph 0 only** (`_after_load`, `view/tflite.py:110-116`) with `as_numpy` for ten dtypes. This FORMAT doc adds:
1. **Schema staleness**: the bundled schema (revision 3b) lacks 3c/3d: `Buffer.offset/size` (so >2 GB models and external data read as empty), `Operator.large_custom_options_*`, `builtin_options_2`, `Tensor.external_buffer`, `Model.external_buffers`, `BlockwiseQuantization`/`MultiAxisQuantization`, StableHLO ops, ops 162-209, and tensor types 18-22 (BFLOAT16, INT2, UINT4, FLOAT8_E4M3FN, FLOAT8_E5M2). Where the data is absent, FlatBuffers reads silently as default (0 / empty), so wrong results rather than errors are likely.
2. **dtype registry input** (decision-2): the full `TensorType` table above incl. sub-byte INT4/UINT4/INT2, BF16 and the two FP8 variants, plus the observation that the view's map covers 10 of 23 ids and raises `KeyError` on FLOAT16/BOOL/STRING.
3. **Graph shape** (decision-3): multiple subgraphs, per-subgraph tensor index spaces, subgraph references via integer fields in IF/WHILE/CALL/CALL_ONCE (and StableHLO) options, signature_defs as entry points, the current view only exposes subgraph 0.
4. **Appended zip** (E2 on the local sample): a trailing deflate zip with file-absolute member offsets; the parser currently treats those bytes as unparsed tail.
5. **Metadata taxonomy**: `CONVERSION_METADATA`, `min_runtime_version`, `TFLITE_METADATA` (`M001`), and where each is reached (`Model.metadata` -> `buffers`).
6. Identification gaps (`.lite`/`.tfl`, missing identifier with `version == 3`, non-TFLite extensions inherited from Netron's list).
7. Latent bugs in the old `view/tflite.py` (fixed 2026-12-14): `STTYPE_NP_MAP` is now the base class table, `reshape` result is used, tensors exist per subgraph (the name-keyed dict of subgraph 0 remains for older callers), absent `buffer` means 0.

## Inferences
Phase B (2026-12-14), all with the refreshed schema (master sha256 daaef02b..., same as Phase A) and `flatc` 23.5.26 as oracle:
- **E5** All 5 samples: tensor name/type/shape/buffer index, every buffer's length and sha256, graph inputs/outputs, operator `opcode_index`/inputs/outputs/options table name, metadata names, buffer count equal the `flatc --json` dump (`tests/unit/test_tflite_parser.py::test_oracle`). Counter-evidence checked: none found.
- **E4** Appended zip (yolo f32/f16): the first local header offset (36,831,412 / 18,463,612) is where the flatbuffer ends; local header (30) + name (13) + compressed size (889) = central directory offset 36,832,344 (E3 arithmetic); EOCD `cd_offset` and `cd_size` tile local part, central directory and 22-byte EOCD with no gap; member offsets are file-absolute. `appended_zip()` accepts a zip only if all of that holds.
- **E3** `Model.version` is 3 in all samples; the version read from the first 64 KiB equals the parsed one.
- **E2/negative** `Buffer.data` is **not** 16-byte aligned by file offset: offsets mod 16 take all of {0, 4, 8, 12} in every sample with data (e.g. yolo f32: 44/42/45/44 buffers). The schema's `force_align: 16` is relative to the end of the buffer as built back to front, so it predicts nothing about file offsets; do not assume 16-byte alignment (4 is the guaranteed alignment).
- **Negative** Buffer 0 is the empty sentinel (vtable size 4, no fields) in every sample; for `multi_add` the only buffer is that sentinel and tensors omit `buffer`, which means 0.
- **Negative** No sample uses `Buffer.offset/size`, `external_buffers`, sparsity, a second options union, subgraph-calling ops (IF/WHILE/CALL_ONCE) or STRING tensors; those code paths are tested on the generated fixture only (E5 for the fixture via flatc, E0 for real producers).
- **E2** Producers differ visibly: TOCO files carry `deprecated_builtin_code` only (no `builtin_code`, no `signature_defs`, no metadata); MLIR files carry both codes, an (empty) `signature_defs` vector, and `min_runtime_version`/`CONVERSION_METADATA` entries (`reduced_precision_support` only in the FP16 file).
- **E2** The view treats an operator's code as `max(builtin_code, deprecated_builtin_code)` (TFLite's own rule); all 5 samples resolve every operator to a schema name.
- **Walker fixes needed to get here** (shared `lazy/flatbuffers`): scalar fields of every width (`long`, `ulong`, `short`, `ushort`, `ubyte`, `double`; bytes and enums now decode to `int`, bools to `bool`); vectors of any scalar; counts of vectors of tables/strings are bounded by the bytes present before anything is consumed; a short read leaves the state re-runnable (resume at every byte passes on the fixture).
Earlier (Phase A):
- **Fingerprint check on `tests/data/models/yolo/yolov5su_float32.tflite` (first and last 4 KiB only), 2026-12-04**:
  - E2 (consistent with the schema, predictions held): bytes 0-7 = `1c 00 00 00 54 46 4c 33` (root offset 28, identifier `TFL3`). Vtable at 8 (size 20, table size 32) with slots in the order of the `Model` field list: version (slot 4) offset 0x1c, operator_codes 0x18, subgraphs 0x14, description 0x10, buffers 0x0c, metadata_buffer absent (0), metadata 0x08, signature_defs 0x04, and no external_buffer_* slots (older writer). `Model.version` read at 56: 3.
  - E2: `Model.metadata` holds two named entries visible in the head: `CONVERSION_METADATA` and `min_runtime_version`.
  - E2: tail contains a zip EOCD (`PK\x05\x06`, 1 entry, central directory size 59 at file offset 36,832,344 = the value stored in the EOCD, i.e. file-absolute), one central-directory entry `metadata.json`, method 8 (deflate), compressed 889 / uncompressed 2,166, local header offset 36,831,412 (file-absolute). Counter-evidence checked: the zip is appended to, not wrapping, the flatbuffer (root offset and identifier are at 0-7).
  - Not checked: sha256 (whole file not read), subgraph/tensor counts, whether a Buffer uses `offset/size`.

## Open questions / next session
Done in the 2026-12-14 session: schema refreshed (`data/fbs/tflite/schema.fbs` + `schema.json`, `build.sh` regenerates it), walker extended, view rewritten (all subgraphs, full dtype table from the schema, quantization, external buffers, graph with subgraph references, signatures, provenance, file map, appended zip), CLI `summary`/`graph`, tests and oracles.

Still open (none blocks the parser; all need a producer or a runtime source this session did not have):
- Sub-byte packing of INT4/UINT4/INT2 (nibble order, row padding): `nbytes` uses ceil(elements x bits / 8) and the view reports it as computed, not verified. Needs an INT4 model (e.g. ai-edge-torch quantizer output) or the LiteRT kernels.
- BOOL width (1 byte assumed), FP8 buffer encodings, STRING tensor layout (`nbytes` is `None`; the dynamic-buffer layout in the runtime is not read).
- Operand layout of IF/WHILE/CALL_ONCE to subgraph inputs/outputs; `STABLEHLO_COMPOSITE` decomposition semantics. The view reports which subgraphs an operator references and by which role, not the operand mapping.
- Which writers emit `Buffer.offset/size` (3c) or `ExternalBuffer` (3d) and where the data sits; `Buffer.offset` threshold (schema "> 1", Netron `!== 0`): the view uses the schema's. `ExternalBuffer` data is in a companion file named by the group: `data_ref()` reports it (`external-group`) but there is no loader and no sample.
- Done 2026-12-23 (yannt-43z.1): `CONVERSION_METADATA` and `TFLITE_METADATA` (`M001`) decoded with their shipped schemas. Their bytes are still one `data` region of the buffer in the file map (the nested FlatBuffer's own tables are not mapped).
- Zip64 appended archives are not detected (`appended_zip()` needs a plain EOCD); `ZIP_MAX_BYTES` caps the zip handed to the zip parser at 64 MiB.
- Done 2026-12-23 (yannt-t9l): per-object extents (see File map). Measured on three local models, outside the test suite: efficientnet_lite0 (18,582,189 B) structure 46,210, padding 254, data 18,525,096, embedded 10,629; blaze_face_short_range (229,746 B) structure 24,695, padding 417, data 204,612, opaque 22 (a zip end record with no members, which `appended_zip()` does not report); yolov5su_float32 (36,832,425 B) structure 58,635, padding 821, data 36,771,956, embedded 1,013. In all three every byte between objects is zero, and no two extents overlap. MNN, RKNN and the other FlatBuffers views do not use `extents()` yet.
- Release mapping of INT4/BFLOAT16/INT2/UINT4/FP8 and 3c/3d to TF/LiteRT versions; LiteRT-LM is not researched (no task exists).
- Ultralytics origin of `metadata.json` (producer unconfirmed); sha256 and licence of the yolo samples before committing them anywhere.
- `ident/extensions.py` `tflite` entry still lists Netron's extension set (`.bin`, `.pb`, ...): content check `TFL3` is the real discriminator; not touched here (identification table, not the parser).

## Test vectors
Nested metadata: `tests/labs/tflite/metadata/` (`generate.sh` builds `model_metadata.tflitemeta` (sha256 e46b79a6...) and `conversion_metadata.bin` (8ff09cbd...) from JSON written for the tests; `tests/unit/test_tflite_metadata.py` embeds them with `tiny_tflite(extra_metadata=...)`). Public M001 files (not committed; `TFLITE_METADATA_SAMPLE=FILE` runs `test_real_model_metadata`): storage.googleapis.com/mediapipe-models `face_detector/blaze_face_short_range/float16/1/blaze_face_short_range.tflite` (sha256 b4578f35940b..., 229,746 bytes, metadata 652 bytes) and `image_classifier/efficientnet_lite0/float32/1/efficientnet_lite0.tflite` (6c7ab0a6e5dc..., 18,582,189 bytes).

Counts from `TFLite` on each sample (first subgraph unless noted; all samples have exactly one subgraph except the fixture). File-map kinds in bytes; the oracle JSON next to this doc's tests holds the per-tensor sha256.

| Sample | subgraphs | tensors | operators | buffers | structure | data | embedded | external |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| multi_add | 1 | 7 | 3 | 1 | 652 | 0 | 0 | 0 |
| mobilenet_v1 | 1 | 88 | 31 | 89 | 12,532 | 16,888,228 | 0 | 0 |
| mobilenet_v1_quant | 1 | 89 | 31 | 90 | 18,452 | 4,257,900 | 0 | 0 |
| yolov5su_float32 | 1 | 448 | 274 | 451 | 59,456 | 36,771,956 | 1,013 (zip at 36,831,412, 1 entry) | 0 |
| yolov5su_float16 | 1 | 603 | 429 | 607 | 77,441 | 18,386,171 | 1,013 (zip at 18,463,612, 1 entry) | 0 |
| fixture (`tiny_tflite()`, 1,874 bytes) | 3 | 7 + 2 + 2 | 2 + 1 + 1 | 5 | 1,704 | 28 | 126 | 16 |

Coverage is 100% by the definition in "File map" (no `opaque` bytes); `structure` is "understood by schema, extents not tracked", not "every byte individually accounted".
