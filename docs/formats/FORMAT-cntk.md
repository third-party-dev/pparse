# FORMAT: cntk

Resolution: "cntk" = Microsoft Cognitive Toolkit model files. Two unrelated on-disk formats share the name: **v1** (legacy ComputationNetwork binary, UTF-16 section markers) and **v2** (a protobuf `CNTK.proto.Dictionary`, the current `Function.save()` output). `.cntk` is, per the repo's own examples, normally a training *config* text file, not a model (see Open questions).

Status: graph   Updated: 2026-12-22
Blocked: none (v2 needs only the existing protobuf state machine; v1 needs a new hand-written marker/record reader; no missing container)
Producer(s): CNTK 1.x and 2.x (repo archived/maintenance mode; last model-format version CNTK_MODEL_VERSION_31 for v1, CompositeFunction serialization version 3 for v2)        Extensions: .model (primary), .dnn, .cmf, .cntk (see Identification)        Backlog: TASK-28

Priority note: Phase A: status=researched schema=official netron=yes samples=none blockers=none family=Protobuf graph (+ weights inside or beside) effort=M

## Sources
Access date for all web sources: 2026-12-04. Line numbers are from the `master` copy fetched that day (files are stable: repo archived).

| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| Netron `source/cntk.js` (local checkout dd82f5d), 1129 lines | RE reader, validated against real files (unconfirmed by us) | v1 signature (l.9), v2 detection by first two pb tags (l.15), full v1 reader `ComputationNetwork` (l.592-958, op payloads l.607-872) incl. per-node-type payloads and version gates, `BinaryReader` (l.960-1110), v2 graph build (l.172-250) | MIT (Lutz Roeder). Only float32 initializer data is surfaced for v2 (l.475); half/Int8/Int16 are not handled. v1 matrix data is skipped, not read (l.1066-1078). |
| Netron `source/cntk-proto.js` (346 lines) | generated from official proto | message decoders for the v2 Dictionary | identical field numbers to the official `.proto` (checked by eye) |
| Netron `source/cntk-metadata.json` | RE | op id -> name/category/inputs for v2 ops; op names for v1 | MIT |
| https://github.com/microsoft/CNTK/blob/master/Source/CNTKv2LibraryDll/proto/CNTK.proto (108 lines) | official | the whole v2 on-disk schema (NDShape, Axis, NDArrayView, Vector, Dictionary, DictionaryValue) | MIT. Raw: https://raw.githubusercontent.com/microsoft/CNTK/master/Source/CNTKv2LibraryDll/proto/CNTK.proto |
| https://github.com/microsoft/CNTK `Source/ComputationNetworkLib/ComputationNetwork.cpp` l.114-215 (save), l.236-251 (`GetModelVersion`), l.254-420 (load) | official source | v1 file layout: markers, node list, relation list, root-node groups | MIT |
| same repo `Source/ComputationNetworkLib/ComputationNode.h` l.33-65 | official source | v1 model version history (1..31) with one-line change notes | MIT |
| same repo `Source/Common/fileutil.cpp` l.745-766, `Source/Common/File.cpp` l.377-455, 550-600, `Source/Common/Include/File.h` l.158-166 | official source | wide strings written as 2-byte code units + 2-byte NUL; markers are such strings; scalars written via `fput` | MIT |
| same repo `Source/Math/Matrix.cpp` l.602-660, `Source/Math/CPUMatrix.h` l.525-559 | official source | v1 matrix record: `'d'`/`'s'` tag, `BMAT`, elem size, name, format, rows, cols, raw elements, `EMAT` | MIT |
| same repo `Source/CNTKv2LibraryDll/BackCompat.cpp` l.570-588, 694-730 | official source | v1-vs-v2 discrimination (8-byte `BCN` marker), element-type detection for pre-v7 models | MIT |
| same repo `Source/CNTKv2LibraryDll/Function.cpp` l.485-526 | official source | `Function.save/load`: v2 = `Serialize()` Dictionary streamed as-is; load sniffs legacy marker first | MIT |
| same repo `Source/CNTKv2LibraryDll/Serialization.cpp` l.31, 735-756, 782-830, 397-470 | official source | the >2 GB variant of v2 (magic `0x636e746b`, metadata length, proto, then raw tensor payloads) | MIT |
| same repo `Source/CNTKv2LibraryDll/Serialization.h` l.14-54, `CompositeFunction.h` l.420, `CompositeFunction.cpp` l.38-47, 100-135, 195, 231 | official source | dictionary key names (`version`, `type`, `uid`, `root`, `primitive_functions`, `inputs`, `block_function_*`, ...), `CompositeFunction` version = 3 | MIT |
| same repo `Source/CNTKv2LibraryDll/API/Internals/PrimitiveOpType.h` (op ids 0..97, "append only") | official source | v2 op enum | MIT |
| https://github.com/microsoft/CNTK/blob/master/PretrainedModels/Image.md | official | list of downloadable `.model` files (ResNet20/110 CIFAR10, ResNet18-152 ImageNet, AlexNet, InceptionV3, VGG ...) | URLs under `www.cntk.ai/Models/...` |
| https://github.com/nietras/CntkProtoSharp (README) | unofficial, working code | confirms a v2 `.model` parses directly as `CNTK.proto.Dictionary` (`ParseFromFile("ResNet20_CIFAR10_CNTK.cntk.model")`) | MIT; note it names the file `*.cntk.model` |
| https://github.com/microsoft/CNTK (README), docs https://docs.microsoft.com/en-us/cognitive-toolkit/ | official | project status, other export paths (ONNX, Keras backend) | ident/extensions.py already links these |

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| v1: `BVersion` = 1..31 (uint64; absent => 1) (ComputationNetwork.cpp l.239-243; ComputationNode.h l.33-65) | CNTK 1.x to 2.x BrainScript/NDL (`.model`, `.dnn`) | per-version gates listed in ComputationNode.h: 7 adds per-node precision tag, 8 dynamic axis on inputs, 13 batch-norm layout, 16/17 dropout RNG state, 18 dilation, 20-27 conv/pool/slice/reduce additions, 31 Cast node ("half,float" precision tags). Loader rejects files newer than its own version (ComputationNetwork.cpp l.245-246). Netron's reader gates on the same numbers (cntk.js l.607-872). | none local |
| v2: `Dictionary.version` plus per-object `version` keys; CompositeFunction `s_serializationVersion = 3` (CompositeFunction.h l.420) | CNTK 2.0+ `Function.save(path)` (default format CNTKv2, Function.cpp l.485-495) | v2 op enum is append-only (PrimitiveOpType.h footer); earlier serialization versions not documented in what we read | none local |
| v2, large-model variant | same | when payload would exceed INT_MAX the file is `u32le 0x636e746b ("ktnc" in file order 6b 74 6e 63)`, `u32le len(proto)`, proto, then raw tensor payloads outside the proto (Serialization.cpp l.31, 743-756, 801-812) | none |

## Samples
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| none local (searched PKG/tests for .model/.dnn/.cmf/.cntk by name: none) | - | - | - | - | - | - |
| ResNet20_CIFAR10_CNTK.model (public, not downloaded; size unknown) | - | - | v2 (CntkProtoSharp README parses it as Dictionary) | https://www.cntk.ai/Models/CNTK_Pretrained/ResNet20_CIFAR10_CNTK.model (Image.md l.77) | unconfirmed (CNTK repo is MIT; model license not stated in Image.md) | trained with `TrainResNet_CIFAR10.py --network resnet20` |

Download attempt on 2026-12-04: `curl` to www.cntk.ai failed TLS verification (certificate subject mismatch), so the host looks abandoned; nothing was fetched and no fingerprint check was done. Producing tiny samples: `pip install cntk` is old (Python 3.6 era); a 1-layer model via `cntk.layers.Dense(2)(cntk.input_variable(3)).save("t.model")` is the usual route (CNTK Python API; unconfirmed it still installs). v1 samples need the BrainScript `cntk.exe`, or the Azure URLs above (Caffe_Converted models are v1-era conversions, unconfirmed).

## Schema and family
- Schema: **official** for v2 (`CNTK.proto`, proto3, MIT, 108 lines): shippable under `data/proto/` as the editable `.proto` plus generated descriptor, like the ONNX one. v1: **none** (layout only in C++ source and Netron's reader); needs a hand-written layout.
- Netron reader: yes: `source/cntk.js`, `source/cntk-proto.js`, `source/cntk-metadata.json`.
- Family (SKILL §4): v2 = "Protobuf graph (+ weights inside or beside)" -> copy `lazy/protobuf` + `lazy/onnx` (schema as data, generic state machine). v1 = none(custom UTF-16 marker-delimited sequential stream); closest in spirit to `lazy/om` for its sequential, version-gated records but no table/offset index exists (walk the stream).

## Identification
- v1 magic: `42 00 43 00 4e 00 00 00` at offset 0 = UTF-16LE "BCN" + NUL (Netron cntk.js l.9; BackCompat.cpp l.570; ComputationNetwork.cpp l.134). Strong (E5 once confirmed on a sample).
- v2: no magic. File is a bare `Dictionary` protobuf. First bytes should be field 1 varint (tag `08`) then field 2 length-delimited (tag `12`) when `version` is non-zero (proto3 omits a zero `version`, so tag 2 may come first); Netron's test is "first-seen tags: field1 wire 0, field2 wire 2" (cntk.js l.15). Weak signal; combine with extension and with successful decode: top-level `data` map containing keys such as `type`="CompositeFunction", `uid`, `root`, `inputs`, `primitive_functions` (CompositeFunction.cpp l.195, 231; Serialization.h l.14-54).
- v2 large variant: first four bytes `6b 74 6e 63` ("ktnc"), then u32le length, then the proto (Serialization.cpp l.31, 801-812). Netron would not recognise it (0x6b = field 13 wire type 3).
- Cheap structural checks (<=4 KiB head, optional tail): v1: after `BCN`, `BVersion` marker, u64 version in 1..31, `EVersion`, u64 node count, `BNodeList` (cntk.js l.599-604). Tail: v1 file ends with marker strings `ERootNodes`, `ECN` each followed by a UTF-16 NUL (ComputationNetwork.cpp l.205-207) -> the last 6 bytes are `43 00 4e 00 00 00`; unconfirmed on a sample. v2: tail has no marker.
- Extensions: `.model` is overloaded (Netron registers the same ext for lightgbm, sklearn, ...; view.js l.7295-7299; sentencepiece `.model` is also protobuf, so a bare "first tags" check can collide), so never claim on extension alone. `.dnn` is the old v1 convention (unconfirmed); `.cntk` in the CNTK repo is a BrainScript config (e.g. Examples/Image/Classification/ConvNet/BrainScript/ConvNet_MNIST.cntk sets `modelPath`), not a model; `.cmf` has no source in what we read (ident/extensions.py lists it; Netron registers it, view.js l.7299, but we found no CNTK doc for it). CntkProtoSharp's README uses `*.cntk.model` for a v2 file.
- Distinguish from: other protobuf files that may start with a varint field 1 (e.g. ONNX `.onnx`) and from other `.model` protobufs (sentencepiece) or pickles/text (lightgbm, sklearn); field-number facts for those formats are not checked here. The discriminator is a clean schema-driven decode as `Dictionary` whose map entries carry `DictionaryValue` messages (field 2 enum `value_type`), plus the CompositeFunction keys above.
- Probe design: v1 Rank.MAGIC. v2 Rank.STRUCTURE (decode as Dictionary, check `type`=="CompositeFunction" or presence of `primitive_functions`), Rank.EXTENSION fallback; ktnc variant Rank.MAGIC. Weak signals: `.model`/`.dnn` ext, first tags 1/0 then 2/2.

## File map
Not covered in breadth pass beyond the following source-stated skeletons (all unconfirmed on a sample).

v1 (ComputationNetwork.cpp l.114-207; "M" = UTF-16LE marker/string with 2-byte NUL; u64 = size_t as written by `fput`, assumed 8 bytes per Netron's `uint64`):
`M"BCN"`, `M"BVersion"`, u64 version, `M"EVersion"`, u64 numNodes, `M"BNodeList"`, numNodes x { [version>=7] M precision ("float"/"double"/"half"/ cast tags "half,float" etc.), M opName, M nodeName, node-specific payload (op-dependent, version-gated; LearnableParameter ends in a `d`+`BMAT` matrix record) }, `M"ENodeList"`, `M"BRelation"`, numNodes x { M nodeName, u64 nChildren, nChildren x M childName }, `M"ERelation"`, `M"BRootNodes"`, optional groups `BFeatureNodes`/`BLabelNodes`/`BCriterionNodes`(legacy `BCriteriaNodes`)/`BEvalNodes`/`BOutputNodes`, each { u64 count, count x M name }, then `M"ERootNodes"`, `M"ECN"`. Node order is `m_nameToNodeMap` iteration order (not meaningful).

v2: `Dictionary` protobuf only (whole file) or the "ktnc" variant: `u32 magic`, `u32 len`, proto[len], then raw tensor payloads in the order the NDArrayView messages appear (Serialization.cpp l.397-470, 743-756). Element encoding of the trailing payloads is `WriteData<T>`/`WriteInt8Data`/`WriteInt16Data` (not read; open question).

## Structures
- v2 schema: take from CNTK.proto verbatim at implementation time (not duplicated here). Salient facts: `Dictionary{version=1 u64, data=2 map<string,DictionaryValue>}`; `DictionaryValue{version=1, value_type=2 enum, oneof value 3..13}`; `NDArrayView{data_type=1, storage_format=2, shape=3, oneof values: float_values=4 (packed float), double_values=5, bytes_value=6, sint32_values=7 (packed sint32)}`; `NDShape{shape_dim=1 packed u64}`; `Axis{static_axis_idx=1, name=2, is_ordered_dynamic_axis=3}` (CNTK.proto l.10-108).
- v2 object model (all keys inside nested Dictionaries): root = CompositeFunction dict (`type`, `root`, `uid`, `name`, `inputs` = Vector of Variable dicts, `primitive_functions` = Vector of function dicts) (CompositeFunction.cpp l.38-47, 195, 231; key names Serialization.h l.14-54). Variable dict keys: `kind`, `data_type`, `shape`, `dynamic_axis`, `is_sparse`, `needs_gradient`, `name`, `uid`, `value` (NDArrayView for parameters/constants). Function dict keys: `uid`, `op` (id), `inputs` (uids, outputs referenced as `<uid>_Output_<n>`, per Netron l.172-340), `attributes`, `name`; block functions (op 57) add `block_function_composite`, `block_function_op_name`, `block_function_composite_arguments_map_keys/values`. Variable kinds (Netron cntk.js l.179 comment): 0 input, 1 output, 2 parameter, 3 constant, 4 placeholder (unconfirmed against `VariableKind` enum, not fetched).
- v1 matrix record (CPUMatrix.h l.545-558; Matrix.cpp l.648): `u8 'd'`, `M"BMAT"`, u64 elemSize (4 or 8), M name ("unnamed"), i32 format, u64 rows, u64 cols, rows*cols elements of elemSize bytes (written one by one, native/little-endian), `M"EMAT"`. Sparse `'s'` is not implemented for CPU saves (Matrix.cpp l.652-657; Netron l.1079).
- v1 shapes (TensorShape): u32 rank, then rank x u32 dims; a legacy layout form is accepted for InputValue (Netron cntk.js l.1086-1107, `shape(acceptLegacyFormat)`); unconfirmed against C++.
- v1 per-node payloads: see Netron `op.*` constructors (cntk.js l.607-872); not reproduced.

## Tensors
- v2: parameters/constants are Variable dicts whose `value` is an `NDArrayView` (data_type, storage_format Dense/SparseCSC/SparseBlockCol, shape, values in one of 4 oneof fields). Data lives inline in the protobuf (packed float/double, `bytes_value`, packed sint32) unless the "ktnc" variant, where it trails the proto (see File map). dtype enum: Unknown 0, Float 1, Double 2, Float16 4, Int8 5, Int16 6 (value 3 skipped) (CNTK.proto l.22-29). Which oneof field carries Float16/Int8/Int16 values: not stated in what we read (open question). Shape order: CNTK stores shapes column-major style (first dim fastest); Netron displays `shape_dim` as given. Layout/stride rules unconfirmed.
- v1: tensor = LearnableParameter node (`learningRateMultiplier` f32, TensorShape sampleLayout, matrix record) (cntk.js l.634-642, `op.LearnableParameter`); data is the raw element array inside `BMAT`...`EMAT`: offset known only by walking the stream; length = elemSize*rows*cols. dtype: per-node precision string "float"/"double"/"half" (empty before version 7: element size read from `BMAT`, BackCompat.cpp l.694-730).
- dtype registry mapping (decision-2): F32, F64, F16, I8, I16 (v2 enum); v1 adds no further types. Quantization: none found in format.

## Graph
- v1: flat node list (op name string, node name) + separate relation list: node name -> ordered child (input) names; names are the edge keys. Cycles exist via `PastValue`/`FutureValue` nodes (recurrence), so a graph view must not assume a DAG. Root groups: feature, label, criterion, eval, output (ComputationNetwork.cpp l.151-207). Op set is open-ended C++ node classes (Netron implements 41 distinct node types; unsupported ones throw, cntk.js l.886): unknown node types have unknown payload size, so a v1 walk must stop at the first op it cannot size and mark the rest opaque.
- v2: `primitive_functions` list with `op` enum ids (0..97; append-only list in PrimitiveOpType.h), inputs as variable uids, outputs named `<function uid>_Output_<i>`; graph inputs = Variables of kind input; parameters/constants carry values. Block functions (op 57 `Block`) wrap a sub-composite (nested `block_function_composite` root uid + argument map) = subgraphs (Netron cntk.js l.186-230). Recurrence uses Placeholder variables inserted at save time to break cycles (CompositeFunction.cpp l.100-135).
- Control flow: none beyond recurrence (PastValue/FutureValue ops 37/38) and sequence ops.

## Provenance metadata
Not covered in breadth pass. Source-stated: none found; v1 has only the model version number; v2 has per-dict `version` and function/variable `name`/`uid` strings (uid generation scheme not checked).

## Companion files and dependencies
- No pparse container is needed: v2 is plain protobuf (existing `lazy/protobuf`), v1 is a custom stream. No `pparse-cont:` task created or updated.
- Training checkpoints (`*.ckp`, `*.ckp.ckp`) and v2 trainer state are also Dictionary protobufs (Serialization.h keys `smoothed_gradients`, `minibatchCount`, ...); not researched further.
- ONNX export (`Function.save(format=ONNX)`) writes `.onnx`, handled by the ONNX parser; out of scope.

## Schemas
None shipped yet. Plan: ship `CNTK.proto` (MIT, upstream commit to be pinned at implementation time) under `data/proto/cntk/` with its generated descriptor, per SKILL §2.4; license text must accompany it.

## Inferences
None (no sample checked). Negative finding: no local sample and www.cntk.ai TLS verification failed on 2026-12-04, so no fingerprint check was possible.

## Open questions / next session
- Obtain one v1 and one v2 sample (<=5 MB): check the `BCN` magic, u64 width of `size_t` fields (assumed 8 from Netron `uint64`, not from the C++ which writes `size_t`; Windows/Linux 64-bit both 8), and tail `ECN`.
- Which `NDArrayView` oneof field holds Float16/Int8/Int16 data; confirm in `Serialization.cpp` `CopyNDArrayViewDataToProtos` (not read).
- VariableKind enum and Variable/Function dict key sets: confirm from `Variable.cpp`/`PrimitiveFunction.cpp` (Variable.cpp was fetched but not read).
- Meaning of `.cmf` and whether `.dnn` appears in v2 docs; keep `.cntk` out of the model-claim list (it is config text).
- `ktnc` variant: payload element encoding and ordering.
- Decide whether v1 support is worth it (L effort: 41+ node types with version-gated payloads, unknown types block the stream) versus v2 only (S-M).
- Whether `v1` `BVersion` precedes `BCN` ambiguity: loader treats `BVersion` as optional (version 1 default, ComputationNetwork.cpp l.239-243).

## Test vectors
Not covered in breadth pass (no sample).

## Implementation (2026-12-22)

Code: `lazy/cntk/`, `view/cntk.py`, `data/proto/cntk.proto` + `.pb` (`LICENSE-cntk.txt`, MIT); CLI `pparse cntk view`.

- Confirmed on 19 public Netron models (10 v2, 9 v1 `.dnn`/`.cmf`; `CNTK_SAMPLE_DIR`, not committed): every
  node gets an op type, no unresolved edges, tensor byte lengths match the shapes.
- Schema change: `FloatValues.value` / `DoubleValues.value` are declared `bytes` (same wire encoding as packed
  float/double) so weight data stays unread and keeps its file offset.
- v1: header, every `BMAT`...`EMAT` matrix, relations and root groups are read. Per-op payloads are not decoded
  (opaque `node records` region); a node's op type is found as the op name written before its node name
  (inferred, E3). Versions seen: 10, 14, 18, 31.
- v2 `ktnc` (large) variant: **synthetic only**; payload region is opaque and its tensors are not mapped.
- Not decoded: sparse arrays, Int8/Int16 (varint) values.
- Graph outputs in v2 are results no other node consumes.
- Test fixtures are written from the layouts above (`tests/labs/cntk/`), not produced by CNTK.
