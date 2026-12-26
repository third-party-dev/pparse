# FORMAT: om

Status: complete (IMOD: identify, tensors, graph, metadata, file map; PICO: identify, graph, file map)   Updated: 2026-12-23
Blocked: `is_encrypt` files (the partitions stay `encrypted` regions, no key recovery); PICO parameter blob layout (no source)
Producer(s): Huawei Ascend CANN `atc` (ATC = Ascend Tensor Compiler), HiAI DDK (1.0 files), HiSilicon SVP tools (`PICO`)
Extensions: `.om`        Beads: yannt-k25

`.om` is the Huawei Ascend "offline model" (DaVinci OM) produced by CANN's
Graph Engine (GE). It is not a MindSpore format: the embedded graph is GE's
`ge.proto.ModelDef`. Netron reads a second, unrelated container under the same
extension: `PICO` (DaVinci OM SVP, Smart Vision Platform), a tag-stream layout.

## Sources

| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| `github.com/Ascend/parser` commit fc02ad76 (2021), local checkout `/opt/ityssd/upstream/Ascend-parser`, read 2026-12-23 | official | `metadef/third_party/graphengine/inc/framework/common/types.h` l.836: `ModelFileHeader`, `ModelPartitionTable`, `ModelPartitionMemInfo`, partition enum 0-4; `parser/common/parser_types.cc` l.444-451: magic `0x444F4D49`, header length 256; `metadef/proto/ge_ir.proto` and `task.proto`; `metadef/inc/external/graph/types.h`: C++ `DataType` and `Format` enums | Apache-2.0. Lifts the header table to E5. |
| Netron `source/om.js`, `om-proto.js` (main, read 2026-12-23) | RE, reliable | header fields after `om_ir_version` (`model_num`, `model_length`, ...), 4/8-byte table width probe, partition types 5-12 and 20-24, `DEVICE_CONFIG` records, Const weight lookup (`merged_offset`, `data_offset`, `weight_size`), `PICO` header and TLV model | MIT. |
| ATC 7.6 output `yolov5su.om` (local, from the ONNX beside it) | sample | `MODEL_INOUT_INFO`, `attr_name_enum` key encoding | see Samples |
| Netron issue attachments (7 files, see Samples) | samples | 1.0 HiAI files, ATC 1.78/1.84 files, two PICO files | not committed; licence unknown |

## Versions

| Format version | Producers | Differences | Samples |
| --- | --- | --- | --- |
| header `version` 0x10000000 (`MODEL_VERSION` in types.h) | HiAI DDK (`custom_version` 3.31.z.0, 3.51.z.0) | no `model_num`: fields after `om_ir_version` start 4 bytes earlier; u32 partition table; TASK_INFO, when present, is a `ge.proto.GraphDef` (GraphOp subgraph) | hwhiaimodel-subgraph, netron_issue_788, netron_issue_798 |
| 0x20000000 | ATC 1.78, 1.84, 7.6 (`custom_version` 1.11.z.0) | `model_num` u32 at 0x9C, `model_length` u64 at 0xB8; partition table in u32 (ATC 1.78) or u64 (ATC 1.84, 7.6) words; TASK_INFO is `domi.ModelTaskDef` | yolov5s (u32), image_HDR_enhance, yolov5su (u64) |
| ATC 7.6 | | `MODEL_INOUT_INFO` partition (type 8); attribute names and string values through `attr_name_enum` / `attr_value_enum` tables; `om_compress_version` 1 | yolov5su |
| `PICO` | SVP tools | different container | resnet50_issue_svp (debug: ops kept), yolov8 (release: no ops) |

The table width does not follow the header version (yolov5s is 0x20000000 with
u32 words), so it is chosen from the bytes (see Identification).

## Samples

| File | sha256 | Size | Version | Source | Produced by |
| --- | --- | --- | --- | --- | --- |
| yolov5su.om | 893a40f9cf0af7fd2678caa3a966adf343a62636713a8cefe8287c1a8597c718 | 19,302,732 | 0x20000000, u64 table | local `imports/models/yolov5-om/` (not in the package) | `atc --model=yolov5su.onnx --framework=5 --output=yolov5su --input_format=NCHW --input_shape=images:1,3,640,640 --soc_version=Ascend310` (ATC 7.6.0.1.220, from the header) |
| hwhiaimodel-subgraph.om | 1c2cda990c0ac4203b3bb4ea1c53da4b66ad096d907b7c7c21a1595040d46853 | 2,264 | 0x10000000, u32 | github.com/lutzroeder/netron/files/7114899 | HiAI |
| netron_issue_788.om | 3fb95b0c1883c7b68f34dd2344f55a68df7c7ee0c1a80c1b5e2886723de9f15d | 1,448,682 | 0x10000000, u32 | netron/files/7104677 | HiAI 3.31 (int8 quantized SqueezeNet) |
| netron_issue_798.om | 387265fe2dc38165ca0ea683330a09554e354544df6672f589bf762ca91db057 | 1,501 | 0x10000000, u32 | netron/files/7104598 | HiAI 3.51 |
| yolov5s.om | d9478fa5e80ab7e4721217fda08fa0ab22b24408bd4c0f404f026ab80e71f948 | 16,208,008 | 0x20000000, u32 | netron/files/12136842 | ATC 1.78.23.34.230 |
| image_HDR_enhance.om | 3df1e84f7785a7538880e09b17d4759390549b8c0dae369c143566881940d1d8 | 1,318,239 | 0x20000000, u64 | netron/files/12787720 | ATC 1.84.T13.0.B228 (TensorFlow source) |
| resnet50_issue_svp.om | e3ed5e4aa1fb44f4b15400e2e76151f37cfaa211a74db5643379932ef2614ef3 | 52,046,951 | PICO | netron/files/9892582 | SVP |
| yolov8.om | 6f423ee626c208f020627c2091dafd3a4e83d042472487f24c770850daa700df | 11,966,632 | PICO | netron/files/12981666 | SVP |

`tests/labs/om/fetch.sh DIR` downloads the public ones, and `OM_SAMPLE_DIR=DIR`
runs `test_public_samples` over them. Unit tests use synthetic files
(`tests/unit/test_om_parser.py`), not these.

## Schema and family

- Schema: official for the graph (`ge_ir.proto`) and the task list
  (`ge_task.proto`, upstream `task.proto`), both Apache-2.0 and shipped in
  `data/proto/` with `build-ge.sh`. The container header has no schema but
  is fully specified in `types.h`.
- Netron reader: yes (`om.js`).
- Family: partitioned proprietary container (`lazy/om` is the reference
  parser for that row); MODEL_DEF and TASK_INFO are schema-driven protobuf.

## Identification

- `IMOD` at 0 (u32 0x444F4D49, E5), followed by the 256-byte header and the
  partition table at `headsize`.
- `probe`: `IMOD` plus a partition table that passes `choose_table`
  (STRUCTURE, reason has the version, label the platform version); `IMOD`
  alone is MAGIC; `PICO` whose `size` equals the file size and whose parameter
  region fits is STRUCTURE (else MAGIC); `.om` alone is EXTENSION.
  `match_magic` accepts `IMOD` and `PICO`.
- Table width (Netron's two-width probe, made stricter): for 8 and 4 bytes,
  read `count` triples; reject when a type is 32 or more or appears twice,
  when a partition ends past the file, or when there is no non-empty
  MODEL_DEF. Prefer the width whose partitions tile the bytes after the table
  exactly (E4); this alone decides all 6 IMOD samples. When the file is cut
  short no width fits, so the contiguous width is accepted and the cut is
  reported as a problem. While the size is unknown, the table is read only
  once both widths are readable.

## File map

IMOD (all offsets from the extraction start):

| Offset | Length | Name | Encoding | Evidence | Parsed |
| --- | --- | --- | --- | --- | --- |
| 0 | 256 | file header | `ModelFileHeader` | E5 | yes |
| 256 | `headsize` - 256 | unknown | - | - | opaque (none seen: `headsize` is 256 in all samples) |
| `headsize` | 4 + (w - 4) + 3·w·count | partition table | u32 count, pad to w, (type, offset, size) in w-byte words | E5 layout (u32 form), E4 width | yes |
| table end + offset | size | partition | see below | E4 (tiling) | per type |

Partitions (offsets are relative to the end of the table):

| Type | Name | Content | Parsed |
| --- | --- | --- | --- |
| 0 | MODEL_DEF | `ge.proto.ModelDef` | protobuf, E5 |
| 1 | WEIGHTS_DATA | Const tensors, quantization parameters, zero padding | data regions, E3 |
| 2 | TASK_INFO | `domi.ModelTaskDef` (0x20000000) / `ge.proto.GraphDef` (0x10000000) | protobuf, E5 |
| 3 | TBE_KERNELS | kernel records: u32 0x5D776EFD, u32 name_len, u32 bin_len, name, ELF binary | records, E4; ELF files become child extractions |
| 4 | CUST_AICPU_KERNELS | - | opaque (no sample) |
| 5 | DEVICE_CONFIG | u32 (0), then records: u32 len, name, u32 device | records, E3 (1 sample) |
| 6, 7, 9-12, 20-24 | FLOW_MODEL ... BUNDLE_MODEL_INFO | - | opaque (names from Netron, no sample) |
| 8 | MODEL_INOUT_INFO | records: u32 kind (0 inputs, 1 outputs), u32 length, body | structure, E4 (1 sample) |

PICO: 32-byte header (u32 magic, reserved, size, param_size, param_offset,
tmp_bufsize, tfm_offset, tfm_size), parameter region (opaque), model TLV run
from the end of the parameters to `tfm_offset` (structure), `tfm` region
(opaque, empty in both samples).

## Structures

### ModelFileHeader (256 bytes, little-endian)

| Offset | Width | Field | Evidence |
| --- | --- | --- | --- |
| 0x00 | 4 | magic `IMOD` | E5 |
| 0x04 | 4 | headsize (256) | E5 |
| 0x08 | 4 | version | E5 |
| 0x0C | 64 | checksum | E5 (zero in all samples) |
| 0x4C | 4 | length: file size - 256 in HiAI and ATC 1.78 files, 0 in ATC 1.84/7.6 | E5 field, E3 meaning |
| 0x50 | 1 | is_encrypt | E5 |
| 0x51 | 1 | is_checksum | E5 |
| 0x52 | 1 | modeltype (0 IR, 1 standard, 2 OM Tiny); 3 in netron_issue_798, 4 in hwhiaimodel-subgraph | E5 |
| 0x53 | 1 | genmode (0 offline, 1 online) | E5 |
| 0x54 | 32 | name | E5 |
| 0x74 | 4 | ops | E5 (0 in all samples) |
| 0x78 | 32 | userdefineinfo | E5 |
| 0x98 | 4 | om_ir_version (2 in all samples) | E5 |
| 0x9C | 4 | model_num (from 0x20000000) | E2 (Netron) + E3 (1 in all v2 samples) |
| 0xA0 | 20 | platform_version ("1.11.z.0") | E5 (0x9C before 0x20000000) |
| 0xB4 | 1 | platform_type | E5 |
| 0xB8 | 8 | model_length: file size - 256 when `length` is 0 | E3 (ATC 1.84, 7.6) |
| 0xC0 | 1 | need_check_os_cpu_info | E2 |
| 0xC1 | 1 | is_unknow_model (0 static, 1 dynamic) | E2 |
| 0xC2 | 62 | reserved (zero in all samples) | E3 |

In 0x10000000 files there is no `model_num`, so `platform_version` starts at
0x9C and `platform_type` sits at 0xB0, as in `types.h`. The bytes after that are
reserved. 788 and 798 hold "3.31.z.0" and "3.51.z.0" at 0x9C (E3). Netron reads
0xA0 there and gets ".z.0".

### MODEL_INOUT_INFO record body (inputs, outputs)

u32 count, then per tensor: u64 size, u32 format (`ge::Format`), u32 dtype
(`ge::DataType`, the C++ enum, not the proto one), u32 name_len, u32 dims_len,
u32 dims_v2_len, u32 shape_range_len, then name, dims (u64 each), dims_v2,
shape range bytes. Evidence E4: the lengths tile the 234-byte partition, and
size = product(dims) × 4 for both F32 tensors. Field names are descriptive.

### Attribute name tables (ATC 7.6)

ModelDef attributes `attr_name_enum` (list of strings), `attr_value_enum` and
`attrs_use_string_value` (list of bool, one per name). An `attr` key that
starts with NUL is an index into `attr_name_enum`: the following bytes are
base-127 digits (byte - 1, least significant first), so no byte is NUL. On
yolov5su the 127 two-byte and 68 three-byte keys map one-to-one onto the 195
names (E3). When `attrs_use_string_value[index]` is set, an integer value is
an index into `attr_value_enum`. On every Const this gives
`_ge_attr_op_kernel_lib_name = DNN_VM_GE_LOCAL_OP_STORE`, which is consistent.

## Tensors

Const ops (`Const`, `Constant`, `QuantizedConst`) are the tensors:

1. With a `value` attribute (HiAI and Netron's cases): `TensorDef.data`
   inline, else `weight_size` bytes in WEIGHTS_DATA at the descriptor's
   `merged_offset` attribute or `data_offset`. HiAI descriptors keep the
   logical shape while the bytes are in the device layout
   (`NC1HWC0`/`FRACTAL_Z`, channel counts rounded up to 16). For example
   [1,1000,1,1] int32 is stored in 4032 bytes, not 4000. Such tensors have
   `packed=True`, and their `nbytes` is the stored length. `as_numpy` refuses
   them.
2. Without `value` (ATC 1.78 and later): the consumer's `input_desc[k]`
   holds `data_offset` into WEIGHTS_DATA. The Const's `output_desc` gives
   dtype, shape (device layout, for example FRACTAL_Z [144,16,16,16]) and
   `origin_shape`/`origin_format`. `size` is the element bytes plus 32.
   Evidence E3: on yolov5s, image_HDR_enhance and yolov5su every Const is
   located (131, 46, 154), no two overlap, all offsets are 32-aligned, the
   first starts at 512 and the gaps are zero (padding).

dtype: `ge.proto.DataType` (`DTYPES` in meta.py) to pparse names; quantized
qint/quint map to the plain integer of the same width. If several consumers
disagree on a Const's offset, that is reported as a problem. An offset outside
WEIGHTS_DATA is a problem, not a crash, and the tensor keeps its metadata.

Quantization parameters (HiAI): `quantize_factor` is a NamedAttrs tree. Each
`X_value` bytes attribute with a partner `X_offset` (`scalereq` →
`scaledreq_offset`) is a copy of WEIGHTS_DATA bytes at that offset. It is
claimed as a data region only when the bytes are equal (E3: all 96 on
netron_issue_788).

## Graph

`graph()` returns nodes, edges, inputs, outputs, initializers and errors, as
the shared Graph view proposes. Nodes are all non-Const ops of every
`ModelDef.graph`, plus the TASK_INFO GraphDef in 0x10000000 files. Inputs are
`"op:index"` names. `"op:-1"` marks a control input: it is listed in
`control` and becomes an edge with `control=True`. Empty inputs are dropped.
Outputs are `name:i`, one per `output_desc`. Graph inputs and outputs come
from `GraphDef.input`/`output`, else from the Data and NetOutput ops. A
consumed tensor that is neither produced nor a Const is an error. All samples
give 0 errors.

PICO: `0x0111` op records (name 0x114, id 0x112, type 0x152, comma-separated
inputs 0x13C, seg_id 0x14B) and `0x0040` graph records with input and output
names. Release builds (yolov8) keep no ops.

## Provenance metadata

`metadata()` returns:
- the header fields;
- the ModelDef name, IR version and `custom_version`;
- all ModelDef attributes, with enum names decoded and the enum tables left
  out;
- `atc_version`, `atc_cmdline`, `soc_version`, `framework_type`,
  `opp_version`, `target_type`, `core_type` and `arch_type` when present;
- DEVICE_CONFIG devices, kernel names, MODEL_INOUT_INFO tensors, and the task
  count with ModelTaskDef memory and weight sizes.

For PICO: the header, model name, `batch_num`, and debug/release.

## Companion files and dependencies

None. TBE kernels are ELF objects, handed to the scanner as child
extractions named after the kernel. `fusion_result.json`, which ATC writes
beside the model, is not part of the file.

## Schemas

- `data/proto/ge_ir.proto` → `ge_ir.pb`, and `data/proto/ge_task.proto`
  (upstream `metadef/proto/task.proto`) → `ge_task.pb`. Both come from
  github.com/Ascend/parser fc02ad76 unchanged, Apache-2.0, and are rebuilt
  with `data/proto/build-ge.sh`. `ge_ir.pb` rebuilds byte-identical.
- `data/proto/om.proto` (`domi.ModelDef`, the older lineage) is unused: no
  sample needs it.
- Newer ATC writes fields that the 2021 `task.proto` lacks (yolov5su has 1162
  unknown-field lines in protoc's decode). The protobuf reader keeps them as
  unknown fields.

## Inferences

| Claim | Evidence | Counter-evidence checked |
| --- | --- | --- |
| Partitions tile the file after the table | E4 on 6 IMOD samples | none |
| u32 vs u64 table width is per producer, not per header version | E4: yolov5s (v2, u32) vs image_HDR (v2, u64) | - |
| Kernel record layout | E4: records tile TBE_KERNELS in 3 samples; every binary starts with `\x7fELF` | - |
| Const data via the consumer's `input_desc.data_offset` | E3 (see Tensors) | no overlaps, all inside WEIGHTS_DATA |
| GE tensor `size` = element bytes + 32 | E3 on all Consts of 3 ATC samples | - |
| MODEL_INOUT_INFO layout | E4 on 1 sample | size = dims × 4 |
| attr_name_enum key encoding | E3 (bijection, consistent values) | - |
| TASK_INFO is a GraphDef in 1.0 files | E5 on 1 sample (protoc decodes it with no unknown fields; as ModelTaskDef it gives 120 unknown fields) | - |
| hwhiaimodel-subgraph's 16 weight bytes are `0xbe` with no Const | E1: a fill pattern, kept opaque | - |

## Open questions / next session

- Field names for MODEL_INOUT_INFO, and record kinds other than 0 and 1
  (dynamic batch, dims info).
- Partition types 4, 6, 7, 9-12, 20-24: no sample. A CANN 8 model with
  dynamic shapes or a flow model would show some of them.
- `om_compress_version` 1 (yolov5su): nothing in the bytes is compressed, as
  far as the tiling shows.
- PICO parameter region (weights plus instructions) and `tfm`: no source.
- `modeltype` 3 (netron_issue_798) and 4 (hwhiaimodel-subgraph): not in the official enum.
- Encrypted files: no sample. Is the partition table clear text?
- `ModelTaskDef` link from tasks to kernels (`stub_func`, `kernel_name`)
  is not used yet.

## Test vectors

| Sample | Table | Partitions | Tensors (located) | Nodes / edges / errors | Coverage |
| --- | --- | --- | --- | --- | --- |
| yolov5su | u64, E4 | 8,0,1,3,2 | 154 (154) | 126 / 157 (2 control) / 0 | 1.0 |
| yolov5s | u32, E4 | 0,1,3,2 | 131 (131) | 121 / 150 / 0 | 1.0 |
| image_HDR_enhance | u64, E4 | 0,1,3,2 | 46 (46) | 49 / 59 / 0 | 1.0 |
| netron_issue_788 | u32, E4 | 0,1,2 (2 empty) | 52 (52, packed int8) + 96 quant ranges | 42 / 49 / 0 | 1.0 |
| netron_issue_798 | u32, E4 | 0,1,5 | 1 (1) | 4 / 3 / 0 | 1.0 |
| hwhiaimodel-subgraph | u32, E4 | 0,1,2 | 0 | 6 (main + subgraph) / 4 / 0 | 0.993 (16 bytes 0xbe) |
| resnet50_issue_svp | PICO | - | - | 75 / 90 / 0 | 0.0006 (parameters opaque) |
| yolov8 (PICO, release) | PICO | - | - | 0 | 0.0001 |
