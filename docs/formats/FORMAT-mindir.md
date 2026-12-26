# FORMAT: mindir

Status: graph   Updated: 2026-12-22
(researched = from sources only, nothing confirmed on bytes; no sample was read)
Blocked: none for plain files (encrypted MindIR variants exist in MindSpore but were not researched, see Open questions)
Producer(s): MindSpore `mindspore.export(..., file_format="MINDIR")` (older: `export` / `save_mindir`), MindSpore Lite `converter_lite --saveType MINDIR`        Extensions: `.mindir`        Backlog: TASK-92

Resolution: MindIR is **MindSpore's protobuf IR** (`mind_ir.ModelProto`, proto2). It is not the FlatBuffers
`.ms` model of MindSpore Lite (FORMAT-mslite.md, TASK-48); `ident/extensions.py` has no `mindir` entry and its
`mslite` entry mentions "`.ms` / `.mindir`" (l.480), which conflates them. Found missing by the Netron gap
list (TASK-81, FORMAT-MISSING.md).

Priority note: Phase A: status=researched schema=official netron=yes samples=none blockers=none family=protobuf effort=S

## Sources
| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| https://raw.githubusercontent.com/mindspore-ai/mindspore/master/mindspore/core/proto/mind_ir.proto (accessed 2026-12-09; 6625 bytes, sha256 c334e8c2f6a1...) | official | the whole schema: `Version`, `AttributeProto`, `FunctorProto`, `ValueInfoProto`, `NodeProto`, `ModelProto`, `PreprocessorProto`, `GraphProto`, `TensorProto`, `MapTensorProto`, `ParallelProto`, `LayoutProto`, `PrimitiveProto` | `syntax = "proto2"`, `package mind_ir`. The file has no license header; the repository is Apache-2.0 per FORMAT-mslite.md (not re-checked here) |
| Netron `source/mindir.js` (288 lines), `source/mindir-proto.js` (1465 lines), `source/mindir-metadata.json` (local checkout 280e6cc7, 2026-12-08, accessed 2026-12-09) | RE (third-party reader) | detection (`mindir.js:6-16`: extension `.mindir` and `context.tags('pb').size > 0`, so no magic and no structural check beyond "parses as protobuf tags"), decode as `mind_ir.ModelProto` (l.18-31), graph/tensor/node construction (l.56-202), TensorProto dtype table (l.236-256) | MIT. Registered `['.mindir']` at `view.js:7314` |
| FORMAT-mslite.md (this repo) | internal | MindIR vs `.ms` split, `converter_lite --saveType MINDIR\|MINDIR_LITE`, `--fmk MINDIR` as converter input | |

Netron reader: yes (`source/mindir.js`).

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| `Version` enum: `IR_VERSION_START = 0`, `IR_VERSION = 1`, `IR_VERSION_WITH_PRIM_FUNCTION = 2` (`mind_ir.proto` l.4-8) | not mapped to MindSpore releases | not diffed | none |

`ModelProto` carries three version-like fields: `ir_version` (string, 1), `model_version` (string, 5; Netron shows it as `MindIR vX`) and `mind_ir_version` (int64, 13). Which MindSpore release writes which values is unknown. The MindSpore Lite converter page says MindIR written by MindSpore <= 1.1.1 needs a matching-version converter (FORMAT-mslite.md), so old files differ from the master schema in ways not yet known.

## Samples
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| none local (`find tests -iname "*.mindir"` empty in FORMAT-mslite.md's pass; not re-run) | | | | | | |

No public sample was located in this pass. Generate a tiny one with a CPU build of MindSpore (`mindspore.export(net, x, file_name="tiny", file_format="MINDIR")`, needs one `nn.Dense` network; API not checked against the installed version) or write a `ModelProto` text-format message and encode it with `protoc --encode` (the schema is shippable).

## Schema and family
- Schema: official, proto2 `.proto`. Shippable under `src/thirdparty/pparse/data/proto/mindir/mind_ir.proto` once the license of the file is confirmed (the repo is Apache-2.0; the file has no header of its own). Build the `.pb` descriptor with `protoc --descriptor_set_out` like the existing schemas (`data/proto/README` pattern: `onnx.pb`, `om.pb`).
- Netron reader: yes.
- Family (§4): protobuf graph, weights inside or beside. Parser to copy: `lazy/protobuf` with ONNX options (`configure_pparser(init_msgtype=".mind_ir.ModelProto", ...)`).

## Identification
- Magic / signature: none known. No file identifier in the schema.
- Cheap structural checks (<=4 KiB head): first tag byte is a field-1..14 tag of `ModelProto` (`0x0a` = `ir_version`, wire type 2, is the natural first byte; unconfirmed), strings are printable (`ir_version`/`producer_name` such as "MindSpore"), lengths fit. Netron's only test is that the whole file yields protobuf tags.
- Distinguish from: MindSpore Lite `.ms` (FlatBuffers: u32 root offset, `MSL2` at 4), ONNX `.onnx` (protobuf too; field 1 is `ir_version` int64 varint, tag `0x08`, while MindIR's field 1 is a *string*, tag `0x0a`: a real discriminator if confirmed), MindSpore checkpoint `.ckpt` (protobuf, a different schema, not researched).
- Probe design: Rank.MAGIC (extension `.mindir` plus first tag `0x0a` and a plausible `ir_version`/`producer_name` string); weak signal: producer string contains `MindSpore`.

## File map
Source-stated only: one protobuf `ModelProto` message filling the file. Large tensors are either inline (`TensorProto.raw_data`) or external (`ExternalDataProto`, see Companion files). No framing, header or trailer is known.

## Structures
Field numbers from `mind_ir.proto` (unconfirmed on bytes):

| Message | Fields |
| --- | --- |
| `ModelProto` (l.108) | 1 ir_version:string, 2 producer_name, 3 producer_version, 4 domain, 5 model_version:string, 6 doc_string, 7 graph:GraphProto, 8 functions:[GraphProto], 9 preprocessor, 10 little_endian:bool, 11 parallel, 12 primitives:[PrimitiveProto], 13 mind_ir_version:int64, 14 user_info:map<string,string> |
| `GraphProto` (l.141) | node:[NodeProto], parameter:[TensorProto], input/output:[ValueInfoProto] plus name and others (exact numbers not copied in this pass) |
| `NodeProto` (l.96) | 1 input:[string], 2 output:[string], 3 name, 4 op_type, 5 attribute:[AttributeProto], 6 doc_string, 7 domain, 8 node_attr, 9 primal_attr |
| `TensorProto` (l.155) | 1 dims:[int64], 2 data_type:int32, 3 float_data, 4 int32_data, 5 string_data, 6 int64_data, 7 name, 8 doc_string, 9 raw_data:bytes, 10 double_data, 11 uint64_data, 12 external_data:ExternalDataProto, 13 ref_key, 14 min_dims, 15 max_dims, 16 compression_type, 17 quant_params |
| `AttributeProto` (l.10) | name, f, i, d, s, t, ... `type:AttributeType` (40 values, `UNDEFINED`..`SCALAR`: tuple, list, dict, tensor, graph, closures, monads, COO/CSR/row tensors) |
| `PrimitiveProto` (l.243) | operator definition referenced from `NodeProto.op_type` (Netron resolves `op_type` against `primitives` by name, `mindir.js:122-130`, and reads `input_names`/`output_names` attributes) |

## Tensors
- Metadata: `GraphProto.parameter` (TensorProto without or with data), constants as `Constant` nodes whose first attribute holds a `TensorProto` (`mindir.js:100-111`).
- Data: `TensorProto.raw_data` (field 9), or typed repeated fields (3-6, 10, 11), or an `ExternalDataProto` (`location` string "POSIX filesystem path relative to the directory where the MindIR model was stored", `offset`, `length`; `mind_ir.proto` l.187-193).
- dtype (`TensorProto.DataType`, l.156-177) to registry names (decision-2): FLOAT 1=F32, UINT8 2, INT8 3, UINT16 4, INT16 5, INT32 6, INT64 7, STRING 8, BOOL 9, FLOAT16 10=F16, DOUBLE 11=F64, UINT32 12, UINT64 13, COMPLEX64 14, COMPLEX128 15, BFLOAT16 16=BF16, FLOAT64 17=F64, QINT4X2 18 (two int4 per byte; packing order unknown). Netron's table (`mindir.js:236-256`) agrees with the schema.
- Compression: `CompressionType` NO_COMPRESSION, INDEXING, SPARSE, FSE, BIT_PACKING, FSE_INT, FSE_INFER (l.178-186): the same names as `WeightQuantCompressType` in the MSLite schema; packed byte layouts are not documented.
- Dynamic shapes: `min_dims`/`max_dims`.

## Graph
- Node: `NodeProto.op_type` (string; Netron strips a leading `REF::` and a trailing `:<n>`), attributes via the node's `PrimitiveProto` (looked up by `op_type`) and `node_attr`/`primal_attr`.
- Edges: by tensor **name** (`input`/`output` string lists); graph `input`/`output` as `ValueInfoProto` names; parameters are graph inputs that carry data.
- Subgraphs: `ModelProto.functions` (all graphs besides the main one); closures and graph references through `AttributeProto` types GRAPH, FUNCGRAPHCLOSURE, PARTIALCLOSURE.
- Control flow and monads (UMONAD, IOMONAD) are attribute types, not special nodes.

## Provenance metadata
`ir_version`, `producer_name`, `producer_version`, `model_version`, `mind_ir_version`, `domain`, `doc_string`, `user_info` map, `little_endian` (byte order for `raw_data` on the loading device: affects tensor decoding).

## Companion files and dependencies
- External tensor data via `ExternalDataProto.location` (relative to the `.mindir` directory); the exact companion naming is not known (MindSpore is said to split weights into a `<name>_variables` directory for large models; **not verified**, no source read).
- Containers: none; protobuf parser exists (`lazy/protobuf`). No `pparse-cont:` task created.
- `PreprocessorProto` carries a data graph from MindData (preprocessing), not model data.

## Schemas
Not shipped in this pass. Proposed: `data/proto/mindir/mind_ir.proto` (master, 6625 bytes) plus derived `mind_ir.pb`.

## Inferences
| Claim | Evidence | Counter-evidence checked |
| --- | --- | --- |
| MindIR is protobuf with root `mind_ir.ModelProto`. | E5-from-source only: official `.proto` and Netron's decode both agree; not run on a sample. | none (no sample) |
| `.pb` field 1 is a string in MindIR but an int64 in ONNX, which gives a first-byte discriminator (`0x0a` vs `0x08`). | E1: from the two schemas only. | not checked on a file |

## Open questions / next session
- Get or build a sample; confirm first bytes, the `ir_version` values and which fields real exporters fill.
- Encrypted MindIR (MindSpore has an encryption option for exported MindIR; wrapper layout, magic and key handling not researched): record as `encrypted`/opaque if a magic exists.
- Where does a large model put its weights (inline `raw_data` vs `external_data`), what is the companion path rule?
- `.mindir` written by MindSpore <= 1.1.1 vs master schema: differences.
- `GraphProto` and `PrimitiveProto` field numbers (copy them from the `.proto` into the Structures table when Phase B starts).
- Packed layouts for `CompressionType` and `QINT4X2`.
- Does `ModelProto` order tensors before nodes (affects how early a probe can see tensor data)?

## Test vectors
None (no sample).

## Implementation (2026-12-22)

Code: `data/proto/mind_ir.{proto,pb}` (MindSpore master), probe and `MINDIR_OPTIONS` in `lazy/protobuf`,
`view/mindir.py`; CLI `pparse mindir view`. The `.proto` has no license header (repository is Apache-2.0).

Confirmed on two public Netron models (mnist: MindSpore 2.2.10; mobilenetv2: 1.1.0), not committed
(`MINDIR_SAMPLE_DIR`):
- First bytes `0a 05 "0.1.x" 12 09 "MindSpore"`; this is the probe (ONNX has an integer field 1).
- No unknown fields; all 270 tensors are inline `raw_data` with `elements x width` bytes.
- **Attributes are on the nodes**, not only in `primitives`. Tuples and lists repeat `ints`/`strings` while `type`
  names the element type; node output shapes are an unnamed `tensors` attribute with `ref_attr_name: "shape:..."`.
- Op types are written `REF::<Name>:<n>` in some exports.

External data is read only from a relative path below the model's directory (synthetic fixture only: no public
sample uses it). Not done: encrypted MindIR (not identified), packed layouts for `compression_type`/`QINT4X2`.
