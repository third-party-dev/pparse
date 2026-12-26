# FORMAT: cambricon

Status: metadata   Updated: 2026-12-23
(binary layout: functions, input/output descriptions, kernels with their header, build records, all as CNRT 4.10 reads them;
text layout: shapes and stored segments. Compiled kernel code stays opaque in both.)
Blocked: the inside of a compiled kernel (sections 3 and up) needs more reading of libcnrt's code; the text layout has one sample
Producer(s): Cambricon CNML/CNRT offline-model writers, driven by Cambricon Caffe (`genoff`) or Cambricon PyTorch (four samples
sit in PyTorch example folders); the build records name CNRT 4.2.0 to 4.9.1 and CNML 7.2.0 to 7.9.2 (E3)
Extensions: `.cambricon`, companion `.cambricon_twins` (text summary written by CNRT beside the model, seen in 15 copies)        Beads: yannt-fl8

Scope resolution: "cambricon" here means the **CNRT offline model** file loaded with
`cnrtLoadModel` / `cnrtLoadModelFromMem` (Cambricon MLU100/MLU2xx-era runtime). The
newer **MagicMind** serialized model (`.magicmind`, loaded with
`magicmind::IModel::DeserializeFromFile`) is a different artifact with a different
header; it is listed under "Distinguish from" and "Open questions", not covered here.
`.cnmodel` (named in the assignment) was **not found in any source**; `.mlu` and
`.model` are named for Cambricon only in `docs/notes/model-attrs.md:21` (no source).

## Sources

| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| `src/thirdparty/pparse/ident/extensions.py:94-105` | pparse seed | ext `.cambricon`, maintainer, "hardware-specific compiled binaries or proprietary formats" | No magic recorded there. |
| Netron `source/view.js:7348` (local checkout dd82f5d, accessed 2026-12-04) | RE (magic only) | `.cambricon` registered with no reader module (`register('', ...)`) | MIT. |
| Netron `source/view.js:7910-7911` | RE (magic only) | Signatures `^\x7fMEF` and `^cambricon_offline` -> error "File contains Cambricon model." | Netron rejects the file; it never parsed it. |
| Netron `test/models.json:31-37, 183-189` | samples | Two public samples (see Samples), expected error string | MIT. |
| Netron issue #917 "Cambricon support", https://github.com/lutzroeder/netron/issues/917 (2026-12-04) | RE/folklore | Samples attached; closed "not planned" | Maintainer gave no layout. |
| Netron removed `source/cambricon.js` at commit 692919be4943 (raw.githubusercontent.com, 2026-12-04); removed in 14d7d7e930ad (2024-09-24) | RE (magic only) | Same two prefixes checked on first 20 bytes; `open()` throws "File contains undocumented Cambricon data." | Confirms there was never a layout in Netron. |
| Cambricon EasyDK v3.1.0 `src/easyinfer/model_loader.cpp:155-198`, `infer_server/src/model/model_cnrt.cpp:179-213` (https://github.com/Cambricon/easydk/tree/v3.1.0, 2026-12-04) | official code (loader user, not the format) | Load path: `cnrtLoadModel(path)` / `cnrtLoadModelFromMem(ptr)` -> `cnrtExtractFunction(model, function_name)`; per-function I/O queried via `cnrtGetInput/OutputDataShape/Type/Size`; `cnrtQueryModelParallelism`, `cnrtQueryModelStackSize` | Apache-2.0. Shows a model holds **named functions** (e.g. "subnet0"); file parsing is inside closed-source libcnrt. |
| Cambricon forum, https://forum.cambricon.com/show-3-611-1.html and show-3-2031-1.html (search snippets only; site timed out 2026-12-04) | folklore | `genoff.py` writes `<name>.cambricon` + `<name>.cambricon_twins` (human-readable summary of inputs/layout/shape) | **Unconfirmed**: page bodies not read. |
| HF `pragnyanramtha/cambricon-magicmind-header-badalloc-poc` (2026-12-04) | RE (security PoC) | MagicMind `.magicmind`: 0x50-byte `ModelHead`, magic qword at 0x10, protobuf-size qword at 0x18; MagicMind 1.8.0 | Different format; license not stated. Unconfirmed. |
| Cambricon patents (e.g. US11699073, US11853760) | patent | "offline model" concept, conversion to target hardware attributes | No byte layout. |
| `libcnrt.so.4.10.4` from Docker Hub image `liyaohong/ubuntu18.04_mlu270_v1.7.604_opencv_grpc_runtime:0.0.1` (layer 0, `usr/local/neuware/lib64/`), and `libcnrt.so.4.6.0.0826` from `dx111/caffe_cambricon:py2-20.12.27` (layer 6), fetched 2026-12-23 | official binary, read statically (objdump; never run) | Whole outer layout of `\x7fMEF`: `cnrtGetModelSize`, `cnrtLoadKernelGraphFromFile` (called by `cnrtLoadModel`), `cnrtDeserializeKernelGraphFromFile`, `cnrtDeserializeKernelFromFile`, the tensor-list reader at 0x190470, the twins writers `writeKernelHeader` and `writeParamDescInfo` (field labels) | Proprietary (Cambricon Neuware). Not committed. Addresses below are in 4.10.4. |
| `cnrt.h` (CNRT 4.x public header) in https://github.com/leliyliu/ICS/blob/master/lab/lab1/code/src/offline/include/cnrt.h (2026-12-23) | official header | `cnrtDataType_t`, `cnrtDimOrder_t`, `cnrtCoreVersion_t` values; API list | Course copy of the SDK header. |
| Docker Hub images `cambricon/no_env_demo_runable:v1` (layer 9) and `hchsmart/education_mlu270-x5k_sdk1.6:latest` (layer 7), 2026-12-23 | samples | Six more `\x7fMEF` models and their `.cambricon_twins` (see Samples) | Public images; licence not stated. Streamed with the registry API, only matching files kept; no container run. |
| Cambricon CNStream and EasyDK git history (all tags, 2026-12-23) | official code | 33 `.cambricon` URLs under `http://video.cambricon.com/models/MLU220/` and `/MLU270/` | Server did not accept connections from here (2026-12-23); the Internet Archive was offline the same day. |

## Versions

| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| Variant A: ASCII header `cambricon_offlineV<x>` | String `V1.01.001.170918.1e87ec5` (looks like version + date 2017-09-18 + git hash, E1) | - | SR_face_x3_530x530.cambricon |
| Variant B: magic `\x7fMEF`, version word a date | CNRT 4.x (MLU220/MLU270). CNRT 4.10 loads 11 dates, 2018-05-31 to 2020-03-30 (table at 0xa93a80, E4) | Entirely different header (binary). The two oldest dates (2018-05-31, 2019-01-10) have no extension at 0x400; model level 12 and up stores kernel graphs, 11 and below single kernels | 7 files: dates 2019-11-30 (level 13) and 2020-03-30 (level 15) |

Variant A is not loaded by CNRT 4.6 or 4.10 (no `cambricon_offline` string in either): it is older (MLU100 era, E1).

## Samples

| File | sha256 | Size | Version | Source | License | Produced by |
| --- | --- | --- | --- | --- | --- | --- |
| SR_face_x3_530x530.cambricon | f5f1eaebdd9eb4085b79071e160e796e9e43caf215c6c537bbb5a5cf43af7be7 | 177 497 | A | https://github.com/lutzroeder/netron/files/8783172/SR_face_x3_530x530.cambricon.zip (36 684 B zip) | not stated (issue attachment) | unknown |
| deepsort_4c4b_bgr_270_v140.cambricon | ecebc54618919e732976e22807b630266906332ef4a916f7d9bb0c2dff07f74f | 5 799 340 | B | https://github.com/lutzroeder/netron/files/8783170/deepsort_4c4b_bgr_270_v140.cambricon.zip (2 363 792 B zip) | not stated | unknown; name hints "270" = MLU270, 4 core / 4 batch (E0) |
| mnist.cambricon (+ twins) | fe61b3b8e58746eac57c7b0d1a359a83d68059d4a07e94df3810fb5ead963cb3 | 2 821 596 | B, 2020-03-30, level 15 | `hchsmart/education_mlu270-x5k_sdk1.6` layer 7, `root/cambricon_examples/mnist_cambricon_pytorch/data/mode_folder/` | not stated | Cambricon PyTorch (twins: path `./data/mode_folder/`), builds 40400/70400 |
| transformermlu220.cambricon, transformermlu270.cambricon (+ twins) | 524d89fd640548f9ac0afab1d004474aecd501fb5f6eb37431a3e231688451f9, f2239ceeee11aa224f9087ed914a715b0e72cd17ec287394ac9e24d3efbfe7af | 6 364 628 each | B, 2020-03-30, level 15 | same image, `root/cambricon_examples/fast_neural_style_pytorch/` | not stated | Cambricon PyTorch, builds 40901/70902 |
| crnn_MLU270.cambricon (+ twins) | 33f2065bfb8cd0b6f79f52874343706ef50e5a60b7e4af2add74ca737208015b | 30 960 420 | B, 2020-03-30, level 15 | `cambricon/no_env_demo_runable` layer 9, `root/cambricon_demo/ocr_project/offline_inference/weight/` | not stated | builds 40901/70902 |
| resnet50_offline.cambricon (+ twins of an older CNRT) | 4f27abb851eef50a78fe5280e4903679e3a2c499c8f2a62569ac8af3c3cca55f | 26 725 764 | B, 2019-11-30, level 13 | same image, `root/cambricon_demo/traffic_ssd/offline_inference/data/models/MLU270/` | not stated | builds 40200/70200 |
| inception-v3_int8_scale_dense_4batch_4core.cambricon | 76ea9c91ce28c4f4af515d02e02310d8f3de9a9c7fb09191599e961496f15444 | 31 905 148 | B, 2019-11-30, level 13 | same image, `.../data/models/MLU220/inceptionv3/` | not stated | builds 40200/70200 |

The same images hold more (ssd, ssd_caffe, yolov3, resnet34_ssd, parkslot, yolov3-1cls; 30-82 MB each) that were not fetched.
All kept only in the session scratchpad; not committed (licence unknown). The tests read them from `PPARSE_CAMBRICON_SAMPLES`. Cambricon ModelZoo (gitee) ships scripts/links, not offline models;
producing new samples needs the Neuware SDK + MLU-enabled Caffe/PyTorch (`genoff`) and an MLU, not freely available.

## Schema and family
- Schema: **none** (no public spec, `.proto` or `.fbs`; loader is closed-source libcnrt).
- Netron reader: **no** (signature-only rejection, `view.js:7910-7911`; former `cambricon.js` was signature-only too).
- Family (§4): no row fits well; closest is "Partitioned proprietary container" -> `lazy/om` as the template, but with no partition table known. Treat as "compiled artifact + opaque kernels".

## Identification
- Magic / signature:
  - Variant A: ASCII `cambricon_offline` at 0 (Netron `view.js:7911`; confirmed on SR_face sample, E1 as structure, fingerprint match). In the sample the ASCII version string is 41 bytes (0x00-0x28) followed by zero fill.
  - Variant B: `7F 4D 45 46` (`\x7fMEF`) at 0 (Netron `view.js:7910`; CNRT compares the whole word, `cmpl $0x46454d7f`, E4).
- Cheap structural checks (<=4 KiB head), E4 from CNRT's code, seen on 7 files:
  - bytes 4-7 a date that CNRT knows (see Versions); i32 @0x08 function count (1 in every file); i32 @0x0C name length, name at 0x10.
  - the first table row (at 0x424, or 0x400 for the two oldest dates) points at `wfcs` (graph) or `hdxf` (single kernel).
  - Variant A: `V` follows `cambricon_offline`; NUL-terminated ASCII then zeros.
- Distinguish from: ELF (`\x7fELF`, differs only in byte 1-2 `ME` vs `EL`; probe must compare all 4 bytes); MagicMind `.magicmind` (magic at 0x10 per PoC page, unconfirmed); Huawei OM (`IMOD`/`PICO`, Netron `om.js:342`), Sophgo BModel (`\xEE\xAA\x55\xFF`) and CviModel (`CviModel`) (Netron `view.js:7909`, `view.js:7912`).
- Probe design: Rank.MAGIC for either prefix, Rank.STRUCTURE for layout B when the first table row points at a marked function; weak signal: `.cambricon` extension.

## File map
Layout A, `cambricon_offlineV1...` (177,497 bytes):

| Offset | Length | Name | Evidence | Parsed? |
| --- | --- | --- | --- | --- |
| 0 | 0x95 | version string, zero filled | signature | yes |
| 0x95 | 76 | input and output | E3 | yes |
| 0xE1 | 1112 | unknown numbers | - | opaque |
| 0x539 | 544 | segment table | E4 | yes |
| 0x759 | 76,160 | 31 data segments | E4 | bytes only |
| 0x130D9 | 99,456 | 2 code segments | E4 | opaque |

Layout B, `\x7fMEF` (deepsort, 5,799,340 bytes; the other six differ only in sizes and names):

| Offset | Length | Name | Evidence | Parsed? |
| --- | --- | --- | --- | --- |
| 0 | 16 + n | magic, version date, function count, name | E4 | yes |
| 0x2D | to 0x400 | leftover writer memory (heap pointers, short strings) | E4: CNRT reads 0x400 bytes and uses only these fields | opaque |
| 0x400 | 0x24 | model level, two build records | E4 | yes |
| 0x424 | 16 per function | function table: u64 offset, u64 size | E4 | yes |
| 0x434 | 20 | graph header (`wfcs`, u32, u64 size), kernel count | E4 | yes |
| 0x448 | 8 | kernel size | E4 | yes |
| 0x450 | 88 | kernel header: `hdxf`, sections, size, section 2, kernel name | E4 | yes |
| 0x4A8 | 5,798,020 | rest of the compiled kernel, to `ZLYF` | E2 | opaque |
| 0x587D2C | 129 | inputs, outputs, function name, cache mode, `CDHB` | E4 | yes |

## Structures
Little-endian, unaligned in layout A.

```
A  0x95 u32 1, 2 x blob                 blob: u32 1, u32 n, c, h, w, u64 begin, u64 end   (device addresses)
   ...  u64 count, count x (u64 address, u64 bytes)    data
        u64 count, count x (u64 address, u64 bytes)    code
        the segments in that order, without padding, to the end of the file

B  file      0x000 7F 4D 45 46, u8[4] version (century, year, month, day), i32 functions, i32 n, name[n], leftover to 0x400
             0x400 i32 model level, build, build          (absent for the dates 2018-05-31 and 2019-01-10)
             then  functions x (u64 offset, u64 size)      model size = offset + size of the last row
   build     u32 number (40400 = 4.4.0), char[8] commit, u32 flags
   graph     "wfcs", u32 (1), u64 size (= the row's), i32 kernels, kernels x (u64 size, kernel),
             inputs, outputs, i32 n, name[n], u8 cache mode, "CDHB"            (model level > 11)
   kernel    "hdxf", u32 last section id (13), u64 size, sections..., "ZLYF"   (a whole row when the model level is <= 11)
   section   u32 size (its own 4 included), i32 id, ...; a reader skips back over a section whose id it does not expect
   section 2 u32 0x38, i32 2, i32 3, i32 4, i32 core version, i32 parallelism, i32 n, u32 0, u64 writer pointer,
             u64 core limit, u64 inst-data split, then name[n] and zeros to the next multiple of 4 after n + 1
   tensors   i32 count, count x tensor
   tensor    u64 size (its own 8 included), u32 mask 0x14260609, i32 rank, i32 dims[rank], i32 n, name[n],
             i32 id, i32 data type (cnrtDataType_t), i32 dim order (cnrtDimOrder_t), i32 quantize position, f32 quantize scale
```

Where each comes from in CNRT 4.10.4 (E4): file header and table `cnrtLoadKernelGraphFromFile` 0x1a6610 (reads 0x400 bytes, the
extension only for the dates after the second, then `count x 16`); model size `cnrtGetModelSize` 0x1a4200; the level test
`cmpl $0xb` at 0x1a6ad0; graph `cnrtDeserializeKernelGraphFromFile` 0x1911d0 (byte compares on `wfcs` and `CDHB`, the size check
"Cnrt kernel graph size wrong", one `fread` of 1 byte for the cache mode); tensors 0x190470; kernel `cnrtDeserializeKernelFromFile`
0x18d860 (`hdxf`, the size check, section 2 and its padded name at 0x18dae0, `atiR` and `ZLYF`). Field names come from the twins
writer's labels: "Mask", "Id", "Data type", "Dim Order", "Quantize position", "Quantize scale", "Model Parallelism", "Core limit",
"Inst data split", "Cache mode".


The place of the table in layout A is not pointed at by anything known, so the parser looks for it: two lists whose addresses run on,
each rounded up to 256, across both.

## Tensors
Layout A keeps constants as separate segments, mostly half floats by their value distribution (E1), with no names, types or shapes.
Layout B has them inside the compiled kernel (the large blobs that sections 3 and up announce). Neither yields tensors.

## Graph
None is stored as such. Layout B names its functions and kernels and describes each function's inputs and outputs (shape, data
type, dim order, id); layout A has one unnamed function with two shapes.

## Provenance metadata
Variant A: version/date/hash string at offset 0 (sample). Variant B: model name at 0x10, format date, model level, and two build
records with a number and a commit each: 40200/70200, 40400/70400, 40901/70902 in the samples. Reading them as CNRT and CNML
versions is E3: the numbers match the CNRT 4.x and CNML 7.x releases shipped in the same images (`cnml_7.9.2`, `cnrt_4.7.12`).

## Companion files and dependencies
- `.cambricon_twins`: text summary written beside the model by CNRT (`cnrtWriteTwinsFileAccordingToOfflineFile`; "We have wrote
  Twins File to: "%s_twins""). Two forms: with a "kernel graph" block (tensor mask, shape, id, data type, dim order, quantize
  fields, kernel header), and an older one (parallelism, "useReshape", param order). The tests use the first form as ground truth.
  Not parsed; could be claimed by name via scanner `Claim`.
- No container parser needed (not zip/tar/protobuf as far as seen).

## Schemas
none.

## Inferences
- A, blobs (E3): `end - begin` of input and output, 9,056,640 and 6,060,544, are stored again at 0x18D and 0x28D.
- A, segment table (E4): 33 addresses run on without a gap at 256-byte rounding; the 33 sizes add up to exactly the bytes left.
- B: every field in Structures is E4 (read from CNRT 4.10.4's code) and agrees with the 7 files; the inputs, outputs, ids, data
  types and kernel names of mnist, both transformers and crnn agree with their twins files (test
  `test_image_models_agree_with_their_twins_files`).
- B: the 2026-12-22 reading had three errors, now fixed: the u32 after `wfcs`'s 16 bytes is the kernel count, not the function
  count (functions are table rows); the "zeros to a multiple of 4" after the function name are the cache-mode byte; tensor
  records carry a name and its length (empty in every sample), so `size == 40 + 4 x rank` holds only for unnamed tensors.
- B, quantize position and scale: often writer memory (0x7f8f, tiny or huge floats). CNRT copies them without a check. Reported
  as stored; a scale that is not finite is reported as none.
- B, kernel section 2 core version: 6 or 8 in the samples. This is not `cnrtCoreVersion_t` (the twins writer prints names only for
  0-3 and leaves "Core version:" empty for these). Reported as the number.
- B, the kernel's inside (E1-E2, not coded): after section 2, section 3 (96 bytes) has a kind (6) and a size (2,221,696 in deepsort)
  of the blob after it; the reader has cases for sections 3 to 11 and an `atiR` block before `ZLYF`. Values such as
  `0x00007f8f........` are heap pointers of the writer.

## Open questions / next session
- The kernel's sections 3-11 and the `atiR` block: `cnrtDeserializeKernelFromFile` 0x18d860 reads them; decoding them would give
  the instruction and data blobs per core (the bulk of each file).
- A file with more than one function or kernel, a named tensor, or model level <= 11 (all coded from CNRT's code and tested on
  hand-written files only).
- A: which segment feeds which operation; a second file.
- MagicMind `.magicmind` is another format and needs its own issue (its sample URLs are in CNStream's history too).

## Test vectors
- A: 33 segments (31 data, 2 code), input 1x1x530x530, output 1x1x1590x1590, 43 % of the bytes known.
- B, deepsort: 1 function `subnet0`, kernel `subnet01` (parallelism 4), input 4x128x64x3 uint8 NHWC id 1, output 4x128 float16
  id 183, date 2020-03-30, level 15, builds 40400 `e305678` and 70400 `ced9e6a`.
- B, mnist: input 10x28x28x1 float32 id 1, output 10x1x1x10 id 55, kernel `subnet013`, parallelism 4.
- B, transformermlu220/270: 1x750x500x3 to 1x752x500x3 float32, ids 210 and 330, kernel `subnet061`.
- B, crnn: 1x32x180x3 to 1x6625x1x45, ids 1 and 1829, kernel `subnet0246`.
- B, resnet50_offline: 1x224x224x4 uint8 to 1x1x1x1000 float16, level 13; inception-v3: 4x299x299x4 uint8 to 4x1x1x1000 float16.
