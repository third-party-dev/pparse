# FORMAT: mnn

Status: graph   Updated: 2026-12-22
(identified = structure confirmed on the first and last 4 KiB of one local sample; nothing else confirmed on bytes)
Blocked: none for plain files; the optional external weight file `<model>.mnn.weight` is a companion (see Companion files)
Producer(s): Alibaba MNN `MNNConvert` (`tools/converter`, from Caffe/TF/TFLite/ONNX/Torch), MNN on-device training export, MNN LLM export        Extensions: `.mnn` (+ `.mnn.weight`)        Backlog: TASK-78

Resolution: "MNN" (`ident/extensions.py:456-467`) is the **Alibaba MNN inference-engine
model**, a FlatBuffers file whose root table is `MNN.Net` (schema `MNN.fbs`, namespace
`MNN`). pparse **already parses it** (`view/mnn.py` -> `lazy/flatbuffers` with the shipped
reflection-JSON schema `data/fbs/mnn/MNN.json`). This doc adds what the parser does not
state: schema drift against upstream, the on-disk quant/compression encodings, the
external-weight sidecar, a dtype table and the graph shape. The `ident/extensions.py` note
"Binary .mnn files." is correct but says nothing about structure.

Priority note: Phase A: status=identified schema=official netron=yes samples=local blockers=none family=FlatBuffers effort=S

## Sources
| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| https://raw.githubusercontent.com/alibaba/MNN/master/schema/default/MNN.fbs (accessed 2026-12-04, 12532 bytes) | official | `Net`, `Op`, `OpType`, `OpParameter` union, `SubGraphProto`, `TensorDescribe`, `WhileParam`/`IfParam`/`LoopParam`, `TensorQuantInfo` | Apache-2.0 (https://raw.githubusercontent.com/alibaba/MNN/master/LICENSE.txt). Upstream is **ahead of** the shipped copy, see Schemas |
| https://raw.githubusercontent.com/alibaba/MNN/master/schema/default/CaffeOp.fbs (7184 bytes) | official | `IDSTQuan`, `QuantizedFloatParam`, `Convolution2D` (`external`), `SparseCommon`, `InnerProduct` | adds `ScaleStorageType`, `alphaFp16`, `scaleStorage` vs shipped |
| `src/thirdparty/pparse/data/fbs/mnn/{MNN,CaffeOp,Type,Tensor,ExtraInfo,TrainInfo,TFQuantizeOp,TensorflowOp,UserDefine}.fbs` + `MNN.json` | official (shipped copy) | what the pparse parser actually reads | `MNN.fbs` is 530 lines; `MNN.json` is flatc reflection output (225240 bytes) |
| `src/thirdparty/pparse/view/mnn.py`, `lazy/flatbuffers/`, `cli/pparse_mnn.py`, `docs/notes/mnn-notes.md` | pparse code | existing parser (read-only here) | notes file only records the `flatc --raw-binary --json` recipe |
| Netron `source/mnn.js` (404 lines), `source/mnn-schema.js` (3432 lines, generated), `source/mnn-metadata.json` (commit dd82f5d, accessed 2026-12-04) | third-party reader (MIT) | Net -> Graph mapping, DataType names (`mnn.js:332-353`), registered for `.mnn` (`view.js:7309`) | no subgraph handling (no `subgraph` hit in `mnn.js`), no IDSTQuan/external decoding; labels the format `MNN v2` (`mnn.js:55`) |
| https://raw.githubusercontent.com/alibaba/MNN/master/source/core/Interpreter.cpp (22370 bytes) | official | `createFromFile` sets `externalFile = file + ".weight"` (l.97); `setExternalFile` (l.195) | |
| https://raw.githubusercontent.com/alibaba/MNN/master/tools/converter/source/common/writeFb.cpp (22393 bytes) and `cli.cpp` (48938 bytes) | official | converter writes `<model>.mnn.weight` (`config.MNNModel + ".weight"`, writeFb.cpp l.327), `--saveExternalData` (cli.cpp l.213, 450), per-op `externalPath` handling (l.131-226) | |
| https://raw.githubusercontent.com/alibaba/MNN/master/source/core/ConvolutionCommon.cpp (42072 bytes) | official | runtime decoder of `IDSTQuan` | read in the Tensors section only as far as listed there; not exhaustively verified |
| https://www.mnn.zone, https://github.com/alibaba/MNN | official | project | from `ident/extensions.py` |

## Versions
Not covered in breadth pass beyond: the local sample's `ExtraInfo.version` is `3.4.0` (E3, string in tail); a generic reader of `MNN.fbs` upstream (master) is a superset of older files (additive evolution, unverified for removed fields); Netron labels the family "MNN v2" (`mnn.js:55`); there
is no file identifier and no version field in `Net` itself (`MNN.fbs` upstream has none);
schema evolves additively (new ops/fields appended, see Schemas). `ExtraInfo.version`
(string) and `Net.mnn_uuid` carry per-file identifiers.

## Samples
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| `tests/data/models/yolo/yolov5su.mnn` (local, private) | f3b744ab0f47542841bc9bd8958a5098317c572201ab426c747bf4fbe766632e | 36711788 | ExtraInfo.version `3.4.0` | local test data (`tests/data/models/yolo/`; sibling of `.onnx`, `.pt`, `.tflite`) | Ultralytics terms: AGPL-3.0 (model metadata says so); not redistributed | Ultralytics 8.4.8 export `yolov5su` to MNN (`bizCode` JSON, see Inferences); `sourceType` = ONNX, so ONNX -> MNNConvert |

## Schema and family
- Schema: official, `.fbs`, Apache-2.0, shippable (already shipped as `data/fbs/mnn/`).
- Netron reader: yes (`source/mnn.js`).
- Family: FlatBuffers; parser to copy: `lazy/flatbuffers` (already used).

## Identification
- Magic / signature: **none** (no `file_identifier` in `MNN.fbs`; bytes 4-7 are the vtable header, not text). Identification is by extension or structure.
- Cheap structural checks (<=4 KiB head), all hold on the local sample (see Inferences): `u32 @0` = root table offset `R`, small (0x20 here) and `< size`; `i32 @R` = soffset `S`, vtable at `R - S` (here 4, i.e. immediately after the root offset) with `u16` vtable length `4 + 2*nfields` (0x1c = 12 fields = `MNN.Net` field count), `u16` table length (0x24), each slot `<` table length; `sourceType` (slot 6) <= 4, `usage` (slot 9) <= 2, `preferForwardType` (slot 5) <= 7; `mnn_uuid` (slot 11) is a 36-char UUID string when present. Tail: converter output tends to end with the `bizCode`/`ExtraInfo` strings and nested buffer (last ~4 KiB) - sample-specific.
- Distinguish from: other FlatBuffers models (TFLite `TFL3` at 4, MSLite `MSL2`), which have identifiers; MNN has none so a generic flatbuffer root cannot be told from MNN by magic.
- Probe design: Rank.EXTENSION (`.mnn`), plus weak structural signal below.

## File map
Only what the 4 KiB head/tail windows of `yolov5su.mnn` (36711788 bytes) show; all unconfirmed beyond that. Not every byte is accounted for; the full map is Phase B.
| Offset | Length | Name | Type/Encoding | Evidence | Parsed? |
| --- | --- | --- | --- | --- | --- |
| 0x0 | 4 | root offset (= 0x20) | u32 LE | E2 | schema-driven |
| 0x4 | 28 | `Net` vtable (12 slots) | flatbuffers vtable | E2 | schema-driven |
| 0x20 | 36 | `Net` table | flatbuffers table | E2 | schema-driven |
| 0x44 | 4+36 | `mnn_uuid` string | UTF-8, len 36 | E2 | schema-driven |
| 0x70 | 4+210*4 | `tensorName` vector of 210 refs | vector of string offsets | E2 (length only) | schema-driven |
| 0x2338 | ? | `oplists` vector | vector of Op | E1 (offset only) | schema-driven |
| ... | | op tables, weights, names | | not read | |
| 0x2301ec6 (vtable), 0x2301ed0 (table) | not measured | `ExtraInfo` vtable+table, `version` "3.4.0", `buffer` (1960 bytes nested FB) | | E3 | schema-driven |
| 0x2302694 | 4+1745 | `bizCode` string (Ultralytics metadata JSON) | UTF-8 | E3 | schema-driven |
| 0x23026e9..EOF (36711788) | 3 | NUL terminator + pad (`00 00 00` after the last `}`) | padding | E2 | n/a |

## Structures
Schema-driven; the root is `MNN.Net` (upstream `MNN.fbs` l.584-599; `root_type Net`). No field
tables are reproduced here. Points that matter to a parser and that a source states
(unconfirmed on bytes unless noted):
- `Net` has 12 fields (bizCode, extraTensorDescribe, extraInfo, oplists, outputName,
  preferForwardType, sourceType, tensorName, tensorNumber, usage, subgraphs, mnn_uuid); the
  local sample's vtable has length 0x1c = 4 + 12*2, consistent (see Inferences).
- The converter writes with `ForceDefaults(true)` (`writeFb.cpp` l.524 of the local copy),
  so default-valued fields are normally present in converter output; hand-built or older files
  need not do so (unconfirmed).
- `ExtraInfo.buffer` is a *nested FlatBuffer*: the converter packs an `MNN.Extra` table into a
  separate `FlatBufferBuilder` and stores its bytes there (`writeFb.cpp` l.517-521). It is an
  `embedded:flatbuffers(MNN.Extra)` candidate region, to be parsed with the same schema, root
  `Extra`. `ExtraInfo.version` = converter `MNN_VERSION` string, `ExtraInfo.name` = an optional
  "auth code" (l.511-516).

## Tensors
**Metadata.** Two places. (1) Tensors are *named by index*: `Net.tensorName[i]` (and
`SubGraphProto.tensors[i]`, upstream `MNN.fbs` l.555-) gives names; ops refer to tensors only by index.
`Net.tensorNumber` is the declared count. (2) Optional per-tensor descriptions in
`Net.extraTensorDescribe` / `SubGraphProto.extraTensorDescribe`: `TensorDescribe{blob, index,
name, regions, quantInfo}`; `blob.dims/dataFormat/dataType` give shape, layout (`MNN_DATA_FORMAT`
NCHW=0, NHWC=1, NC4HW4=2, NHWC4=3, UNKNOWN=4, `Tensor.fbs`), dtype; `quantInfo` is
`TensorQuantInfo{scale, zero=0, min=-128, max=127, type:DataType}` (activation quant, per-tensor).
Netron indexes `extraTensorDescribe[index]` by position, not by the `index` field
(`mnn.js` l.110); whether the two always agree is unverified.

**Data.** Weights are not a tensor table; they live inside op parameters:
- constants: `Op{type=Const, main=Blob}`; `Blob` has typed vectors `uint8s/int8s/int32s/int64s/
  float32s/strings`, shape `dims`, `dataFormat`, `dataType` (`Tensor.fbs`). Netron picks the
  vector by dtype and reads fp16/bf16 from `uint8s` raw (`mnn.js` createTensor, l.377-392);
- Convolution/Deconvolution: `Convolution2D{common, weight:[float], bias:[float], quanParameter:
  IDSTQuan, symmetricQuan:QuantizedFloatParam, sparseParameter, external:[int64]}` (`CaffeOp.fbs`
  l.102-109); `InnerProduct{weight, bias, quanParameter}`; plus BatchNorm/Scale/PRelu float
  vectors (Netron handles these, `mnn.js` l.173-210; it deletes `quanParameter`/`symmetricQuan` instead of decoding them, l.180-181);
- **external**: `Blob.external:[int64] = [offset, bytes_size]`; `Convolution2D.external =
  [offset, weight_bytes_size, bias_bytes_size]` (schema comments; for quantized convs the runtime
  reads `external[2]` as the byte size of the `alpha` array, `ConvolutionCommon.cpp` l.612-625,
  so the third element is "alpha/bias bytes" depending on op). Offsets are into the sidecar file
  named by `Op.externalPath` (see Companion files).

**dtype (registry input).** `Blob.dataType`/`Attribute.type`/`TensorQuantInfo.type` use
`MNN.DataType : int` (`Type.fbs`; numbering mirrors TensorFlow's DataType). Values, confirmed
against the shipped `MNN.json`: 0 INVALID, 1 FLOAT (F32), 2 DOUBLE (F64), 3 INT32, 4 UINT8,
5 INT16, 6 INT8, 7 STRING, 8 COMPLEX64, 9 INT64, 10 BOOL, 11 QINT8, 12 QUINT8, 13 QINT32,
14 BFLOAT16 (BF16), 15 QINT16, 16 QUINT16, 17 UINT16, 18 COMPLEX128, 19 HALF (F16), 20 RESOURCE,
21 VARIANT. Netron's name mapping is `mnn.js:332-353`. Registry notes: QINT*/QUINT* carry no
scale in the dtype, the scale lives in `TensorQuantInfo` or in the op's `QuantizedFloatParam`;
for Blob data only uint8/int8/int32/int64/float32 have typed vectors, fp16/bf16 data is raw bytes
in `uint8s` (Netron), and `DT_FLOAT` is the default (`Blob.dataType: DataType = DT_FLOAT`).

**Compressed / quantized weight encodings** (all hang off `IDSTQuan` / `QuantizedFloatParam`):
- `IDSTQuan.type` (schema comment, `CaffeOp.fbs`): 1 = idstQuanInt8 (codebook + packed
  indices), 2 = idstSparseQuan, 3 = fp16, 4 = weightInt8 (plain int8 buffer). The runtime also
  tests `type == 8` for **external float32 weights** (`ConvolutionCommon.cpp` l.588), a value
  the schema comment does not list.
- Type 1 `buffer` layout as read by `ReadQuanData_c` (`ConvolutionCommon.cpp` l.26-43, 235-262,
  unconfirmed on bytes): `u8 ndim` (must be <= 4), `ndim x u16` dims (`u32` if
  `shapeInt32`), `u8 sampleCnt` (0 means 256), `sampleCnt x i8` codebook (sorted by the
  reader), then bit-packed indices of `idxBits = bits(sampleCnt)` each, `ceil(idxBits*count/8)`
  bytes; 4 and 8 bits are the "linear" fast paths, 4-bit nibble = index, minus 8 when
  dequantizing. `alpha:[float]` holds per-channel scale (and zero point pairs when
  `readType != 0` / asymmetric, l.788-791, unconfirmed). Related scalar fields: `useInt32`,
  `quantScale`, `scaleIn/scaleOut`, `aMaxOrBits`, `aMin`, `readType`, `has_scaleInt`,
  `shapeInt32`, `weightSize`, `index:[uint32]` (sparse).
- Type 3: `buffer` = IEEE half array; element count = `buffer_size / 2` (l.749-755).
- Type 4: raw int8 weights, count = buffer size (l.778-786); asymmetric flag derived from
  `readType != 0` or the "old type 4" test `aMin==0 && |quantScale|<1e-6` (l.788).
- Upstream master adds `IDSTQuan.alphaFp16:[ushort]` and `scaleStorage:ScaleStorageType`
  (FP32=0, FP16=1): alpha stored as fp16, and the scalar survives externalization (l.610-611,
  687-695; upstream `CaffeOp.fbs`). **The shipped schema lacks these.**
- `QuantizedFloatParam` (int8 *model* path, op types `ConvInt8=513`, `DepthwiseConvInt8=515`,
  `Int8ToFloat=514`, `FloatToInt8=517`, `EltwiseInt8=518`): `weight:[byte]`, `bias:[int]`,
  `scale:[float]` (channel-wise, int32*scale->int8), `tensorScale`, `method:QuantizeAlgo`
  (DEFAULT/OVERFLOW_AWARE/WINOGRAD_AWARE), `nbits=8`, `zeroPoint`, `outputZeroPoint`,
  `clampMin=-128`, `clampMax=127`, `winogradAttr`, `outputDataType=DT_INT8`, `floatzeros`.
- Converter switches that produce these: `--fp16` (conv weights as half), `--weightQuantBits`,
  `--weightQuantAsymmetric`, `--weightQuantBlock`, `--hqq`, `--saveExternalData`
  (`cli.cpp` l.169-191, 213, 375-404); a model over ~2000 MB is auto-externalized for non-MNN
  inputs (`writeFb.cpp` `_largeModel`, l.279-298).
- Byte-length formulas are *per encoding* and need the op's `common.{inputCount,outputCount,
  kernelX,kernelY}` for sizes in the external case (l.619-626); Phase B must derive and verify.

## Graph
Source for all of this: `MNN.fbs` upstream l.584-599 (Net), `Op`, `SubGraphProto`, and the
Netron reader. Shape:
- **Flat op list with tensor-index edges.** `Net.oplists:[Op]`, each `Op{inputIndexes:[int],
  outputIndexes:[int], main:OpParameter (union), name, type:OpType, defaultDimentionFormat=NHWC,
  externalPath}`. Edges are indices into `Net.tensorName` (same global index space, no
  separate edge table); order of `inputIndexes` is operand order. List order is the
  execution order (converter-sorted; not verified as topological).
- **Op type table**: `OpType : int`, positional numbering from 0 with explicit jumps (e.g.
  Raster=128, Plugin=256, Select=257, Attention=299..IndexedLinear=309, Extra=512,
  ConvInt8=513, While=600, If=601, LayerNorm=603, GridSample=604; upstream l.142-215). The
  `OpParameter` union (~120 members) is an independent numbering: union tag per op, so the
  parser needs both tables (shipped `MNN.json` has both). Many ops carry no parameter table.
- **Constants** are ops: `OpType.Const` with `main=Blob`, no inputs, one output
  (Netron folds single-use Consts into node inputs, `mnn.js` l.91-100). Net inputs are
  `OpType.Input` ops (`main=Input{dims, dtype, dformat}`, Netron `mnn.js` l.120-123); there is
  no explicit graph-input list. Graph outputs: `Net.outputName:[string]` (names, resolved
  through `tensorName`); Netron instead treats every tensor never consumed as an output.
- **Subgraphs**: `Net.subgraphs:[SubGraphProto]`, each with its own `name`, `inputs/outputs`
  (tensor ids local to the subgraph), `tensors:[string]` (local index = position), `nodes:[Op]`,
  `extraTensorDescribe`. Subgraph tensor indices are therefore **a separate index space** from
  the main `tensorName`. Netron's reader has no subgraph handling (no match in `mnn.js`).
- **Control flow**: `OpType.While` (600) with `WhileParam{cond_graph, body_graph (subgraph
  names), aliases_inputs:[StringVec], aliases_outputs:[string], aliases_updates:[StringVec]}`,
  and `OpType.If` (601) with `IfParam{then_graph, else_graph, aliases_inputs, aliases_outputs}`.
  Subgraphs are referenced **by name string**, and the alias lists map outer tensor *names*
  to subgraph tensor names (one outer input may feed several subgraph inputs). `LoopParam`
  (an `OpParameter` union member, upstream l.384; `OpType` has no `Loop` entry and the schema does not say which op type carries it, unverified; `RegionCommand` list with embedded `Op`, `loopNumber`,
  `inputIndexes/outputIndexes`, `extraTensorInfos`) is a third kind of nested structure: a
  region/loop program inside one op; also `TensorArray*` ops.
- **Graph-view friction**: (a) edges are by index in the main graph but by name in control-flow
  aliases; (b) two index spaces (main vs per-subgraph); (c) `RegionCommand.op` and `LoopParam`
  nest `Op` tables inside an op parameter; (d) `Raster`/`Region` ops carry `TensorDescribe.
  regions` (View offset/stride) as data-movement edges, not just index lists; (e) `Extra` /
  `Plugin` ops store opaque `info:[byte]` and attribute lists keyed by string.
- `Net.sourceType` (CAFFE, TENSORFLOW, TFLITE, ONNX, TORCH), `usage`
  (INFERENCE/TRAIN/INFERENCE_STATIC; `MNNTrain.TrainInfo` exists in `TrainInfo.fbs`).

## Provenance metadata
`Net.bizCode` (string, converter business code), `Net.mnn_uuid` (string; the sample has a
36-char UUID, see Inferences), `Net.sourceType`, `Net.preferForwardType` (CPU, METAL, CUDA,
OPENCL, AUTO, NNAPI, OPENGLES, VULKAN), `ExtraInfo{version, name, buffer}` (converter version
and auth code; `writeFb.cpp` l.511-521), per-op `Op.name`. No timestamps are known from
sources.

## Companion files and dependencies
- **`<model>.mnn.weight`** (external weight file, optional). The converter names it
  `config.MNNModel + ".weight"` (`writeFb.cpp` l.327) and the runtime default for a model loaded
  from file `F` is `F + ".weight"` (`Interpreter.cpp` l.97); callers can override
  (`setExternalFile`, l.195). Each op that has external data records `Op.externalPath` (string)
  (converter sets it to `modelFile + ".weight"`, `writeFb.cpp` l.131, 214); the string is the path as
  written at conversion time, so it may not match the actual file location (unverified how the
  runtime falls back when it is relative or missing). The file is a raw concatenation of
  weight bytes addressed by `[offset, size...]` int64 triples/pairs in the op parameter; no
  header was found in sources (unconfirmed). Used automatically when `--saveExternalData` is set
  or a non-MNN source exceeds ~2000 MB.
- No container beyond FlatBuffers is needed, so **no `pparse-cont:` task**. pparse has
  `lazy/flatbuffers` already. The sidecar is a "Companion-file sets" case (scanner `Claim`),
  and needs a way to hand a second raw `Extraction` to the Tensors view.
- Embedded: `ExtraInfo.buffer` = nested FlatBuffer (`MNN.Extra`); `Extra.info:[byte]` and
  `Plugin` payloads are opaque.

## Schemas
Shipped: `src/thirdparty/pparse/data/fbs/mnn/{MNN,CaffeOp,TensorflowOp,TFQuantizeOp,Type,
Tensor,ExtraInfo,TrainInfo,UserDefine}.fbs` plus flatc reflection JSON `MNN.json`
(root `MNN.Net`, 118 objects, 30 enums by python count; `file_ident` key present). Upstream is
**ahead** of the shipped copy: master `MNN.fbs` has OpType `RoPE=306`, `FusedLinear=307`,
`GatedRMSNorm=308`, `IndexedLinear=309`, new `AttentionParam` fields (`kv_shared_layer`,
`layer_index`, `kv_shared_layer_index`, `mhq_quant`, `output_c4`), new tables such as
`IndexedLinearParam{linears, inputMode, fusedActivation, routeWeight, routeEps, routeScale}` (upstream l.274-283), and `CaffeOp.fbs` has
`ScaleStorageType` + `IDSTQuan.alphaFp16/scaleStorage`; shipped `MNN.json` has no `RoPE`,
`scaleStorage` or `mhq_quant` (grep count 0). 75 differing lines in `MNN.fbs`, 12 in `CaffeOp.fbs`
(diff of the upstream raw copy vs the shipped copy, 2026-12-04). Consequences: files from recent
LLM exports may contain union members/op types/fields the shipped schema cannot decode (union
tag beyond the table ends or unknown op names) -> unknown values must stay opaque, not fail.
Upstream has no file identifier, no version stamp in the schema file itself.

## Inferences
Fingerprint check on the local sample (head 4 KiB and tail 4 KiB only, `python -I`), 2026-12-04:
1. **File is an `MNN.Net` FlatBuffers table with no file identifier.** Evidence E3: root offset 0x20; soffset 0x1c gives vtable at 4 with length 28 = 4 + 2*12 (upstream `Net` has 12 fields) and table length 36; `sourceType`=3 (ONNX, `NetSource`), `usage`=0, `preferForwardType`=0, `tensorNumber`=0 (present at its default, consistent with converter `ForceDefaults(true)`), `tensorName` vector length 210 at 0x70, `mnn_uuid` at 0x44 = `aa9ca5e0-c874-42ab-b3f7-2de78f78b46a` (36 bytes). Counter-evidence checked: bytes 4-7 are not an ASCII identifier (they are `1c 00 24 00`, the vtable header), so MNN has no `file_identifier` and magic-based probing is impossible. `extraTensorDescribe` and `subgraphs` slots are absent (zero).
2. **`bizCode` holds a JSON string** of Ultralytics metadata (1745 bytes: description, author, date 2026-02-24, version 8.4.8, license, stride, task, imgsz, names, args, channels, end2end), E3 (tail window, offset 0x2302694 reached through the `Net` vtable slot 0 offset at 0x28). The name `bizCode` suggests a short code; here it is used as a free-form metadata carrier. This is a producer-specific use, not a format rule.
3. **`ExtraInfo` = {buffer (1960 bytes), version "3.4.0"}**, `name` absent, E3 (vtable at 0x2301ec6 = length 10, slots [4, 0, 8]); `buffer` begins `10 00 00 00 0c 00 10 00 ...`, i.e. a root offset of 0x10 followed by a vtable: a nested FlatBuffer, consistent with the converter packing an `MNN.Extra` table (`writeFb.cpp` l.517-521), E2 (not parsed).
4. `subgraphs` is absent (E2). Whether any op uses `externalPath`/`external` was **not** checked (ops not read); no `.mnn.weight` exists next to the sample, and the 36.7 MB size (about a float32 yolov5su) suggests inline weights, E1.

## Open questions / next session
- Run the existing parser on `yolov5su.mnn` and report coverage (opaque fraction); check how it reacts to an op/union tag unknown to the shipped schema, and refresh `MNN.json` from upstream master (`flatc --binary --schema --reflect-names ...`), keeping the license header (Apache-2.0).
- Decode `IDSTQuan` type 1/2/3/4/8 and `QuantizedFloatParam` on a small sample made with `MNNConvert --weightQuantBits 8/4`, `--fp16`, `--saveExternalData` (needs a CPU MNN build or the `MNN` PyPI wheel as an out-of-tree oracle; never a pparse dependency). Verify the type-1 buffer layout above and byte-length formulas against the runtime.
- Sidecar layout: is `.mnn.weight` a bare concatenation? what is in `external[1..2]` for each op kind (Convolution2D, Blob, Attention/MoE experts, `ConvolutionCommon.cpp` l.534, 588-625; `writeFb.cpp` l.253)? how `Op.externalPath` is resolved when relative.
- `Op.defaultDimentionFormat` default NHWC and `Blob.dataFormat`; do tensor shapes in converter output use NC4HW4 padded dims? unverified.
- Which `OpType` carries `LoopParam`; whether `While`/`If` subgraphs always exist in `Net.subgraphs`, and how subgraph name collisions are handled.
- Op list ordering (topological?) and whether `outputName` is always set.
- Version history: no format version in `Net`; check upstream tags for removed/renamed fields (`MNN.fbs` git history).
- Siblings with no task, not created: MNN training files (`MNNTrain.TrainInfo`), MNN LLM export bundles (`llm.mnn` + `llm.mnn.weight` + tokenizer/config; not read); MNN `.mnn.json` text form (Netron accepts a JSON `Net`, `mnn.js` l.9-12).

## Test vectors
`tests/data/models/yolo/yolov5su.mnn` (36711788 bytes, sha256 f3b744ab...6632e): root offset 0x20; vtable at 0x4 length 28; `mnn_uuid` = `aa9ca5e0-c874-42ab-b3f7-2de78f78b46a`; `sourceType` 3; `tensorName` length 210 at 0x70; `ExtraInfo.version` `3.4.0`; `bizCode` length 1745; expected tensor/op counts and coverage % are Phase B (not measured).

## What this doc adds beyond the existing parser
The parser (`view/mnn.py` -> `lazy/flatbuffers`, schema `data/fbs/mnn/MNN.json`) already walks the whole `Net`; it does not know (a) that the shipped schema lags upstream (new ops/fields), (b) how to read the nested/compressed byte payloads (`IDSTQuan.buffer` types 1/2/3/4/8, `QuantizedFloatParam`), (c) that weights may live in `<model>.mnn.weight` addressed by `external` triples, (d) that `ExtraInfo.buffer` is a nested FlatBuffer and `bizCode` may hold JSON, (e) the dtype/quantization registry input and the graph shape above (two index spaces, control flow by name). `docs/notes/mnn-notes.md` only records the flatc JSON recipe.

## Implementation (2026-12-22)

Code: `view/mnn.py` (tensors, graph, metadata, regions) over the existing FlatBuffers parse; schema refreshed from
upstream master (`MNN.fbs`, `CaffeOp.fbs`, `TensorflowOp.fbs`, additive changes only) with `data/fbs/mnn/build.sh`
(the script reproduced the previous `MNN.json` byte for byte before the refresh).

- Confirmed on 11 public Netron models (`MNN_SAMPLE_DIR`, not committed): all op types resolve, no dangling
  tensor indices. Several benchmark models ship without weights.
- Quantized weights: `symmetricQuan` (ConvInt8) and `IDSTQuan` types 3 (fp16) and 4 (int8) give typed tensors;
  codebook types 1/2 keep the encoded buffer. Exercised by the synthetic fixture and `blazeface_quant`.
- Sidecar `<model>.mnn.weight`: read only from beside the model; `Op.externalPath` is never followed. Layout from
  `writeFb.cpp`/`ConvolutionCommon.cpp` (Blob `[offset, bytes]`, Convolution2D `[offset, weight bytes, bias or
  alpha bytes]`, second segment right after the first). **No public sample uses it: synthetic fixture only.**
- `ExtraInfo.buffer` (nested `MNN.Extra`) is reported as an embedded region, not parsed.

Not done: IDSTQuan codebook decoding; sidecar layouts of Scale/LayerNorm/attention parameters.
