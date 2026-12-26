# FORMAT: caffe2

Status: graph   Updated: 2026-12-23
(graph = tensors and operator edges checked against `protoc` on the public SqueezeNet pair; nested graph attributes,
other init operations and quantized variants are open)
Blocked: none at the container level. The binary schema is available, and `lazy/protobuf_text` reads `.pbtxt` and `.prototxt`.
2026-12-18: The previously downloaded scratchpad and upstream schema are no
longer local, and the execution environment cannot resolve external hosts.
The independently published [Caffe2 schema index](https://protodoc.io/snuspl/nimble/caffe2)
corroborates the NetDef/OperatorDef/Argument field layout recorded below. A
bounded schema reconstructed from those field facts is suitable for the NetDef
path; unknown fields must remain visible. Full upstream schema pinning and a
fresh zoo fixture still require obtaining the upstream files.

Update: the upstream PyTorch v2.3.0 schema and BSD license were obtained and
shipped; its SHA-256 matches the recorded `702f9a7c...b8c628`. The complete
public SqueezeNet predict/init pair was downloaded to scratch storage and
matches the hashes below. The view parsed 66 predict operators, 53 init
operators and 52 `GivenTensorFill` tensors with no graph errors. Each tensor's
values matched a `protoc`-generated Python reader of the official schema.

Implementation progress: `view/caffe2.py` reads binary NetDef using the
official `caffe2_netdef.proto` descriptor, or protobuf text through the
schema-free text reader. It joins conventional predict/init siblings, exposes
supported `GivenTensor*` fill values, and produces ordered graph edges that
handle in-place writes. The scanner recognizes and groups the conventional
binary pair. Unrecognized binary fields are exposed as opaque regions.
`tests/unit/test_caffe2_view.py` checks a small hand-encoded pair, protobuf
text, scanner grouping, audit and XML; an additional `protoc --encode` NetDef
was parsed successfully, followed by the public zoo pair described above.
Nested graph attributes, additional naming conventions, other init operations
and quantized variants remain to be verified.
Producer(s): Caffe2 (Facebook/Meta, merged into PyTorch), `caffe2.python.caffe_translator`, `caffe2.python.onnx` backend/`caffe2.python.predictor`, Detectron/Detectron2 `export` tools, `torch.onnx` (caffe2 export mode, historical)   Extensions: `.pb`, `.pbtxt`, `.prototxt`   Backlog: TASK-24

Resolution of the task name: "caffe2" is a family of protobuf messages from one
schema (`caffe2.proto`, package `caffe2`), not a single file type. The common
on-disk artifacts are a pair of serialized `NetDef` messages (`predict_net.pb` +
`init_net.pb`, or text `predict_net.pbtxt`); less common are serialized `PlanDef`,
`TensorProtos`, and `BlobProto` values kept in a key-value DB (minidb/leveldb/lmdb)
by the checkpoint `Save` op. Only the NetDef pair has a Netron reader and public
samples; the others are listed as open questions. Caffe2 ("Caffe" the original is a
different format, task `caffe`, `.caffemodel`) must not be confused with this one.

## Sources
Access date for all web sources: 2026-12-04.

| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| Netron `source/caffe2.js` (local checkout, commit dd82f5d) | RE, validated against real files by Netron | `ModelFactory.match` heuristic for `.pb` (caffe2.js:17-54) and `.pbtxt`/`.prototxt` (:10-16); predict/init pairing by file name (:58-148); NetDef -> graph, init-op -> tensor handling (:203-349, :431-466) | MIT (Lutz Roeder). Netron has a reader: yes |
| Netron `source/caffe2-proto.js` (1751 lines) | RE/generated, equals the upstream proto field-for-field as far as checked | Full message/field/enum table incl. `TensorProto.DataType` (:130), `NetDef` (:1232), `OperatorDef` (:931), `Argument` (:720), `BlobProto` (:1512), `PlanDef` (:1456), `DeviceTypeProto` (:839) | MIT. Bundled schema: yes (JS form, not `.proto`) |
| Netron `source/caffe2-metadata.json` | RE (derived from Caffe2 operator docs, unconfirmed) | 792 operator entries (name, inputs/outputs, attributes) | MIT; useful as an operator catalog, not needed to parse |
| https://raw.githubusercontent.com/pytorch/pytorch/v2.3.0/caffe2/proto/caffe2.proto (identical bytes at v1.13.1, v2.0.0, v2.1.0, v2.2.0, v2.3.0; sha256 702f9a7cbdddcfe540c270cf010df0b68cb3e821ab8f907078ae941939b8c628, 20721 bytes) | official | The schema (proto2): TensorProto, QTensorProto, Argument, DeviceOption, OperatorDef, NetDef, ExecutionStep, PlanDef, BlobProto, DBReaderProto, serialization options | PyTorch repo license: BSD-style (`LICENSE`, "Copyright (c) 2016- Facebook, Inc ..."). The file itself carries no license header. 404 at v2.4.0 and `main`: `caffe2/proto` was removed after v2.3.0 (the `caffe2/` dir on `main` holds only core, perfkernels, serialize, utils) |
| https://github.com/caffe2/models (now redirects to facebookarchive/models; archived 2020-05-05) | official model zoo | Pretrained pairs `init_net.pb` + `predict_net.pb` (+ `value_info.json`, sometimes `predict_net.pbtxt`) for squeezenet, resnet50, mobilenet_v2, densenet121, detectron, inception_v1/v2, vgg19, zfnet512, style_transfer, mask_rcnn_2go, bvlc_* | Apache-2.0. Files are Git LFS objects (raw URL returns a pointer) |
| https://caffe2.ai/docs/tutorial-loading-pre-trained-models.html | official docs | `init_net.pb` / `predict_net.pb` naming, loaded into a `Workspace` with `Predictor` | Does not say binary vs text; docs are thin on format |
| https://caffe2.ai/docs/caffe-migration.html | official docs | Caffe -> Caffe2 via `caffe2.python.caffe_translator deploy.prototxt pretrained.caffemodel` | Produces the NetDef pair |
| Debian `berrynet` script and community gists (search result, not opened) | folklore | Newer squeezenet model-zoo downloads may be named `exec_net.pb` instead of `init_net.pb` | Unconfirmed; affects companion-file discovery |
| PyTorch PRs #126035 "Remove Caffe2 python code", #127511 "Remove more caffe2 files" (search results, not opened) | folklore (titles only) | Caffe2 retirement in 2024 | Unconfirmed detail |

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| No explicit version field in `NetDef`; schema evolves additively (proto2) | Caffe2 as in PyTorch <= 2.3 (last proto: v2.3.0) | Newer optional fields: `OperatorDef.domain`(11), `op_version`(12) (added for ONNX-style op versioning; introduction release unconfirmed); `NetDef.partition_info`(9) with `BackendOptions`; `TensorProto.data_format`(15) with `FMT_BFLOAT16`; `QTensorProto.axis/is_multiparam`(11,12); `TensorProto` fields 12 and 14 reserved (caffe2.proto:101) | squeezenet predict/init (below) |

## Samples
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| squeezenet `predict_net.pb` (fully fetched, scratchpad only: /tmp/claude-1000/s/807194241304/scratchpad/c2dl/sqz/predict_net.pb) | d20be00eb448d3952265620357132916aba8744b027937b56c469b001b46472b | 6175 B | n/a | caffe2/models `squeezenet/` via LFS | Apache-2.0 (repo) | Caffe2 model zoo; `python -m caffe2.python.models.download squeezenet` fetches it |
| squeezenet `init_net.pb` (only first and last 4 KiB fetched with HTTP Range; not stored as a whole) | d8115221de899d081a1a83785bf0dbaeea19463cdf7dbddba662cc7abb4f32dc | 6181001 B | n/a | same | Apache-2.0 (repo) | same |
| other zoo models (resnet50 `predict_net.pbtxt` is 63371 B text; mobilenet_v2; detectron; mask_rcnn_2go) | see LFS pointers | not measured | n/a | https://github.com/caffe2/models | Apache-2.0 | same |

Local samples: none in PKG/tests (searched by name for `*caffe*`, `predict_net*`, `init_net*`, `*.pbtxt`, `*.prototxt`, `*.caffemodel`). Tiny samples can be generated with Caffe2 itself (`core.Net` + `workspace`, `net.Proto().SerializeToString()`) only with a PyTorch <= 2.3 install; not tried.

## Schema and family
- Schema: official, `caffe2.proto` (proto2), BSD-style PyTorch license, shippable: yes in principle (facts/schema; copy the `.proto` into `data/proto/` and build a `.pb` descriptor like `onnx.proto3`/`ge_ir.proto`), but confirm license wording with the user because the upstream file has no header and was deleted upstream. The 20 KB file contains more than needed (Tensor/Net/Plan/Blob parts).
- Netron reader: yes (`source/caffe2.js`, `source/caffe2-proto.js`, `source/caffe2-metadata.json`; registered for `.pb`, `.pbtxt`, `.prototxt` at view.js:7287).
- Family (SKILL §4): "Protobuf graph (+ weights inside or beside)". Existing parser to copy: `lazy/protobuf` driven by a compiled descriptor (ONNX path: `lazy/onnx/meta.py`, `view/onnx.py`, schema `data/proto/onnx.pb`). Note `lazy/protobuf/__init__.py:158` `probe()` is ONNX-specific (name `.onnx` plus a field-1 varint start); a Caffe2 probe must be separate, since NetDef starts with a LEN field.

## Identification
- Magic / signature: none (protobuf). Netron's `.pb` heuristic (caffe2.js:17-54): top-level field numbers all <= 9; wire types all <= 4; field 4 (`num_workers`) varint and fields 1,2,3,5,6,7,8,9 length-delimited; and first byte either `0x0A` (field 1 `name`) with length < 64, printable ASCII name, and the byte right after the name being `0x12` (field 2 `op`), or first byte `0x12` (init_net, no name) (E1 from Netron; both cases checked on the two samples below at E3/E4). Rejects a lone field 2 in `saved_model.pb`.
- Cheap structural checks (<= 4 KiB head, optional tail): the top level is a sequence of tags 1,2,3,4,5,6,7,8,9 whose lengths tile the file exactly; ops (field 2) dominate; tail of `predict_net.pb` is `external_input` (tag `0x3A`) then `external_output` (tag `0x42`) strings; `init_net.pb` ends with the last op (no trailing fields).
- Text form (`.pbtxt`/`.prototxt`): Netron requires a top-level `op` tag and absence of `op.attr`, `op.graph_op_name`, `op.endpoint` (caffe2.js:10-16, to avoid TF/other pbtxt). Unconfirmed on real files here.
- Distinguish from: TensorFlow `GraphDef`/`saved_model.pb` (see the explicit exclusion at caffe2.js:23-24), ONNX `ModelProto` (field 1 varint `ir_version`, first byte `0x08`), Caffe `.caffemodel`/`NetParameter` (different schema, name `.caffemodel`; discriminating bytes not checked here: unconfirmed), PyTorch `.pt` (zip), `caffe2.TensorProtos`/`PlanDef` (unconfirmed shapes). Ambiguous `.pb` ordering vs other protobuf-based formats in `ident/extensions.py` (line 149 CoreML, 590 ONNX, 751 TensorFlow, 832 UFF/TensorRT) is an open question.
- Probe design (proposal): Rank.STRUCTURE for `.pb` (extension alone is weak since `.pb` is shared by 4+ formats); weak signals: name contains `predict_net`/`init_net`/`exec_net`, first byte `0x0A 0x..` + printable name + `0x12`, or `0x12` with an `OperatorDef`-shaped payload (`0x0A`/`0x12` string fields inside field 2), and a sibling file of the pair existing.

## File map
Typical `predict_net.pb` (confirmed on the squeezenet sample, E4: lengths tile all 6175 bytes with no gap):

| Offset | Length | Name | Type/Encoding | Evidence | Parsed? |
| --- | --- | --- | --- | --- | --- |
| 0 | 2 | `NetDef.name` (field 1, empty string `0A 00`) | string | E4 | n/a (not parsed) |
| 2 | variable | 66 x `NetDef.op` (field 2, `OperatorDef`) | LEN messages | E4 | n/a |
| after ops | variable | 53 x `NetDef.external_input` (field 7) | strings | E4 | n/a |
| tail | variable | 1 x `NetDef.external_output` (field 8) = `softmaxout` | string | E4 | n/a |

Typical `init_net.pb`: head and tail 4 KiB only (squeezenet, 6181001 B): a flat sequence of ops (field 2, no NetDef name; starts `12 F8 43`), each a fill op writing one blob; the last op in the file is a `ConstantFill` named `data`. Interior is unseen: unconfirmed.

## Structures
All from `caffe2.proto` v2.3.0 (field numbers); unconfirmed on bytes except where noted.

- `NetDef`: name=1 (string), op=2 (repeated OperatorDef), type=3 (string, executor type), num_workers=4 (int32), device_option=5, arg=6 (repeated Argument), external_input=7, external_output=8 (repeated string), partition_info=9. Confirmed present on sample: 1,2,7,8.
- `OperatorDef`: input=1, output=2 (repeated string, blob names), name=3, type=4 (op type string, e.g. `Conv`, `GivenTensorFill`), arg=5, device_option=6, engine=7, control_input=8, is_gradient_op=9, debug_info=10, domain=11, op_version=12. Confirmed on sample: 1,2,4,5 (`Conv`, `Relu`, `Concat`, `MaxPool`, `Dropout`, `AveragePool`, `Softmax` counts 26/26/8/3/1/1/1) and in init_net head (2,3,4,5).
- `Argument`: name=1, f=2 (float), i=3 (int64), s=4 (bytes), t=10 (TensorProto), n=8 (NetDef), floats=5, ints=6, strings=7, tensors=11, nets=9 (repeated NetDef), qtensors=12. All repeated numeric fields are NOT packed (no `[packed=true]` in proto): in the init_net head each float is written as its own tag `0x2D` + 4 bytes little-endian (5-byte stride) and each int as `0x30` + varint (E3: first op arg `values` length `0xC8 0x43` = 8648 = 1728 floats x 5 + 8 for the name field, matching `shape` ints 64,3,3,3).
- `TensorProto`: dims=1 (int64), data_type=2 (enum, default FLOAT), float_data=3, int32_data=4, byte_data=5, string_data=6, double_data=9, int64_data=10 (the numeric ones packed), raw_data=13, name=7, device_detail=8, segment=11 (begin=1, end=2), data_format=15 (0=FMT_PROTOBUF, 1=FMT_BFLOAT16).
- `QTensorProto`: dims=1, precision=2, scale=3, bias=4, is_signed=5, data=6 (packed int32), name=7, data_type=8, scales=9, biases=10, axis=11, is_multiparam=12.
- `BlobProto`: name=1, type=2, tensor=3, content=4 (serialized non-tensor blob), qtensor=5, content_num_chunks=6, content_chunk_id=7 (checkpoint DB values).
- `PlanDef`: name=1, network=2 (NetDef), execution_step=3; `ExecutionStep` has substeps, network names, loop control (training/driver plans).
- `DeviceOption.device_type`: 0 CPU, 1 CUDA, 2 MKLDNN, 3 OPENGL, 4 OPENCL, 5 IDEEP, 6 HIP, 7 FPGA, 8 MAIA, 9 XLA, 10 MPS (caffe2-proto.js:839).

## Tensors
- Where metadata lives: Caffe2 has no separate tensor table. In a predict/init pair, weights are the output blobs of fill ops in `init_net` (op output name = blob name), and the predict net lists weights as `external_input`. Netron (caffe2.js:217-231) maps fill op type to dtype: `GivenTensorFill` float32, `GivenTensorDoubleFill` float64, `GivenTensorBoolFill` boolean, `GivenTensorByteStringToUInt8Fill` uint8, `GivenTensorInt16Fill`/`GivenTensorSInt16Fill` int16, `GivenTensorIntFill` int32, `GivenTensorInt64Fill` int64, `GivenTensorStringFill` string, `Int8GivenIntTensorFill` int32, `Int8GivenTensorFill` int8, `XavierFill`/`ConstantFill` unknown dtype (no data). Shape = arg `shape` `ints`; data = arg `values` (`floats`/`ints`/`s`); quantization = args `Y_scale`, `Y_zero_point` (caffe2.js:431-460). Netron throws on any other init op type (e.g. `Int8Quantize`-style or `Load` ops are not handled; unconfirmed list).
- Where data lives: inside the same file, in non-packed repeated fields: float arg `values` is a run of `2D xx xx xx xx` records, so an `F32` tensor is a strided region (stride 5 bytes, 4 data bytes) rather than a contiguous byte range. Offset+length of the whole run is computable (`Argument.floats` entries are consecutive), but numpy view needs stride 5 on a uint8 buffer, or a copy. Int8 data may be in `s` (bytes, contiguous). `TensorProto.raw_data`/`byte_data` (contiguous, little-endian) occur in `TensorProto` messages (checkpoints, `Argument.t`). Base of offsets: file start (or extraction start).
- dtype mapping (to be matched to the decision-2 registry names; `TensorProto.DataType`, caffe2-proto.js:130): 1 FLOAT -> F32, 2 INT32 -> I32, 3 BYTE -> U8 ("restored as uint8" per proto comment), 4 STRING -> (no numeric dtype), 5 BOOL -> BOOL, 6 UINT8 -> U8, 7 INT8 -> I8, 8 UINT16 -> U16, 9 INT16 -> I16, 10 INT64 -> I64, 12 FLOAT16 -> F16 (stored as uint16 bits inside `int32_data`), 13 DOUBLE -> F64, 14 ZERO_COLLISION_HASH, 15 REBATCHING_BUFFER (non-numeric); `data_format=1` means BF16 in `raw_data`. Quantized: `QTensorProto` uses `precision` bits with `scale`/`bias` (or `scales`/`biases` per axis), data as packed int32 (so sub-byte packing is by value, not bit-packed in the file; unconfirmed).
- Packed/quantized byte length: `float_data` packed = 4 x count bytes; non-packed `Argument.floats` = 5 x count bytes; `int32_data` varint-encoded (variable length, cannot be computed from count).

## Graph
- Node record = `OperatorDef`; op type = `type` string (no numeric id table; names come from the registered C++ operator, catalog in `caffe2-metadata.json`, 792 entries). Attributes = `arg` list (`Argument` with typed value fields; `n`/`nets` carry nested `NetDef` subgraphs, handled as `graph`/`graph[]` attribute values, caffe2.js:368-373; which ops use them is unconfirmed).
- Edges are by name: `OperatorDef.input`/`output` are blob names; blobs may be re-assigned (in-place ops like `Relu` writing its input); Netron disambiguates with a scope counter (caffe2.js:250-262), so an edge model must be SSA-ified by position. Ops have a positional `input` list (no names); input/output role names come from the metadata JSON.
- Graph inputs/outputs: `NetDef.external_input` (includes the weight blobs, so real inputs are those not produced by init_net) and `external_output`.
- Constants/initializers: produced by ops in `init_net`, not stored on the graph itself; the pair must be joined by blob name.
- Subgraphs: nested NetDefs inside `Argument.n`/`nets`; the file can also be a `PlanDef` with several networks (unconfirmed).

## Provenance metadata
`NetDef.name`, `NetDef.type` (executor), `OperatorDef.debug_info`, `OperatorDef.domain`/`op_version`, `DeviceOption` (device_type, node_name, extra_info) and `value_info.json` (zoo sidecar: `{"data": [1, [1, 3, 227, 227]]}` = dtype enum + shape of inputs; sample content from the raw GitHub file). No producer/version string in the sample's predict_net (only fields 1,2,7,8 present).

## Companion files and dependencies
- `predict_net.pb` + `init_net.pb` pair: Netron joins them by file name (caffe2.js:58-148): `init_net` <-> `predict_net` substitution, `<base>_init.pb` <-> `<base>.pb`, `.pbtxt` predict with `.pb` init; extensions tried `pb`, `pbtxt`. Newer zoo downloads may name the init file `exec_net.pb` (folklore, unconfirmed). Either file alone is accepted by Netron (init-only has no graph, predict-only has no weights). `value_info.json` is an optional sidecar. In pparse the scanner `Claim` mechanism (`lib/identify.py`) is the place for pair claiming.
- Text format: `lazy/protobuf_text` reads the fields of `.pbtxt` and `.prototxt` NetDef messages for the Caffe2 reader.
- Containers/embedded: none for binary `.pb`; checkpoint DBs (minidb/leveldb/lmdb) holding serialized `BlobProto` values are out of scope here (no pparse parser, no sample; open question).

## Schemas
None shipped yet. Candidate: copy `caffe2.proto` v2.3.0 (sha256 above) into `src/thirdparty/pparse/data/proto/` and build a descriptor `.pb` like `ge_ir.pb`/`onnx.pb`; the proto uses `required` and `[default=...]`, `[packed=true]` fields (proto2), which the current protobuf parser's descriptor handling must accept (not checked).

## Inferences
Fingerprint check (2026-12-04), public squeezenet pair from caffe2/models:
- `predict_net.pb` (6175 B, fully read): hand-written wire walker (scratchpad, throw-away) decodes the whole file as NetDef: tags {1:1, 2:66, 7:53, 8:1}, every length-delimited field fits, spans tile the file exactly. Evidence E4 (self-describing framing tiles the file); field numbers/types agree with `caffe2.proto` for the fields walked, but only a subset was decoded, so not claimed as E5. Bytes: starts `0A 00 12 46`, ends `42 0A "softmaxout"`. Matches Netron's `0x0A`/size<64/`0x12` rule (an empty name satisfies the printable check vacuously).
- `init_net.pb` (first and last 4 KiB via HTTP Range only): starts `12 F8 43` (field 2, length 8696) -> first op `GivenTensorFill`, output `conv1_w`, args `shape` ints 64,3,3,3 and `values` floats; arithmetic E3: 1728 floats x 5 bytes + 8 = 8648 = the `values` arg length, 8696 = op length. Non-packed repeated floats/ints confirmed (E3). Final op is `ConstantFill` named `data`, file ends right after it (E1: only the tail window).
- Negative finding: `predict_net.pb` has no `NetDef.type`, `device_option`, `arg`, or `partition_info` fields; `init_net.pb` has no `NetDef.name` (top-level starts at field 2).

## Open questions / next session
- Interior of `init_net.pb`: full download is 6.18 MB (over the pass limit); verify all fill-op kinds present in zoo models (`Int8GivenTensorFill`, quantized models `mobilenet_v2_quantized`/`resnet50_quantized`, `detectron`), and confirm `TensorProto` use in `Argument.t`/`tensors`.
- Decide how pparse represents non-packed `Argument.floats` as a tensor (strided region vs a new "repeated-scalar run" kind): relevant to decision-1/2.
- Real-file check of `.pbtxt` samples (resnet50 `predict_net.pbtxt`, 63371 B, mobilenet_v2) against Netron's text rule.
- `.pb` disambiguation vs TF `GraphDef`, Caffe, CoreML/UFF in the same extension; check Netron `caffe.js`/`tensorflow.js` match order.
- Checkpoint artifacts (`BlobProto` in minidb/leveldb/lmdb DBs, `TensorProtos`, `PlanDef`): format and whether worth supporting; Detectron pickles (`.pkl`) belong to the pickle parser.
- Does the current `lazy/protobuf` descriptor loader handle proto2 `required`/`default`/unpacked repeated numeric fields, and is `caffe2.proto` licensing acceptable to ship (upstream file removed after v2.3.0)?
- Whether to read `init_net`+`predict_net` as one logical model (view-level join by blob name).

## Test vectors
- squeezenet `predict_net.pb` (6175 B, sha256 d20be00e...472b): top-level tags {1:1, 2:66, 7:53, 8:1}; 66 ops (Conv 26, Relu 26, Concat 8, MaxPool 3, Dropout 1, AveragePool 1, Softmax 1); 53 external_input, external_output `softmaxout`; 0 opaque bytes (E4 tiling). Coverage target: 100% via schema.
- squeezenet `init_net.pb` (6181001 B, sha256 d8115221...32dc): first op at offset 0, `12 F8 43`, length 8696, `GivenTensorFill`, blob `conv1_w`, shape (64,3,3,3); final op `ConstantFill` blob `data`, ends at EOF. Op count not measured.
