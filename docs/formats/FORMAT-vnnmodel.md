# FORMAT: vnnmodel

Status: complete (layout)   Updated: 2026-12-22
(every byte of 15 public files is assigned; a few single numbers have no known purpose)
Blocked: none
Producer(s): JOYY Inc. (Guangzhou Joyy Information Technology Co., Ltd.) "VNN" SDK; all public models are tagged `[1.0.0]` in their file names        Extensions: `.vnnmodel` (+ optional companion `*_process_config.json` / `*_label.json`)        Beads: yannt-dfh

**Identity resolution.** `.vnnmodel` is the model file of **JOYY's VNN SDK**, a
lightweight on-device inference framework (Android, iOS, Windows, macOS, Linux) used for
live streaming and short-video effects: face landmarks, segmentation, stylisation,
gesture, pose and so on. It is **not**:
- a "Verifiable Neural Networks" (VNN-COMP / VNNLIB) file. The first ident entry and the issue text said so; both were wrong. VNN-COMP
  benchmarks ship plain ONNX models plus `.vnnlib` property files. No source uses a
  `.vnnmodel` extension for them;
- VeriSilicon/Vivante ovxlib "vnn_*" generated code from Acuity (see
  [FORMAT-acuity.md](FORMAT-acuity.md));
- Cambricon ([FORMAT-cambricon.md](FORMAT-cambricon.md)) or Samsung NNC
  ([FORMAT-nnc.md](FORMAT-nnc.md)).

Netron registers `.cambricon`, `.vnnmodel` and `.nnc` in a single
`register('', [...])` call (`source/view.js:7348`). The only reason is that all three
are stubs that Netron recognises and rejects without a reader. The call says nothing
about how the formats are related.

## Sources

| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| Netron `source/view.js:7348` (local checkout dd82f5d, MIT, accessed 2026-12-04) | RE (magic only) | `.vnnmodel` is registered with no reader module | |
| Netron `source/view.js:7948` | RE (magic only) | `{ name: 'VNN model', value: /^\x2F\x4E\x00\x00.\x00\x00\x00/, identifier: /.vnnmodel$/ }`: Netron raises "Invalid file content. File contains VNN model." | Netron uses the first 4 KiB only (l.7952). |
| Netron issue #1367 "VNN support", https://github.com/lutzroeder/netron/issues/1367 (2024-09-25, accessed 2026-12-04) | RE / folklore | Links the sample `joyycom/VNN/models/vnn_face278_data/face_mobile[1.0.0].vnnmodel`. Closed "not planned"; the linked commit 7559e81 is "Detect invalid content (#1367)" | Confirms identity = JOYY VNN. The maintainer gave no layout. |
| `github.com/joyycom/VNN` (original repo) | official (SDK) | | **Gone**: HTTP 404 on web and API (2026-12-04). |
| Gitee mirror `https://gitee.com/flyaha/VNN` (master, 29 commits, no tags; accessed 2026-12-04) | official SDK mirror | README; `libs/` (prebuilt `libvnn_core.so` etc., headers `libs/headers/*.h`); `models/` (24 `.vnnmodel` files); `doc/*.md` per capability | MIT (`license.txt`, (c) 2021 Guangzhou Joyy). The README roadmap lists "publish libs core source" and "model conversion toolchain" as **future** items: there is no engine source and no converter (WebFetch summary, unconfirmed). The README thanks ncnn, ppl.nn, MNN, TNN and RapidJSON. |
| Gitee mirror `libs/headers/vnn_face.h:14`, `vnn_kit.h:14` | official API | `VNN_Create_Face(handle, argc, argv[])`: models are passed as argv strings (paths); `VNN_GetKitVersion(major, minor)` | No format details in the headers. |
| Fingerprint check (this doc, see Inferences) | RE | magic, length-prefixed strings, kernel-name tables | First/last 4 KiB of 3 samples. |

## Versions

| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| unknown (only one generation public) | VNN SDK as of 2021. Every model name carries `[1.0.0]`, which is probably the model version, not the format version (E1) | - | Gitee `models/` |

## Samples

All are public in the Gitee mirror under `models/<dir>/` (MIT per repo `license.txt`; model-weight licence not stated separately). Producer tool: not public.

| File | sha256 (whole file) | Size | Notes |
| --- | --- | --- | --- |
| `vnn_cartoon_data/stylize_cartoon[1.0.0].vnnmodel` | 056552e6e172cbdebc606ee0ec165f55a3fa9b2ddd948f0656ba45638c9567bd | 58,624 | smallest; Metal F16 kernels in tail |
| `vnn_comic_data/stylize_comic[1.0.0].vnnmodel` | eaff416db624ed2f3ebe8e75df13301d3c52763a87010902ff8387a8f971ac42 | 142,402 | |
| `vnn_face_mask_data/face_mask[1.0.0].vnnmodel` | c8c743e7e68bd8c1e767ecac234743b6cd3ae27fdb4c6877ac738f18a60f0168 | 206,368 | ARMv8 F32 kernels in tail |
| `vnn_face278_data/face_mobile[1.0.0].vnnmodel` | - | 2,934,936 | the Netron #1367 sample; nine networks |
| 11 more fetched for Phase B (15 files, 36 networks in all) | - | up to 2.94 MB | named in the test vectors |

None is committed; `PPARSE_VNN_SAMPLES` points the test at a directory of them (tests/labs/vnnmodel/README.md).
Raw URL pattern: `https://gitee.com/flyaha/VNN/raw/master/models/<dir>/<name>%5B1.0.0%5D.vnnmodel`.
Gitee ignores HTTP Range on the first request and sends the whole file, but honours suffix ranges (`bytes=-4096`).

## Schema and family
- Schema: **none** (no spec, no converter, closed runtime).
- Netron reader: **no** (magic-only rejection, `view.js:7948`).
- Family: own serializer, length-prefixed records without a table of contents; read front to back. Parser: `lazy/vnnmodel`, record cursor `lib/records.py`.

## Identification
- Magic: `2F 4E 00 00` ("/N\0\0") at offset 0. Netron's regex also needs bytes 5..7 = 0 (`view.js:7948`). Confirmed on 3 of 3 samples (E3).
- Cheap structural check (E2, observed on 3 samples): bytes 4..11 are a u64 LE length `n` (7 or 11 observed), followed by `n` ASCII bytes of a module name (`General`, `Face_Parser`). Next come small u32/u64 fields and the u64-length-prefixed string `VNModelInfoArr` (length 14), which is a strong second signal.
- Distinguish from: the Netron regex alone is weak (`/N` plus zeros). Require the `.vnnmodel` extension or the `VNModelInfoArr` string within the first 64 bytes.
- Probe: Rank.STRUCTURE when the magic, a module name, two u32s and the `VNModelInfoArr` string follow each other; Rank.EXTENSION for `.vnnmodel` alone.

## File map
| Part | Type | Evidence | Parsed? |
| --- | --- | --- | --- |
| magic, module name, versions, network names | structure | names repeated behind the networks (E3) | yes |
| networks, each a header and its layers with inline weights | structure + data | names and codes stored twice, weight counts (E3) | yes |
| network names again | structure | equal to the first list (E3) | yes |
| 8 targets per network, each a kernel per layer | structure | layer names repeated; the last one ends the file (E3) | yes |

There is no padding, alignment or checksum. The "zero fill" at the end seen in the first pass is empty target slots.

## Structures
Little-endian. `str` = u64 length + bytes; `strs` = u64 count + `str`s; `halves` = u64 count + IEEE half floats.

```
file      2F 4E 00 00, str module, u32 1, u32 1, str "VNModelInfoArr", strs network names, network..., strs network names, target...
network   str "VNModelInfo", strs outputs,
          str "NetExtraInfo", u32 version, u32 id, u32 part, u32 height, u32 width, u64 multiply-adds,
          str "TimeInfo", 6 x u32 (year, month, day, hour, minute, second), str device, str description,
          strs layer names, u64 n, n x u16 layer code, layer...
layer     str type, u16 code, str name, strs inputs, u16 uses, fields of the type
target    str name, strs layer names (the network's, or none), kernel...
kernel    str summary, conversions, str kernel name, param, conversions
conversions  strs input numbers, then for each: str kernel name, param
param     str type ("" = none), then its u16s: InferenceParamActQuant 1, InferenceParamConv2DQuant 2, InferenceParamUpsampling2DQuant 1
```

| Type (code) | Fields |
| --- | --- |
| InputInfo (0) | u16 0 |
| ActivationInfo (1) | u16 function (2 Relu, 3 Relu6, 4 LeakyRelu, 6 Sigmoid), half alpha, half beta, u16 1, halves (always empty) |
| Conv2dInfo (2), ConvTranspose2dInfo (3) | 13 x u16: in, out, kernel w, h, pads left, top, right, bottom, stride w, h, dilation w, h, groups; u8 has bias; halves weights; halves bias |
| AvgPool2dInfo (6) | 8 x u16: kernel w, h, pads as above, stride w, h; u8, u8 |
| MaxPool2dInfo (7) | the same 8 x u16, dilation w, h; u8 |
| Upsample2dInfo (10) | f32, f32 scales; u8; u16 |
| ElementWiseOperatorInfo (11) | u16 operation (only 0) |
| ConcatenateInfo (12) | u16 axis (only 1) |
| TensorReshapeInfo (13) | u64 n, n x u16 (65535 = the rest) |
| FullConnectionInfo (17) | u16 in, u16 out, u8 has bias, halves weights, halves bias |
| PixelShuffleInfo (21) | f32 scale; 0.5 is a pixel *un*shuffle: each side halves, channels grow fourfold |

Layer types with other codes exist by the gaps in the numbering but are in no sample; the parser stops there and keeps the rest opaque.

Targets come in a fixed order of eight slots; seen in use: 0 `SSE2`, 2 `ARM-V7`, 3 `ARM-V8`, 5 Metal (named `gpu_metal` or not at
all), 7 `ARM-V82`.

## Tensors
Inline in the layers, always half precision (F16). Conv weights are `[out, in / groups, h, w]`, transposed ones are given as
`[in, out / groups, h, w]` (order inferred by analogy only), fully connected ones `[out, in]`. Names are `network/layer.weight`.

## Graph
A layer has one output that carries the layer's name; inputs are names of earlier layers. `uses` counts the consumers, 0 for an
output. Shapes are not stored: the view derives them from the input size, and the multiply-adds they give equal the stored total. A
transposed convolution's output is input x stride.

## Provenance metadata
Module name, and per network a version, creation time, device (`cpu`, `cpu or gpu`), description and input size.

## Companion files and dependencies
- `<name>[1.0.0]_process_config.json` (preprocessing; one family spells it `_proceess_config.json`), `<name>[1.0.0]_label.json`,
  `driving.kps.json`: plain JSON beside the model, named after it by convention. Not linked by the parser.

## Schemas
None.

## Inferences
- Weights, E3: in all 1248 convolutions the count is in x out x kernel / groups, and the bias count is `out` or 0.
- Graph, E3: layer names and codes are stored twice and agree; `uses` equals the real number of consumers in every layer.
- Kernel is width first, E3: the kernels chosen for the 30 non-square ones are named the other way round (`Conv2d_K3x1` for a stored
  1, 3), and one network with a 192 x 128 input reaches its stored multiply-add total only when kernel and sizes are paired this way.
- Multiply-adds, E3: derived from shapes and equal to the stored number in all 22 networks that store
  both a total and an input size (the other 14 store 0 for one of them).
- Weight order, E1-E2: neighbouring values correlate most along the last axis (207 votes to 46), and bias size follows the per-output
  weight norm when outputs come first (0.26 against -0.01; first in 400 of 526 layers).
- Activation codes, E2: each code occurs with one kernel name (Leaky, ReLU, ReLU6, Sigmoid).
- Order of the pads within a pair, E0: all samples pad symmetrically.

## Open questions / next session
- `id` and `part`, the constant u16/u8 fields, the two version numbers of the file header.
- Which of the two upsampling scales is the height: always equal in the samples.
- The two numbers of `InferenceParamConv2DQuant` look like fraction bits of data and weights (E1).

## Test vectors
15 public files: 36 networks, 100 % of the bytes assigned, no graph errors. `stylize_cartoon`: 63 layers, 56 tensors, 338,690,048
multiply-adds. `gesture`: 3 networks, 364 layers, 386 tensors. `clothes_segment`: 150 layers, 132 tensors, 1,463,046,144 multiply-adds.
