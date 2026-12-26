# pparse formats: difficulty and identification overview

Date: 2026-12-07. Built from the `FORMAT-<name>.md` docs and the Phase A table in `REPORT.md` (2026-12-04).
Those docs are the source of truth; this is a summary of them.

## How to read it

- **Order** is estimated difficulty, easiest first. It is a judgement from what the research found
  (schema, samples, magic, existing parser, blockers, effort size), not a score. It differs from the
  ranking in `REPORT.md`, which also weighs real-world use.
- **Model / effort** is `Phase B investigation → implementation`, using Opus 5.5 and Sonnet 5.5.
  The parser skill calls for Opus at high effort in Phase B; medium is suggested here where the layout is
  schema-driven or simple.
- **\*** after a name: Phase A status is `researched`, so nothing is confirmed on sample bytes.
- **†** in the last column: that signature comes from sources only.
- `@n` is a byte offset. Magic confirmed on a sample was often checked on only one or two files.

## Difficulty bands

| Rows | Band |
| --- | --- |
| 1-6 | Parser already exists; the work is closing known gaps |
| 7-19 | Small and unblocked: schema-driven or simple layout |
| 20-26 | Medium, with a published schema or several variants |
| 27-38 | Hand-written layouts, mostly multi-file sets |
| 39-45 | Needs a container parser first (TASK-18.x) |
| 46-54 | No sample or nothing confirmed on bytes (plus dot, not a model format) |
| 55-61 | Opaque, encrypted, undocumented or toolchain-blocked bodies |

## Formats

| # | Name | Model / effort | Possible extensions | Magic bytes / signature notes |
| --- | --- | --- | --- | --- |
| 1 | safetensors | Opus/med → Sonnet/med | `.safetensors`, `.safetensors.index.json` | No magic. u64 LE header length @0, `{` @8; sizes must add up to file size |
| 2 | tflite | Opus/med → Sonnet/med | `.tflite`, `.lite`, `.tfl` | `TFL3` @4 (FlatBuffers identifier) |
| 3 | mnn | Opus/med → Sonnet/med | `.mnn`, `.mnn.weight` | No magic. Extension plus FlatBuffers root/vtable plausibility |
| 4 | gguf | Opus/med → Sonnet/med | `.gguf` | `GGUF` @0, u32 version @4 (1-3) |
| 5 | onnx | Opus/high → Sonnet/med | `.onnx`, `.onnx_data`, `.onnx.data` | No magic. Usually starts `08 <ir_version> 12 <len>` (protobuf) |
| 6 | pytorch * | Opus/high → Sonnet/high | `.pt`, `.pth`, `.bin`, `.ptl`, `.pt2` | Zip `PK 03 04` with a `data.pkl` member. Legacy: pickled magic number `80 02 8a 0a 6c fc 9c 46 ...`† |
| 7 | catboost | Opus/med → Sonnet/med | `.cbm` | `CBM1` @0, u32 core size @4 |
| 8 | numpy | Opus/med → Sonnet/med | `.npy`, `.npz` | `93 4E 55 4D 50 59` (`\x93NUMPY`) @0; `.npz` is a zip of `.npy` |
| 9 | mslite | Opus/med → Sonnet/med | `.ms`, `.bin` | `MSL2` / `MSL1` @4†; the MSL0 sample has no identifier |
| 10 | kann | Opus/med → Sonnet/med | `.kgraph`, `.kann`, `.bin` | `KaNN` @4 |
| 11 | xmodel | Opus/med → Sonnet/med | `.xmodel` | No magic. Protobuf: graph name (field 1), then op nodes (field 5) |
| 12 | uff | Opus/med → Sonnet/med | `.uff`, `.pb`, `.pbtxt`, `.uff.txt` | No magic. Protobuf, typically starts `08 01 10 01 1a` |
| 13 | bigdl | Opus/med → Sonnet/med | `.bigdl`, `.model` | No magic. Protobuf with `com.intel.analytics.bigdl.*` type strings |
| 14 | caffe | Opus/med → Sonnet/med | `.caffemodel`, `.prototxt`, `.pbtxt`, `.binaryproto`, `.solverstate` | No magic. Protobuf, `0a` first in samples; text form has `layer {` |
| 15 | sentencepiece | Opus/med → Sonnet/med | `.model`, `.vocab`, `.spm.fb` | No magic. `.model` starts `0A <len>` (repeated `pieces`) |
| 16 | onednn | Opus/med → Sonnet/med | `.json` | No magic. JSON identified by key names |
| 17 | lightgbm | Opus/med → Sonnet/med | `.txt`, `.model`, `.pkl` | `tree\n` @0, then `version=v<N>` |
| 18 | transformers | Opus/med → Sonnet/med | `.json`, `.index.json` | No magic. JSON keys (`architectures`, `model_type`, `weight_map`) |
| 19 | barracuda | Opus/med → Sonnet/med | `.nn` | No magic. int64 LE version @0 (small value, e.g. 16) |
| 20 | executorch | Opus/med → Sonnet/med | `.pte` | `ET12` @4, optional `eh00` @8 |
| 21 | dlc | Opus/med → Sonnet/med | `.dlc`; members `model`, `model.params` | Zip; `model` member starts `D5 0A`, FlatBuffers `NETD` identifier |
| 22 | megengine | Opus/high → Sonnet/med | `.mge`, `.tm`, `.pkl` | `mgv2` @8; `mgbtest0`, `MGBC`†, `MGBS`†, `packed_model`† @0 |
| 23 | coreml | Opus/high → Sonnet/high | `.mlmodel`, `.mlpackage`, `.mlmodelc`, `weight.bin` | No magic on `.mlmodel` (`08 <ver> 12`); `weight.bin` blob entries marked `0xDEADBEEF` |
| 24 | caffe2 | Opus/med → Sonnet/med | `.pb`, `.pbtxt`, `.prototxt` | No magic. Protobuf field-number and wire-type heuristic |
| 25 | paddle | Opus/high → Sonnet/high | `.pdmodel`, `.pdiparams`, `.pdparams`, `.pdopt`, `.json`, `.nb` | Five variants. ProgramDesc starts `0a`; tensor stream starts with 16 zero bytes; PIR JSON has `"magic":"pir"` |
| 26 | mediapipe | Opus/med → Sonnet/med | `.task`, `.binarypb`, `.pbtxt`, `.tflite` | `.task` is a stored zip (`PK` @2 in the sample); `.tflite` has `TFL3` @4 |
| 27 | mxnet | Opus/high → Sonnet/med | `-symbol.json`, `.params`, `.mar` | u64 LE `0x112` @0 (`.params`); `.mar` is a zip |
| 28 | ncnn | Opus/high → Sonnet/med | `.param`, `.param.bin`, `.bin` | Text begins with ASCII `"7767517"`; binary `DD 85 76 00`†; `.bin` has no magic |
| 29 | nnef | Opus/high → Sonnet/med | `.nnef`, `.dat`, `.tgz`, `graph.quant` | `4E EF` @0 (`.dat`); graph text starts `version <x.y>;`† |
| 30 | tnn | Opus/high → Sonnet/med | `.tnnproto`, `.tnnmodel` | `02 00 BC FA` or `04 00 BC FA`† @0; proto first line holds the ASCII digits `"4206624770"` (0xFABC0002) or `"4206624772"` (0xFABC0004)† |
| 31 | openvino | Opus/high → Sonnet/med | `.xml`, `.bin`, `.blob` | XML root `<net ... version="11">`; `.bin` has no header; blob `OVBLS` / `OVWSH`† |
| 32 | darknet | Opus/high → Sonnet/med | `.cfg`, `.weights` | No magic. Three small int32 versions @0; cfg starts `[net]` |
| 33 | kmodel | Opus/high → Sonnet/med | `.kmodel` | `LDMK` @0 (V4+); V3 is only `03 00 00 00` |
| 34 | mlnet | Opus/high → Sonnet/med | `.zip`, `.mlnet` | Zip with `TransformerChain` or `Predictor` entries and `Model.key` |
| 35 | dl4j | Opus/high → Sonnet/med | `.zip` | Zip with `configuration.json` + `coefficients.bin` (big-endian Java header) |
| 36 | torch | Opus/high → Sonnet/med | `.t7`, `.net` | No magic. Tagged Lua object stream, often `04 00 00 00`; also ASCII form |
| 37 | espresso | Opus/high → Sonnet/med | `.espresso.net`, `.espresso.shape`, `.espresso.weights` | No magic; JSON, or `pbze`† @0 |
| 38 | acuity | Opus/med → Sonnet/med | `.json`, `.data`, `.quantize` | No magic. JSON with `MetaData` and `Layers`. Weights need the licensed toolkit |
| 39 | xgboost | Opus/high → Sonnet/med | `.json`, `.ubj`, `.model`, `.bin`, `.txt` | UBJSON `{L` + int64 7 + `learner`; legacy `binf`; dump `booster[0]:`. Needs UBJSON (18.10) |
| 40 | flax | Opus/high → Sonnet/med | `.msgpack`, extensionless checkpoints | No magic. MessagePack map. Needs msgpack (18.4) |
| 41 | flux | Opus/high → Sonnet/med | `.bson` | No magic. int32 @0 equals file size. Needs BSON (18.3) |
| 42 | hickle | Opus/high → Sonnet/med | `.hkl`, `.h5` | HDF5 `89 48 44 46 0D 0A 1A 0A`, `hickle` root attributes. Needs HDF5 (18.1) |
| 43 | keras | Opus/high → Sonnet/med | `.h5`, `.hdf5`, `.keras`, `.weights.h5` | HDF5 signature, or zip for `.keras`. Needs HDF5 (18.1) |
| 44 | nnabla | Opus/high → Sonnet/high | `.nnp`, `.nntxt`, `.protobuf`, `.h5`, `.nnb` | No magic. `.nnp` is a zip; text starts `network {`. Needs 18.1, 18.2 |
| 45 | tf | Opus/high → Opus/med | `.pb`, `.meta`, `.pbtxt`, `.index`, `.data-*`, `.ckpt` | No magic on `.pb`; `.index` table magic is in the last 8 bytes. Needs 18.2, 18.6, 18.7, Snappy |
| 46 | armnn * | Opus/med → Sonnet/med | `.armnn`, `.json` | `ARMN` @4†. No sample |
| 47 | circle * | Opus/med → Sonnet/med | `.circle`, `.json` | `CIR0` @4†. No sample |
| 48 | om * | Opus/high → Sonnet/high | `.om` | `IMOD` or `PICO` @0†. Parser exists but there is no sample |
| 49 | dot * | Opus/med → Sonnet/med | `.dot`, `.gv` | Text: `digraph` / `graph ... {`† |
| 50 | cntk * | Opus/high → Sonnet/med | `.model`, `.dnn`, `.cmf`, `.cntk` | v1: UTF-16LE `BCN` + NUL†; v2: bare protobuf. No sample |
| 51 | mlir * | Opus/high → Sonnet/high | `.mlirbc`, `.mlir` | `ML EF 52` @0†; text form has no magic |
| 52 | tengine * | Opus/high → Sonnet/med | `.tmfile` | No magic†; u16 major version 2 @0. No sample |
| 53 | weka * | Opus/high → Sonnet/med | `.model`, `.model.gz` | `AC ED 00 05`† (Java serialization). Needs 18.9; no sample |
| 54 | tvm * | Opus/high → Sonnet/med | `.json`, `.params`, `.so`, `.tar` | `.params` magic `B7 9C 04 05 4F 8D E5 F7`†. Needs ELF (18.8); no sample |
| 55 | rknn | Opus/high → Opus/med | `.rknn`, `.nb` | `RKNN` @0; `RKNX`†, `CYPTRKNN`† (encrypted) |
| 56 | qnn | Opus/high → Opus/med | `_net.json`, `.bin`, `.serialized.bin`, `.so`, `.dll` | JSON `model.cpp` key; weights are a tar of `.raw`; context binary has 16-byte signatures† |
| 57 | hailo | Opus/high → Opus/med | `.hef`, `.har`, `.hn` | HEF `01 48 45 46` @0. HAR samples need the toolchain |
| 58 | nnc | Opus/high → Opus/med | `.nnc` | Two formats: `ENNC` @4 (one synthetic sample); MPEG NNR has no magic† |
| 59 | cambricon | Opus/high → Opus/med | `.cambricon`, `.cambricon_twins` | `cambricon_offline` or `7F 4D 45 46` (`\x7fMEF`) @0 |
| 60 | vnnmodel | Opus/high → Opus/med | `.vnnmodel` | `2F 4E 00 00` @0, `VNModelInfoArr` string near the start |
| 61 | tensorrt | Opus/high → Opus/med | `.engine`, `.plan`, `.trt`, `.trtmodel` | `ptrt` at engine start (`ftrt`†); body undocumented and device-locked |
