# FORMAT: tengine

Identity (resolved 2026-12-04): `.tmfile` is the serialized model of **Tengine**
(OPEN AI LAB / OAID; "Tengine Lite" branch of https://github.com/OAID/Tengine),
a lightweight embedded C inference engine. The in-file format is called "tm2"
(`TM2_FILE_VER_MAIN 2`). It is a hand-laid-out, offset-linked little-endian
binary (FlatBuffers-like in spirit, but NOT FlatBuffers: no file identifier, no
vtables). `ident/extensions.py` entry 'tengine' (line 723-735) is correct on
extension, maintainer and links, but vague ("framework-specific IR"); its
purpose string has a stray trailing "3" ("...inference engine.3") copied from a
footnote. The `.tmfile` extension also appears in the 'tensorrt' (line 737) and
'tflite' (line 765) entries; those come from Netron's registration lists
(Netron view.js:7283, 7290) and are not evidence that those engines write
`.tmfile`: Netron tries its readers in turn and `tengine` has no magic, only a
structural check (see Identification).

Is it dead? **Not archived, but effectively dormant.** The GitHub repo is not
archived (no banner); its most recent commit on the `tengine-lite` branch is
2024-09-15 ("Build if supporting __ARM_FEATURE_FP16_VECTOR_ARITHMETIC (#1436)"),
before that 2023-05-18 and 2023-03-05 (commits page, accessed 2026-12-04).
Little activity for 2+ years; no releases listed. The documented model zoo is
on Baidu Netdisk / Google Drive (not freely scriptable). The `tengine.org` host
did not resolve from the research machine.

Status: graph   Updated: 2026-12-22
Blocked: none (format is open, header-documented; no container needed)
Producer(s): Tengine `convert_tool` (`tools/convert_tool`), `save_graph` (`tools/save_graph`, C API `save_graph`)        Extensions: .tmfile        Backlog: TASK-61

Priority note: Phase A: status=researched schema=unofficial netron=yes samples=none blockers=none family=none(offset-linked proprietary tables) effort=M

## Sources
| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| https://raw.githubusercontent.com/OAID/Tengine/tengine-lite/source/serializer/tmfile/tm2_format.h (28799 bytes, accessed 2026-12-04) | official (vendor header) | all struct layouts (TM2_Header 273, Model 282, Subgraph 297, Sub_Info 308, Node 326, Operator 333, QuantParam 340, Tensor 352, Buffer 358, per-op param structs), op type ids (`TM2_OPTYPE_*` 0..107, NUM=108), `TM2_FILE_VER_MAIN 2 / SUB 0 / COMPILE 0`, `TM2_OP_VER 1` | Apache-2.0. Most authoritative source. Canonical schema-equivalent. |
| https://raw.githubusercontent.com/OAID/Tengine/tengine-lite/source/serializer/tmfile/tm2_serializer.c (accessed 2026-12-04) | official | reader: version check `ver_main != 2` rejects (line 840); header at file base, root at `base + header->offset_root` (lines 83-90); NCHW/model_layout handling, const tensor handling (line 236) | Apache-2.0 |
| https://raw.githubusercontent.com/OAID/Tengine/tengine-lite/tools/save_graph/save_graph.cpp (accessed 2026-12-04) | official | writer: `SaveModelIntoMem` (line 325): header size = `sizeof(TM2_Header)`, objects appended, model root written last, header written last at position 0 (lines 329-369); `orig_format = graph->model_format`, `sub_format = 0`, only 1 subgraph, model name not saved (`offset_s_mname = 0`) | Apache-2.0 |
| https://raw.githubusercontent.com/OAID/Tengine/tengine-lite/source/api/c_api.h (accessed 2026-12-04) | official | enum values: `TENGINE_DT_FP32 0, FP16 1, INT8 2, UINT8 3, INT32 4, INT16 5` (58-63); `TENGINE_LAYOUT_NCHW 0, NHWC 1` (66-67); `TENSOR_TYPE_UNKNOWN 0, VAR 1, CONST 2, INPUT 3, DEP 4` (70-74) | Apache-2.0 |
| https://github.com/OAID/Tengine/wiki/The-format-of-tmfile (accessed 2026-12-04, fetched as summary) | official wiki | prose: header 10 bytes (u16 main, u16 sub, u16 compile, offset-to-root), root table 16 bytes, little-endian, tables aligned to largest member, offsets relative to file start, "only one subgraph is supported" | unconfirmed: summary only. Wiki header says 10 bytes; C struct `TM2_Header` is naturally padded to 12 (see Open questions). No magic given. |
| Netron `source/tengine.js` (local checkout dd82f5d, accessed 2026-12-04), 689 lines | RE (third-party reader) | working reader; sniffing at 237-245; format read 382-535; source-framework table 393-400; op registry with param type lists 276-380; dtype switch 160-167; header/layout refs at 249-251 | MIT (Lutz Roeder). Marked "Experimental" (line 2). Op table is older than the header (see Inferences). |
| Netron `source/tengine-metadata.json` (27942 bytes, ~447 `"name"` keys) | RE | op attribute names/types/defaults per op | MIT |
| https://github.com/OAID/Tengine (accessed 2026-12-04) | official | repo page: Apache-2.0, ~4.5k stars, 695 commits on `tengine-lite`, description "lite, high performance, modular inference engine for embedded device" | not archived |
| https://github.com/OAID/Tengine/tree/tengine-lite/tools/convert_tool (README) | official | producer: `./convert_tool -f onnx -m mobilenet.onnx -o mobilenet.tmfile`; source dirs caffe, darknet, mxnet, ncnn, onnx, tensorflow, tflite | fetched as summary; the full `-f` value list is unconfirmed |
| https://github.com/OAID/Tengine-Convert-Tools | official | older, separate converter repo (132 commits, Apache-2.0) | not archived by banner; relation to in-tree `convert_tool` not checked |

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| tm2 `2.0` (ver_main 2, ver_sub 0, ver_compile 0), `TM2_OP_VER 1` | Tengine Lite (tm2_format.h lines 35-39) | Per-op `op_ver` is stored on each operator (TM2_Operator.op_ver) so params can evolve; Netron resolves by version fallback (tengine.js:~253-275) | none local |
| tm1 (pre-Lite Tengine) | original "Tengine" (not Lite) | Netron and the Lite loader reject `ver_main != 2` (Netron 384-386, tm2_serializer.c:840) | unknown; unconfirmed that tm1 files exist publicly |

Source-framework enum (`TM2_Model.orig_format`), from Netron only (tengine.js:393-400, unconfirmed against the C enum, which was not located): 0 none, 1 Tengine, 2 Caffe, 3 ONNX, 4 MXNet, 5 TensorFlow, 6 TF Lite, 7 Darknet, 8 DLA (uses `sub_format` as version), 9 ncnn, 10 MegEngine, 11 OneFlow, 12 Horizon, 13 Bitman.

## Samples
None local (searched PKG/tests for `*.tmfile`: no hits). No raw public sample URL found: the upstream model zoo links are Baidu Netdisk and Google Drive folders (README), not reachable by plain HTTP. Small samples can be produced with `convert_tool` from a tiny ONNX/Caffe model (Apache-2.0 tools; build needs protobuf >= 3.10 per its README). Netron's test data may hold one (not checked; Netron checkout read-only, `find` by name could be done in Phase B).

| File | sha256 | Size | Version | Source | License | Produced by |
| --- | --- | --- | --- | --- | --- | --- |
| (none) | | | | | | |

## Schema and family
- Schema: **unofficial-as-schema, but official header**. There is no `.fbs`/`.proto`; the layout is defined by C structs in `tm2_format.h` (Apache-2.0, vendor-authored, shippable as facts; do not copy text wholesale). Rate as `schema=unofficial` in the Phase A line because it is not a machine-readable IDL and would be hand-coded in pparse.
- Netron reader: **yes** (`source/tengine.js`, `source/tengine-metadata.json`).
- Family (SKILL §4): no catalog row fits. Closest in spirit: "FlatBuffers" (u32 offsets, vectors as `{u32 count, items}`, strings as `{u32 size, u32 offset}`) and "Partitioned proprietary container". Existing pparse parser to copy for structure: `lazy/flatbuffers` (offset-table traversal) and `lazy/om` (hand-written header + tables). No FlatBuffers machinery can be reused for decoding; tables are plain C structs.

## Identification
- Magic / signature: **none**. The file starts with header u16 `ver_main`(=2), u16 `ver_sub`, u16 `ver_compile`, 2 pad bytes (assumed), u32 `offset_root`. Netron's sniff: `b[0] < 4 && b[1] == 0 && b[3] == 0` on the first 4 bytes and stream length > 12 (tengine.js:237-245). Strong prior: bytes 0-1 `02 00`. Evidence level E1 (source only).
- Cheap structural checks (<=4 KiB head, optional tail): `ver_main == 2`; `offset_root` (u32 at offset 8, assuming padded header) must be `< file size`, and `offset_root + 16 <= file size`; root table is written last before the header and therefore tends to sit near the END of the file (save_graph.cpp:364-369: root appended after subgraphs; header written at 0 afterwards). So a tail 4 KiB check is more informative than the head: parse the 16-byte root, check `orig_format` in 0..13, check the subgraph vector offset and that its `v_num` is 1 (writer emits exactly 1, save_graph.cpp:349-352). Whole structure is reachable through offsets, so a probe can follow root -> subgraph vector -> subgraph and bounds-check every offset against file size.
- Distinguish from: TFLite (bytes 4-7 `TFL3`; Netron registers `.tmfile` for its tflite reader but tflite needs the file identifier, view.js:7283), TensorRT engines (`ptrt`/`ftrt` magic, view.js:7290), ncnn `.bin`. Generic risk: a first-4-bytes sniff `02 00 ?? 00` is weak; confusable with any little-endian u16=2..3 header.
- Probe design: Rank.STRUCTURE (offset-chain validation) with extension `.tmfile` as a weak signal; never Rank.MAGIC (no magic).

## File map
Not covered in breadth pass beyond the writer order stated by save_graph.cpp (unconfirmed on bytes): `[TM2_Header at 0 (size sizeof(TM2_Header))] [subgraph payload objects: buffers/tensors/nodes/strings/vectors, appended in write order] [subgraph vector] [TM2_Model root]`, where `offset_root` points at the final root table (save_graph.cpp:329-369). All offsets are absolute from file start (wiki, unconfirmed).

## Structures
From tm2_format.h (field order = layout order; widths from the typedefs `tm_uoffset_t`=u32, `tm_size_t`=u32, `tm_bool_t`=u8, lines 21-23). Little-endian per wiki (unconfirmed). Padding follows C natural alignment of the compiler that wrote the file (unconfirmed; see Open questions).

| Structure | Fields (order) | Source line |
| --- | --- | --- |
| TM2_Header | u16 ver_main, u16 ver_sub, u16 ver_compile, u32 offset_root | tm2_format.h:273 |
| TM2_Model (root) | i32 orig_format, i32 sub_format, u32 offset_vo_subgraphs, u32 offset_s_mname | :282 |
| TM2_Subgraph | u32 subgraph_id, i32 graph_layout, i32 model_layout, u32 off_input_indices, u32 off_output_indices, u32 off_nodes, u32 off_tensors, u32 off_buffers, u32 off_name, u32 off_sub_info | :297 |
| TM2_Sub_Info | u32 subgraph_id, u32 input_wait_count, i32 data_type, u32 off_node_list, u32 off_input_tensor, u32 off_output_tensor, u32 off_device_name | :308 (Netron ignores) |
| TM2_Node | u32 node_id, u32 off_input_tensors, u32 off_output_tensors, u32 off_operator, u32 off_name, u32 off_attrs, u8 dynamic_shape | :326 |
| TM2_Operator | u32 op_ver, u32 operator_type, u32 off_param | :333 |
| TM2_Tensor | u32 tensor_id, u32 buffer_id, u32 off_dims, u32 off_name, u32 off_quantparams, i32 layout, i32 type, i32 data_type | :352 |
| TM2_QuantParam | i32 zero_point, f32 scale, i32 width | :340 |
| TM2_Buffer | u32 size, u32 off_data (0 = no data, Netron 493-500) | :358 |
| TM2_String | u32 size (incl. NUL), u32 off_data | tm2_format.h (struct before the vector types) |
| Vectors | `{u32 v_num; items...}` for offsets, indices, dims (i32), floats, anchors (4 f32 each) | tm2_format.h |
| TM2_Attr | u32 off_attr_name, u32 off_attr_val, i32 attr_type (string name/value pair) | tm2_format.h |

Netron reads exactly this chain (tengine.js:382-535), notable details: the 16-bit pad after `ver_compile` is skipped (line 388); `tensor.quantparams` is a single struct pointed at, although the header calls it a "vector of offsets" (`offect_vo_quantparams`, a typo upstream); see Open questions. Per-op param structs (`TM2_ConvParam` etc.) are listed in tm2_format.h after line 358; Netron encodes them as ordered type lists (i32/f32/vectors) in `register(...)` (tengine.js:276-380).

## Tensors
- Metadata: TM2_Tensor (dims vector of i32, name string, layout, type, data_type, quant params). Source: tm2_format.h:352.
- Data: constant tensors have `type == 2` (CONST) and a `buffer_id` into the subgraph's buffer vector; buffer = `{size, offset}` absolute (Netron 493-515; `Value` uses `tensor.type === 2` to decide initializer, line ~86 of tengine.js). Data is inside the same file; no companion file.
- dtype codes (c_api.h:58-63): 0 FP32, 1 FP16, 2 INT8, 3 UINT8, 4 INT32, 5 INT16 (Netron agrees, tengine.js:160-165). No BF16, no sub-byte or packed types stated. Quantization: per-tensor `zero_point`, `scale`, `width` (bit width) only (tm2_format.h:340); per-channel not represented in the header (unconfirmed: the vector-of-offsets name may allow several).
- Layout: `graph_layout` / `model_layout`: 0 NCHW, 1 NHWC (c_api.h:66-67); per-tensor `layout` too. Netron patches Convolution `input_channel` from weight dims depending on `graph_layout` (tengine.js:~545-560).
- Registry mapping (decision-2): F32, F16, I8, U8, I32, I16 only.

## Graph
- Node record: `TM2_Node` -> `TM2_Operator{op_ver, operator_type, off_param}`; `operator_type` -> op name via `TM2_OPTYPE_*` (tm2_format.h ~150-262, ids 0..107, with gaps: 104 is not defined, 105 SPATIALTRANSFORMER, 106 GELU, 107 LAYERNORM, NUM=108). Params are a packed struct per op (4-byte aligned i32/f32; `Generic` op carries an op-name string + max input/output counts).
- Edges: by tensor index: node `inputs`/`outputs` are index vectors into the subgraph tensor vector; no names needed. Graph inputs/outputs are node indices (not tensor ids) in Netron's reading (tengine.js:~40-47: `graph.nodes[input].outputs`). Const/INPUT nodes are suppressed in the view.
- Subgraphs: the vector holds subgraphs but writer emits 1 ("only 1 subgraph is supported", save_graph.cpp:349; wiki). `TM2_Sub_Info` (device name, node list, input wait count) exists for multi-device partitioning (VSI/TIM-VX/ACL) and is unused by Netron. No control flow ops in the op list (no If/While/Loop); has Cast, Where, Scatter, etc.
- Decision-3: flat single graph, indexed edges; trivial for a Graph view.

## Provenance metadata
Only `orig_format` (source framework) and `sub_format` (DLA version) in the root; model name string (`offset_s_mname`) is 0 in files from `save_graph` (save_graph.cpp:344). Per-node/graph names are optional strings (writer has `IsSaveString()`; unconfirmed whether the default is on). Per-node attributes (`TM2_Attr`) are string key/values. No producer/version string, no timestamp.

## Companion files and dependencies
None. No pparse-cont container needed (not HDF5, protobuf-text, BSON, etc.).

## Schemas
None shipped yet. Phase B/E: hand-code from `tm2_format.h`; keep an op-id table (108 entries) and a per-op param type list under `data/` as pparse-owned facts (Netron's `tengine-metadata.json` can be consulted but is MIT and Netron-specific).

## Inferences
No fingerprint check done (no local sample, no public tiny sample). No E-level claims on bytes.
- Netron's op table is stale vs the header: Netron registers 95 `Where`, 102 `PackModel`, 103 `Num` (tengine.js:372-380), while `tm2_format.h` has 102 SOFTPLUS, 103 RECIPROCAL, 105 SPATIALTRANSFORMER, 106 GELU, 107 LAYERNORM, NUM=108 (and its constants lack 104 and use NUM=108). Netron also has no entries for 104-107. Treat `tm2_format.h` as authoritative; E1 source-vs-source comparison.
- Netron's op name spellings differ from `TM2_OPSTR_*` (e.g. `DropOut` vs "Dropout", `INPUT` vs "InputOp", `Max` vs "Maximum"): names are cosmetic; use the header strings.

## Open questions / next session
- Header padding: C `TM2_Header` is u16 x3 + u32. Natural alignment gives `offset_root` at byte 8 and `sizeof = 12`, matching Netron's `skip(2)` (tengine.js:388); the wiki says 10 bytes. If the writer compiled with packing, the root offset would be at 6. Verify on a real sample (first 12 bytes).
- Where does the tail root table sit and is `v_num == 1` always? Check on a sample (tail 4 KiB).
- Not located: the C-side enum for `orig_format` (`graph->model_format`); only Netron's table. Look under `source/` for `MODEL_FORMAT_*`.
- `TM2_Tensor.offect_vo_quantparams` is "vector of offsets" in the header but read as a single struct by Netron; clarify per-channel quantization (INT8 models from the Tengine quantize tool, `tools/quantize`).
- String default: does `save_graph` store names by default (`IsSaveString`)?
- Param struct layouts for all ~100 ops; bool fields (`tm_bool_t`) are unaligned in Netron's reader (align(4) skipped for 'boolean').
- Samples: find a freely downloadable tiny `.tmfile` (or build one with `convert_tool` from a tiny ONNX model).
- tm1 / older Tengine (non-Lite) `.tmfile` files: do they exist in the wild? `ver_main != 2` is rejected by both readers.
- Siblings with no tasks/not covered: TIM-VX / VeriSilicon, Tengine-Convert-Tools (older converter repo).
- Opaque regions (decision-1): none known; every byte is reachable via offsets, but padding between objects needs alignment rules from a real sample.

## Test vectors
not covered in breadth pass

## Implementation (2026-12-22)

Code: `lazy/tengine/` (`meta.py` generated from `tm2_format.h` by `tests/labs/tengine/gen_meta.py`),
`view/tengine.py`; CLI `pparse tengine view`.

Confirmed on 14 public Netron models (Caffe, ONNX, TensorFlow, TFLite sources; `TENGINE_SAMPLE_DIR`, not
committed):
- Header is 12 bytes (`u16 x3`, pad, `u32 offset_root`); the root table is last in the file.
- `offect_vo_quantparams` points to a **vector of offsets** `{count, offset...}`; Netron reads it as one struct.
- A dims offset of 0 means no dimensions.
- `op_ver` does not identify the parameter layout. The writer puts each parameter block right before its
  operator table, so the block size does: smaller than the header's struct = older revision (leading fields
  decoded: `Eltwise`, `Reshape`, `Deconvolution`, `Slice`); larger = unknown, kept as `raw_words`
  (`Split` with `squeeze_axis`, a 6-word `Reshape`). The trailing fields of an old `Slice` are unreliable.
- `retinaface_benchmark.tmfile` ships constants without data (buffer offset 0).

Not done: `TM2_Sub_Info` (only counted); tm1 files (rejected).
