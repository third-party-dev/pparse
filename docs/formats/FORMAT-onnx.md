# FORMAT: onnx

Status: graph   Updated: 2026-12-23
(tensors, external data, nested graphs and functions are read; open: scanner grouping of non-sibling companions,
some low-precision float encodings, further graph validation)
Blocked: none for the `.onnx` protobuf form. `.ort` (ONNX Runtime FlatBuffers) is a sibling format needing its own task (see Open questions).
Producer(s): PyTorch `torch.onnx.export` (local sample: `pytorch 2.9.1`), onnx-caffe2 (public sample), tf2onnx, onnxruntime tools, skl2onnx, `onnx.helper`, many more
Extensions: `.onnx`; external tensor data `.onnx_data` / `.onnx.data` / any name (referenced by `location`); `.ort`; text form (no extension defined upstream)   Backlog: TASK-76

2026-12-18 implementation progress: the view handles graphs without nodes or
initializers, walks `g` and `graphs` attributes, and ignores empty optional
input/output names. Scalar shape is `[]`; unsupported NumPy dtypes raise
instead of being interpreted as float64. Standard numeric typed initializer
fields, including float16 bit patterns and complex pairs, can be read through
`as_numpy()`, as can strings and 2-bit/4-bit integers. External tensors can
be read on demand from a local companion, with checked relative paths and
offsets; missing companions do not prevent model parsing. `graph_view()`
preserves nested graphs and function scopes. The descriptor has been updated
for IR 14. An ONNX 1.23.2-generated IR 14 model confirmed external ranges,
and generated If/function graphs confirmed nested captures. These changes are
covered by `tests/unit/test_onnx_view.py`. The scanner groups sibling external
companions using bounded random reads (or whole-file reads up to 8 MiB when
random access is unavailable) and node/depth limits. An ONNX-generated 9 MB
model with inline and external weights also grouped successfully. Sparse
initializers expose separate value and index tensors. Scanner grouping for
non-sibling companions, some low-precision float encodings and further graph
validation remain outstanding. The earlier gap
analysis below describes the baseline before these fixes.

Identity: ONNX = Open Neural Network Exchange; the file is a serialized `onnx.ModelProto` (proto3, package `onnx`). The task is NOT a placeholder
and pparse ALREADY has a working schema-driven parser (generic `lazy/protobuf` + `data/proto/onnx.pb`, view `view/onnx.py`, constants
`lazy/onnx/meta.py`, CLI `cli/pparse_onnx.py`). This doc records what it does not yet cover.

## What this doc adds beyond the existing parser
1. **Stale schema.** The shipped proto stops at IR_VERSION 12 and TensorProto dtype 24 (`data/proto/onnx.proto3:117-121,649`). Upstream main is IR_VERSION 14 and has dtypes 25-28 (UINT2, INT2, FLOAT6E2M3, FLOAT6E3M2), a new `TypeProto.Opaque` message, and sub-byte packing rules (upstream `onnx.proto3` lines 124-129, 660-667, 702-760, fetched 2026-12-04). Unknown enum values are not fatal in protobuf, but the dtype tables in `meta.py` and the schema should be refreshed (shipped diff vs upstream: only these items plus one comment fix, checked with `diff`).
2. **External data not handled.** `view/onnx.py:52-53` reads only `raw_data`; `data_location=EXTERNAL` / `external_data` (location/offset/length/checksum) are not resolved and no companion file is claimed (no `onnx` entry in the scanner; see Companion files). Large models (> 2 GB protobuf limit, or exporters that always split) are therefore unreadable.
3. **Only `raw_data` tensors.** `float_data`, `int32_data`, `int64_data`, `double_data`, `uint64_data`, `string_data`, `segment`, `sparse_initializer` are ignored (view/onnx.py:52-53, 95-99). Netron decodes these (onnx.js:446-560).
4. **dtype gaps.** `OnnxDataType.STTYPES` maps FLOAT8*, UINT4/INT4, FLOAT4E2M1, FLOAT8E8M0, STRING, COMPLEX* to `"UNK"` and `NPTYPES` to `None` (`meta.py:35-90`). `as_numpy` then calls `numpy.frombuffer(data, dtype=None)`, which silently reinterprets as float64 (view/onnx.py:65). Sub-byte types also need byte-length arithmetic (see Tensors).
5. **Graph view inputs.** `graph_nodes()` already descends into `g` attributes (view/onnx.py:122-135) but: it iterates the attribute value `g` directly rather than its `node` field (suspected bug, unverified, check in Phase B); `graphs` is marked untested; `ModelProto.functions` (FunctionProto bodies) are not walked; empty-string input names (omitted optional inputs) get an index like real values; subgraph boundaries and outer-scope references are flattened (see Graph).
6. **Sibling formats**: `.ort` FlatBuffers, text form, JSON form, and the other things people call "onnx" (see Identification, which also corrects `ident/extensions.py`).
7. **Verified fingerprints** for two samples (Inferences).

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| PKG `src/thirdparty/pparse/data/proto/onnx.proto3`, `onnx-ml.proto3`, `onnx-data.proto3`, `onnx-operators*.proto3`, compiled `onnx.pb` | official (copy of upstream onnx/onnx; SPDX Apache-2.0, onnx.proto3:7) | ModelProto/GraphProto/TensorProto, IR table, DataType 0..24, external_data keys | stale vs upstream, see above |
| https://raw.githubusercontent.com/onnx/onnx/main/onnx/onnx.proto3 (1031 lines, accessed 2026-12-04) | official | IR_VERSION up to 14, dtypes up to 28, packing rules for 2-bit/4-bit/6-bit | Apache-2.0 |
| https://raw.githubusercontent.com/onnx/onnx/main/docs/IR.md (accessed 2026-12-04, via summarizing fetch) | official | scoping (SSA, no shadowing, inner nodes may read outer names), initializer-vs-input rule, functions, external data summary | no file extension / magic defined there |
| https://raw.githubusercontent.com/onnx/onnx/main/docs/ExternalData.md (accessed 2026-12-04, summarizing fetch) | official | external_data keys, relative-path rule, offsets, STRING not allowed | |
| https://raw.githubusercontent.com/onnx/onnx/main/docs/Versioning.md (accessed 2026-12-04, summarizing fetch) | official | ONNX release -> IR version -> opset table | |
| https://raw.githubusercontent.com/onnx/onnx/main/docs/Syntax.md (accessed 2026-12-04) | official | textual syntax, experimental | no extension specified |
| Netron `source/onnx.js` (2917 lines), `onnx-proto.js`, `onnx-schema.js`, `onnx-metadata.json` (commit dd82f5d) | RE, validated on real files | detection of binary/text/json/ORT/data/meta files; tensor decode; ORT FlatBuffers schema | Netron reader: yes. MIT licence unconfirmed (not read) |
| https://onnxruntime.ai/docs/performance/model-optimizations/ort-format-models.html (accessed 2026-12-04, summarizing fetch) | official | `.ort` extension, producing tool, ORT-format versions 1-5 | does not say FlatBuffers; schema path not on that page |
| PKG `view/onnx.py`, `lazy/onnx/meta.py`, `cli/pparse_onnx.py`, `docs/notes/caps.md`, `docs/notes/model-attrs.md` | existing | current coverage, producer commands | read for gap analysis |
| `ort.fbs` (microsoft/onnxruntime, path `onnxruntime/core/flatbuffers/schema/ort.fbs` per a web search result) | official, not fetched | ORT schema | direct raw/blob fetches returned 404 on 2026-12-04, so unconfirmed; Netron's generated `onnx-schema.js` is the stand-in |

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| IR 1 | 2017-10-10 | initial | |
| IR 2 | | `AttributeProto.type` discriminator | |
| IR 3 | ONNX 1.0-1.3 | OperatorSetIdProto, `ModelProto.opset_import` | public light_* sample (ir_version 3) |
| IR 4 | 1.4.1 | initializers need not be a subset of graph inputs; BFLOAT16 | |
| IR 5 | 1.5.0 | TensorAnnotation, `quantization_annotation` | |
| IR 6 | 1.6.0 | SparseTensorProto | |
| IR 7 | 1.7-1.9 | TrainingInfoProto, function bodies may use several opsets | |
| IR 8 | 1.10-1.13 | TypeProto.SparseTensor/Optional, `ModelProto.functions` | |
| IR 9 | 1.14 | FLOAT8E4M3FN/FNUZ/E5M2/E5M2FNUZ (17-20) | |
| IR 10 | 1.16-1.17 | UINT4/INT4 (21,22), function overload, metadata_props on more messages | yolov5su.onnx (local) |
| IR 11 | 1.18 | FLOAT4E2M1 (23), multi-device (DeviceConfigurationProto, ShardingSpec) | |
| IR 12 | 1.19 | FLOAT8E8M0 (24) | |
| IR 13 | 1.20-1.22 | UINT2/INT2 (25,26) | |
| IR 14 | 1.23 | FLOAT6E2M3/FLOAT6E3M2 (27,28), Opaque type in non-ML builds | |

Sources: IR notes from onnx.proto3 comments (upstream lines 59-129; shipped copy lines 59-121); release-to-IR/opset mapping from Versioning.md (summarized fetch; e.g. ONNX 1.17.0 = IR 10, opset 22; 1.23.0 = IR 14, opset 28; ai.onnx.ml opset up to 5). The per-IR differences column is from the shipped proto comments (onnx.proto3:59-121).
ORT format (`.ort`) versions: v1 in ORT 1.5, v2/v3 in 1.6/1.7, v4 in 1.8-1.12, v5 from 1.13 (limited v4 support from 1.14) per the ORT docs page (unconfirmed beyond that summary).

## Samples
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| `PKG/tests/data/models/yolo/yolov5su.onnx` | 71000ad0a2c5b28ba576a864d8a7a8fe60a6ba1a72636ec56ba847a33714705e | 36 822 519 | ir_version 10, opset 22 | local, Ultralytics YOLOv5su export | AGPL-3.0 likely (Ultralytics, unconfirmed) | PyTorch 2.9.1 exporter; metadata_props include Ultralytics `args` (`'simplify': True`), `description`, `channels`, `end2end` |
| https://raw.githubusercontent.com/onnx/onnx/main/onnx/backend/test/data/light/light_squeezenet.onnx (also light_resnet50, light_vgg19 ... in the same dir) | not computed (only head/tail ranges read) | 15 618 | ir_version 3, opset 9 | onnx repo | Apache-2.0 (README header SPDX) | onnx-caffe2; the "light" models replace float initializers with `ConstantOfShape` nodes, so tiny, no weights (folder README) |
| External-data and big models | | | | Hugging Face `onnx-community/*` repos (`model.onnx` + `model.onnx_data`), ONNX model zoo | per repo | no URL verified in this pass; none downloaded |
| `.ort`, text form | | | | none found | | `python -m onnxruntime.tools.convert_onnx_models_to_ort model.onnx` makes `.ort` (ORT docs); `onnx.parser`/C++ `OnnxParser` makes text form (Syntax.md). `onnx` and `onnxruntime` are not installed in this environment |

Samples for If/Loop/Scan and for float8/int4 initializers were not located (upstream `backend/test/data/node/` is not present on main as of 2026-12-04; the API listing shows only `light`, `real`, `simple`). Generate with `onnx.helper` (unconfirmed plan).

## Schema and family
- Schema: official, `.proto` (proto3), Apache-2.0, shippable: yes, already shipped (needs refresh to IR 14, see top).
- ORT format: official FlatBuffers `ort.fbs` (not fetched; see Sources); Netron ships a generated JS form (`onnx-schema.js`, namespace `onnxruntime.fbs`).
- Netron reader: yes (`source/onnx.js`, `onnx-proto.js`, `onnx-schema.js`).
- Family (SKILL §4): "Protobuf graph (+ weights inside or beside)"; parser to copy: `lazy/protobuf` with `onnx.pb` (already in place). `.ort` is family "FlatBuffers" (parser to copy `lazy/flatbuffers`).

## Identification
- Magic: none (IR.md defines no extension, MIME or magic). Binary ModelProto starts with protobuf tags.
- Netron heuristic (onnx.js:1484-1491): `buf[0]==0x08 && buf[1]<0x0B && buf[2]==0x12 && buf[3]<64`, then either `buf[3]==0 && buf[4]==0x1A && buf[5]==0` or the producer string (`buf[4..4+buf[3]]`) matches `^[A-Za-z][A-Za-z0-9_+-. ]+$`. Fallback: scan top-level tags; ModelProto if tag 7 is length-delimited and every present tag among {1:varint, 2,3,4:len, 5:varint, 6,7,8,14,20:len} (onnx.js:1581-1591). Also accepts a 4-byte little-endian length prefix equal to `filesize-4` followed by 0x08/0x0A (onnx.js:1496-1499, odd variant, unconfirmed provenance). The extensions.py comment regexes (`^\x08[\x00-\x10]\x12...`) are the same idea.
- Cheap structural check (first 4 KiB): `08 <ir_version varint>` `12 <len> <producer_name>` `1a <len> <producer_version>` ... `3a <varint len>` (graph, field 7). Arithmetic that must hold: the graph length ends at an offset from which the remaining bytes parse as fields 8 (`42`, opset_import), 14 (`72`, metadata_props), 20 etc. Verified on both samples (Inferences). Field order is producer-dependent: yolov5su writes graph before opset_import.
- Tail check (last 4 KiB): ends inside `opset_import` (`42 04 0a 00 10 09` in the light sample) or `metadata_props` (`72 ..`, yolov5su). Not a footer.
- Other forms (all recognised by Netron, `source/onnx.js`):
  - `.onnx_data` / `.onnx.data`: external tensor data, name-based claim only; the model is the name minus the last 5 characters (DataReader, onnx.js:2816-2843, so `model.onnx_data` and `model.onnx.data` both map to `model.onnx`).
  - `.onnx.meta`: Unity asset-import metadata (YAML text starting `fileFormatVersion:` or `- !<AssetImportMetadata/`), NOT ONNX data (MetaReader onnx.js:2845-2876).
  - Text form: first 32 lines match `^\s*<\s*ir_version\s*:` or `name(...) => (` (TextReader, onnx.js:2058-2085); only tried when the extension is not onnx/bin/data/onnxmodel/pt/pth.
  - JSON form (protobuf JSON mapping, `ir_version`/`irVersion` keys; ProtoReader onnx.js:1602-1606, JsonReader onnx.js:1946-1953) and text-format protobuf (`ir_version:` key, via `pbtxt` tags, onnx.js:1593-1600; relates to TASK-18.2).
  - ORT: FlatBuffers with file identifier `ORTM` (onnx.js:1782-1795; `InferenceSession.identifier` checks `reader.identifier === 'ORTM'`, onnx-schema.js:426-428). For `.ort` files without the identifier, Netron accepts a leading `08 00 00 00 00 00 00 00` (onnx.js:1796-1802, weak; unconfirmed meaning: root offset 8 and identifier absent).
  - A `.onnx` file that starts `0x80 <ver<7>` is a pickle (PickleReader, onnx.js:2792-2808), unsupported by Netron.
- Distinguish from: other protobuf graph files (`.pb` TensorFlow GraphDef/SavedModel, caffe2 `predict_net.pb`, Caffe `.caffemodel`): ModelProto has tag 1 varint then tag 2 string with a short printable producer name; GraphDef starts `0a` (field 1 node). Netron explicitly excludes `saved_model.pb`, `predict_net.pb`, `init_net.pb` names from ONNX (onnx.js:8-12).
- `ident/extensions.py` corrections: lists `.onnx.meta` (Unity metadata, not ONNX), `.ort` and `.ort.onnx` (ORT is FlatBuffers, notes say only "Protobuf .onnx"; `.ort.onnx` unverified), `.pt/.pth/.pkl/.bin/.json/.txt/.pbtxt/.prototxt/.pb/.model/.ngf` as candidate ONNX extensions (most are Netron's fallbacks for text/protobuf; `.ngf` and `.onn` unverified). Its commented regex `/^....ORTM/` matches the ORT identifier at offset 4, consistent with Netron.
- Probe design: Rank.STRUCTURE for binary ModelProto (tags above plus extension `.onnx`), Rank.MAGIC for `ORTM` at offset 4 (`.ort`), Rank.EXTENSION for `.onnx_data`/`.onnx.data` claims (companion by name). Weak signals: producer_name printable, ir_version in 1..14.

## File map
not covered in breadth pass (a ModelProto is a single protobuf message; no section table. Tensor payloads are `raw_data` fields inside GraphProto.initializer, or external).

## Structures
Top-level fields as stated by the shipped proto (onnx.proto3:442-520, unconfirmed on bytes except those seen in the samples):
`ir_version=1 (varint)`, `opset_import=8`, `producer_name=2`, `producer_version=3`, `domain=4`, `model_version=5`, `doc_string=6`, `graph=7`, `metadata_props=14`, `training_info=20`, `functions=25`, `configuration=26`. GraphProto: `node=1, name=2, initializer=5, sparse_initializer=15, doc_string=10, input=11, output=12, value_info=13, quantization_annotation=14, metadata_props=16` (onnx.proto3:565-601 upstream). Seen on bytes: fields 1, 2, 3, 7, 8, 14 of ModelProto, and 4, 5, 6 (empty strings/zero) written by onnx-caffe2.

## Tensors
- Metadata: `TensorProto` in `GraphProto.initializer` (field 5) and `sparse_initializer` (field 15), plus `Constant` node attributes `value` (tensor); fields: `dims=1`, `data_type=2`, `segment=3`, `float_data=4`, `int32_data=5`, `string_data=6`, `int64_data=7`, `name=8`, `raw_data=9`, `external_data=13`, `data_location=14`, `double_data=10`, `uint64_data=11`, `doc_string=12`, `metadata_props=16` (field numbers checked against the upstream proto text; `int32_data=5`, `int64_data=7`).
- Quantization: `GraphProto.quantization_annotation` (`TensorAnnotation`: tensor_name -> key/value names of scale/zero-point tensors); real quantized models mostly use QuantizeLinear/DequantizeLinear/QLinear* ops with scale and zero_point as ordinary initializers (Netron reads annotations at onnx.js:170-175).
- Data location: (a) inside the message via `raw_data` (little-endian fixed-width; bool one byte; complex as two floats/doubles) or the typed arrays; (b) external: `data_location = EXTERNAL (1)` + `external_data` key/value strings: `location` (required, path relative to the model's directory, `..` components disallowed), `offset` (optional, decimal string, SHOULD be a multiple of the page size, usually 4 KiB, 64 KiB on Windows), `length` (optional, decimal string), `checksum` (optional, SHA1 of the whole file); external data uses the same byte layout as `raw_data`; STRING tensors cannot be external (ExternalData.md summary; onnx.proto3:736-743 for the key list). Netron: offset default 0, length default -1 = to EOF, file `location` relative to model (onnx.js:574-587, 2878-2905). Netron also adds only `location`s as companions (onnx.js:1722-1731, walks all graphs and sparse initializers).
- Packing (upstream proto comments): 4-bit types two per byte, first element in the 4 LSB; 2-bit types four per byte LSB first; 6-bit types four elements in 3 bytes as a contiguous LSB-first bitstream, packed length `ceil(6*n/8)`; for `int32_data` each entry holds 2 (4-bit) / 4 (2-bit) elements, or 1 element for 6-bit (upstream lines 702-723, 725-760). Note Netron packs FLOAT6 `int32_data` bit-wise itself (onnx.js:537-552) and passes INT4/UINT4 `int32_data` through byte-wise (onnx.js:556-562); that differs from the proto text, which says each int32 stores two 4-bit elements: treat int32_data decoding for sub-byte types as an open question (unconfirmed).
- dtype registry input (decision-2). `TensorProto.DataType` values (onnx.proto3 shipped 601-650, upstream 601-668; Netron onnx.js:1430-1459 agrees on all 0..28):

| id | name | bits | notes | current pparse STTYPES | suggested registry mapping (unconfirmed names) |
| --- | --- | --- | --- | --- | --- |
| 0 | UNDEFINED | | | UNK | UNK |
| 1 | FLOAT | 32 | | F32 | F32 |
| 2 | UINT8 | 8 | | U8 | U8 |
| 3 | INT8 | 8 | | I8 | I8 |
| 4 | UINT16 | 16 | | U16 | U16 |
| 5 | INT16 | 16 | | I16 | I16 |
| 6 | INT32 | 32 | | I32 | I32 |
| 7 | INT64 | 64 | | I64 | I64 |
| 8 | STRING | var | `string_data` only, never raw/external | UNK | needs a non-numeric kind |
| 9 | BOOL | 8 | one byte per element | BOOL | BOOL |
| 10 | FLOAT16 | 16 | IEEE half | F16 | F16 |
| 11 | DOUBLE | 64 | | F64 | F64 |
| 12 | UINT32 | 32 | | U32 | U32 |
| 13 | UINT64 | 64 | | U64 | U64 |
| 14 | COMPLEX64 | 64 | two f32, real first | UNK | needs complex |
| 15 | COMPLEX128 | 128 | two f64 | UNK | needs complex |
| 16 | BFLOAT16 | 16 | | BF16 | BF16 |
| 17 | FLOAT8E4M3FN | 8 | nan, no inf | UNK | F8 e4m3fn |
| 18 | FLOAT8E4M3FNUZ | 8 | nan, no inf, no negative zero | UNK | F8 e4m3fnuz |
| 19 | FLOAT8E5M2 | 8 | IEEE-like | UNK | F8 e5m2 |
| 20 | FLOAT8E5M2FNUZ | 8 | | UNK | F8 e5m2fnuz |
| 21 | UINT4 | 4 | packed 2/byte, low nibble first | UNK | U4 |
| 22 | INT4 | 4 | two's complement, range [-8,7] | UNK | I4 |
| 23 | FLOAT4E2M1 | 4 | packed 2/byte | UNK | F4 e2m1 |
| 24 | FLOAT8E8M0 | 8 | MX scale type (IR 12) | UNK | F8 e8m0 |
| 25 | UINT2 | 2 | packed 4/byte (IR 13, upstream only) | absent | U2 |
| 26 | INT2 | 2 | range [-2,1] | absent | I2 |
| 27 | FLOAT6E2M3 | 6 | 4 elems in 3 bytes (IR 14) | absent | F6 e2m3 |
| 28 | FLOAT6E3M2 | 6 | | absent | F6 e3m2 |

  The registry needs: variant float8 flavours (4 distinct), sub-byte widths 2/4/6 with a "packed byte length = ceil(bits*n/8)" rule and an element-order rule (LSB first), complex, string, and an "unknown id" path (protobuf enums are open). Per-tensor `dims` may contain 0 or be empty (scalar); the current view returns `[1]` for missing dims (view/onnx.py:41-47) which conflates a scalar with a 1-element vector.
- Shapes in typed values (graph inputs/outputs): `ValueInfoProto.type.tensor_type.shape.dim[]` with `dim_value` or `dim_param` (symbolic) (proto TypeProto/TensorShapeProto; not yet read by pparse).

## Graph
- Node: `NodeProto` (`input=1, output=2, name=3, op_type=4, attribute=5, doc_string=6, domain=7, overload=8, metadata_props=9`, upstream proto, unconfirmed on bytes; seen on bytes: `op_type` `Conv`, `Sigmoid`, `Mul`, attribute with name `dilations` etc. in yolov5su head). `op_type` is a string; `domain` empty = `ai.onnx`; `opset_import` gives the version per domain; operators outside `ai.onnx` include `ai.onnx.ml`, `com.microsoft` (153 op names in Netron's metadata), `com.microsoft.nchwc`, `com.ms.internal.nhwc` (Netron `onnx-metadata.json`, counted with a script).
- Edges are by tensor NAME (strings), not indices. The graph must be SSA: node output names unique per graph, no shadowing across nested scopes, and a node in a subgraph may read names from enclosing graphs (IR.md). An empty input name denotes an omitted optional input (proto convention, unconfirmed here).
- Graph inputs/outputs: `GraphProto.input/output` (`ValueInfoProto`); an initializer that also appears in `input` is a default value that a caller may override (IR.md; IR>=4 forbids that in nested subgraphs).
- Constants: `GraphProto.initializer`, `Constant` nodes with tensor/sparse attribute, `sparse_initializer`.
- Subgraphs / control flow: attributes of type GRAPH (field `g`) or GRAPHS (field `graphs`) hold GraphProto bodies. In ai.onnx (latest versions in Netron's metadata): `If` has graph attributes `then_branch` and `else_branch`; `Loop` has `body`; `Scan` has `body`; `SequenceMap` has `body`. Other domains (ai.onnx.ml, com.microsoft) may add more: the list above was produced by scanning attributes of type `graph`/`graph[]` in `onnx-metadata.json`. Subgraphs have their own inputs/outputs (for Loop: iteration number, condition, loop-carried values), and read outer-scope names without declaring them (so a Graph view needs a scope chain: subgraph -> parent, edges to outer names must not be treated as graph inputs).
- Functions: `ModelProto.functions` (`FunctionProto`, key = (domain, name, overload) from IR 10); a node whose (domain, op_type) matches a model-local function is a call, the function body is a nested node list with its own `input`/`output`/`attribute` parameters, and attributes with `ref_attr_name` refer to the caller's attribute (proto, IR.md, Netron onnx.js:835-836, 997-1112).
- Training: `TrainingInfoProto` (`training_info`, IR 7+) holds extra graphs (initialization, algorithm) with bindings; rare. Multi-device (`configuration`, `NodeProto.device_configurations`, `ShardingSpecProto`) is IR 11+.
- Suggestions for decision-3: node list per graph with a graph id and parent link; node = (op_type, domain, name, inputs[], outputs[], attrs, subgraph refs by attribute name); keep names as the canonical edge keys with index tables derived per scope; functions as separate graph objects. Existing view flattens all subgraph nodes into one list with one global name->index map (view/onnx.py:122-205), which is workable only because ONNX forbids shadowing.

## Provenance metadata
`ModelProto.producer_name` (2), `producer_version` (3), `domain` (4), `model_version` (5), `doc_string` (6), `metadata_props` (14, string key/value pairs; also on GraphProto, NodeProto, TensorProto, ValueInfoProto from IR 10). Seen: producer `pytorch` `2.9.1` (yolov5su), `onnx-caffe2` with empty version (light sample). yolov5su.onnx's metadata_props sit at the end of the file (`72 3d 0a 0b "description" ...` from offset 36 820 892+4).

## Companion files and dependencies
- `.onnx_data` / `.onnx.data` / any relative path named by `external_data["location"]`. Not currently claimed by the scanner (grep of `lib/identify.py` and `ident/` shows no onnx claim apart from extensions.py), so a companion-file claim by name is needed. The location may be one shared file with many offsets, or one file per tensor; `checksum` is SHA1 of the whole file, so verifying it needs reading the entire file (a coverage/opaque-region consideration for decision-1: the data file regions are `opaque` except for offsets named by tensors; padding between tensor offsets when offsets are page-aligned).
- Models above the 2 GB protobuf limit must use external data (ExternalData.md summary: checker takes a path for models > 2 GB).
- pparse-cont: none needed for `.onnx` (protobuf is `lazy/protobuf`). Text-format protobuf (`.onnx` text, `.pbtxt`) would use TASK-18.2 (protobuf-text). The ONNX *text syntax* (`<ir_version: 8> agraph (...) => (...)`) is a different grammar from protobuf text format (Syntax.md) and is not covered by TASK-18.2.
- `.ort` FlatBuffers: parser `lazy/flatbuffers` exists, so no container task; needs a schema (`ort.fbs`) and its own task (sibling).

## Schemas
Shipped: `src/thirdparty/pparse/data/proto/onnx.proto3`, `onnx-ml.proto3`, `onnx-data.proto3`, `onnx-operators.proto3`, `onnx-operators-ml.proto3`, compiled `onnx.pb` (view uses `relative_path: proto/onnx.pb`, `init_msgtype: .onnx.ModelProto`, view/onnx.py:96-101). Upstream version: IR 12 snapshot, newer upstream is IR 14. Not shipped: ORT `ort.fbs`.

## Inferences
- I1 (local, `yolov5su.onnx`, first 4 KiB, E3 arithmetic check). `08 0a` ir_version=10; `12 07 "pytorch"` producer_name; `1a 05 "2.9.1"` producer_version; `3a 85 af c7 11` at 0x12 = graph, length 36 820 869 (varint decoded with a script), ending at 36 820 892; the remaining 1 627 bytes (36 822 519 - 36 820 892) begin `42 02 10 16` = opset_import {version=22} and then `72 3d 0a 0b "description" 12 2e "Ultralytics YOLOv5s model trained on coco."` = metadata_props entries to EOF. Last 4 KiB (offset 0xe20..0xfff of the tail dump) is inside those metadata_props (class-name dict, args, `channels`, `end2end`). Counter-evidence checked: none; field numbers match the shipped schema. Graph (field 7) precedes opset_import (field 8) in this producer.
- I2 (public, `light_squeezenet.onnx`, first 4 KiB via HTTP Range + last 4 KiB via Range, E3). `08 03` ir_version=3; `12 0b "onnx-caffe2"`; `1a 00`, `22 00`, `28 00`, `32 00` explicit empty producer_version/domain/model_version/doc_string; `3a e2 79` graph length 15 586 starting at offset 26, ending at 15 612; the last 6 bytes `42 04 0a 00 10 09` = opset_import {domain "", version 9}. Total 15 618 bytes = 26 + 15 586 + 6. Counter-evidence: none. Shows explicit zero/empty fields exist, so a probe must not require field 1 followed by field 2 only with non-empty content (consistent with Netron's `buf[3]==0` special case).
- I3 (not verified on bytes). `.ort` identifier `ORTM` at offset 4 is stated by Netron and ORT-tooling issues; no sample was available.

## Open questions / next session
- Refresh `data/proto/onnx.proto3` to IR 14 (dtypes 25-28, Opaque) and regenerate `onnx.pb`; update `OnnxDataType` (also decide the registry names, decision-2).
- Implement external-data resolution and companion claim; check how offsets/length behave when `length` is missing and when one file holds many tensors; test with an HF `onnx-community` model (URL not verified).
- Decide int32_data decoding for sub-byte types (proto text vs Netron's byte-wise pass-through, see Tensors); need a sample with `int32_data` INT4 initializers.
- Verify the suspected bug in `view/onnx.py:128-131` (`g` attribute passed to `_collect_all_nodes` instead of its `node` list) with a sample containing If/Loop/Scan; locate such a sample (upstream `backend/test/data/node` not present on main; generate with `onnx.helper`).
- `.ort` sibling: needs a task (none exists; not created per brief). Needs `ort.fbs` (fetch failed this pass), its Tensor table (Netron: `name, doc_string, dims, data_type, raw_data, string_data, external_data_offset=-1`, onnx-schema.js:202-213), Graph table (initializers, node_args, nodes, node_edges, inputs, outputs, sparse_initializers, runtime_optimizations; onnx-schema.js:305-320), Model table (onnx-schema.js:332-346), `InferenceSession` root with `ort_version`, `model`, `session_state` (deprecated), `kernel_type_str_resolver` (onnx-schema.js:424-436). Note ORT TensorDataType in Netron's schema stops at 20 (FLOAT8E5M2FNUZ, onnx-schema.js:58-80), so int4/fp4 in `.ort` is unconfirmed. Meaning of `external_data_offset` and whether `.ort` can reference an external initializer file unverified.
- ONNX text syntax and JSON forms: decide whether to support; text syntax has its own grammar (not protobuf text).
- Related things named "onnx" but different: `ai.onnx.ml` classical-ML models are the same container (ModelProto, domain `ai.onnx.ml`); ONNX-MLIR / TOSA / IREE not investigated. `.onnx.meta` is Unity metadata (not ONNX).
- Licence of Netron and Ultralytics sample not read.

## Test vectors
- `yolov5su.onnx`: ModelProto fields: ir_version 10 @0x1, producer `pytorch`/`2.9.1`, graph @0x12 (tag) with 5-byte varint length 36 820 869 so payload at 0x17..36 820 892, opset_import {22} then metadata_props to EOF at 36 822 519. Node/initializer counts and coverage not measured.
- `light_squeezenet.onnx`: ir_version 3, producer `onnx-caffe2`, graph payload 26..15 612, opset_import {"" : 9} at 15 612..15 618. Counts not measured.

Priority note: Phase A: status=identified schema=official netron=yes samples=local blockers=none family=Protobuf graph (+ weights inside or beside) effort=M
