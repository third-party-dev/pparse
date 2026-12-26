# pparse format schedule, revision 2

**Status snapshot · 2026-12-23 · updates [FORMAT-SCHEDULE.md](FORMAT-SCHEDULE.md) of 2026-12-14**

Of the 70 scheduled formats, **33 are closed** and **37 are implemented and waiting for your review**. None is unfinished: tensorrt's graph was recovered statically, without a GPU. What remains is review and two decisions.

## Scope and sources

This document covers 85 Beads tickets: the 73 named in the original schedule (70 formats, the planning ticket `yannt-ayu`, `yannt-cvh` and `yannt-5bv.1.4`), their 10 child tickets, and 2 directly linked tickets (`yannt-47t`, `yannt-5bv.16`). Follow-up tickets that are only mentioned in ticket notes are left out, so a closed format can still have known gaps tracked elsewhere.

Status comes from the live Beads database. "Implemented" means the ticket says so and the parser code and its tests are in the working tree. Oracle and sample results are quoted from the tickets and were not repeated for this document.

## Progress

"Original estimate" is the token figure from the first schedule, in thousands. Beads holds no actual token usage, so the estimates could not be recalibrated.

| State | Formats | Original estimate | Share |
| --- | ---: | ---: | ---: |
| Closed | 33 | 2,678 | 47% |
| Implemented, waiting for review | 37 | 3,018 | 53% |
| Unfinished | 0 | 0 | 0% |
| **Total** | **70** | **5,696** | **100%** |

| Original day | Closed | Waiting for review | Unfinished |
| ---: | ---: | ---: | --- |
| 1 | 3 | 4 | – |
| 2 | 6 | 1 | – |
| 3 | 7 | 0 | – |
| 4 | 4 | 3 | – |
| 5 | 6 | 1 | – |
| 6 | 4 | 3 | – |
| 7 | 0 | 7 | – |
| 8 | 1 | 6 | – |
| 9 | 1 | 6 | – |
| 10 | 1 | 6 | – |
| **Total** | **33** | **37** | **0** |

## Decisions needed from you

| Ticket | Decision | What it unblocks |
| --- | --- | --- |
| `yannt-5bv.1.4` HDF5 hard links | (a) keep the load-order behaviour and document it, (b) choose the holding link by a fixed rule, or (c) keep all objects in one table under the root. The ticket recommends (c), which changes the tree of every HDF5 file. | The ticket itself; no format is formally blocked by it |
| `yannt-fl8` cambricon | Close at the current evidence (layout read from the CNRT 4.10 library; tensor descriptions and kernel headers parsed; compiled kernels opaque), or keep open for the vendor toolchain. | Closing cambricon |

Decided on 2026-12-23: `yannt-cvh` (gaps are `padding`; legacy ZF files are not identified), `yannt-tpl` (the scanner claims a complete model directory) and `yannt-1pb` (the format is parsed, not only identified).

## Remaining work

### 1. Shared checks

All done on 2026-12-23: the failing shared tests are fixed, the full suite passes, the wheel holds every package file, and the stale status lines in the format documents are corrected. The work is on branch `format-schedule-2`, not pushed.

### 2. Review and close the implemented formats

All 37 are `in_progress` in Beads. The review estimate is the original Verify figure, 673k in total. It is an upper guide, since much of that checking has been done.

| Format | Beads | Day | Review · k | Known gaps and what closing needs |
| --- | --- | ---: | ---: | --- |
| [tflite](FORMAT-tflite.md) | `yannt-43z` | 1 | 22 | Metadata is decoded (`yannt-43z.1`). The nested metadata buffers are not split up in the file map. |
| [paddle](FORMAT-paddle.md) | `yannt-l10` | 1 | 29 | All seven phases are done, but the acceptance boxes are not ticked. Paddle Lite `.nb` is read (`yannt-l10.1`). |
| [weka](FORMAT-weka.md) | `yannt-h9z` | 1 | 17 | Only J48 and Instances were checked. Other learners are untested. Acceptance boxes are not ticked. |
| [dl4j](FORMAT-dl4j.md) | `yannt-8te` | 1 | 20 | No updaterState, normalizer or graph view. The current header is unconfirmed on a real file, and tensor order is inferred. |
| [sentencepiece](FORMAT-sentencepiece.md) | `yannt-wzq` | 2 | 11 | The planned 99% coverage is unreachable because the charsmap stays opaque. Accept that; boxes are not ticked. |
| [circle](FORMAT-circle.md) | `yannt-w9g` | 4 | 16 | All acceptance boxes are ticked. HUFFMAN, sparse and MX payloads stay opaque. |
| [tosa](FORMAT-tosa.md) | `yannt-71z` | 4 | 16 | v0.80, released 1.x, the JSON form and the file map are done (`yannt-71z.1`). External tensor data has no sample; 30 bytes of one public file are unexplained. |
| [tensorrt](FORMAT-tensorrt.md) | `yannt-1b9` | 4 | 16 | Layers, tensors and edges are read from the plan's tagged stream on three public plans: two raw revision-0 plans and one modern `ftrt` plan. On the modern plan the layers' ONNX origins are read too. Checked against a yolov8n ONNX. Data types, concat slices and the weight-to-tensor mapping are open. SDK checks are in the optional `yannt-pgot`. |
| [onednn](FORMAT-onednn.md) | `yannt-brz` | 5 | 10 | All acceptance boxes are ticked. The format holds no tensor data. |
| [caffe](FORMAT-caffe.md) | `yannt-jpb` | 6 | 13 | Phase filtering and older producer files are not covered. |
| [cambricon](FORMAT-cambricon.md) | `yannt-fl8` | 6 | 17 | Binary `\x7fMEF` read the way CNRT 4.10 reads it (disassembly), checked on 7 public models and 4 twins files: functions, kernels, input/output tensor descriptions. Compiled kernel code stays opaque; quantization fields are unchecked. |
| [catboost](FORMAT-catboost.md) | `yannt-l9y` | 7 | 16 | Text and embedding parts stay opaque. The pickle variant is not covered. |
| [lightgbm](FORMAT-lightgbm.md) | `yannt-e69` | 7 | 12 | The pickled Booster variant is not covered. |
| [espresso](FORMAT-espresso.md) | `yannt-1bv` | 7 | 19 | Binary `pbze` needs LZFSE. Loops, branches and quantization parameters are open. |
| [barracuda](FORMAT-barracuda.md) | `yannt-kyi` | 7 | 18 | v16 is checked on a real file; v19 and v20 only on synthetic ones. |
| [ncnn](FORMAT-ncnn.md) | `yannt-c94` | 7 | 24 | 18 public pairs match exactly. BF16, lookup-table and block-quantized weights have no real sample (open criterion). |
| [openvino](FORMAT-openvino.md) | `yannt-yzn` | 7 | 20 | No real sample for TensorIterator/Loop or IR v10. Compiled blobs are out of scope. |
| [qnn](FORMAT-qnn.md) | `yannt-pok` | 7 | 20 | Converter output resolves fully. The context binary is signature plus opaque payload until a real sample arrives. |
| [coreml](FORMAT-coreml.md) | `yannt-xqj` | 8 | 24 | MIL text, `coremldata.bin`, encrypted models and neural-network weight shapes are open. |
| [flax](FORMAT-flax.md) | `yannt-1mn` | 8 | 22 | Zarr v3 and multi-host Orbax, and a real sharded export, are open. |
| [transformers](FORMAT-transformers.md) | `yannt-tpl` | 8 | 17 | `.bin` shards and the directory claim are done. The view does not read `.h5` weights. Variant names and subfolders are not claimed. |
| [torch](FORMAT-torch.md) | `yannt-u4c` | 8 | 23 | 14 public files parse to the end. 32-bit, big-endian, Half and tds data have no real sample (open criterion). |
| [dot](FORMAT-dot.md) | `yannt-bxi` | 8 | 10 | No open gap recorded. |
| [dlc](FORMAT-dlc.md) | `yannt-wqh` | 9 | 20 | v2, HTP cache records and quantization fields are open. |
| [kann](FORMAT-kann.md) | `yannt-75s` | 9 | 12 | No open gap recorded. The public zoo files carry no weight values. |
| [espdl](FORMAT-espdl.md) | `yannt-3fk` | 9 | 18 | Encrypted payloads are reported as an encrypted region, with no sample to check. |
| [mindir](FORMAT-mindir.md) | `yannt-5ef` | 9 | 16 | Encrypted MindIR and compressed tensor layouts are open. |
| [kmodel](FORMAT-kmodel.md) | `yannt-6qj` | 9 | 23 | StackVM bytecode is not decoded, so V5 and later expose no tensors or operator graph. |
| [tengine](FORMAT-tengine.md) | `yannt-app` | 9 | 19 | No open gap recorded. 14 public models checked. |
| [mnn](FORMAT-mnn.md) | `yannt-0z8` | 10 | 20 | Codebook weights are not decoded. The sidecar is checked on synthetic data only. |
| [megengine](FORMAT-megengine.md) | `yannt-p02` | 10 | 19 | The v1 graph is not decoded. Packed and v1 files are synthetic only. `.tm` pickles are out of scope. |
| [cntk](FORMAT-cntk.md) | `yannt-upe` | 10 | 22 | v1 per-operator attributes are not decoded. The `ktnc` variant is synthetic only. |
| [uff](FORMAT-uff.md) | `yannt-e3l` | 10 | 16 | No open gap recorded. Checked on a real 21 MB binary file. |
| [pytorch](FORMAT-pytorch.md) | `yannt-7ay` | 6 | 28 | 12 generated samples match PyTorch by hash. `Tensor.get_data_bytes()` now returns bytes and shapes are no longer reversed. Mobile (PTMF) graph edges and the oldest tar files are open. |
| [om](FORMAT-om.md) | `yannt-k25` | 10 | 23 | Seven public samples checked. Rarer partition types, PICO parameters and encrypted files have no evidence. |
| [snapml](FORMAT-snapml.md) | `yannt-ib5` | 8 | 14 | Three public files map completely. The schema is hand-written from their bytes. |
| [imgdnn](FORMAT-imgdnn.md) | `yannt-1pb` | 10 | 11 | Only the header comes from the vendor library's code. The bodies are checked on synthetic files; `yannt-1pb.1` is to confirm them. |

### 3. Finish the unfinished format

None is left. tensorrt moved to the review table on 2026-12-23.

### 4. Child tickets

None of these had an estimate in the original schedule, so none is given here.

| Ticket | Parent | Status | Remaining work |
| --- | --- | --- | --- |
| `yannt-43z.1` | tflite | in progress | Done; your review. |
| `yannt-l10.1` | paddle | in progress | Done; your review. |
| `yannt-71z.1` | tosa | in progress | Done; your review. |
| `yannt-1pb.1` | imgdnn | open | Load the sample pair with the vendor library on an aarch64 host. |
| `yannt-pgot` | none (optional) | open | Everything that needs an NVIDIA GPU: SDK-built plans, inspector oracle, weight-stripped builds, timing caches. tensorrt does not wait for it. |
| `yannt-1b9.1` | GPU task | blocked | Check headers against plans built with a pinned SDK. Needs an NVIDIA GPU host with TensorRT. |
| `yannt-1b9.3` | tensorrt | in progress | Done statically; your review. A tagged-stream walker gives layers, tensors and edges on three complete public plans. Before this, 658 tensor records and 56 CUDA binaries were extracted from five plans. |
| `yannt-1b9.5` | tensorrt | open | Optional static follow-ups: data types, concat slices, weight-to-tensor table, kernel arrays as children. |
| `yannt-1b9.4` | GPU task | open | Identify builder timing caches. No public sample exists; needs the SDK host. |

## Suggested order

1. Review the formats with the fewest gaps: circle, onednn, dot, kann, tengine and uff. Then work through the rest of the review table.
2. Decide `yannt-fl8` (cambricon).
3. Decide and resolve `yannt-5bv.1.4` when the tree shape can change without disturbing the reviews.
4. Take up the optional GPU task `yannt-pgot` (with `yannt-1b9.1` and `yannt-1b9.4`), `yannt-1pb.1` and further cambricon work when hardware, samples or toolchains arrive.

## Dependencies

| Ticket | Relation | State |
| --- | --- | --- |
| `yannt-cvh` | Blocked lasagne and sklearn | All closed on 2026-12-23 |
| `yannt-6vq` mlir | Blocked jax-export | Both closed |
| `yannt-9kz.1`, then `yannt-9kz.2` | NNR parser, then DeepCABAC decoder; children of nnc | Both closed. Profile 1 was added later; see [FORMAT-nnr.md](FORMAT-nnr.md). |
| `yannt-47t` | Related to nnc: FlatBuffers union bug | Closed |
| `yannt-1b9.2` | TensorRT envelope parser, child of tensorrt | Closed |
| `yannt-5bv.16` | Related to flax: Zarr arrays | Closed |
| `yannt-5bv.1.4` | HDF5 load order; no formal link to a format | Open; waiting for a decision |

## Completed formats

| Format | Beads | Day | Closed | Delivered scope |
| --- | --- | ---: | --- | --- |
| [gguf](FORMAT-gguf.md) | `yannt-ygr` | 1 | 2026-12-22 | Rewritten parser, split-shard claim, `tensors` and `kv` commands. The 57 tensors of a real three-shard set resolve. |
| [safetensors](FORMAT-safetensors.md) | `yannt-nln` | 1 | 2026-12-14 | Bounded header parsing, shard and index claims, coverage. All 629 tensor hashes match the reference reader. |
| [bigdl](FORMAT-bigdl.md) | `yannt-2pl` | 1 | 2026-12-14 | Protobuf module and big-endian weight companion. 16 tensor references verified on two public samples. |
| [numpy](FORMAT-numpy.md) | `yannt-x0n` | 2 | 2026-12-15 | NPY v1–v3, NPZ, and static inspection of object arrays. |
| [mlir](FORMAT-mlir.md) | `yannt-6vq` | 2 | 2026-12-15 | Bytecode v0–v6, dense and resource tensors, region graph. Properties are decoded for five operations; the rest stay raw. |
| [darknet](FORMAT-darknet.md) | `yannt-lij` | 2 | 2026-12-22 | cfg and weights pair with regions, coverage and a partial graph. You confirmed D1–D3 and D5 on 2026-12-22. |
| [keras](FORMAT-keras.md) | `yannt-nzi` | 2 | 2026-12-15 | `.keras`, legacy `.h5` and `.weights.h5`, with tensors, graph and provenance. |
| [nnabla](FORMAT-nnabla.md) | `yannt-8xu` | 2 | 2026-12-15 | NNP, NNTXT and NNB v2/v3. NNB operator arguments stay opaque. |
| [mlnet](FORMAT-mlnet.md) | `yannt-gyz` | 2 | 2026-12-15 | Archive, model headers, pipeline graph, linear and FastTree tensors. Other component bodies stay opaque. |
| [jax-export](FORMAT-jax-export.md) | `yannt-fk5` | 3 | 2026-12-16 | Exported wrapper and bounded StableHLO child, handed to the MLIR parser. |
| [litertlm](FORMAT-litertlm.md) | `yannt-6za` | 3 | 2026-12-16 | Section directory and typed children, including external TFLite weights. |
| [mxnet](FORMAT-mxnet.md) | `yannt-9a5` | 3 | 2026-12-16 | NDArray streams V1–V3, sparse arrays, Symbol graph and MAR grouping. |
| [tvm](FORMAT-tvm.md) | `yannt-dvi` | 3 | 2026-12-16 | Params, graph JSON, VM, tensor cache and the legacy ELF blob. Device-private records stay opaque. |
| [hickle](FORMAT-hickle.md) | `yannt-8un` | 3 | 2026-12-16 | Hickle v3–v5 view over HDF5. Pickle fallbacks stay opaque. |
| [flux](FORMAT-flux.md) | `yannt-72m` | 3 | 2026-12-16 | BSON.jl arrays, aliases and Chain/Dense view. |
| [rknn](FORMAT-rknn.md) | `yannt-3m0` | 3 | 2026-12-17 | Outer header, JSON trailer and sections, checked on 11 exports. Encrypted variants stay opaque. |
| [xmodel](FORMAT-xmodel.md) | `yannt-p2y` | 4 | 2026-12-17 | serial_v2 graph and tensors, matched to protoc on a full V70 sample. |
| [hailo](FORMAT-hailo.md) | `yannt-9ry` | 4 | 2026-12-17 | HEF v0–v3 framing, HN and plain-tar HAR. All 73 HAR array hashes match. |
| [nnef](FORMAT-nnef.md) | `yannt-b0e` | 4 | 2026-12-17 | Flat NNEF 1.0 graph, quantization and `.dat` tensors. 106 tensors match on the public MobileNet. |
| [nnc](FORMAT-nnc.md) | `yannt-9kz` | 4 | 2026-12-17 | Samsung ENNC/NNC3 here; MPEG NNR in the two closed child tickets. |
| [onnx](FORMAT-onnx.md) | `yannt-zjv` | 5 | 2026-12-18 | IR 14 schema, typed, packed and string tensors, external data, nested graphs and functions. |
| [tf](FORMAT-tf.md) | `yannt-bgf` | 5 | 2026-12-22 | GraphDef, MetaGraphDef, SavedModel and variables, matched to TensorFlow 2.22.1. |
| [caffe2](FORMAT-caffe2.md) | `yannt-az0` | 5 | 2026-12-18 | Predict/init pairing and fill tensors, matched to the official reader on SqueezeNet. |
| [executorch](FORMAT-executorch.md) | `yannt-6zu` | 5 | 2026-12-18 | ET12 program, constant segments and bounded delegates. Mutable and external tensors are not covered. |
| [armnn](FORMAT-armnn.md) | `yannt-dq9` | 5 | 2026-12-18 | ARMN graph and constants, checked on a generated fixture only. |
| [acuity](FORMAT-acuity.md) | `yannt-dbh` | 5 | 2026-12-18 | JSON graph on all 78 public zoo files. `.data` and `.quantize` are inventoried, not decoded. |
| [mediapipe](FORMAT-mediapipe.md) | `yannt-yr5` | 6 | 2026-12-22 | `.task` bundles and calculator graphs, checked on 215 official text graphs. |
| [mslite](FORMAT-mslite.md) | `yannt-9vm` | 6 | 2026-12-22 | MSL0–MSL2 schemas; one public model is 100% mapped. MSL1 and MSL2 files from the real converter are unchecked, and packed weights stay opaque. |
| [tnn](FORMAT-tnn.md) | `yannt-4nf` | 6 | 2026-12-22 | Paired proto and model reader, checked with TNN's own loader and packer. |
| [xgboost](FORMAT-xgboost.md) | `yannt-34x` | 6 | 2026-12-22 | JSON, UBJSON and legacy binary, matched to XGBoost 1.7.6, 2.0.3 and 3.5.0. |
| [vnnmodel](FORMAT-vnnmodel.md) | `yannt-dfh` | 9 | 2026-12-22 | 15 public files (36 networks) fully mapped. Weight axis order is inferred; no reference reader exists. |
| [lasagne](FORMAT-lasagne.md) | `yannt-tyo` | 8 | 2026-12-23 | Layers, edges and parameters of nolearn networks, checked on one public model. Merge layers have no sample. |
| [sklearn](FORMAT-sklearn.md) | `yannt-gqv` | 10 | 2026-12-23 | Estimators, arrays and Pipeline steps, checked against scikit-learn 1.10.0. Older releases, scipy and hmmlearn are unchecked. |

The planning ticket `yannt-ayu` closed on 2026-12-14 with the original schedule.

## Test evidence for this snapshot

On 2026-12-23, after the cambricon and tensorrt changes, the full unit suite gave **8,064 passed, 0 failed and 142 skipped**. Most skips need sample files that are not in the repository. The cambricon and tensorrt sample tests were also run with their sample folders set (`PPARSE_CAMBRICON_SAMPLES`, `PPARSE_TENSORRT_SAMPLES`), and all passed.
