# FORMAT: armnn

Status: graph (synthetic file only)   Updated: 2026-12-23
(graph = layers, connections and tensor bytes checked on a `flatc`-generated file; no file from the Arm NN serializer
has been read)
Blocked: none
2026-12-18: Recovered the official MIT schema (SHA-256
`235cb8ee4beb6374a0cd1753220a8ca7853a4f5a85ec75558101deaced717906`)
and generated its reflection schema with flatc 23.5.26. A flatc-generated
ARMN fixture confirms a `ConstantLayer`, `IntData` constant, output slot,
boolean dimension specificity and `Connection` struct; pparse now reads the
inline struct and projects the connection and tensor bytes. The view reports
layer/slot references and feature versions. The fixture is synthetic: no Arm
NN serializer-produced model was available. JSON-form graphs, nested inline
structs, and broader layer/dtype variants remain unverified.
Producer(s): Arm NN `armnnSerializer` (`ISerializer`); `ArmnnConverter` tool (older trees)        Extensions: .armnn (binary), .json (flatc text form)        Backlog: TASK-20

Resolution: "armnn" is the Arm NN serialized network, a FlatBuffers file
(schema `ArmnnSchema.fbs`, namespace `armnnSerializer`, root `SerializedGraph`).
The `.json` entry in `ident/extensions.py` is not a separate format: it is the
`flatc --json` text rendering of the same schema (Netron's reader accepts it,
`source/armnn.js:15-20`). Arm NN itself is not a model format; it ingests
TFLite/ONNX and can then serialize its own network to `.armnn`.

## Sources
| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| https://raw.githubusercontent.com/ARM-software/armnn/main/src/armnnSerializer/ArmnnSchema.fbs (accessed 2026-12-04) | official | full schema: DataType enum (l.33-45), FeatureCompatibilityVersions (l.1171-1175), SerializedGraph (l.1178-1183), `Layer` union (l.1091-1165, 73 members), `file_identifier "ARMN"` (l.8), `file_extension "armnn"` (l.10), `root_type` (l.1185) | line numbers as reported by the fetch tool, unconfirmed. SPDX MIT header |
| https://github.com/ARM-software/armnn (accessed 2026-12-04) | official | license MIT; project is "legacy", no longer actively maintained by Arm; supports TFLite and ONNX input | README does not describe `.armnn` |
| https://api.github.com/repos/ARM-software/armnn/tags (accessed 2026-12-04) | official | tags up to v26.07, then v26.01, v25.11, v25.02, v24.11, v24.08, v24.05, v24.02 | |
| https://raw.githubusercontent.com/ARM-software/armnn/main/src/armnnSerializer/Serializer.cpp (accessed 2026-12-04) | official | writer: `GetVersionTable()` emits FeatureCompatibilityVersions(1, 1, 1) | `flatbuffers::Finish` and identifier use not seen (file truncated in fetch) |
| https://raw.githubusercontent.com/ARM-software/armnn/main/src/armnnDeserializer/Deserializer.cpp (accessed 2026-12-04) | official | reader: `VerifyBuffer<SerializedGraph>()` called without an identifier argument; semantics of the three feature-version fields (see Versions) | only first 100000 chars read |
| Netron `source/armnn.js`, `source/armnn-schema.js`, `source/armnn-metadata.json` (local checkout dd82f5d, accessed 2026-12-04) | RE (third-party reader, generated from the official schema) | detection, graph construction, tensor/dtype mapping, per-layer metadata | Netron license MIT (Lutz Roeder) |
| https://en.opensuse.org/Arm_NN (via web search, accessed 2026-12-04, page not fetched) | folklore | says ArmnnConverter writes `.armnn` | secondary |
| https://github.com/skane1024/files (via web search, not fetched) | folklore | example command `ArmnnConverter --model-format onnx-binary ... --output-path model.armnn` | personal repo; ArmnnConverter.cpp and `src/armnnConverter` returned 404 on `main` on 2026-12-04, so the tool may have been removed from current trees (unconfirmed) |

Netron reader: yes (`source/armnn.js`, `source/armnn-schema.js`, `source/armnn-metadata.json`; registered for `.armnn` and `.json` at `source/view.js:7308`).

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| No file-level version number. `SerializedGraph.featureVersions` (table, vtable slot offset 10) holds three u32 scheme versions, all default 0 (`source/armnn-schema.js:3035-3052`, `FeatureCompatibilityVersions`) | Current writer emits (1, 1, 1) for `bindingIdsScheme`, `weightsLayoutScheme`, `constantTensorsAsInputs` (Serializer.cpp `GetVersionTable`, per fetch) | Reader treats value 0 (or absent table) as legacy: `bindingIdsScheme == 0` -> index-based input/output lookup; `weightsLayoutScheme <= 0` -> legacy weight permute [M,I,H,W] -> [1,H,W,I*M]; `constantTensorsAsInputs <= 0` -> conv/depthwise/fully-connected weights and bias carried as members of the layer table, otherwise as `ConstantLayer` feeding input slots (Deserializer.cpp, per fetch, unconfirmed) | none |

Arm NN release tags go up to v26.07 (see Sources). The schema has grown by
appending layers (Layer union 73 members; `DataType` gained `Signed64 = 10`,
Netron `armnn-schema.js:36`), so older files carry fewer layer types. Which
release introduced each scheme-version bump: open question.

## Samples
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| none local (`find tests -iname "*.armnn"` empty) | | | | | | |

- No public `.armnn` sample was found. Arm's repo does not appear to ship any (not confirmed; `samples/` directory not inspected).
- To produce a small one: build Arm NN with the serializer and a TFLite/ONNX parser, then either use `ArmnnConverter` (older trees; example from a third-party repo: `ArmnnConverter --model-format onnx-binary --model-path m.onnx --input-name input --output-name output --output-path m.armnn`) or write a short C++ program that builds an `INetwork` and calls `ISerializer::Serialize` + `SaveSerializedToStream` (`Serializer.cpp`). A pure-Python route is possible from the official `.fbs` with `flatc --python` / `flatc` JSON-to-binary (a JSON file carrying the `"ARMN"` identifier via `flatc -b`), which would give controlled, tiny, license-clean samples.
- Producer toolchain: `flatc` plus the official `.fbs`; no Arm NN build required for that route.

## Schema and family
- Schema: official (`ArmnnSchema.fbs`), FlatBuffers `.fbs`, MIT (SPDX header in the file, repo license MIT), shippable under `src/thirdparty/pparse/data/fbs/armnn/` with the copyright/SPDX header kept. Netron's `armnn-schema.js` is a generated reader, not a source of truth.
- Netron reader: yes (`source/armnn.js`).
- Family (§4 catalog): FlatBuffers (file identifier at offset 4). Parser to copy: `lazy/flatbuffers` (TFLite/MNN/RKNN schemas, `data/fbs/<name>/schema.json` + `probe`); `view/mnn.py` or `view/tflite.py` for the View layer. No new container type needed.

## Identification
- Magic / signature: `ARMN` at offset 4 (FlatBuffers file identifier; schema declares it, `ArmnnSchema.fbs` l.8, per fetch; Netron `armnn-schema.js:3056-3058` `identifier(reader)` compares to `'ARMN'`). Unconfirmed on bytes. Caveat: Arm NN's own reader verifies the buffer without passing an identifier (Deserializer.cpp, per fetch), and Netron's armnn match does not test the identifier at all (`source/armnn.js:9-14`: extension `.armnn` plus a generic flatbuffers.binary reader), so files with a missing identifier may exist; treat `ARMN` as a strong, not mandatory, signal.
- Cheap structural checks (<=4 KiB head): u32 LE root offset at 0 must satisfy 8 <= root < file size; root table begins with an soffset to its vtable; vtable fields for `SerializedGraph` are `layers` (slot 4), `inputIds` (6), `outputIds` (8), `featureVersions` (10) (`armnn-schema.js:3054-3075`). Last-4 KiB check: not useful (FlatBuffers data is not footer-indexed).
- Distinguish from: other FlatBuffers files by identifier (`TFL3` TFLite, `MNN` files have none, RKNN schema also unidentified in pparse's probe); the `.json` form from other `.json` by top-level keys `layers`, `inputIds`, `outputIds` (`source/armnn.js:15-18`).
- Probe design: Rank.STRUCTURE on `head[4:8] == b"ARMN"` with a plausible root offset; Rank.EXTENSION on `.armnn`; for `.json` a weak claim requiring the three keys `layers`/`inputIds`/`outputIds` (needs a JSON-text-to-flatbuffer-schema path, which pparse's flatbuffers parser does not currently have; see Open questions). Extend `lazy/flatbuffers/__init__.py` `probe` (currently only TFL3 and `.mnn`, lines 222-232).

## File map
not covered in breadth pass (FlatBuffers layout: root offset, vtables, tables, vectors, strings; a source-stated outline only)

| Offset | Length | Name | Type/Encoding | Evidence | Parsed? |
| --- | --- | --- | --- | --- | --- |
| 0 | 4 | root table offset (u32 LE) | flatbuffers | unconfirmed (FlatBuffers spec convention, not checked on a sample) | no |
| 4 | 4 | file identifier `ARMN` | ASCII | unconfirmed | no |

## Structures
Source-stated, unconfirmed (all from `ArmnnSchema.fbs` via Netron `armnn-schema.js`):
- `SerializedGraph` table: `layers:[AnyLayer]`, `inputIds:[int]`, `outputIds:[int]`, `featureVersions:FeatureCompatibilityVersions` (`armnn-schema.js:3054-3075`).
- `AnyLayer` table: single union field `layer:Layer` (type tag + value) (`armnn-schema.js:3020-3029`). `Layer` union has 73 members (fbs l.1091-1165, per fetch). Each layer table has a `base` (`LayerBase`, possibly nested one more level: `layer.layer.base.base`, `armnn.js:` `getBase`) carrying `index`, `layerName`, `layerType`, `inputSlots`, `outputSlots`.
- `InputSlot`: `index`, `connection` (struct `Connection{sourceLayerIndex:u32, outputSlotIndex:u32}`, 8 bytes inline, `armnn-schema.js:98-113`), `isOverridden`, `overriddenTensorInfo` (`armnn-schema.js:215-234`).
- `OutputSlot`: `index`, `tensorInfo` (`armnn-schema.js:236-251`).
- `TensorInfo`: `dimensions:[uint]`, `dataType:byte` (default 0), `quantizationScale:float` (default 1), `quantizationOffset:int`, `quantizationScales:[float]` (per-axis), `quantizationDim:uint`, `dimensionality:uint` (default 1), `dimensionSpecificity:[bool]`, `isConstant:bool` (`armnn-schema.js:67-79`).
- `ConstTensor`: `info:TensorInfo`, `data:ConstTensorData` union of `ByteData`(1)/`ShortData`(2)/`IntData`(3)/`LongData`(4), each wrapping a typed vector `data` of int8/int16/int32/int64 (`armnn-schema.js:115-213`).
- `FeatureCompatibilityVersions`: three `uint` fields (see Versions).

## Tensors
- Metadata: `TensorInfo` on each `OutputSlot` (activation tensors, no data) and on each `ConstTensor` (weights/constants). Dtype, shape (`dimensions`), quantization (`quantizationScale`/`quantizationOffset`, or per-axis `quantizationScales` + `quantizationDim`). Names: none per tensor; tensors are identified by `"<sourceLayerIndex>:<outputSlotIndex>"` (as Netron does, `source/armnn.js:82-91`). Layout comes from layer descriptors (`DataLayout` enum NHWC/NCHW/NDHWC/NCDHW, `armnn-schema.js:39-45`).
- Data: inline in the same file as a FlatBuffers vector inside the `ConstTensorData` union member; located by following the table/vector offsets (no separate offset+length field). Byte length = vector length times element width of the union member (1/2/4/8). Constants appear either as `ConstantLayer.input` or as `ConstTensor` members (weights, bias, mean/variance, ...) of other layers, depending on `constantTensorsAsInputs`.
- dtype mapping (`DataType`, `armnn-schema.js:25-39`; Netron mapping `source/armnn.js:246-262`), to be matched to decision-2 registry names:
  | id | Arm NN name | Netron name | registry candidate |
  | --- | --- | --- | --- |
  | 0 | Float16 | float16 | F16 |
  | 1 | Float32 | float32 | F32 |
  | 2 | QuantisedAsymm8 (deprecated) | quint8 | U8 + quant |
  | 3 | Signed32 | int32 | I32 |
  | 4 | Boolean | boolean | BOOL |
  | 5 | QuantisedSymm16 (deprecated) | qint16 | I16 + quant |
  | 6 | QAsymmU8 | quint8 | U8 + quant |
  | 7 | QSymmS16 | qint16 | I16 + quant |
  | 8 | QAsymmS8 | qint8 | I8 + quant |
  | 9 | QSymmS8 | qint8 | I8 + quant |
  | 10 | Signed64 | not handled (Netron throws "Unsupported data type", `source/armnn.js:262`) | I64 |
- Which `ConstTensorData` member carries which dtype (e.g. Float32 stored as `IntData` raw words, or `ByteData` bytes) is not stated in any source read: open question.

## Graph
- Flat list of layers (`SerializedGraph.layers`), no subgraphs, no control flow stated in the sources read. Each layer has a type (`LayerType` enum, `armnn-schema.js:253-`; typed union member `Layer`), a `layerName`, and a per-layer descriptor table (attributes).
- Edges: by index. Each input slot holds `connection{sourceLayerIndex, outputSlotIndex}` pointing at an earlier layer's output slot; output slots carry `TensorInfo`. Input slots are ordered; the per-layer input/output argument names come from Netron's `armnn-metadata.json` (214 `"name"` strings; layers plus attributes), not from the file.
- Graph inputs/outputs: layers of type Input/Output (`InputLayer`/`OutputLayer`); `inputIds`/`outputIds` list binding ids (`SerializedGraph.inputIds/outputIds`). `bindingIdsScheme` decides whether lookup is by layer index (0) or binding id (otherwise) (Deserializer, per fetch).
- Netron folds `ConstantLayer`s with a single consumer into the consumer as initializers (`source/armnn.js:93-102`).
- Note: the `LayerType` enum and the `Layer` union carry separate numeric ids (e.g. enum `Addition: 0`, union `AdditionLayer: 2`), so both tables are needed (`armnn-schema.js:253-256` vs `2859-2864`).

## Provenance metadata
none found in the schema: no producer string, timestamp, or source-model field in `SerializedGraph`. Only `featureVersions` and per-layer `layerName`. Arm NN release is not recorded in the file (per schema as read).

## Companion files and dependencies
None: weights are inline. No pparse container needed (FlatBuffers parser and JSON parser already exist in `lazy/flatbuffers`, `lazy/json`).

## Schemas
Not shipped yet. Plan: add `ArmnnSchema.fbs` (+ generated `schema.json` via `flatc --bfbs`/the reflection route used for TFLite/RKNN, see `src/thirdparty/pparse/data/fbs/README.md` and `rknn/build.sh`) under `data/fbs/armnn/`, preserving the MIT SPDX header, pinned to an upstream tag.

## Inferences
None (no sample available for a fingerprint check).

## Open questions / next session
- Obtain or generate a `.armnn` sample (see Samples) and confirm `ARMN` at bytes 4-7, root offset sanity, and that `featureVersions` is present.
- Whether files written by older Arm NN releases lack the `ARMN` identifier (the reader ignores it).
- Which `ConstTensorData` member carries each `DataType` (Float32/Float16 into Int/Short data?).
- Release at which each feature-version scheme was introduced; whether ArmnnConverter still exists in the tree.
- Per-layer descriptor field list: not tabulated here; generated from the schema in Phase B.
- `.json` text form: pparse has no flatbuffers-JSON-text reader; decide whether it is out of scope (plain `lazy/json` view with a key-based probe is the cheap option).
- pparse's flatbuffers parser is driven by a JSON-converted schema; check it copes with unions (`Layer`, `ConstTensorData`), struct `Connection`, and `[bool]` vectors, which TFLite/MNN may not exercise.

## Test vectors
not covered in breadth pass

Priority note: Phase A: status=researched schema=official netron=yes samples=none blockers=none family=FlatBuffers effort=S
