# FORMAT: nnc

Status: graph (Samsung)   Updated: 2026-12-17
(Samsung: parsed by `lazy/nnc` and `view/nnc.py`, checked on 11 whole vendor files. The MPEG format with the same extension is in `FORMAT-nnr.md`.)
Blocked: none for identify, graph, metadata and whole-file regions. Opaque by nature: NPU program, NPU weights
(Samsung), two encrypted metadata strings (Samsung compiler v2.4 files)
Producer(s): Samsung `nncontainer-gen` / NPUC v2.3 to v2.4        Extensions: .nnc        Beads: yannt-9kz

**`.nnc` is two unrelated formats:**

| | Samsung "NN Container" | MPEG NNR bitstream |
| --- | --- | --- |
| What | Compiled model for the Exynos NPU | Compressed weights, ISO/IEC 15938-17 |
| Layout | Optional `NNC3` wrapper, `ENNC` FlatBuffer (TFLite fork), NCP program | Size-prefixed, bit-packed units |
| Magic | `NNC3` at 0, or `ENNC` at 4 | None. Starts `00 04 02 00` or `00 04 02 01` |
| Public files | 17 from one vendor repository | ISO conformance streams (`.nctm`); generated with NNCodec |

Corrections to the 2026-12-04 version of this document:

- Vendor files are public. `NNC3` is the wrapper of container versions 303 and 307.
- The FlatBuffer is not plain TFLite. `Tensor`, `Operator` and `Model` each have Samsung fields in slots that
  current TFLite uses for something else, so the shipped TFLite schema misreads them.
- `add_hw2.nnc` (third-party, synthetic) uses several slots differently from vendor files. Do not use it as a
  layout reference.

## Sources
All accessed 2026-12-17 unless noted.

| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| https://github.com/exynos-eco/enn-sdk-samples commit `ec3e58b324cbdcda65e566a36e20e80844290362` | official samples | 17 compiled models inside Android sample apps | MIT, "Copyright (c) 2023 Samsung Electronics Co. LTD" |
| https://github.com/FlopKernel-Series/flop_s5e8855_kernel branch `floppy-main`, `drivers/vision/npu/include/ncp_header_v26.h`, `_v27.h`, `_v28.h` | official (Samsung driver headers in a third-party kernel tree) | Every NCP struct, v26 to v28 | GPL-2.0: facts only, no copied text |
| https://github.com/AhmetTheDev0725/android_kernel_samsung_s5e9945 | official headers, mirrored | v26 and v27; v27 is byte-identical to the one above | GPL-2.0 |
| https://github.com/LineageOS/android_kernel_samsung_s5e9925 branch `lineage-24.0`, `drivers/vision/npu/core/include/` | official headers, mirrored | NCP v21, v25 | GPL-2.0. No sample of these versions |
| https://github.com/LongtermSecurityInc/samsung_kernel_sm-g980f | official headers, mirrored | NCP v9, v21 | GPL-2.0. No sample of these versions |
| TFLite `schema.fbs`, shipped in `data/fbs/tflite/` | official | Base of the ENNC schema | Apache-2.0 |
| https://github.com/mertgoevse-wq/exynova-npu | RE, single author | ENNC operator and option codes, slot names | Apache-2.0. Its label "TRANSPOSE" for code 53 is wrong (see Inferences) |
| Netron `source/nnc.js`, `source/view.js` (commit dd82f5d, MIT, accessed 2026-12-04) | RE | Recognises the patterns, has no reader | Its regex is now explained under Identification |
| https://blog.impalabs.com/2103_reversing-samsung-npu.html, https://blog.impalabs.com/2110_exploiting-samsung-npu.html | RE | NPU driver | Search results only, not opened |

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| ENNC 211 | third-party generator only | not vendor-representative | add_hw2.nnc |
| ENNC 212, NCP 27 | NPUC v2.3.18.c | Bare FlatBuffer, NCP stored inline in `Buffer.data` | PoseNet |
| NNC3 303, NCP 28 | NPUC v2.3.27.c | Adds the `NNC3` wrapper, external buffers, tensor binding, `Model` slot 10, `Operator` slots 10 and 11 | 11 files |
| NNC3 307, NCP 28 or 29 | NPUC v2.4.11.l | `Model` slot 8 is `[4]` instead of `[0]`; two option strings encrypted; NCP 29 moves weights and constants to wrapper sections 2 and 3 | 5 files: 3 with NCP 28, 2 with NCP 29 |

NCP 29 has no public header. Its layout below is inferred from two files.

## Samples
Vendor files: `<app>/app/src/main/assets/<file>` in the enn-sdk-samples commit above. MIT. Not stored in this
repository; `tests/labs/nnc/fetch_samples.sh` downloads and verifies them.

| File | sha256 | Size | Version | App folder |
| --- | --- | --- | --- | --- |
| FSRCNN_x2.nnc | aaf82a9f4f896ec2afebd4b2a0ebe9b88bee9caaae78feced665d36034edd27d | 413696 | 303 / NCP 28 | image-enhancement/FSRCNN_x2 |
| Real-ESRGAN-General-x4v3.nnc | 1a36e24c91b33358a437d432cfc5e57a5ccde1a683ce80dd00a13fd00dbb0c37 | 2867200 | 303 / 28 | image-enhancement/Real_ESRGAN_General_x4v3 |
| YOLOX_nano.nnc | 86178420fd602959dc552e870cb2058ca796b955e7f5e858f39b955a1d11ca44 | 3178496 | 303 / 28 | object-detection/YOLOX_nano |
| Gaze_MobileNetV2.nnc | b64ba2db5e1c5e94997044ece7a5dd77b8b651c0c0ca792221fc8d6819c9d158 | 5816320 | 307 / 28 | gaze-estimation/Gaze_MobileNetV2 |
| PoseNet_MobileNet.nnc | 04547801912281c8c72fdc4d66a0f4f2acd08b54b645d73cef3288a19c771131 | 7675904 | 212 / 27 | pose-estimation/PoseNet_MobileNet |
| YamNet.nnc | 00918370f278b35d44d073abce4978130d365357fc7ef7a7de01c92181e8a938 | 7757824 | 307 / 28 | audio-classification |
| NanoDet_EfficientLite0.nnc | 95bd80d3063f7027bb46f531c738c5aaf650b4252e9b7c2a64e4bb18e192ebec | 8085504 | 303 / 28 | object-detection/NanoDet_EfficientLite0 |
| RIFE.nnc | 089bd0a308711e337b85f3f644ad5ad81f7b07a867e8ff0195793bc8789744f9 | 10203136 | 307 / 29 | video-enhancement |
| MegaDepth.nnc | b9f0a9fa9ddb229948ad760ce845205fb2e1aafeff5bfdad3d4b8d9d4e87dd3a | 14430208 | 303 / 28 | depth-estimation/MegaDepth |
| DenseNet121.nnc | 8d30491283618bb2d01d266f05e0c2162895f2dd89667df114998509f91824d8 | 18604032 | 303 / 28 | image-classification/DenseNet121 |
| YoloP_320x320_simplify_O2_SingleCore.nnc | 0b9e20db7b4accf9ba99a6e57e9d6d6d1531eed88296e156fc53c6ec7dfd0da8 | 18624512 | 307 / 29 | drive-assistance |

Only the first 64 KiB of six more was read, which covers the wrapper, FlatBuffer and NCP header: DDRNet23_slim
(16343040 bytes), DLA34 (35287040), MiDaS_v2 (38682624), HRNet_Pose (68939776), HRNet_Segmentation (163254272), all
303 / 28, and TSN_ResNet50 (83869696), 307 / 28.

| File | Size | Source | License | Produced by |
| --- | --- | --- | --- | --- |
| add_hw2.nnc | 656 | exynova-npu `examples/`, sha256 ab0d59fb9f5fcbcbda0d6f111376767f3715102f5d23d0853034ac39804073f4 | Apache-2.0 | third-party generator, synthetic |

## Schema and family
- Schema, Samsung: no official one. `tests/labs/nnc/ennc.fbs` is derived from the shipped TFLite schema (Apache-2.0,
  shippable) and decodes all 17 vendor FlatBuffers. NCP has no schema: the layout is hand-written below.
- Netron reader: no (stub that refuses the file).
- Family: Samsung = partitioned container plus FlatBuffers. Copy `lazy/litertlm` for the wrapper and child extractions,
  `lazy/flatbuffers` with its TFLite use for the graph.

## Identification
- `NNC3`: ASCII at 0 (E4). Check u32 at 8 = `0x1000` and `ENNC` at `0x1004`. The version is u32 at 4.
- `ENNC`: FlatBuffers identifier at 4 (E5). Check the root offset is 4-aligned and at least 8. The version is `Model`
  slot 0. The root offset of vendor files is 4024 or 4028, so the vtable is inside the first 4 KiB.
- MPEG NNR: see `FORMAT-nnr.md`.
- Netron's regex `(\xC0|\xBC)\x0F\x00\x00ENNC|NNC3`: `0x0FBC` is the root offset of version 212, and `NNC3` is the
  wrapper. `0x0FC0` was not seen. Inside a wrapper the value is `0x0FB8`.
- Distinguish from: TFLite (`TFL3` at 4), Circle (`CIR0` at 4).
- Probe design: `Rank.STRUCTURE` for all three checks, `Rank.MAGIC` for a bare `NNC3` or `ENNC` signature. A name
  ending in `.nnc` alone must stay `Rank.EXTENSION`, because it cannot tell the two formats apart.
- Tried on 2026-12-17: all 20 samples matched exactly one check. None of 9,293 other files matched (package tests and
  data, the third-party sources above, and a checkout of MNN), with the extension ignored. No probe registered today
  matches any of the samples.

## File map
Offsets are from the start of the file. The full region list for all 11 files is in `tests/labs/nnc/regions.json`.

FSRCNN_x2.nnc (303, NCP 28, 413696 bytes):

| Offset | Length | Name | Type/Encoding | Evidence | Parsed? |
| --- | --- | --- | --- | --- | --- |
| 0x0 | 0x38 | NNC3 header | fixed header and 1 section record | E4 | yes |
| 0x38 | 0xfc8 | padding | zero, align 0x1000 | E3 | yes |
| 0x1000 | 0x2000 | ENNC FlatBuffer | FlatBuffers | E5 | yes |
| 0x3000 | 0x22c | NCP header | struct v28 | E5 | yes |
| 0x322c | 0xc0 | address vector | 12 x 16 | E5 | yes |
| 0x32ec | 0x4e0 | memory vector | 12 x 104 | E5 | yes |
| 0x37cc | 0x78 | group vector | 2 x 60 | E5 | yes |
| 0x3844 | 0x30 | thread vector | 2 x 24 | E5 | yes |
| 0x3874 | 0xd0 | llc vector | 13 x 16 | E5 | yes |
| 0x3944 | 0x16bc | padding | zero, includes the first 0x1000 bytes of the body | E3 | yes |
| 0x5000 | 0x16890 | isa[0] | opaque, NPU instructions | E4 | opaque |
| 0x1b890 | 0x2000 | padding | zero | E3 | yes |
| 0x1d890 | 0xdf14 | isa[1] | opaque, NPU instructions | E4 | opaque |
| 0x2b7a4 | 0x185c | padding | zero | E3 | yes |
| 0x2d000 | 0x324a0 | weight | opaque | E4 | opaque |
| 0x5f4a0 | 0x160 | padding | zero | E3 | yes |
| 0x5f600 | 0x2c20 | cdata[0] | opaque | E4 | opaque |
| 0x62220 | 0x20 | padding | zero | E3 | yes |
| 0x62240 | 0x2c20 | cdata[1] | opaque | E4 | opaque |
| 0x64e60 | 0x1a0 | padding | zero, file rounded up to 0x1000 | E3 | yes |

PoseNet_MobileNet.nnc (212, NCP 27, 7675904 bytes). One FlatBuffer spans the whole file, and the NCP sits inside its
`Buffer.data`:

| Offset | Length | Name | Evidence |
| --- | --- | --- | --- |
| 0x0 | 0x2000 | FlatBuffer head (tables, vector length of the NCP) | E5 |
| 0x2000 | 0x1b0 | NCP header v27 | E5 |
| 0x21b0 | 0x4cc | address, memory, group, thread, cu, constant, ntc and llc vectors, back to back | E5 |
| 0x267c | 0x86850 | isa[0], isa[1] | E4 |
| 0x89000 | 0x65b4a0 | weight | E4 |
| 0x6e4600 | 0x240 | cucode | E4 |
| 0x6e4840 | 0x6c4e0 | cdata[0], cdata[1] with a zero gap between them | E4 |
| 0x750d20 | 0x12e0 | FlatBuffer tail (tables after the buffer) | E5 |

RIFE.nnc (307, NCP 29, 10203136 bytes): NNC3 header 0x68 bytes (3 sections), FlatBuffer at 0x1000, NCP at 0x3000,
isa at 0x5000 to 0x469674, cucode at 0x46a674, weight at 0x46b000 (section 2), cdata at 0x918000 (section 3).

## Structures
All Samsung integers are little-endian.

### NNC3 wrapper (E4)
| Offset | Width | Name | Notes |
| --- | --- | --- | --- |
| 0x00 | 4 | magic | `NNC3` |
| 0x04 | u32 | version | 303 or 307, equal to `Model.version` in all 16 files |
| 0x08 | u32 | flatbuffer_offset | 0x1000 |
| 0x0c | u32 | pad | **Uninitialised memory** in 303 files: values vary and look like halves of pointers. Zero in 307 files. Never validate |
| 0x10 | u64 | flatbuffer_size | 0x2000 or 0x3000 |
| 0x18 | u32 | section_count | 1 or 3 |
| 0x1c | u32 | pad | uninitialised, as above |
| 0x20 + 24 i | u32, u32 pad, u64, u64 | index, pad, offset, size | index counts from 1. The pad is uninitialised |

Section offsets are relative to `flatbuffer_offset`, not to the file. Each section starts at the next 0x1000 boundary
after the previous one. Section order is NPU_BINARY, WEIGHT_BINARY, BIAS_BINARY.

### ENNC FlatBuffer (E5 for the shape, levels per field below)
The tables are TFLite up to `Tensor` slot 7 and `Operator` slot 8. The changes, all in `tests/labs/nnc/ennc.fbs`:

| Table.slot | Type | Name | Meaning | Level | Versions |
| --- | --- | --- | --- | --- | --- |
| Model.7, slot 2 | string | signature key | `EvX.Y.Z@LvX.Y.Z@SoCType_________` | E1 | all |
| Model.8 | [int] | slot_8 | `[0]` in 212 and 303, `[4]` in 307 | E0 | all |
| Model.9 | ubyte | slot_9 | 0 in all files | E0 | all |
| Model.10 | 4 bytes | slot_10 | `00 00 01 00` | E0 | 303+ |
| Tensor.8 | uint | producer | operator that writes the tensor. Absent if none | E3 | all |
| Tensor.9 | [int] | consumers | operators that read it. Empty for constants | E3 | all |
| Tensor.10 | - | - | never present | - | - |
| Tensor.11 | ubyte | slot_11 | 100 on constants and on the RESHAPE output | E0 | all |
| Tensor.12 | 4 bytes | binding | byte 0 = order, 1 to N; byte 3 = position in inputs + outputs, 1-based, 0 if internal; others 0 | E3 | 303+ |
| Operator.9 | ubyte | target_hw | 1 for CAST and RESHAPE, 4 for ENN_NPU | E3 | all |
| Operator.10, 11 | 4 bytes | slot_10, slot_11 | `00 01 00 01`, `00 21 00 00` | E0 | 303+ |
| BuiltinOptions 127 | table | EnnNpuOptions | 0 = FlexBuffer map, 1 = binary name, 2 = 4 bytes `01 01 00 01` (303+) | E5 | all |

The 4-byte values may be structs of bytes. The schema declares them `uint`, because pparse's FlatBuffers parser does not
read a struct stored inside a table.

Operator codes seen (`OperatorCode` slot 3): 53 CAST, 22 RESHAPE, 1013 ENN_NPU. exynova-npu also lists 1012 with options
126; not seen.

`Buffer`: version 212 stores `data` inline. The wrapper versions store `offset` and `size` (u64), with the offset
relative to the start of the FlatBuffer. Buffer 0 is empty. A `NEW_SHAPE` constant (8 or 12 bytes) sits at 0x2000 of the
FlatBuffer region, which is then 0x3000 long.

### NCP, the NPU program
Magic `0x0C0FFEE0` at 0, `hdr_version` at 4, `hdr_size` at 8, `intrinsic_version` at 0xc, `abi_version` at 0x10
(`0x03010100`). The last u32 of the header is `0xC0DEC0DE`. Offsets below are from the NCP start. Records are arrays of
u32.

| Field | v27 (E5) | v28 (E5) | v29 (inferred, E3) |
| --- | --- | --- | --- |
| Header size | 0x1b0 | 0x22c | 0x280 |
| Build strings | none | 0x158, inside `reserved` | 40 bytes at 0x14, 40 bytes at 0x3c |
| model_name | 0x14, 20 bytes | 0x14, 64 bytes | 0x64, 64 bytes |
| body_offset, body_size | 0x88, 0x8c | 0x7c, 0x80 | 0xcc, 0xd0 |
| Vector directory | fixed (offset, count) pairs from 0x40 | 14 x (version, offset, count) at 0x180 | 14 x same at 0x1d4 |
| address record | 16 bytes: m_addr at 4, size at 12 | same as v27 | 24 bytes: m_addr at 4, size at 0x14 |
| memory record | 36 bytes: address index at 0x20 | 104 bytes: address index at 0x54 | same as v28 |
| group record | 68 bytes: isa offset at 0x3c, size at 0x40 | 60 bytes: isa offset at 0x1c, size at 0x24 | 68 bytes: isa offset at 0x24, size at 0x2c |
| thread record | 28 bytes | 24 bytes | 72 bytes |
| interruption, llc | 28, 16 bytes | 28, 16 bytes | none present; llc 16 bytes |
| m_addr is relative to | NCP start | body | body, or 0 when the data is in a wrapper section |

- v27 pairs: address 0x40, memory 0x48, pwrest 0x50, interruption 0x58, group 0x60, thread 0x68, constant 0x70 (12-byte
  records), cu 0x78 (16), ntc 0x80 (offset only, no count, 4 bytes), io 0x90, rq 0x98, llc 0xa4.
- v28 directory order: address, memory, group, thread, interruption, descriptor (20), kernel (72), pwrest (16), llc,
  then 5 spare. In v29 llc is entry 7, not 8.
- isa offsets are relative to the body in all three versions.
- memory record: type at 0, pixel_format 4, width 8, height 0xc, channels 0x10, wstride 0x14, cstride 0x18,
  iomap_index 0x1c.
- memory types, v28 and v29: 0 input, 1 output, 2 intermediate, 3 to 6 pixel planes, 7 cucode, 8 weight, 9 cdata,
  10 rodata, 11 bypass, 12 golden, 13 global intermediate. v27: 7 weight, 10 cdata, 13 cucode.
- `hdr_size` is **not** the size of the header struct. It is 0x1000 in v28 and v29, and 0x67c in v27, where it covers the vectors.
- v28 `operation_group` (0x78) is 0x40 for FP16. Every model seen is FP16.

## Tensors
- Samsung metadata: the TFLite `Tensor` table. Data: `Buffer`, inline or by offset as described above.
- dtype: TFLite `TensorType` names. Seen: FLOAT32, FLOAT16, INT32, UINT8. No file has quantization parameters.
- Constants are `NPU_BINARY`, `WEIGHT_BINARY`, `BIAS_BINARY` (UINT8) and `NEW_SHAPE` (INT32). **The original layer weights
  are not separate tensors.** They are packed for the NPU in one block, with no table that names layers or shapes.
- Length check: `shape x dtype` equals the buffer size in 10 of 11 files. In PoseNet the inline vector is 7662881 bytes,
  one more than the tensor shape. The shape is right: it equals the NCP `hdr_size + body_size`.
- NCP feature maps: `width x height x channels x 2` bytes (FP16). They match the FLOAT16 tensors around ENN_NPU.

## Graph
- Samsung: one subgraph, TFLite operators and index lists. Shape of every file: one CAST (FLOAT32 to FLOAT16) per input,
  one ENN_NPU, one CAST back per output, sometimes a RESHAPE. The network itself is inside ENN_NPU as instructions, so
  the original graph cannot be recovered.
- ENN_NPU takes the feature inputs and then the constant tensors.
- Edges can be checked twice: from the operator lists, and from `producer` and `consumers`. They agree in all 17 files.

## Provenance metadata
- `Model.version`, `Model.description` (input names, types and shapes as text), signature key string, subgraph name.
- ENN_NPU options, a FlexBuffer map: COMPILED_COMMAND, FRAMEWORK (`SNC`), HW_CFU, NAME, NCP_VERSION, NPUC_VERSION,
  OPT_LEVEL, QUANT_BW, QUANT_DEV, QUANT_MODE, SOC_TYPE (`Root`, `Solomon`, `Thetis`).
- 212 and 303: COMPILED_COMMAND is the full compiler command line, with build-host paths.
- 307: adds `Encripted` (their spelling) = `true`, and COMPILED_COMMAND and NAME are hex text of unknown ciphertext.
  Treated as opaque; recorded on `yannt-aia`.
- NCP: model_name, v28 and v29 build strings such as `CDI:20250614-cfda1`.

## Companion files and dependencies
None. The NCP was not found to embed ELF, ZIP or TFLite files. No `pparse-cont:` issue is needed: FlatBuffers and
FlexBuffers parsers exist, and NCP is specific to this format.

## Schemas
`data/fbs/ennc/` holds `schema.fbs` (a copy of `tests/labs/nnc/ennc.fbs`), the TFLite Apache-2.0 license, `build.sh` and the
rendered `schema.json`. `EnnOptions126` is an empty placeholder that keeps `EnnNpuOptions` at union value 127.

## Inferences
| Claim | Evidence | Level | Counter-evidence checked |
| --- | --- | --- | --- |
| The wrapper and NCP tables account for every byte | 11 files: no overlaps, and every byte outside a region is zero (`ncp_layout.py`) | E4 | One earlier miss, the 4-byte v27 ntc record, is now a region |
| Wrapper u32s at 0x0c, 0x1c and in section records are uninitialised | Vary between 303 files with no relation to any size | E1 | Zero in all five 307 files |
| Tensor.8 and 9 are producer and consumers | Equal to the operator lists in 17 of 17 files | E3 | Constants list no consumers although ENN_NPU reads them |
| Tensor.12 byte 3 is the I/O position | Equal to inputs + outputs order in 16 of 16 files | E3 | Absent in 212 |
| Operator code 53 is CAST, not TRANSPOSE | Options type is 37 (CastOptions), and its two dtypes equal the tensor dtypes in every case | E3 | exynova-npu says TRANSPOSE |
| NCP v29 layout | Second magic at the header end, isa and data regions tile the file, section sizes match weight and cdata sizes | E3 | Two files only, from one compiler version |
| The NPU payload is not encrypted in 307 files | Byte entropy per region matches 212 and 303: isa 3.9 to 4.2 bits, weight 7.1 to 7.5, while ciphertext would be near 8. Addresses and sizes in the NCP header are plain | E3 | FSRCNN_x2 weight is 2.6 bits, a small and sparse model |

## Open questions / next session
- `Model` slots 8 to 10, `Tensor` slot 11, `Operator` slots 10 and 11: constant in all files, so differential evidence is
  needed. That needs Samsung's compiler, which is not public. Keep them as raw values.
- NCP v29: confirm against an official header when a newer kernel source is published. Versions below 27: headers exist,
  no file.
- No quantized (INT8) vendor file was found. Check the quantization table and feature-map sizes when one turns up.
- Last tried: read all 17 vendor files with one schema (works), and locate per-layer weights in the NCP (no table found).

## Test vectors
The parser's named regions equal `tests/labs/nnc/regions.json` for all 11 files, and its graphs equal `graphs.json`.
`tests/unit/test_nnc_parser.py` checks both when `NNC_VENDOR_DIR` is set.

Coverage is the share of bytes in named regions, opaque ones included; the rest is zero padding. Both add up to the whole
file in all 11 cases. Most of each file is opaque: isa, weight, cdata and cucode.
Expected graphs are in `tests/labs/nnc/graphs.json`.

| File | Tensors | Operators | NCP at | Regions | Padding bytes | Coverage |
| --- | --- | --- | --- | --- | --- | --- |
| FSRCNN_x2 | 5 | CAST, ENN_NPU, CAST | 0x3000 | 13 | 25088 | 93.9% |
| PoseNet_MobileNet | 13 | CAST, ENN_NPU, 5 x CAST | 0x2000 | 17 | 692 | 99.99% |
| RIFE | 9 | 2 x CAST, ENN_NPU, CAST | 0x3000 | 14 | 36416 | 99.6% |
| DenseNet121 | 7 | CAST, ENN_NPU, CAST, RESHAPE | 0x4000 | 13 | 29638 | 99.8% |
| YoloP | 15 | CAST, ENN_NPU, 5 x CAST | 0x3000 | 14 | 34130 | 99.8% |
