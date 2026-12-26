# FORMAT: acuity

Status: graph   Updated: 2026-12-23
(graph = layers and edges of all 78 public zoo graphs match independent counts; `.data` weights and `.quantize`
files are not decoded)
Blocked: needs toolchain (VeriSilicon Acuity toolkit, licensed/login-gated) for the companion `.data` weights and `.quantize` files; the `.json` graph file itself is not blocked
2026-12-18: Implemented a progressive JSON graph adapter, bounded signature
probe, layer/port edges, metadata, CLI, and missing/opaque weight-companion
reports. Synthetic fixtures based on the observations below cover graph edges,
malformed references, audit and XML. All 78 public zoo graphs were subsequently
downloaded to scratch storage and parsed: 17,698 layers and 21,102 edges,
matching independent `json` counts with no unresolved references. This includes
the 23 larger files. Zoo files were not added to the repository because their
license is unstated. `.data`/`.quantize` bodies remain unverified.
Producer(s): VeriSilicon Acuity toolkit ("AcuityNet", `pegasus import ...`; ACUITY 6.x seen in third-party docs)        Extensions: `.json` (plus companion `.data`, `.quantize`)        Backlog: TASK-19

Priority note: Phase A: status=identified schema=none netron=yes samples=public blockers=toolchain:acuity-toolkit (for .data weights and .quantize companions only) family=JSON claimed by key signature on lazy/json (no catalog row) effort=M

Resolution of the task name: "acuity" is the Acuity ML model description of VeriSilicon (Vivante NPU toolchain), as seeded in `src/thirdparty/pparse/ident/extensions.py:7-20`. The identifiable artifact is a JSON text file with top-level keys `MetaData` and `Layers`. It is the graph description only: weights live in a separate `.data` file and quantization parameters in a separate `.quantize` file, both written by the same toolkit (see Companion files). The `.json` extension is shared with many unrelated JSON model files, so identification is by key signature, not extension.

## Sources
Access date for every web source: 2026-12-04.

| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| Netron `source/acuity.js` and `source/acuity-metadata.json` (local checkout, commit dd82f5d, 2026-12-03); registered at `source/view.js:7324` as `acuity`, ext `.json` | RE, reader validated on real files (the zoo below) | Match rule (`acuity.js:6-11`: top-level `MetaData` and `Layers`, fewer than 256 top-level keys); model name/version/platform fields (`acuity.js:23-25`); layer record fields `inputs`, `outputs`, `op`, `parameters` (`acuity.js:32-110`); `@<layer>:<port>` edge naming (`acuity.js:50`); op metadata for 237 op types incl. attribute defaults and weight "constants" (metadata json) | MIT (Lutz Roeder). Netron reads no weights and no `.data`/`.quantize`; constant tensors are shown as shapeless placeholders (`acuity.js:140-148`) |
| https://github.com/VeriSilicon/acuity-models (model zoo; 78 `.json` files under `models/`, about 9.9 MB total; branch master, last push 2026-09-10) | Official (vendor repo) | Public sample `.json` graph files from Caffe, TensorFlow, TFLite, ONNX sources; states "Acuity uses JSON format to describe a neural-network model" | No LICENSE file; GitHub API reports `license: null`. Treat sample reuse terms as unstated. No `.data`/`.quantize` files in the repo (file listing 2026-12-04) |
| https://verisilicon.github.io/acuity-models/ | Official | Acuity described as "a python based neural-network framework built on top of Tensorflow"; import from Caffe, TensorFlow, PyTorch, ONNX, TFLite, DarkNet (Keras also listed); viewer is part of Netron since 4.6.8 | Marketing level; no structure description |
| https://github.com/VeriSilicon/acuity-models/issues/9 | Official (maintainer reply, 2022-09-28) | Calls the json a "graph connection description json file"; says the original model must first be converted "to Acuity format .json .data file" with `acuitylib`; json and data are loaded into an `AcuityNet` object | Confirms `.data` is the weights companion; no format detail |
| https://github.com/VeriSilicon/acuitylite | Official | Lightweight successor toolkit (Caffe/Darknet/ONNX/TF/TFLite to TIM-VX/TFLite, nbg export); asymmetric uint8 and symmetric int8 quantization; API incompatible with <= 6.21.0 | MIT. Does not mention the Acuity json/data/quantize files; the repo listing (demo/, docker/, docs/) shows no importable source for the json writer |
| https://docs.radxa.com/en/cubie/a7a/app-dev/npu-dev/cubie-acuity-usage | Third-party vendor docs (folklore-grade but consistent across several boards) | Import writes `MODEL_DIR.json` (architecture) and `MODEL_DIR.data` (weights) plus YAML templates `_inputmeta.yml` and `_postprocess_file.yml`; quantize writes `MODEL_DIR_<TYPE>.quantize`; qtype/quantizer table uint8 `asymmetric_affine`, int16 `dynamic_fixed_point`, int8 (`pcq`) `perchannel_symmetric_affine`, bf16 `qbfloat16`; export to OpenVX/NBG (`network_binary.nb`) | Does not state the internal format of `.data` or `.quantize` |
| https://docs.radxa.com/en/cubie/a7s/app-dev/npu-dev/cubie-quant-acc-improve | Third-party vendor docs | Hybrid quantization writes a new `quantize.json` structure file and updates the `.data` file; `.quantize` has a `customized_quantize_layers` section | Unconfirmed on bytes |
| Khadas docs, e.g. http://docs.khadas.com/products/sbc/vim3/npu/vim3_demo_lite/yolov8n | Third-party | CLI form `pegasus import onnx --model X.onnx --output-model X.json --output-data X.data`; `pegasus export ovxlib --model X.json --model-data X.data --model-quantize X.quantize` | |
| https://sunplus.atlassian.net/wiki/spaces/C3/pages/2005860371/Vivante+ACUITY+Toolkit | Third-party | ACUITY toolkit versions 6.18.1, 6.21.1, 6.30.7 with TensorFlow 2.10/2.12/2.15; pegasus subcommands import, export, generate, prune, inference, quantize, train, dump, measure | |
| Vivante "acuity operation mapping and support" PDF (found via search, hosted on bbs.aw-ol.com / forums.100ask.net) | Vendor document marked "VERISILICON LEVEL B: CONFIDENTIAL" | ONNX-op to Acuity-op mapping | Not read and not used: confidential-marked, third-party-hosted. Listed so a later session knows it exists and decides |
| PKG `src/thirdparty/pparse/ident/extensions.py:7-20` | Project seed | name, maintainer, links, notes | Only repeats the two links above |

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| `MetaData.AcuityVersion` = "2.0" | Old zoo models, `Platform` caffe or tensorflow (44 of the 55 surveyed files); 3 of them (yolo_v5, mobilenet_v3, efficientnet_edgetpu) already carry `Org_Platform` | none known | alexnet.json, mtcnn_pnet.json |
| `AcuityVersion` = "6" | Newer zoo models, `Platform` always "tensorflow", extra `MetaData.Org_Platform` giving the source framework (onnx, tflite, tensorflow seen) and a top-level `quantize_info` key (empty object `{}` in all 11 files seen) | `quantize_info` appears in every file of this group (11 of 11); `Org_Platform` in all 11 (and in 3 "2.0" files) | e.g. models/yolo_v8, models/sid |
| `AcuityVersion` = "6.39.1" | models/ultraface | same shape as "6" (1 file) | models/ultraface |

The "AcuityVersion" strings are not a format version in any documented sense; a real format version field, if any, is not known. Distribution above is from my survey of 55 of the 78 zoo files (all files under 120 KB; see Inferences). ACUITY tool releases 6.18.1 / 6.21.1 / 6.30.7 / 6.30.22 are named by third-party docs (see Sources), and none of them are tied to a json difference.

## Samples
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| mtcnn_pnet.json | dac2c32e6e0f5c1affa48b959cae32928cc979126e397782d64806d7705a5453 | 5629 | AcuityVersion 2.0, Platform caffe | https://raw.githubusercontent.com/VeriSilicon/acuity-models/master/models/mtcnn/mtcnn_pnet.json | not stated (repo has no LICENSE) | Acuity toolkit import from Caffe; command not published |
| alexnet.json | 1a07893e1264b56f502e8b68134a63842309328b3e676d94ee32f43b3f33502f | 10056 | AcuityVersion 2.0, Platform caffe | .../models/alexnet/alexnet.json | not stated | same |

Other public samples: the 78 files under https://github.com/VeriSilicon/acuity-models/tree/master/models (smallest: models/rnn-t/encoder_layernorm.json 2225 B; largest models/esrgan/esrgan.json 669601 B). Local copies of the two above plus 53 more surveyed files are in the session scratchpad only (`.../scratchpad/acuity-samples/`, `.../scratchpad/acuity-survey/`), not in PKG. No local samples in `tests/data` or `tests/labs` found by file name. No `.data` or `.quantize` sample is public (zoo has none; maintainer says weights are not provided). Producing one requires the licensed toolkit (see Blockers).

## Schema and family
- Schema: none (no official schema published). Netron's `acuity-metadata.json` is an unofficial op/attribute table (237 ops, attribute names and defaults, input/output/constant slot names), MIT; it can be shipped as data if a permissive copy is acceptable, but it is not a validating schema.
- Netron reader: yes (`source/acuity.js`, `source/acuity-metadata.json`).
- Family (§4 catalog): no row fits exactly. Closest is a JSON document claimed by key signature on top of the existing generic JSON parser `lazy/json` (identify, then a view/graph layer), the way "Companion-file sets (claim by name)" would handle the `.data`/`.quantize` companions via scanner `Claim`. Parser to copy: `lazy/json` for the progressive JSON tree; `view/onnx.py` or `view/tflite.py` for the Graph/Tensor view shape.

## Identification
Fingerprint check done on the two public samples above (full byte-level reads were tiny; first and last 4 KiB cover whole files).
- Magic / signature: none. Text file starting with `{` then newline and 4 spaces then `"Layers"` or `"MetaData"` (all 55 surveyed files; E1 for the prefix). 4 of 55 use CRLF.
- Cheap structural checks (<= 4 KiB head, optional tail): valid JSON object; top-level keys are exactly `MetaData` and `Layers` (optionally `quantize_info`), matching Netron's rule at `acuity.js:6-11`; `MetaData` contains `AcuityVersion`, `Name`, `Platform`; every `Layers` value has `inputs` (list), `outputs` (list), `op` (string), `name` (string). Key order varies: `Layers` first in 25 of 55 files (keys alphabetical, so `MetaData` is then at the end of the file and needs the tail 4 KiB), `MetaData` first in 30. A head-only probe can therefore see `"Layers"` or `"MetaData"` as first key but not both, and files with `Layers` first need the tail window to see `MetaData`.
- Distinguish from: other `.json` model files that pparse seeds (Arm NN, Hailo, MXNet `-symbol.json`, TVM, Keras `model.json`, etc.). The pair `MetaData` + `Layers` with dict-valued `Layers` is the discriminator; Netron uses the same pair. Not checked against sample JSON from the other formats.
- Probe design (proposal, not implemented): Rank.STRUCTURE on JSON first-key `"MetaData"`/`"Layers"` plus (head or tail window) the other one; weak signals: `AcuityVersion` string in tail/head, layer keys of the form `<name>_<n>`, values like `"@<layer>:out0"` in `inputs`; Rank.EXTENSION fallback on `.json` is useless alone.

## File map
Not covered in breadth pass beyond: the `.json` is one JSON text file, nothing else (no header or trailer; 4-space indent, 1 MB scale at most in the zoo). Companion `.data` and `.quantize` internal layout unknown.

## Structures
Observed in the 55 surveyed zoo files and consistent with Netron (`acuity.js`); everything below is "observed on public samples", not a spec.

Top level (object):
- `MetaData` (object): `Name` (string), `AcuityVersion` (string), `Platform` (string: caffe or tensorflow seen), optional `Org_Platform` (string: onnx, tflite, tensorflow, caffe seen). (Netron reads Name, AcuityVersion, Platform: `acuity.js:23-25`.)
- `Layers` (object): key -> layer object. Key is usually `<name>_<n>` where `name` equals the layer's `name` field and `<n>` is a layer index (47 of 55 files fully conform); fused layers have composite keys such as `a_<n>_b_<m>` and a few have names that differ from the key stem (rnn-t input/output layers). Key order is not topological; indices are not contiguous in 28 of 55 files. Treat the key as an opaque unique id.
- `quantize_info` (object, optional, newer files): empty `{}` in all 11 files seen.

Layer object: `name` (string), `op` (string), `inputs` (list of strings), `outputs` (list of strings), optional `parameters` (object, absent on parameterless ops). Seen op names: 58 distinct in the survey (convolution, relu, leakyrelu, add, pooling, reshape, concat, prelu, fullconnect, eltwise, input, output, permute, multiply, hard_swish, swish, batchnormalize, variable, softmax, deconvolution, slice, split, lstm, gru, ...); Netron's metadata lists 237 op types.
- `parameters` is op specific (101 distinct parameter names across the survey). For `convolution` e.g. `ksize_h/w`, `stride_h/w`, `pad_h/w`, `padding`, `dilation`, `group_number`, `weights` (output channel count, a number, not tensor data), `bias` (bool). `input` carries `size` ("W H" string), `channels`, optionally `shape`, `is_scalar`, `type`. `variable` carries `shape`, `is_scalar`, `type` (`float32` or `int64` seen). Shape inference for ops without explicit shapes is done in Netron (`acuity.js` Inference class).

## Tensors
- Constant tensors (weights, bias, per-channel scales) are not in the json. `parameters.weights` is only the output channel/unit count. Netron lists per-op `constants` slots (e.g. fullconnect: weight, bias; variable: data) in `acuity-metadata.json` but gets no values. Data lives in the companion `.data` file (format unknown: neither Netron nor the public docs state it). Quantization parameters presumably live in `.quantize` (unknown format; see Open questions).
- Activation tensors are not declared as records. A tensor is an (layer key, output port) pair, named `@<layer key>:<port>` (ports seen: `out0`, `out1`, ...). Shapes appear only on `input` and `variable` layers (`parameters.shape` or `size`+`channels`).
- dtype: only `parameters.type` on `input`/`variable` layers: `float32` (40) and `int64` (2) seen. Quantized types named by the toolkit (third-party docs): uint8, int8, int16, bf16 (see Provenance/quantization). Registry mapping for decision-2: uint8 -> U8, int8 -> I8, int16 -> I16 (dynamic fixed point, fraction length unknown), bf16 -> BF16, float32 -> F32, int64 -> I64; quantization schemes asymmetric_affine, perchannel_symmetric_affine, dynamic_fixed_point, qbfloat16 are not representable by dtype alone.

## Graph
- Node record: layer object above; op type is the string `op` (no numeric ids); attributes are `parameters`.
- Edge encoding: by name. Layer `inputs` entries are `@<layer key>:<port>` strings naming an output of another layer; a layer's own `outputs` are bare port names (`out0`, ...). Every `inputs` entry in all 55 surveyed files resolves to an output of some layer (0 unresolved).
- Graph inputs/outputs: layers with `op` = `input` are graph inputs (Netron: `acuity.js:90-95`; Netron treats `variable` layers as ordinary nodes), `op` = `output` mark graph outputs (`acuity.js:96-101`); multiple output layers occur (mtcnn_pnet has two).
- Subgraphs / control flow: none seen in the survey; Netron's metadata names `subgraph`, `loop`, `while_loop`, `lstm`, `gru`, `conv2d_lstm`, `customlayer` ops, but Netron builds only a single flat graph. Open question for decision-3.

## Provenance metadata
`MetaData.Name`, `MetaData.AcuityVersion`, `MetaData.Platform`, `MetaData.Org_Platform` (Netron shows format "Acuity v<AcuityVersion>", runtime = Platform; `acuity.js:24-25`). No timestamps, no toolkit build string, no source-model hash seen.

## Companion files and dependencies
- `<name>.data`: weights, written by `pegasus import ... --output-data` (Khadas, Radxa docs; maintainer reply in issue 9). Reference by naming convention only; the json does not name it (no field seen). Format unknown.
- `<name>_<qtype>.quantize` (qtype uint8/int16/pcq/bf16): quantization parameters, passed with `--model-quantize` at export; contains a `customized_quantize_layers` section (Radxa; unconfirmed). Format unknown (YAML-like per same source, unconfirmed).
- `quantize.json`: hybrid quantization writes a new json of this same format with the updated `.data` (Radxa; unconfirmed).
- `<name>_inputmeta.yml`, `<name>_postprocess_file.yml`: YAML templates (Radxa). Out of scope for a model parser.
- Downstream: OpenVX project or `network_binary.nb` (NBG, compiled for the NPU) is a different, compiled format (not covered here; the `nb` extension is claimed by other seed formats).
- Containers without a pparse parser needed: none for the json (JSON parser exists, `lazy/json`). No `pparse-cont:` task created or updated.

## Schemas
None shipped. Candidate data file: Netron `acuity-metadata.json` (MIT, 237 ops) if an op/attribute table is wanted in `data/`.

## Inferences
- Fingerprint check, 2026-12-04, on mtcnn_pnet.json and alexnet.json (first and last 4 KiB, then full parse with `python -I`): top-level keys `Layers`, `MetaData`; `MetaData` = {AcuityVersion "2.0", Name, Platform "caffe"}; 13 and 25 layers respectively; layer keys fields inputs/name/op/outputs/(parameters). Claim: these are Acuity model files. Evidence E3 (redundancy: Netron's match rule satisfied; every `inputs` entry resolves to `@<key>:<port>` of an existing layer, 0 unresolved in both; every layer has the four mandatory fields). Edge resolution then held for all 55 surveyed zoo files (E3 across the survey, a stronger check than the two samples). Counter-evidence checked: the structure is only JSON, so it cannot be told from a lookalike by magic; discrimination rests on key names.
- Survey claims above (version strings, key order, CRLF, op counts, `quantize_info` empty, `type` values) are E1/E3 observations over 55 of 78 zoo files (all files < 120 KB; the 23 larger ones not read). Edge resolution (0 unresolved `inputs`) was checked on all 55 files.
- Negative findings: no quantization fields in any `parameters` (names containing quant/dtype/scale are shape/ratio parameters like `scale_h`, `hyperbolic_tan_scale_a`, `anchor_scales`); `quantize_info` was empty in all 11 files that had it; no field in the json names the `.data` file.

## Open questions / next session
- `.data` binary layout: unknown (npz/raw/custom?). Needs a sample from the licensed toolkit (docker/SDK is login-gated; request recorded on TASK-19).
- `.quantize` layout and where per-tensor scale/zero-point/fraction-length live; `customized_quantize_layers` structure.
- Whether the json carries, for non-float models, per-layer dtype or quantization fields once `quantize_info` is filled (all zoo samples are float, `quantize_info` empty).
- Layer key rule (`name_<n>`, composite for fused) and whether index n has meaning (topological order?).
- Ops with subgraphs or loops (`subgraph`, `while_loop`, `loop`) and `customlayer`: how nested graphs are encoded; no sample found.
- Whether any real version field exists; whether `AcuityVersion` "2.0" vs "6" vs "6.39.1" change layout beyond `Org_Platform` and `quantize_info`.
- Confirm probe discrimination against other seeded `.json` model formats (armnn, hailo, mxnet, tvm) using their own samples.
- Whether the zoo's remaining 23 files (> 120 KB, up to 669 KB) deviate (e.g. `Layers` keys that clash, other top-level keys).

## Test vectors
Per sample (observed 2026-12-04):
- mtcnn_pnet.json: 13 layers (conv 5, prelu 3, output 2, input 1, pooling 1, softmax 1); 2 graph outputs; 1 graph input of size "12 12", channels 3.
- alexnet.json: 25 layers (relu 7, convolution 5, fullconnect 3, pooling 3, dropout 2, localresponsenormalization 2, input 1, output 1, softmax 1); input size "227 227", channels 3.
Coverage is by JSON structure only; tensor data coverage is 0% (no weights in file).
