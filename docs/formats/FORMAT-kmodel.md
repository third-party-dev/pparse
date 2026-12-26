# FORMAT: kmodel

Status: tensors   Updated: 2026-12-22
(identified = magic/version and header arithmetic checked on head bytes of public samples; no full Phase B)
Blocked: none for the container; K230/K510 module payloads come from closed-source nncase backends (opaque); graph for V5+ needs a stackvm bytecode decoder
Producer(s): nncase (`kendryte/nncase`): v0.1.x (C#, `ncc -o k210model`) -> V3; v0.2.x -> V4; v1.x -> V5; v2.0.0-v2.3.0 -> V6; v2.4.0+ and v3.x -> V7        Extensions: .kmodel        Backlog: TASK-42

Resolution: `.kmodel` is the compiled runtime model written by nncase for Kendryte /
Canaan chips (K210, and with nncase 1.x/2.x also K510/K230). It is one file format
with several incompatible layout generations selected by a version field. The
`ident/extensions.py:366-377` entry ("Kendryte / Kendryte K210") is not wrong but is
narrow: V5+ files carry modules for `stackvm`, `k210`, `k230`, `k510` (Netron
`source/kmodel.js:1133-1136`), and the K230 line is produced by nncase 2.x.

## Sources
| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| https://raw.githubusercontent.com/kendryte/nncase/master/src/Native/include/nncase/runtime/model.h (accessed 2026-12-04) | official | V7 structs: `model_header` (l.38-47), `function_header` (l.49-55), `module_header` (l.57-64), `section_header` (l.66-74), `SECTION_MERGED_INTO_RDATA = 1` (l.76), `shape_header` (l.78-96), `MODEL_IDENTIFIER = 'KMDL'` (l.98), `MODEL_VERSION = 7` (l.99), `MAX_SECTION_NAME_LENGTH = 16`, `MAX_MODULE_KIND_LENGTH = 16` (l.21-22), `MODEL_HAS_NO_ENTRY = -1` (l.23) | Apache-2.0 (repo `LICENSE`) |
| same path at tags v2.0.0, v2.1.0, v2.2.0, v2.3.0 (MODEL_VERSION = 6) and v2.4.0, v2.5.0, v2.8.0, v2.11.0, v3.0.0, v3.10.1 (= 7) (accessed 2026-12-04) | official | V6 structs (v2.1.0 l.38-76: all u32 fields, `section_header` has `size`, `memory_size`, `reserved0`) and the V6 -> V7 switch | version per tag read by grep of `MODEL_VERSION` |
| https://raw.githubusercontent.com/kendryte/nncase/release/1.0/include/nncase/runtime/model.h (identical at v1.0.0, v1.9.0) (accessed 2026-12-04) | official | V5 structs: `model_header` with `header_size` (l.23-33), `function_header` (l.35-45), `module_header` (l.47-58), `mempool_desc` (l.60-65), `shared_mempool_desc` (l.67-71), `section_header` (l.73-80), `MODEL_VERSION = 5` (l.110) | Apache-2.0 |
| https://raw.githubusercontent.com/kendryte/nncase/v1.9.0/include/nncase/runtime/datatypes.h and `datatypes.def` (accessed 2026-12-04) | official | V5 `memory_range` {u8 location, u8 datatype, u16 shared_module, u32 start, u32 size} (datatypes.h l.487-494); memory locations input=0, output=1, rdata=2, data=3, shared_data=4, private_base=64 (l.407-413); datatype codes int8=0x00 ... bfloat16=0x0B (datatypes.def l.1-12) | Apache-2.0 |
| https://raw.githubusercontent.com/kendryte/nncase/v1.9.0/src/runtime/interpreter.cpp, `runtime_module.cpp`; master `src/Native/src/runtime/interpreter.cpp`, `runtime_module.cpp` (accessed 2026-12-04) | official | loader order: model header, then `modules` x (module read as a span of `module_header.size` bytes, interpreter.cpp v1.9.0 l.51-55, master l.45-50); inside a module: header, mempools (V5), functions (each `function_header.size` bytes, runtime_module.cpp v1.9.0 l.60-72), then sections | Apache-2.0 |
| https://raw.githubusercontent.com/kendryte/kendryte-standalone-sdk/develop/lib/nncase/v0/include/runtime/model.h (accessed 2026-12-04) | official (nncase v0.2 runtime bundled in the K210 SDK) | V4: `model_target` CPU=0/K210=1 (l.23-27), `model_header` 10 x u32 (l.29-41), `MODEL_VERSION = 4` (l.44), `node_header` {opcode, body_size} (l.46-50) | Apache-2.0 |
| https://raw.githubusercontent.com/kendryte/kendryte-standalone-sdk/develop/lib/nncase/v0/include/datatypes.h (accessed 2026-12-04) | official | V4 `datatype_t` float32=0, uint8=1 (l.26-30); `memory_type_t` const=0, main=1, k210_kpu=2 (l.116-121); `runtime_shape_t = std::array<int,4>` (l.123); `memory_range` {memory_type, datatype, start, size} (l.152-158) | enum width is the C++ default (4 bytes); 16-byte `memory_range` checked by tiling (Inferences) |
| https://raw.githubusercontent.com/kendryte/nncase/v0.2.0-beta4/src/runtime/interpreter.cpp (accessed 2026-12-04) | official | V4 load order (l.23-50): header, inputs `memory_range[]`, input shapes `runtime_shape_t[]`, outputs `memory_range[]`, `constants` bytes, `node_header[nodes]`, node bodies; checks identifier, version, target in {CPU, K210} (l.29) | Apache-2.0 |
| https://raw.githubusercontent.com/kendryte/kendryte-standalone-sdk/develop/lib/drivers/include/kpu.h, `lib/drivers/kpu.c` (accessed 2026-12-04) | official | V3 `kpu_kmodel_header_t` 7 x u32 {version, flags, arch, layers_length, max_start_address, main_mem_usage, output_count} (kpu.h l.350-359); `kpu_model_output_t` {address, size} (l.370-374); layer types `KL_*` incl. `KL_K210_CONV = 10240` (l.376-408); `kpu_model_layer_header_t` {type, body_size} (l.410-414); loader accepts `version == 3 && arch == 0`, else `version == 'KMDL'` goes to nncase (kpu.c l.1372-1400); older `kpu_model_header_t` with `version == 1` (kpu.h l.361-368, kpu.c l.316) | Apache-2.0 (kpu.h l.3) |
| https://raw.githubusercontent.com/kendryte/nncase/v0.1.0-rc5/src/NnCase.Converter.K210/Converters/Stages/Generate/Generator.cs (accessed 2026-12-04) | official (V3 writer) | writes version 3, flags (bit0 = 8-bit weights), arch 0, layer count, max start address, main mem usage, output count + outputs, then layer headers and bodies (l.73-100); an `AlignStreamPosition(8)` call precedes this in an earlier loop (l.70), meaning unconfirmed | Apache-2.0 |
| https://raw.githubusercontent.com/kendryte/nncase/{v0.1.0-rc5,master}/README.md (accessed 2026-12-04) | official | v0.1 `ncc -i tflite -o k210model ... .kmodel` (l.58-60); master: K510/K230 backend sources are not open source, use pip packages `nncase-kpu` (l.118) | |
| Netron `source/kmodel.js` (local checkout dd82f5d, accessed 2026-12-04), registered at `source/view.js:7319` for `.kmodel` | RE with samples (third-party reader) | detection (l.231-246); supported versions 3-7 (l.255); V3 layers incl. K210_CONV register bitfields (l.263-538); V4 header + ops (l.540-1030); V5-V7 modules/functions/sections (l.1031-1148); per-version readers (V3 l.1245, V4 l.1288, V5 l.1409, V6 l.1558, V7 l.1670); stackvm bytecode readers (l.1752, l.2059) | MIT (Lutz Roeder). Stackvm decoding is present but disabled (`reader = null`, l.1127) |
| Netron `test/models.json` l.2973-3110 (local checkout) | RE | public sample URLs for V3-V7 (GitHub issue #871 attachments) | |

Netron reader: yes (`source/kmodel.js`); no bundled schema (layouts are hand-coded).

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| V1 (unconfirmed as ".kmodel") | pre-nncase K210 SDK tool (unknown) | `kpu_model_header_t` {version=1, flags, layers_length, max_start_address, layers_argument_start} (kpu.h l.361-368, kpu.c l.316). Netron rejects < 3 (l.255) | none |
| V3 | nncase v0.1.x (Generator.cs l.73) | no magic; u32 version = 3 at 0; 28-byte header, outputs table, layer header table, layer bodies; K210 KPU register images inside K210_CONV bodies (Netron l.420-470) | cifar10.kmodel, mbnetv1.kmodel |
| V4 | nncase v0.2.x (SDK `lib/nncase/v0`, MODEL_VERSION = 4) | magic `KMDL` (bytes `LDMK`) + version; target CPU/K210; inputs/shapes/outputs/constants/node headers/node bodies; dtypes float32/uint8 only | iris.kmodel, deskv2beta4, mbnet75, ... |
| V5 | nncase v1.0.0 - v1.9.0 | module/function/section container; `header_size` fields in model, module and function headers; mempools; 12 dtypes | mnist.kmodel, mobilenet_v2.kmodel |
| V6 | nncase v2.0.0 - v2.3.0 | `header_size` and mempools dropped; function header {parameters, entrypoint, text_size, size, sections, reserved0}; section header gains `size`, `memory_size` (all u32) | face_detection_320.v6 and 2 more |
| V7 | nncase v2.4.0 - v3.10.1 (current master) | same as V6 but module `size`, function `entrypoint/text_size/size`, section `size/body_start/body_size/memory_size` widened to u64 | face_detection_320.v7 and 2 more |

V6 -> V7 tag boundary from `MODEL_VERSION` at v2.3.0 (6) vs v2.4.0 (7); intermediate commits not checked.

## Samples
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| cifar10.kmodel | 3138c1eb...7818 | 283,924 | V3 | https://github.com/lutzroeder/netron/files/7965167/cifar10.kmodel.zip | unknown (issue attachment) | unknown (nncase v0.1) |
| iris.kmodel | d2003044...f815 | 720 | V4 | https://github.com/lutzroeder/netron/files/8111178/iris.kmodel.zip | unknown | unknown (nncase v0.2) |
| mnist.kmodel | 30ba6919...ed42 | 1,472 | V5 | https://github.com/lutzroeder/netron/files/8111312/mnist.kmodel.zip | unknown | unknown (nncase v1.x) |
| face_detection_320.v6.kmodel | 2b6ce992...9fcf | 589,000 | V6 | https://github.com/user-attachments/files/22859146/face_detection_320.v6.kmodel.zip | unknown | unknown (nncase 2.0-2.3, K230) |
| face_detection_320.v7.kmodel | 56d35ded...eae9 | 584,576 | V7 | https://github.com/user-attachments/files/22859159/face_detection_320.v7.kmodel.zip | unknown | unknown (nncase 2.4+, K230) |

Downloaded to the scratchpad only (not committed, not in PKG). More URLs (V3: mbnetv1; V4: deskv2beta4, LPbox_1_branch, mbnet75, model, RFB-320, test1, ulffd_landmark, yolofast; V5: mobilenet_v2; V6/V7: person_detect_yolov5n, retinaface) in Netron `test/models.json` l.2973-3110. No local samples in `PKG/tests/data` or `PKG/tests/labs`.
Producer for tiny samples: `pip install nncase` (2.x, CPU/stackvm target writes V7) or nncase 1.x `ncc compile ... -t cpu` (V5); not tried.

## Schema and family
- Schema: none in schema-language form. Official C++ struct headers (above, Apache-2.0) are the layout source per version; facts can be implemented, headers are not shipped.
- Netron reader: yes (`source/kmodel.js`), V3-V7.
- Family (§4 catalog) and parser to copy: V5-V7 fit "Partitioned proprietary container" (`lazy/om`): magic + header, then size-prefixed modules -> functions -> named sections. V3/V4 are a flat header + `{type, body_size}` table + concatenated bodies, same tiling idea.

## Identification
- Magic / signature:
  - V4+: bytes `4C 44 4D 4B` ("LDMK", i.e. `'KMDL'` multichar constant stored little-endian) at 0, u32 LE version at 4 (Netron l.238-242; nncase model.h `MODEL_IDENTIFIER = 'KMDL'`). Seen on 4 samples (E3: magic + version + header arithmetic, see Inferences).
  - V3: no magic, u32 LE `03 00 00 00` at 0 (Netron l.235-236). Very weak alone.
- Cheap structural checks (<= 4 KiB head):
  - V3: `arch == 0` (kpu.c l.1372); `28 + 8*output_count + 8*layers_length` <= file size; when the layer table fits in the head, `body_start + sum(body_size) == file size`.
  - V4: `target in {0,1}`; `40 + 32*inputs + 16*outputs + constants + 8*nodes + sum(body_size) == file size`.
  - V5: `header_size >= 32` (Netron l.1428); module kind is NUL-padded ASCII (`stackvm`, `k210`, `k230`, `k510`); `header_size + module.size` chains to the next module / file end.
  - V6/V7: module kind at 32; module `size` (u32 at 32+20 for V6, u64 at 32+32 for V7) chains to the next module.
- Distinguish from: any file starting with u32 3 (V3) - require `.kmodel` extension plus the V3 arithmetic. Not confusable with other AI formats for V4+.
- Probe design: Rank.MAGIC for `LDMK` + version 4..7; Rank.STRUCTURE for V3 only with extension and arithmetic; weak signals: module kind strings, `.text`/`.rdata` section names.

## File map
Only what sources state (Phase B to extend):
- V3: header (28) | outputs (8 x output_count) | layer headers (8 x layers_length) | layer bodies, back to back (offsets per kpu.c l.1377-1381). Generator.cs l.70 calls `AlignStreamPosition(8)` in an earlier loop; on cifar10 the bodies tile with no padding (body 0 is 1444 bytes, not a multiple of 8), so that alignment is not between bodies (I1).
- V4: header (40) | inputs memory_range (16 x inputs) | input shapes (16 x inputs) | outputs memory_range (16 x outputs) | constants (`constants` bytes) | node headers (8 x nodes) | node bodies (interpreter.cpp v0.2 l.36-48).
- V5: model header (`header_size`) | modules: module header (`header_size`) | mempool_desc (8 x mempools) | shared mempools (8 x shared_mempools) | functions (each `function_header.size`, containing header + input/output memory_ranges + shapes, 8-aligned) | sections (32-byte header, `body_start` bytes of padding, `body_size` body, align 8) (Netron l.1041-1104).
- V6/V7: model header (32) | modules: module header | functions (each `size`) | sections (V6 header 40 bytes, V7 56 bytes, per struct) (Netron l.1081-1104).

## Structures
not covered in breadth pass (struct lists are in the cited headers; widths per version in the Versions table).

## Tensors
Breadth-pass pointers only:
- V3: weights live inside layer bodies; K210_CONV body has offsets to weights, batch-norm and activation tables relative to the body (Netron l.420-470), KPU 8/16-bit quantized (flags bit0 = 8-bit, Generator.cs l.74).
- V4: `constants` blob plus per-op bodies; tensors addressed by `memory_range {memory_type, datatype, start, size}`; dtypes float32/uint8.
- V5+: constants in the `.rdata` section (memory location `rdata` = 2); no tensor names in the container (Netron names values `<location>:<start>`, l.1527-1531).
- Not checked: whether nncase 2.x embeds names/type signatures (Netron V6 `deserialize_type`/`deserialize_datatype`, l.1606-1658, typecodes bool=0 ... bfloat16=12, pointer=100, valuetype=101).

## Graph
- V3/V4: ordered list of layers/nodes `{opcode, body_size}`; edges are memory addresses (no names); opcode tables in kpu.h l.376-408 and Netron V4 `register(...)` (l.583-1029).
- V5+: each function is stackvm bytecode in `.text` (entrypoint/text_size); a graph needs a bytecode decoder (Netron has opcode tables l.1752, l.2059, but disables them). `k210`/`k230`/`k510` module payloads are backend-specific; K230/K510 backends are closed source.
- Multiple modules and functions per file (entry_module/entry_function); no subgraph/control-flow structure documented beyond that.

## Provenance metadata
Only version, flags, target/arch and module kinds/versions are documented. No producer string known from sources.

## Companion files and dependencies
None: self-contained single file. No container parser needed.

## Schemas
None shipped.

## Inferences
- I1 (E4): V3 cifar10.kmodel: `28 + 8*1 + 8*9 = 108` and `108 + sum(9 body sizes) = 283924` = file size (head 4 KiB only; layer types 10240, 8, 10243, ... match kpu.h enum). Header: version 3, flags 1, arch 0.
- I2 (E4): V4 iris.kmodel: header flags 0, target 1 (K210), constants 280, nodes 4, inputs 1, outputs 1; `40 + 16 + 16 + 16 + 280 + 32 = 400`, `400 + 64+112+64+80 = 720` = file size. Confirms 16-byte memory_range and 16-byte shape. `reserved0` = 374 (non-zero; meaning unknown).
- I3 (E4): V5 mnist.kmodel (whole file < 4 KiB): header_size 32, alignment 8, 1 module `stackvm` (version 1, header_size 48, size 1440); `32 + 1440 = 1472` = file size; 2 mempools (rdata 0, data 51008), 1 function (header_size 32, size 88), sections `.rdata` (empty) and `.text` (1221 bytes); section walk with align 8 ends exactly at 1472.
- I4 (E3): V6/V7 face_detection_320: magic, version 6/7, alignment 8, 2 modules, first module `stackvm` with V6 size 5976 / V7 size 5792 read at the struct offsets. The second module header (at 6008 / 5824) lies beyond the 4 KiB head and was not read.

## Open questions / next session
- V6/V7: confirm `sum(module sizes) + 32 == file size` and read the second module kind (expected `k230`).
- Second-module (`k230`) payload layout: sections, and whether weights are separable from kernel code.
- V4 `reserved0` non-zero (374) on iris.kmodel.
- V3 `max_start_address`, KPU register bitfields: names only from Netron/kpu.h.
- Does V1 (K210 SDK `version == 1`) appear in the wild with the `.kmodel` extension?
- nncase 3.x (current master, MODEL_VERSION 7) adds new targets (ntt/cpu); check whether new module kinds appear.

## Test vectors
not covered in breadth pass (see Inferences for header values).

Priority note: Phase A: status=identified schema=none netron=yes samples=public blockers=none family=Partitioned proprietary container effort=M

## Implementation (2026-12-22)

Code: `lazy/kmodel/` (container tables, one record per step), `view/kmodel.py`; CLI `pparse kmodel view`.

Confirmed on Netron's public samples (V3 x2, V4 x8, V5 x4, V6 x3, V7 x2; `KMODEL_SAMPLE_DIR`, not committed):
- V3 `K210_CONV` body offsets are absolute file offsets; `FULLY_CONNECTED` body length is exactly 24 + weights + bias.
- V4: node bodies end at file size; every `kpu_conv2d` yields its weights through the relative offsets in its
  register block. `test1.kmodel` is 4 bytes short of its own node table.
- V5-V7: module, function and section walk ends exactly at each module end. V7 function header is
  {parameters u32, sections u32, entrypoint u64, text_size u64, size u64} (official header; Netron differs).
- One upstream "V7" download (`person_detect_yolov5n.v7.kmodel`) is a zip archive.

Graph: V3/V4 layers joined by memory address (no names in the format). V5+: one node per function.
Not done: StackVM bytecode, K210/K230 kernel sections and `.rdata` contents (reported as regions, so V5+ has
no tensor list); V5+ function type signatures in V6/V7; KPU batch-norm/activation tables (offsets only).
