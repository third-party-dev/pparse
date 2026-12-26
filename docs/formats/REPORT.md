# Phase A breadth pass: report (COMPLETE: TASK-19..72 and 74..80, 61 formats)

Snapshot date: 2026-12-04 (final, all formats done). Not committed. Source of truth per format is its `FORMAT-<name>.md` and the
`Phase A:` note on its Backlog task; this file only collects the cross-format view so it survives a lost session.

## Progress

| Wave | Tasks | Formats | State |
| --- | --- | --- | --- |
| 1 | 19-26 | acuity, armnn, barracuda, bigdl, caffe, caffe2, cambricon, catboost | done, reviewed |
| 2 | 27-34 | circle, cntk, coreml, darknet, dl4j, dlc, dot, espresso | done, reviewed |
| 3 | 35-42 | executorch, flax, flux, hailo, hickle, kann, keras, kmodel | done, reviewed |
| 4 | 43-50 | lightgbm, mediapipe, megengine, mlir, mlnet, mslite, mxnet, ncnn | done, reviewed |
| 5 | 51-58 | nnabla, nnc, nnef, numpy, onednn, openvino, paddle, qnn | done, reviewed |
| 6 | 59-66 | rknn (Opus), sentencepiece, tengine, tensorrt (Opus), tf, tnn, torch, transformers | done, reviewed |
| 7 | 67-72, 74, 75 | tvm, uff, vnnmodel (Opus), weka, xgboost, xmodel (Opus), om (Opus), gguf | done, reviewed (run one format at a time after wave 6, at the user's request) |
| 8 | 76-80 | onnx, tflite, mnn, safetensors, pytorch | done, reviewed (run one at a time, same change) |

Tasks I created for formats that had none: TASK-74 om, 75 gguf, 76 onnx, 77 tflite, 78 mnn, 79 safetensors, 80 pytorch.
om, gguf, onnx, tflite, mnn, safetensors and pytorch already have pparse parsers (`lazy/<name>`, `docs/notes`).

The pass is complete. Nothing is committed. The shared subagent brief was `/tmp/claude-1000/s/807194241304/scratchpad/BRIEF.md` (scratchpad, may be cleared).
Backlog writes went through `flock` on `/tmp/claude-1000/s/807194241304/scratchpad/backlog.lock`, run from `/opt/ityssd/planning`.
Wave 4 lesson: a usage-limit cutoff lost every unwritten doc, so agents now write the FORMAT doc draft early.

## Per-format Phase A lines (all formats; rows 74-80 are at the end)

Columns: Task, Format, Status, Schema, Netron, Samples, Blockers, Family, Effort.
`none(...)` family = no catalog row fits.

| Task | Format | Status | Schema | Netron | Samples | Blockers | Family | Effort |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 19 | acuity | identified | none | yes | public | toolchain:acuity-toolkit (.data weights, .quantize only) | JSON claimed by key signature on lazy/json (no catalog row) | M |
| 20 | armnn | researched | official | yes | none | none | FlatBuffers | S |
| 21 | barracuda | identified | none | yes | public | none | magic+header (int64 version) + layer/tensor table + raw weights (copy lazy/gguf) | S |
| 22 | bigdl | identified | official | yes | public | none | Protobuf graph (lazy/protobuf, ONNX) | S |
| 23 | caffe | identified | official | yes | public | none | Protobuf graph (+ weights inside or beside) | S |
| 24 | caffe2 | identified | official | yes | public | container:protobuf-text (.pbtxt only) | Protobuf graph (+ weights inside or beside) | M |
| 25 | cambricon | identified | none | no | public | toolchain:cambricon-neuware-cnrt | Partitioned proprietary container | L |
| 26 | catboost | identified | official | yes | public | none | FlatBuffers | S |
| 27 | circle | researched | official | yes | none | none | FlatBuffers | S |
| 28 | cntk | researched | official | yes | none | none | Protobuf graph (+ weights inside or beside) | M |
| 29 | coreml | identified | official | yes | public | none | Protobuf graph (+ weights inside or beside) | M |
| 30 | darknet | identified | none | yes | public | none | Companion-file sets | M |
| 31 | dl4j | identified | none | yes | public | none | Zip of pickles + `data/<n>` blobs (poor fit, see TASK-31 correction note) | M |
| 32 | dlc | identified | unofficial | yes | public | none | FlatBuffers | M |
| 33 | dot | researched | none | yes | local | none | none(text graph description language) | S |
| 34 | espresso | identified | none | yes | public | none | Companion-file sets | M |
| 35 | executorch | identified | official | yes | public | none | FlatBuffers | M |
| 36 | flax | identified | none | yes | public | container:msgpack | none(msgpack tagged-value stream) | M |
| 37 | flux | identified | none | yes | public | container:BSON | none(BSON document tree with Julia type tags) | M |
| 38 | hailo | identified | official | yes | public | toolchain:hailo-dfc (HAR samples) | none(HEF hdr+protobuf+blob; HAR tar of JSON+npz) | M |
| 39 | hickle | identified | none | yes | public | container:HDF5 | none(HDF5 container + Python object convention) | S |
| 40 | kann | identified | official | yes | public | none | FlatBuffers | S |
| 41 | keras | identified | none | yes | public | container:HDF5 | none(HDF5 container; .keras = zip of JSON + HDF5 member) | M |
| 42 | kmodel | identified | none | yes | public | none | Partitioned proprietary container | M |
| 43 | lightgbm | identified | none | yes | public | none | none(plain-text key=value tree ensemble) | S |
| 44 | mediapipe | identified | official | yes | public | container:protobuf-text | none(stored zip bundle of tflite + protobuf) | M |
| 45 | megengine | identified | official | yes | public | none | FlatBuffers | M |
| 46 | mlir | researched | none | yes | public | none | none(TLV-sectioned IR bytecode; text form is a language) | M |
| 47 | mlnet | identified | none | yes | public | none | none(zip of per-transformer folders, .NET BinaryWriter streams) | M |
| 48 | mslite | identified | official | yes | public | none | FlatBuffers | S |
| 49 | mxnet | identified | none | yes | public | none | none(sequential binary NDArray list + JSON graph companion) | M |
| 50 | ncnn | identified | none | yes | public | none | Companion-file sets | M |
| 51 | nnabla | identified | official | yes | public | container:HDF5,protobuf-text | Protobuf graph (+ weights inside or beside) | M |
| 52 | nnc | identified | none | yes | public | toolchain:deepcabac+proprietary-ncp | none(.nnc collision: ENNC FlatBuffers vs MPEG NNR units) | L |
| 53 | nnef | identified | official | yes | public | none | Companion-file sets | M |
| 54 | numpy | identified | official | yes | public | none | none(tiny header + raw data; zip of those; pickle payload) | S |
| 55 | onednn | identified | none | yes | public | none | none(plain JSON graph document, no weights) | S |
| 56 | openvino | identified | none | yes | public | none | Companion-file sets | M |
| 57 | paddle | identified | official | yes | public | none | Protobuf graph (+ weights inside or beside) | M |
| 58 | qnn | identified | none | yes | public | undocumented:context-binary | Companion-file sets | M |
| 59 | rknn | identified | unofficial | yes | public | encrypted | none(header + FlatBuffers + JSON trailer) | M |
| 60 | sentencepiece | identified | official | yes | public | none | none(protobuf tokenizer artifact, no tensors/graph) | S |
| 61 | tengine | researched | unofficial | yes | none | none | none(offset-linked proprietary tables) | M |
| 62 | tensorrt | identified | none | yes | public | undocumented-body, device-locked, toolchain:tensorrt+nvidia-gpu | none(magic+size header, opaque proprietary body) | L |
| 63 | tf | identified | official | yes | public | container:protobuf-text, container:tf-table, container:tfrecord, codec:snappy | Protobuf graph (+ weights inside or beside) | M |
| 64 | tnn | identified | none | yes | public | none | Companion-file sets | M |
| 65 | torch | identified | none | yes | public | none | none(Lua-object stream: tagged values, back-references, nn module tree) | M |
| 66 | transformers | identified | none | yes | public | none | Companion-file sets | S |
| 67 | tvm | researched | none | yes | none | container:ELF | none(sequential binary NDArray list + JSON graph companion; compiled module in native library) | M |
| 68 | uff | identified | unofficial | yes | public | none | Protobuf graph (+ weights inside or beside) | S |
| 69 | vnnmodel | identified | none | no | public | toolchain:joyy-vnn-sdk (closed, no spec) | none(custom u64-length-prefixed KV binary) | L |
| 70 | weka | researched | official | yes | none | container:Java serialization | none(Java object serialization stream) | M |
| 71 | xgboost | identified | none | yes | public | container:ubjson | none(JSON/UBJSON document with typed-array tree ensemble) | M |
| 72 | xmodel | identified | official | yes | public | none | Protobuf graph (+ weights inside or beside) | S |
| 80 | pytorch | researched | none | yes | local | none | Zip of pickles + `data/<n>` blobs | M |
| 79 | safetensors | identified | none | yes | local | none | Length-prefixed JSON header + raw data | S |
| 78 | mnn | identified | official | yes | local | none | FlatBuffers | S |
| 77 | tflite | identified | official | yes | local | none | FlatBuffers | S |
| 76 | onnx | identified | official | yes | local | none | Protobuf graph (+ weights inside or beside) | M |
| 75 | gguf | identified | none | yes | public | none | Magic + KV metadata + tensor-info table + aligned data | M |
| 74 | om | researched | official | yes | none | none (clear-text); `is_encrypt` variants would be encrypted | Partitioned proprietary container | M |

Weak `identified` entries (evidence thinner than the status suggests):
- nnc: one 656-byte synthetic third-party sample; MPEG start unit derived from source only.
- qnn: the 16-byte context-binary prefix is unconfirmed on a real file.
- openvino: one sample, `.bin` (132 MB) read by Range request, first 4 KiB only.
- mlnet: docs not re-read end to end by its agent; one 95 MB sample read by Range request, first/last 4 KiB only.
- mxnet, ncnn: fingerprints not re-checked by me.
- megengine: doc says Netron's schema uses `mge2` while the reader (`megengine.js:21`) checks `mgv2`; unchecked.
- mlir: no sample opened (status stays researched).
- rknn: one 1.4 MB public sample (first/last 4 KiB). Weight location, several tensor/node field types and the RKCE magic unverified.
- tensorrt: only the 24-byte header and the Ultralytics prefix were checked (two public samples); the body is undocumented.
- tengine: researched only; no public tiny sample exists (model zoo is on Baidu Netdisk / Google Drive).

## Identity corrections (the format is not what the task or ident table says)

- circle = Samsung Circle (TFLite-derived, `CIR0`). Task text TASK-27 is wrong.
- dlc = Qualcomm SNPE, not DeepLabCut. Task text TASK-32 is wrong.
- vnnmodel = JOYY VNN SDK model, not Verifiable-NN/VNNLIB. Task text TASK-69 is wrong.
- kann = Kalray KaNN `.kgraph`. flux = Flux.jl BSON. flax = msgpack state dict.
- hickle = HDF5 layer with a Python-object convention, not its own parser.
- dot = Graphviz language, not a model format (lowest priority).
- cntk = two formats (v1 UTF-16 stream, v2 protobuf) plus a `ktnc` variant.
- hailo = HEF / HAR / HN.
- lightgbm: no binary model file; the text model starts with `tree`; `.bin` is a training-data cache.
- mediapipe = four artifacts: `.task` stored zip, `.tflite` with metadata, `.binarypb`, `.pbtxt`.
- megengine: `.mge` is v2 dump (`mgv2` at byte 8), v1 dump, or a pickle; `.tm` is TracedModule pickle; `.tmodel` appears in no source.
- mlir: only `.mlirbc` (magic `ML\xEFR`) is a binary format; text `.mlir` is a language. StableHLO is a dialect serialized via the same bytecode.
- mslite: `.ms` is not MindIR (MindIR is protobuf, separate format).
- mxnet is a file set: `-symbol.json` + `-NNNN.params` (u64 `0x112`); `.mar` is a zip archive.
- ncnn: `.param` is normally text; `.param.bin` has i32 magic `0x007685DD`; `.bin` is headerless.
- nnabla = two formats: `.nnp` (stored zip: nntxt + protobuf or h5) and `.nnb` (magic-less C-struct binary).
- nnc = two unrelated formats: Samsung ENNC (FlatBuffers, `ENNC` at 4) and MPEG NNR (no magic).
- numpy: `.npy`, `.npz`; `lazy/zip` covers npz, no `.npy` parser.
- onednn: a library; the only artifact is the Graph API JSON dump (`ONEDNN_GRAPH_DUMP`), no weights.
- openvino: IR `.xml` + headerless `.bin`; compiled `.blob` is separate (version-locked).
- paddle = five formats: ProgramDesc, DenseTensor stream `.pdiparams`, pickle state dict, PIR JSON, Paddle Lite `.nb`.
- qnn = Qualcomm AI Engine Direct, not ARM; converter `.bin` is a plain tar of `.raw`; `_net.json` is the readable format;
  the context binary is the one proprietary opaque binary.

- rknn: outer wrapper = 64-byte header (`RKNN`, u64 version, u64 data size, 40 reserved), FlatBuffer with identifier `RKNN` at 0x44,
  then a u64-length JSON graph trailer; header + data + JSON length + JSON add up to the file size. Other signatures: `RKNX`, `CYPTRKNN`
  (encrypted), `VPMN` (legacy OpenVX `.nb`). `.rknpu` is not a format (NPU/driver name). pparse has no `lazy/rknn` but ships a home-made
  `data/fbs/rknn` schema (inner model buffer only) that the FlatBuffers probe never selects.
- tengine: `.tmfile` = OAID Tengine Lite "tm2" file; no magic; offset-linked little-endian tables (not FlatBuffers), root table near the end,
  header written last at offset 0. Repo dormant (last commit 2024-09-15). Netron's op table is stale against `tm2_format.h`.
- tensorrt: 24-byte header (u64 at offset 12 or 16, by header version, equals bytes after the header, E3 on two samples), optional Ultralytics
  prefix (4-byte LE length + JSON + engine); body undocumented, device/OS/TensorRT-version locked. Real extensions: `.engine`, `.plan`, `.trt`.

- tf is a family of 10 TensorFlow artifacts, not one format. In scope for TASK-63: frozen GraphDef `.pb`, `.meta`, SavedModel directory, TensorBundle
  `.index` + `.data-*`; V1 `.ckpt` and `.pbmm` low priority. Text pbtxt goes to TASK-18.2; tfevents/TFRecord optional or out of scope; TF.js out of scope;
  TFLite and Keras are separate tasks. A TensorBundle `.index` has its magic in the last 8 bytes (needs a tail probe); the TF 1.14 sample's data block is Snappy-compressed
  (compression byte 1) and its blocks tile the file with no gaps.
- sentencepiece: `.model` is a serialized `sentencepiece.ModelProto` (proto2, no magic); `.vocab` is a derived UTF-8 text export (`piece<TAB>score`), not binary;
  a newer separate `.spm.fb` FlatBuffers artifact (SentencePiece Lite) exists. The `.model` extension is shared with ~10 other formats in `ident/extensions.py`.
- tnn = companion pair: `.tnnproto` is a quoted-CSV text graph (not protobuf text, so TASK-18.2 does not apply; header magic in ASCII digits, `"4206624770"` (0xFABC0002) or `"4206624772"` (0xFABC0004));
  `.tnnmodel` is binary per-layer resources (magic `0xFABC0002` or `0xFABC0004`) with no offset table. Layer type id in `.tnnmodel` is not authoritative:
  the loader replaces it with an id looked up from the type string (sample: Convolution has id 0; source enum says 1; Netron says 6). Netron's reader lacks `Const`, `Scale`
  and the int8 zero-point + scale layout.
- torch = legacy Lua Torch7 serialization (`torch.save`, `.t7`/`.net`), not PyTorch and not a duplicate of TASK-80. ASCII `.t7` files exist; binary files are
  platform-dependent (byte order, `long` width) with no header saying which; OpenCV needs the caller to say binary or ASCII.
- pytorch: ident lists many non-PyTorch extensions under `pytorch`. Parser follow-ups from FORMAT-pytorch.md (code reading only, not run): `lazy/pytorch` `get_shape` reverses `size` and ignores stride and storage_offset; pickle gaps at `state.py:415` and `:72`. The doc adds the legacy non-zip stream (signature `80 ?? 8a 0a 6c fc 9c 46 f9 20 6a a8 50 19`), TorchScript, `.ptl`, `.pt2`, the full dtype table (ScalarType ids 0-47) and the `_rebuild_tensor_v3`/UntypedStorage path. Local sample `tests/data/models/yolo/yolov5su.pt` (zip64 trailers, LFH extra field `0x4246` padding data to 64 bytes). Unverified: `version` record, `byteorder`, `.pt2` JSON schema, `.ptl`/`bytecode.pkl`, quantized per-channel layout.
- safetensors: parser follow-ups (index test confirmed by me at `lazy/safetensors/index/__init__.py:54-60`): the STRUCTURE test (`{` first byte + `"weight_map"` in head) matches any JSON with a weight_map, including `pytorch_model.bin.index.json`, and the name test is `endswith(".safetensors.index.json")`, so variants like `model.safetensors.index.fp32.json` match only through the structure test; `claim()` does not check shard suffixes (agent's claim, unverified by me). Agent also reports the view knows only 10 of 22 dtypes (no F16/BF16) and neither probe nor state parser enforces the reference validation rules or the 100 MB header cap. Scope slip: the agent read the sample's whole 39 KB header for the fingerprint check (disclosed in the doc), beyond the first/last 4 KiB rule.
- mnn: no file identifier, so identification is the `.mnn` extension plus root-table structure only. Shipped schema lags upstream master (op types 306-309 RoPE etc., `IDSTQuan.alphaFp16/scaleStorage`, new param tables); unknown union tags must stay opaque. In the local sample `bizCode` holds a 1745-byte Ultralytics JSON and `ExtraInfo.buffer` is a nested FlatBuffer. Optional `<model>.mnn.weight` sidecar is a companion file. Local sample `tests/data/models/yolo/yolov5su.mnn`. `IDSTQuan` byte layouts, `.mnn.weight` layout and `external` triple semantics unverified.
- tflite: ident extension list is copied from Netron, most of its extensions belong to other formats. Parser follow-ups from FORMAT-tflite.md: bundled schema is revision 3b and stale (no `Buffer.offset/size`, no `ExternalBuffer`, no `builtin_options_2`; TensorType stops at 17, missing BFLOAT16, INT2, UINT4, two FP8 types, ids 18-22); `view/tflite.py` maps 10 of 23 dtype ids (its own comments mark FLOAT16, STRING, BOOL "not supported") and exposes only subgraph 0; the local sample has a deflate-compressed appended zip (`metadata.json`, file-absolute offsets) that is an unparsed tail today. Upstream schema moved to `tensorflow/compiler/mlir/lite/schema/schema.fbs`. Local sample: `tests/data/models/yolo/yolov5su_float32.tflite`. FlexBuffers `custom_options` has a parser (`lazy/flexbuffers`, TASK-18.12).
- onnx: ident entry lists `.onnx.meta` (Unity metadata) and `.ort` (ONNX Runtime FlatBuffers; needs its own task, none exists). Parser follow-ups from FORMAT-onnx.md, not verified by me (my grep for `UNK`/`float64` in `view/onnx.py` found nothing, so the agent's wording or file may differ): shipped proto is stale (IR 12, dtypes up to 24; upstream IR 14 adds UINT2, INT2, FLOAT6E2M3, FLOAT6E3M2); the view reads only `raw_data` and ignores external data; FLOAT8/INT4 map to an unknown dtype; possible bug in the view's subgraph `g` handling. Local sample `tests/data/models/yolo/yolov5su.onnx` exists.
- gguf parser follow-ups (from FORMAT-gguf.md; I confirmed the code values, not the spec values): `lazy/gguf/meta.py:167,169` has IQ1_S = 58 bytes and IQ3_S = 106 bytes per block, the doc says 50 and 110; ggml_type 39-43 (MXFP4, NVFP4, Q1_0, Q2_0, F8_E4M3) are missing; no hostile-input checks; alignment is a power of 2 in code but the spec says a multiple of 8. Only a v3 sample (stories260K, 1.18 MB, header checked) was seen; v1, big-endian and split files are unverified.
- om: ident entry wrongly calls om a MindSpore format and lists `.onnx/.pb/.engine/.bin` for it. Parser follow-ups (from FORMAT-om.md, unverified by me except the 0x80 constant): `lazy/om/state.py:31` `MODELDEF_HEADER_SIZE = 0x80` has the comment "OR partition table size? 5 * 24 + 8" (the agent cited line 157/167, but the file has 141 lines, so its line numbers are off; re-check before acting); `headsize` hardcoded 0x100 and `version >= 0x20000000` shifts later fields by 4; `meta.py` partition enum differs from Netron's (2=TASK_INFO, 3=TBE_KERNELS); a second container `PICO` (DaVinci SVP) shares `.om` and `match_magic()` returns False unconditionally.
- xmodel: one binary protobuf `serial_v2.Graph`, no magic/header/trailer; official Apache-2.0 schema `graph_proto_v2.proto` (Vitis-AI `serialize_v2.cpp` l.700-728); compiled DPU variants use the same message. Netron detection only checks that field 5 is length-delimited (weak; TF GraphDef can look similar). `ident/extensions.py` is right but does not say protobuf. Older `serial_v1` has no reader left.
- xgboost: `save_model` writes UBJSON for any extension other than `.json`, so `.model`, `.bin`, `.txt` files are UBJSON; UBJSON signature `{L\0\0` is the first key's `L`+int64 length; pickles embed a UBJSON snapshot starting with `Config`; legacy binary has `binf` magic only in some files (master recognises it only to refuse it). 5 public samples (14 KB, from Netron issue 1452, not copied).
- weka: `.model` is a Java serialization stream (`AC ED 00 05`); Explorer writes classifier then training-header `Instances` as two root objects; gzip chosen by a `.gz` file name, not magic. Netron `weka.js` is a stub (magic + root class name; `open()` throws). No sample. Java serialization parser would also serve `.bsi`, legacy BigDL and DL4J `objects/*`.
- vnnmodel: JOYY VNN SDK model, strings stored as u64 length + text (`VNModelInfoArr`, `NetExtraInfo`), file ends with backend kernel names then zeros. Original GitHub repo 404; Gitee mirror `gitee.com/flyaha/VNN` (MIT, samples + libs only). Structure not decoded.
- uff: a protobuf `uff.MetaGraph` (binary `.uff`/`.pb`, text `.pbtxt`/`.uff.txt`), not an engine or container; deprecated in TensorRT 7.0. Netron's "resnet50" sample is a 38-byte empty-graph stub.
- tvm: four artifacts, not one format: graph-executor JSON (`tvm_op` nodes), `.params` NDArray list (magic `B7 9C 04 05 4F 8D E5 F7`), compiled `.so`/`.tar` carrying `__tvm_dev_mblob`, Relax VM executable (magic `0xD225DE2F4214151D`) plus `tensor-cache.json`. No sample, all layouts unconfirmed on bytes.
- transformers: not a distinct file format; a directory naming convention with JSON config/tokenizer files, a shard-index JSON
  (`{metadata, weight_map}` pointing to shards by bare file name in the same folder), and weight files that belong to TASK-79, TASK-80, TASK-18.1 and the flax doc.

## `ident/extensions.py` errors (do NOT edit; for a later fix)

- barracuda: says JSON; missing comma after the barracuda entry.
- bigdl: "built on ONNX".
- dlc: says DeepLabCut. qnn: maintainer "ARM", ComputeLibrary links (lines 657-669, confirmed).
- dl4j: says protobuf. circle: wrong vendor. `.gv` missing.
- executorch: ".ptc" custom AOT claim.
- kann: dead link, wrong maintainer, "JSON/Text" note.
- keras: copied Netron probe list; `.pb` listed twice. flux: "BSON/JSON". hailo: `.hef` missing.
- lightgbm: says binary and JSON model files exist.
- mxnet: `.mar` commented out although real. ncnn: says ".param + .bin binary files".
- megengine: "pickle JSON + weights"; `.mge` also listed under numpy and pickle.
- mediapipe: lists only `.pbtxt`. mslite: conflates `.ms` with MindIR.
- mlir: conflates text language and bytecode. mlnet: says it contains protobuf.
- nnabla: only `.nntxt` listed; `.nnp`, `.nnb` missing. nnef: `.dat` also listed under tensorrt and tflite.
- numpy: `.npy` listed under pickle; `.pkl`, `.joblib`, `.mge`, `.model*` listed under numpy.
- onednn: "no standard model format" only partly right. paddle: Netron's list copied (`.txt`, `.tar`, `.json`); misses `.pdiparams.info`, `__params__`, `params`.
- nnc: entry describes only the MPEG form.
- rknn: lists `.onnx` only because Netron registers it. tensorrt: copied Netron's try-list (`.onnx`, `.pb`, `.pt`); real ones are `.engine/.plan/.trt`.
- torch: `.t7` is also listed under `pytorch` (line 643); the `torch` entry's notes/links (around line 802) are copy-pasted from PyTorch and wrong.
- tf: the list is Netron's try-list, not what TensorFlow writes (details in FORMAT-tf.md).
- sentencepiece: says `.vocab` is binary (it is UTF-8 text); `.spm.fb` is missing; `.model` is shared with ~10 other formats, so extension alone is a weak signal.
- vnnmodel: ident entry (lines 844-855) and TASK-69 text say Verifiable-NN/VNNLIB; wrong. `.vnnmodel` is the model file of JOYY's VNN on-device inference SDK (magic `2F 4E 00 00` at 0, matched in 3 public samples). Netron registers it with `.cambricon` and `.nnc` only as stubs with no reader.
- uff: `.trt`/`.engine` in the ident entry are TensorRT engines (TASK-62), not UFF.
- xgboost: `.ubj` missing from the ident entry (line 870).
- weka: ident note "Java serialized .arff" is wrong (`.arff` is plain text); link `Waikato/weka-3-8` is 404 (mirror `weka-3.8`).
- vnnmodel: says Verifiable-NN/VNNLIB; wrong (JOYY VNN SDK), lines 844-855.
- tvm: ident note says "relay IR"; Relay and the graph executor were removed in TVM v0.20.0, and "tvm" is four artifacts (see FORMAT-tvm.md).
- transformers: weight-format note is not specific to transformers; TF weights are `tf_model.h5`, not `.ckpt`.
- tengine: `.tmfile` also appears in the tensorrt and tflite lists (Netron registration lists; Netron's tflite reader needs `TFL3` at 4-7);
  purpose string has a stray trailing "3".

## pparse-cont tasks (umbrella TASK-18; search before creating, update never duplicate)

18.1 HDF5 (keras, hickle, caffe, nnabla; note: `.h5` is shared by keras/hickle/caffe and needs a root-attribute discriminator),
18.2 protobuf-text (caffe, caffe2, mediapipe, nnabla, paddle, uff `.pbtxt`), 18.3 BSON (flux), 18.4 msgpack (flax),
18.5 tensorstore-ocdbt (flax), 18.6 tf-table (LevelDB-style table, Snappy blocks; tf; title carries a parenthetical beyond the brief's exact-title rule),
18.7 tfrecord (tf event files; shared with TFRecord dataset shards), 18.8 ELF (tvm compiled `.so`; ELF section map for coverage), 18.9 Java serialization (weka; also `.bsi`, legacy BigDL, DL4J `objects/*`), 18.10 UBJSON (xgboost `.ubj`/`.model`; pparse has none). No task created in waves 4-5. pparse has no Snappy codec (TASK-7 is the nearest task, not edited).

## Open follow-ups

- Decide: split TASK-52 (nnc) into Samsung ENNC and MPEG NNR (agent suggestion, not done).
- Decide: a follow-up doc for the compiled OpenVINO blob (`OVCPU_RR`, `OVBLS`/`OVWSH`), not created.
- Sibling formats with no task: MindIR (protobuf), TOSA (FlatBuffers `TOSA`), IREE `.vmfb` (FlatBuffers `IREE`),
  LiteRT-LM `.litertlm`. A WIP StableHLO FlatBuffers schema exists at `tests/labs/refonly/tflite/schemas/stablehlo.fbs`.
- Parser checks: `lazy/pickle` fails on object-array `.npy` payloads (`state.py:415`, `state.py:72`);
  does `lazy/tar` handle PAX headers (nnef sample); does `lazy/zip` handle backslash entry names (mlnet).
- Probe pitfalls: mediapipe `.task` can have first `PK` at offset 2; mslite MSL0 samples have no identifier at byte 4;
  oneDNN dumps need key-name matching (order varies, `graph` last); `.dat` identifies as NNEF only via magic `4E EF`.
- TASK-30 darknet draft plan disagrees with its sources in 4 places.
- Shipped-schema licences unconfirmed: caffe.proto, caffe2.proto (removed after PyTorch v2.3), kann.fbs.
- TASK-23 caffe `.prototxt` depends on TASK-18.2. nnabla schema must be pinned per release.
- rknn: `rknn_api.h` is under the proprietary RKNN SDK licence (facts only, nothing shippable). Sibling formats with no task: `.rkllm`, `RKNX`.
  Encrypted variants (`CYPTRKNN`, RKCE with a user-supplied key) stay opaque; TASK-8 not edited.
- rknn: the FlatBuffers probe never selects the shipped `data/fbs/rknn` schema; our 22-field root table matches the sample, Netron decodes only 14.
- tensorrt: Ultralytics prefix length counts Python characters, not UTF-8 bytes. Open: meaning of header versions, u32 at offset 20 (checksum?),
  `ftrt` magic and Netron's "TensorRT FlatBuffers" matcher, timing-cache layout (no sample).
- tf: unverified: block CRCs, frozen `.pb`, `.meta`, `.pbmm`, tfevents and TF2 SavedModel `object_graph_def` (no samples fetched), int4 packing, mapping of TF2 variable
  names to the object graph. Only one public sample (tensorflow/serving half_plus_two, TF 1.14.0, 12 KB across three files).
- sentencepiece: `.spm.fb` schema came from a summarising fetch (no raw lines) and no sample was seen; `trainer_spec` offset unverified (first/last 4 KiB only);
  older writers omit `score` on control pieces; sample corpus licence unknown. `.spm.fb` has no task.
- tnn: unverified: full `.tnnmodel` interior walk (only first/last 4 KiB read), v2 sample, dynamic-range int8 sample, I64/U32 in real files, ~70 of ~85 layer interpreters.
  `ident/extensions.py` agrees with Netron's list (no error found).
- torch: the reference `File.lua` reads no index for function tag 6 but Netron, torchfile and OpenCV do; Netron maps `CudaFloatStorage` to float64 (looks like a bug).
  Unverified: full-file walk (4.4 MB vgg_7 is the suggested first Phase B sample), ASCII storage framing, nngraph edge layout, `referenced=false` files, sample-repo licences.
- transformers (parser bug, read not run): `lazy/safetensors/index` also matches `pytorch_model.bin.index.json`, which would hand `.bin` shards to the
  safetensors parser, and its name test misses variants such as `model.safetensors.index.fp32.json`. Public sample index has an unexplained top-level
  `"dtype": "int64"` key. v5 drops TF/Flax constants and raises the default shard size from 5 GB to 50 GB. Licences of the sample repo and local samples unknown.
- tengine: header padding (root offset at byte 8 vs wiki's 10-byte header), C-side `orig_format` enum and per-channel quantization unverified.

## Inputs for the three shared decisions (running)

### decision-1: opaque/padding regions and coverage
- Delegate or compiled payloads stay opaque: executorch, hailo CCWS, kmodel k210/k230, cambricon heap pointers, qnn context binary, nnc ENNC NCP payload.
- HDF5 free-space gaps. Zip padding between entries (mediapipe). Trailing test data (megengine v2).
- Strided or unaligned tensor data: caffe2 fill-ops, flax msgpack ext.
- Sequential streams without an index (cntk v1, mxnet params, ncnn bin, paddle pdiparams): offsets only from a full walk or from the companion graph.
- Companion-dependent coverage with dedup / shared offsets (openvino `.bin`).
- Deflated members need decompressed-relative offsets (dl4j). Computed weights start (barracuda).
- rknn: 40-byte reserved block, weight location, NPU command streams and encrypted payloads stay opaque. tensorrt: nearly the whole file is one opaque
  region, but the header size field bounds the engine exactly, so coverage can still be precise. tengine: all bytes reachable via offsets, padding rules need a sample.
- tf: frozen-graph weights are `tensor_content` bytes inside the protobuf, so the protobuf state must expose the byte range of a `bytes` field as a data region.
- sentencepiece: `precompiled_charsmap` (trie plus string pool) is an opaque blob; proto2 extension fields 200+ may appear.
- tnn: no offset table, so one unknown layer type makes the rest of the `.tnnmodel` one opaque tail.
- torch: binary storages are contiguous and seekable, ASCII storages are text lines; Lua bytecode in `LuaFunction` objects is opaque.
- safetensors: the reference guarantees a gap-free data region with no trailing bytes, so exact coverage is feasible; holes or trailing bytes in non-reference files become opaque regions.
- mnn: `ExtraInfo.buffer` is a nested FlatBuffer; unknown union tags must stay opaque rather than fail.
- tflite: appended zip is an unparsed tail; `Buffer.offset/size` and `ExternalBuffer` data regions cannot be seen with the stale schema.
- onnx: external data files and page-aligned padding are opaque regions; the SHA1 `checksum` needs the whole companion file.
- gguf: ggml requires tensor offsets to tile the data section, so gaps can be named padding; alignment base is the GGUF start. The head 4 KiB usually ends inside the token array, so identification can use only the magic.
- om: TASK_INFO, TBE_KERNELS, TILING_DATA and PRE_* partitions are compiled binaries that stay opaque named regions; per-partition coverage is the natural unit.
- xmodel: compiled files hold DPU machine code and register parameters as opaque byte attributes (`mc_code`, `reg_id_to_parameter_value`).
- xgboost: UBJSON typed arrays give offset+length+dtype, JSON number lists have no byte ranges.
- weka: classes with custom `writeObject` (ArrayList, HashMap) keep data in block data only their class defines, so those regions stay opaque.
- vnnmodel: everything between the head and tail strings is opaque for now.
- tvm: compiled `.so` is mostly opaque code around a small blob, so coverage needs an ELF section map (TASK-18.8).
- Embedded foreign payloads as child extractions (mlnet TFModel/OnnxModel). All-ASCII formats (lightgbm, onednn): opaque spans are text lines or keys.

### decision-2: dtype registry
- Needs an endianness notion (dl4j big-endian).
- Quant schemes a dtype name cannot express: acuity dynamic fixed point, armnn per-axis scale, caffe2 QTensorProto, kann linear scale/zero_point,
  kmodel KPU 8/16-bit, megengine linear-quantized + asymmetric + 1/2/4-bit, nnabla fixed-point with position field, nnef via `graph.quant`,
  nnc MPEG codebook/uniform/integer, ncnn U8 lookup table, qnn scale/offset (per-axis open), mslite `numBits` + compress types.
- Sub-byte and odd types: coreml int4/uint1-6/fp8 (two enums), circle negative ids + GGML/MX, executorch ~23 ScalarTypes,
  dlc/qnn `Qnn_DataType_t`, openvino int2/4, uint1/2/4, fp8 e4m3/e5m2/e8m0, fp4 e2m1, nf4, onednn f8/s4/u4, paddle FP8, mslite TypeId (int4, bf16, complex, string).
- rknn: the file's dtype enum (1 = f32 ... 16 = bf16, with complex) differs from the runtime API enum (0 = f32, plus INT4, BF16), so the registry needs a
  mapping per enum; quantization is DFP or affine-asymmetric, int4 weights. tengine: F32, F16, I8, U8, I32, I16 with per-tensor zero-point/scale/bit width, no BF16.
  tensorrt: no dtype information readable from the file. tf: 34-value dtype enum incl. 5 quantized int types, float8 variants, int4/int2, string, variant, resource; quantization parameters live in separate graph tensors. sentencepiece: only F32 piece scores, no tensors. tnn: F32, F16, I8, I32, BF16, possibly I64 and U32; int8 weights carry separate scale and zero-point buffers. torch: u8, i8, i16, i32, i64, f32, f64 (f16 unconfirmed), no bf16, no quantization; tensors carry explicit strides and a 1-based storage offset. transformers: config `dtype` uses PyTorch names (`float32`), safetensors uses `F32`, so the registry needs a name mapping.
- pytorch: F8 variants, F4x2, complex, U16/32/64, sub-byte and bits types, quantized tensors (dtype plus scale/zero-point metadata).
- safetensors: needs sub-byte types (F4, F6_*), F8_E8M0, FNUZ F8 variants, C64, BOOL; 22 dtypes in the reference; numpy has no native BF16 or F8.
- mnn: `MNN.DataType` has 22 values (0-21, in the doc); quantization lives in `IDSTQuan` types 1-4 (type 8 used by the runtime but not in the schema) and `QuantizedFloatParam`, not in the dtype.
- tflite: TensorType 0-22, adds sub-byte INT4/UINT4/INT2, BF16, FP8 E4M3FN/E5M2; the same numeric id means different dtypes in Circle, so dtype tables must be per-format.
- onnx: needs 4 float8 variants, packed 2/4/6-bit types with a byte-length rule, complex, string and a path for unknown dtype ids (table in the doc).
- gguf: full ggml_type table (block elements and bytes) in FORMAT-gguf.md; enum still growing (COUNT=44), so unknown types need an opaque fallback.
- om: GE `DataType` needs F32/F16/I8..U64/BOOL/F64/STRING/COMPLEX64/128 plus DT_DUAL_SUB_INT8/UINT8 (14/15), DT_QINT8/16/32, DT_QUINT8/16 (18-22), DT_RESOURCE (23).
- xmodel: `XINT`/`XUINT` fixed point with arbitrary bit width and power-of-two scale (`fix_point`), plus `BFLOAT`.
- xgboost: F32/I32/I64/U8 (writer can also emit F64/I8/I16).
- weka: Java primitive type codes map to F64, F32, I32 etc.; no quantization.
- vnnmodel: kernel names point to F16 and F32 only; no quantised types seen.
- uff: dtype enum only I8, I16, I32, I64, F16, F32 plus a Netron-only value 7 of unknown meaning.
- tvm: dtype is `{code,bits,lanes}`, so vector lanes and sub-byte widths are needed.
- Types missing from the current registry: complex, datetime, string/void/object, structured dtypes, U16/U32/U64, bfloat16 (numpy, paddle, mxnet), mlnet `Key`.
- Free-form type strings: Julia names (flux), numpy `dtype.name` + bfloat16 (flax, hickle), BF16 as HDF5 attribute (keras).

### decision-3: Graph view
- Name-based edges are the common case (caffe, mediapipe, ncnn text, openvino, qnn `_net.json`, mlnet by column name, paddle ProgramDesc).
- Index or id edges: armnn (layerIndex, outputSlot), mxnet `[node, out_idx]`, megengine/mslite integer tensor ids, onednn numeric ids, paddle PIR value ids, ncnn binary blob index.
- Exceptions: caffe reuses `top` names in place; kmodel V3/V4 edges are memory addresses; executorch is a linear instruction list with jumps;
  hailo HEF is a device execution plan, not an op graph; cntk v1 has cycles (PastValue/FutureValue).
- Subgraphs and control flow: circle IF/WHILE, coreml MIL functions/pipelines, cntk Block, espresso loop/branch (unconfirmed), caffe2 nested NetDefs,
  bigdl module tree with shared ids, mlir module/func/region/block/op tree, paddle blocks + PIR regions, openvino TensorIterator/Loop/If bodies (port_map, back_edges),
  mslite optional `subGraph` lists, nnabla `repeat_info`.
- rknn: two graph levels (outer JSON trailer graph; one node `RKNN_OP_NNBG`/`VSI_NN_OP_NBG` stands for the compiled FlatBuffer, needs subgraph support), tensor-index
  edges, several graphs per file possible. tengine: one flat graph with indexed edges, no control flow (`TM2_Sub_Info` exists but the writer emits one subgraph).
  tensorrt: no graph recoverable without running it (fused kernels; layers only via `IEngineInspector` on a GPU).
  tf: two control-flow styles (v1 Switch/Merge/Enter/Exit/NextIteration; v2 functional If/While with a FunctionDef library referenced by name).
  sentencepiece: no graph.
  tnn: flat layer list with edges keyed by blob name, no subgraphs seen.
  torch: nested `nn` module tree with implied data flow, no edge list, no control flow (nngraph `gModule` is a real graph but Netron does not decode it).
  transformers: no graph; at most a dotted-name tensor tree.
- pytorch: pickled Module tree has no edges, TorchScript needs a text parser, `.pt2` JSON is the only explicit graph.
- safetensors: no graph, flat name-to-tensor table.
- mnn: edges are tensor indices in the main graph but names in the While/If aliases; subgraphs have their own index space; `LoopParam` nests `Op` tables; constants and inputs are ops.
- tflite: list of subgraphs with per-subgraph tensor index spaces; CALL, IF, WHILE, CALL_ONCE and StableHLO ops refer to other subgraphs by integer option fields; `signature_defs` act as entry points.
- onnx: edges are tensor names; subgraph attributes `then_branch`/`else_branch` (If) and `body` (Loop/Scan/SequenceMap); subgraphs read outer-scope names; `FunctionProto` bodies need separate graph objects.
- gguf: no graph stored, only a tensor table plus KV metadata.
- om: edges are name strings `producer:index` (`-1` = control dependency); several GraphDefs per file; `Const` ops are initializers; fused activations hide in attributes; subgraphs via `func`/`NamedAttrs` plus FLOW_MODEL/FLOW_SUBMODEL partitions.
- xmodel: ops reference inputs by op name, one output per op; compiled files add a nested subgraph tree (`USER`/`CPU`/`DPU`), no control flow.
- xgboost: forest of trees, no control flow.
- weka: a possibly cyclic object graph, not a dataflow graph; does not fit the common Graph view.
- vnnmodel: graph looks like a node list tied to one backend's kernels, so each file likely targets one backend.
- uff: flat DAG per graph, one output per node, constants as `Const` nodes, no control flow seen.
- tvm: graph JSON is a flat DAG of fused `tvm_op` kernels, no subgraphs; Relax VM is a bytecode program with `If` control flow.
- Multiple graphs per file: dlc, kann, nnabla (executors/optimizers/monitors), qnn context binary (opaque).
- No graph, or a non-dataflow shape: keras JSON tree, flax/flux/hickle pytrees, catboost ensemble, lightgbm forest of trees, mlnet transformer tree, numpy (none), dot (lossy), nnef (flat DAG, compile-time macros only).

## Open decisions waiting for the user (all unanswered; nothing changed until answered)

1. Split TASK-52 (nnc) into Samsung ENNC and MPEG NNR? (agent suggestion, not done)
2. Create a follow-up doc/task for the compiled OpenVINO blob (`OVCPU_RR`, `OVBLS`/`OVWSH`)?
3. Rename TASK-18.6 to exactly `pparse-cont: tf-table`? (current title has a parenthetical)
4. Tasks for sibling formats found along the way (none created): MindIR, TOSA, IREE `.vmfb`, LiteRT-LM `.litertlm`, `.spm.fb`, `.rkllm`, `RKNX`, ONNX Runtime `.ort`.
5. Redo the lighter-checked `identified` entries with more evidence (nnc, qnn, openvino, mlnet, rknn, tensorrt; see "Weak identified" above)?
6. What formats does nettron support that we've not covered here?

## Resume notes (for a fresh session)

- Phase A is complete for TASK-19..72 and 74..80. The next step is the user's answers to the five open decisions, then Phase B for the chosen formats (see the ranking below).
- Netron reference checkout (read-only, commit dd82f5d, 2026-12-03): `/tmp/claude-1000/s/807194241304/scratchpad/netron` (scratchpad; re-clone shallow at that commit if cleared).
- Process notes that worked: write each FORMAT doc early and update as facts arrive; verify each agent's Phase A line with `backlog task view TASK-n --plain | grep "^Phase A:"`;
  search `pparse-cont:` tasks before creating (now 18.1-18.10); spot-check agent-cited code lines (some om line numbers were wrong).
- Do not commit unless asked.

## Final ranking (written after the last format; judgement, not SKILL section 8.1 scoring)

Rule used: schema-driven or tiny layout first, a sample on hand, high real-world use, a gap or bug in an existing parser, and few `pparse-cont` blockers. Blocked or sample-less formats go last.

Tier 1, start here (S/M, official schema or existing parser to fix, samples local or public):
- Existing parsers with known gaps: 76 onnx, 77 tflite, 78 mnn, 79 safetensors, 80 pytorch, 75 gguf, 74 om (no sample, bugs listed above).
- Schema-driven, no blockers: 72 xmodel, 68 uff, 48 mslite, 40 kann, 26 catboost, 23 caffe, 29 coreml, 22 bigdl, 57 paddle, 45 megengine, 35 executorch, 32 dlc, 20 armnn and 27 circle (no sample yet).
- Small hand-written: 54 numpy, 66 transformers, 60 sentencepiece, 55 onednn, 43 lightgbm, 21 barracuda.

Tier 2 (M, workable, some need a container task or have one sample):
- 63 tf (high use, needs 18.2, 18.6, 18.7 and a Snappy codec), 41 keras and 39 hickle and 51 nnabla (need HDF5, 18.1), 71 xgboost (UBJSON, 18.10), 36 flax (msgpack 18.4, ocdbt 18.5), 37 flux (BSON 18.3), 24 caffe2 (18.2), 44 mediapipe (18.2).
- 49 mxnet, 50 ncnn, 64 tnn, 56 openvino, 53 nnef, 30 darknet, 47 mlnet, 31 dl4j, 65 torch (legacy Lua), 42 kmodel, 46 mlir, 61 tengine (no sample), 28 cntk (no sample), 34 espresso, 70 weka (Java serialization 18.9, no sample), 67 tvm (ELF 18.8, no sample).

Tier 3 (L, blocked, or not a real file format):
- Blocked or opaque body: 59 rknn (encrypted variants), 62 tensorrt (device-locked), 58 qnn (context binary), 38 hailo, 25 cambricon, 52 nnc (two formats, split pending), 69 vnnmodel (closed SDK, no spec), 19 acuity (toolchain).
- Not a distinct binary format: 33 dot (text language), 39 hickle (a view over HDF5, rank with HDF5), 66 transformers (naming convention, but cheap).

## Merged inputs for the three shared decisions (themes; per-format detail is in the running lists above)

decision-1, opaque/padding regions and coverage:
- Named opaque regions for compiled or delegate payloads (om partitions, executorch, kmodel, qnn, hailo, rknn NPU streams, nnc NCP, xmodel `mc_code`, tvm `.so`).
- Sequential streams with no index need a full walk (mxnet, ncnn, paddle, cntk, tnn): tnn's unknown layer type turns the rest into one tail.
- A `bytes` field inside a protobuf or JSON document must expose its byte range as a data region (tf `tensor_content`, onnx `raw_data`, sentencepiece charsmap, xgboost UBJSON typed arrays; JSON number lists have no ranges).
- Companion files and dedup (openvino `.bin`, onnx external data with SHA1, mnn `.mnn.weight`); embedded foreign formats become child extractions (mlnet, tflite appended zip, mediapipe).
- Padding needs an alignment base (gguf and safetensors tile exactly; zip, HDF5 and onnx have holes). Text-only formats use text lines as the opaque unit.

decision-2, dtype registry:
- Missing today: sub-byte and packed types (INT2/4, UINT2/4, F4, F6 variants), FP8 variants (E4M3FN, E5M2, FNUZ, E8M0), BF16, complex, bool, string/object/void, U16/U32/U64, structured dtypes.
- Quantised types need scale/zero-point metadata, not just a dtype (qint/quint, mnn `IDSTQuan`, rknn DFP and affine, xmodel `fix_point`, tnn int8 buffers, tengine); tvm adds vector lanes.
- Numeric ids are per-format (tflite vs circle, rknn file vs runtime, ggml type enum with 44 values, GE `DataType`), and names differ (numpy, torch, safetensors `F32`, HF `float32`, Julia): the registry needs per-format tables plus name mapping and an unknown-dtype fallback.

decision-3, Graph view:
- Edges by tensor name (onnx, caffe, openvino, mediapipe, om `producer:index`, xmodel), by index (tflite, mnn, armnn, mxnet, megengine, mslite, rknn) or by address (kmodel V3/V4); caffe reuses `top` names in place.
- Subgraphs and control flow: tflite IF/WHILE/CALL_ONCE with per-subgraph index spaces, onnx If/Loop/Scan plus `FunctionProto`, tf v1 and v2 styles, mnn While/If, circle, openvino TensorIterator, mlir regions, xmodel/om device partition trees, tvm Relax VM `If`.
- Several graphs per file (dlc, kann, nnabla, om, rknn two-level graph) and no-graph shapes (forests: catboost, lightgbm, xgboost; pytrees: flax, flux, hickle; object graphs: weka, pytorch, torch; tokenizer and tensor-table files: sentencepiece, gguf, safetensors, transformers).

## Errors and follow-ups, merged (details in the sections above)

- `ident/extensions.py` errors: the list above, plus (from the last 13 formats) tvm (stale "relay IR"), uff (`.trt`/`.engine`), vnnmodel (wrong format entirely), weka (`.arff`, dead link), xgboost (`.ubj` missing), om (called MindSpore, wrong extensions), onnx (`.onnx.meta`, `.ort`), tflite (Netron's list copied), pytorch (many foreign extensions). Never edited.
- Task-text identity errors: TASK-27 (circle), TASK-32 (dlc), TASK-69 (vnnmodel).
- Parser follow-ups, from reading code (not run): `lazy/safetensors/index` over-matches (confirmed at lines 54-60); `lazy/pickle` object-array `.npy`; `lazy/om` header constant and enum mismatches (cited line numbers were wrong); `meta.py` gguf IQ1_S/IQ3_S sizes and missing ggml types 39-43; onnx/tflite/safetensors views cover few dtypes; shipped onnx, tflite and mnn schemas are stale; `lazy/pytorch` `get_shape`.
- Licences unconfirmed: caffe.proto, caffe2.proto, kann.fbs; rknn_api.h is proprietary (facts only).
- Siblings with no task: MindIR, TOSA, IREE `.vmfb`, LiteRT-LM `.litertlm`, `.spm.fb`, `.rkllm`, RKNX, ONNX Runtime `.ort`, compiled OpenVINO blob.
