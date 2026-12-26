# FORMAT: rknn

Status: metadata   Updated: 2026-12-17   Beads: yannt-3m0
Phase E implemented for the verified subset. Unresolved fields and edges are reported below.
Blocked: none for observed framing. Unknown RV records and encrypted bodies remain opaque.
Producers: RKNN-Toolkit and RKNN-Toolkit2. Extension: .rknn.

Identity resolution: "RKNN" here is the Rockchip NPU deployment model written by
RKNN-Toolkit2 and loaded by the RKNPU2 runtime (`rknn_init`). ".rknpu" (named in the
assignment) is **not a file format**: RKNPU is the name of the NPU, its kernel driver
and the `rknpu2` runtime repo; no `.rknpu` extension was found in any source (web
search 2026-12-04). LLM models for the same NPU use `.rkllm` (RKNN-LLM SDK), a
separate format outside this ticket.

## Implementation

Use `pparse rknn view PATH`. The registered `lazy/rknn` wrapper bounds each
payload, checks schema references and queues the generic FlatBuffers and JSON
readers. `view/rknn.py` derives graph-local edges, tensor storage, metadata
and coverage. This implementation does not use a Rockchip runtime.

## Sources

Phase A accessed 2026-12-04.

| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| Netron `source/rknn.js` (local checkout dd82f5d) | RE with evidence | outer container read (`:498-555`), signatures (`:557-590`), flatbuffers/rknx/openvx/json model mapping, file dtype table (`:213`), OpenVX NBG header (`:628-663`) | MIT. Primary layout source. |
| Netron `source/rknn-schema.js` (dd82f5d) | RE with evidence | compiled inner schema: `rknn.Model/Graph/Node/Tensor` (`:6-121`), `rknx.*` (`:123-258`); identifier `RKNN` (`:8-10`) | MIT. Field names partial (`var1`...). |
| Netron `source/view.js:7306` | RE | registration: exts `.rknn .nb .onnx .json .bin /^model$/`, magics `^RKNN`, `^VPMN`, `^....RKNN` | source of pparse `ident/extensions.py:670-683` |
| pparse `data/fbs/rknn/schema.fbs` | RE (in-house) | original inner schema, 22 root fields | no license header; ours |
| airockchip/rknn-toolkit2 `rknpu2/runtime/Linux/librknn_api/include/rknn_api.h` (master, raw) https://github.com/airockchip/rknn-toolkit2 | official (runtime API, not file layout) | runtime dtype enum (`:173-186`), qnt types (`:212-216`), layouts NCHW/NHWC/NC1HWC2 (`:233-261`), decryption errors (`:111-113`), RKKE key envelope / RKCE encrypted models (`:443-465`) | "RKNN SDK License" (proprietary, redistribution restricted). Facts only; do not ship. |
| airockchip/rknn-toolkit2 `README.md`, `CHANGELOG.md` | official | versions (latest v2.5.0; "Update RKNN model encryption", `mini_rknn` conversion) | same license |
| HF `csukuangfj/sherpa-onnx-rknn-models` | sample host | small public `.rknn` files (silero-vad, 1.4-2.4 MB, per-SoC) | repo has no license tag |

No public spec of the file layout exists; no third-party RE write-up was found
(web searches 2026-12-04).

Phase B sources checked 2026-12-17. Paths and full SHA-256 keys in
[the manifest](../../tests/labs/rknn/samples.json) are relative to these roots.

* [Rockchip legacy](https://github.com/rockchip-linux/rknn-toolkit/tree/8e30ee72e772d6d39f2fcaf4047fead450b3ee89) — official examples `legacy` and `resize`. Redistribution rights unverified.
* [Rockchip Toolkit2](https://github.com/airockchip/rknn-toolkit2/tree/59a913d172e7f5ff03c9076e2ec7b1b1288ffd08) — official examples except those two and `vad`. RKNN SDK License.
* [Silero](https://huggingface.co/csukuangfj/sherpa-onnx-rknn-models/tree/main/vad) — third-party export `vad`, no license tag observed.
* [Netron tools/rknn.fbs](https://github.com/lutzroeder/netron/blob/dd82f5d/tools/rknn.fbs) — independent editable MIT RE schema, checked locally. Corrects the Phase A assumption that only generated JS exists. Partial, especially for inner 6.

## Versions and samples

The outer word, inner Root id 0 and JSON producer string are separate.
All sizes below are decimal bytes. Producer commands are unavailable for these
published exports. No sample is shipped. Use `python3 -I tests/labs/rknn/verify_layout.py PATH ...`
from the package root on local copies. The lab accepts only the pinned digests.

|Manifest id|Bytes|Outer / inner|JSON version|Payload bytes|JSON bytes|Header bytes|
|---|---:|---|---|---:|---:|---:|
|legacy|11745865|1 / raw|1.7.3|11702112|43721|24|
|resize|32416|2 / custom|1.3.0|0|1375|24|
|v2|4414774|2 / 1|1.4.2-source_code|4413632|1070|64|
|v6|10807|6 / 6|1.6.1-source_code|9152|1583|64|
|dual_residual_custom|18999|6 / 6|1.6.2-source_code|17344|1583|64|
|multiple_input_demo|23500|6 / 6|1.6.2-source_code|22080|1348|64|
|mobilenet_v2|4898701|6 / 6|1.6.1b16+6cc7752f|4897600|1029|64|
|mobilenet_v2_for_rk3562|4955201|6 / 6|2.3.2|4954112|1017|64|
|vad|1403693|6 / 6|2.1.0+708089d1|1401472|2149|64|
|v4099|7752683|0x1003 / RV1106|1.5.2-source_code|7750952|1659|64|
|v4100|4492530|0x1004 / RV1106|2.2.2-source_code|4491388|1070|64|

## Schema and family

- Schema: unofficial only. Two independent RE schemas: Netron `rknn-schema.js`
  (MIT, JS and tools/rknn.fbs) and pparse `data/fbs/rknn/schema.fbs` (in-house, shippable,
  already shipped). No official schema; the RKNN SDK License forbids treating the
  toolkit as a source to ship.
- Netron reader: yes (`source/rknn.js`, `source/rknn-schema.js`, `rknn-metadata.json`).
- Family (§4 catalog): none(header + FlatBuffers + JSON trailer). A small fixed
  header wrapping a FlatBuffers model (identifier `RKNN` at +4) followed by a
  u64-length-prefixed JSON graph. Parser to copy: `lazy/flatbuffers` with the existing
  `data/fbs/rknn/schema.json` for the payload, a small outer state (like
  `lazy/safetensors` for the length-prefixed parts) and `lazy/json` for the trailer.
  No new container type needed.

## Identification

E4 for the measured envelopes below. Use at most 4096 bytes from each end.
Rank.MAGIC for ASCII RKNN at 0, report the full u64 version if available.
Promote to STRUCTURE for consistent bounds plus a valid inner identifier,
root and vtable, or an in-window length and JSON start consistent with the map.
The legacy JSON length can be outside both windows. Require independent framing
before picking the short v2 alternative. Preserve ambiguity on truncation.
Unknown versions retain raw header and opaque remainder. Only .rknn merits
EXTENSION. Do not claim arbitrary .nb, .onnx, .json, .bin or model by name.

Netron-only candidates (E1 here) include bare +4 RKNN (validate root before
specializing), VPMN OpenVX NBG, RKNX/RKNX_SUB and CYPTRKNN. Check CYPTRKNN
before looking for bare RKNN at +4. Keep encrypted data opaque. RKCE/RKKE
are SDK terms without a verified file signature. No sample for these variants.
JSON keys alone are weak. Leave generic JSON and unrelated TFL3/ARMN to their readers.

## File map

All offsets relative to extraction start. LE fixed-width integers throughout.
H, D and J are header, payload and JSON sizes in the sample table. E4 across
all files except the explicitly single-sample extension. Half-open ranges.

|Start|Length|Region|Handling|
|---|---:|---|---|
|0|4|RKNN|ASCII|
|4|4|unknown|opaque, zero in all eleven|
|8|8|version|u64|
|16|8|D|u64|
|24|H−24|header extension|opaque, nonzero in both RV cases, never assume padding|
|H|D|payload|raw constants for legacy, FlatBuffers for inner 1/6, opaque for RV|
|H+D|8|J|u64|
|H+D+8|J|graph|UTF-8 JSON, ends at EOF except resize|

For resize, version 2 with D=0, the first length is at 24 and JSON is
[32,1407). The low-byte >1 rule in Netron fails here. At 1407 a u64 400
precedes a JSON array [1415,1815). At 1815 a u64 30593 precedes the
custom payload [1823,32416). Offsets in that array are relative to 1823.
`vx_kernel_bin` [1823,5432) starts SHDR, leave opaque. `op_lib_x86`
[5432,19200) and `op_lib_aarch64` [19200,32416) begin ELF and tile the rest
(E4 from *_offset and *_len). Expose bounded child extractions, never load libraries.
Do not extrapolate to every zero-length payload.

## Structures

FlatBuffers (E4 for tested paths): u32 at H points forward from H to Root,
RKNN at H+4. Table T has signed i32 displacement to V=T−i32(T).
V contains u16 vtable length and u16 object length, then u16 offsets
at V+4+2×id relative to T. Missing/zero means absent. Each reference at
P resolves to P+u32(P). Vectors start with u32 count, followed by elements
or individually relative u32 references. Strings have byte count and trailing
NUL. Bound every step to [H,H+D), including shared vtables and vector bodies.
For vad T=120, V=72, lengths 48 and 88. The 22 slots include absent fields.

Historical cross-check of the pre-Phase-E inner FlatBuffer root table (vtable slot = 4 + 2*id). Netron names
from `rknn-schema.js:16-33`; pparse names from `schema.fbs` `table Root`.

| id | Netron | pparse | Agreement |
| --- | --- | --- | --- |
| 0 | `var1` int32 | `rknn_version` uint32 | width same |
| 1 | `format` string | `libname` string | name differs |
| 2 | `graphs` [Graph] | `f2_graph` [root_f2] | agree |
| 3 | `generator` string | `f3_json` string | name differs |
| 4 | `var2` [Type1] | `f4` uint8 | both incomplete, inner 1 section tables |
| 5,6 | int32 | uint8 dummies | pparse placeholder |
| 7 | `compiler` string | `compiler` | agree |
| 8 | `runtime` string | `target` | agree (type) |
| 9 | `source` string | `model_format` | agree (type) |
| 10 | `var5` bool | `model_version` uint8 | agree (width) |
| 11 | int32 | uint8 | pparse placeholder |
| 12,13 | `input_json`, `output_json` | `f12_unk`, `f13_unk` (comment: input/output json) | agree |
| 14-21 | absent | `f14_unk`..`config_data` (`names`, `sections`, `f16_unk` e.g. `dynamic_shape`) | pparse only |

Use ids throughout (Netron slot 16 means id 6). E3 from repeated valid
references and independent lengths unless indicated. Root 2 is a graph table
vector. Root 4 in inner 1 and 20 in inner 6 are vectors of Section tables.
Section 0 can be empty. Section field 0 is a byte vector. Root 10 can be 2
so preserve the byte. Root 21 in v6 points to a length-prefixed
`cstDualResidual` string at 9196 (E3 for this example only). Preserve untyped
fields and gaps, including command data, as bounded opaque ranges. No blanket
alignment rule. Section starts 9152 and 9088 in v6 are 64-aligned but
the v2 example has one at 4398576.

## Tensors

|Tensor id|Wire shape|Evidence and use|
|---|---|---|
|0,1,2|three adjacent bytes|file dtype, raw layout code, kind (E3). Kinds 4/5 are constant candidates|
|3,4|u32 vectors|physical dimensions and logical shape (E3), keep both|
|5,6,7|strings|name, granularity and quantized type, including empty strings, layer and int8 (E3)|
|8–11|vectors of 4-byte words|retain bits. E3 affine example below|
|12,13|u32|declared size and raw auxiliary value. Never seek by 13|
|15–17|references to vectors|empty examples establish no element width. Keep unknown bodies opaque|
|18|u32|section index, zero means no verified storage (E3)|
|14,19,20 and later|unsettled|preserve raw slots|

For section field position P, Q=P+u32(P), stored data [Q+4,Q+4+u32(Q)).
This is the lazy physical span. Compare independently to id 12 and both
dimension products times width. Never expand a short section to match a
declared size. For v6 Pre_weight0, logical [3,3,1,1] F16 gives 18 bytes,
physical [1,1,1,1,4,4] gives 32, matching section 1 [9152,9184).
Pre_weight1 uses section 2 [9088,9120). In the RK3576 dual example both
physical spans are 64 bytes and neither matches id 12. In vad sections
38–40 are four bytes each against 32, 0, 32. In the 2.3.2 dynamic model
conv1_W uses sections 2,120,236 across graphs, lengths 1152,0,0. No alias
is proven. Preserve empty references and report unavailable data.

In v2, ids 8–11 as f32 low/high/scale and i32 zero point give
−1, 0.9921875, 0.0078125, 0. Both signed int8 endpoints reconstruct exactly.
Another gives 0, 5.99976158, 0.023528477, −128. E3 for this pattern only.
No general per-channel, INT4 or deblocking rule. Netron's byte vectors
would truncate those words.

Legacy JSON constants (E4) use `offset` relative to 24 and `len` bytes.
All 42 sorted intervals tile D. Each matches product(size) times
VSI_NN_TYPE_UINT8 (1) or VSI_NN_TYPE_INT32 (4). Keep tensor_id, dim_num,
dtype.vx_type, qnt_type, scale and zero_point. The first by id starts at
3170072 with 9408 bytes. Six VPMN hits inside constants 30/36 lack valid
independent framing and are not children.

- **File dtype enum** (Netron `rknn.js:213`): 0 `?`, 1 float32, 2 uint8, 3 int8,
  4 uint16, 5 int16, 6 int32, 7 int64, 8 string, 9 bool, 10 float16, 11 float64,
  12 uint32, 13 uint64, 14 complex64, 15 complex128, 16 bfloat16. This is **not** the
  runtime enum: `rknn_api.h:173-186` has FLOAT32=0, FLOAT16, INT8, UINT8, INT16,
  UINT16, INT32, UINT32, INT64, BOOL, INT4, BFLOAT16.
- Quantization (runtime API): NONE, DFP (fractional length `fl`), AFFINE_ASYMMETRIC
  (`zp`, scale) (`rknn_api.h:212-216, 292-293`); INT4 weights exist (w4a8/w4a16 per
  CHANGELOG v2.5.0). Native layout NC1HWC2 (`rknn_api.h:235`).

Use canonical F32/U8/I8/I32/F16 for verified widths, retain the raw enum.
The wider Netron list is a source hypothesis for unobserved types.

## Graph

Graph ids 0/1 point to ordered tensor/node table vectors. 2/3 are graph input
and output index vectors. Node 1/2 are type/name strings, 4/5 ordered i32
input/output vectors (E3, all nonnegative references in range). Preserve tensor
slot 0 even if empty. The vad Split consumes [282,53] and produces
[−1,283,284,−1]. Retain holes without indexing from the end. Producer checks
leave kind 3 names containing exSecondary unresolved, e.g. vad 307,313,315
and v2 92. Report them without fabricating producers. Keep all dynamic graphs.

Node 6 in v2 node 2 points to a two-table vector (first field values 95/96).
Node 8 in v6 Conv points to a table at 4280 with ids 0,1,3,4,5.
These disprove byte placeholders (E3). The table content may depend on op.
Node 9 points at an empty vector here. Preserve raw attributes and source
ranges until their widths are proven. Do not cast all ops to a single table.

JSON (E3) contains nodes with op and attribute objects (nn/vx in legacy).
Each connection binds node_id, left direction and left_tensor_id port to
right_tensor.{type,tensor_id} or right_node.{node_id,tensor_id}. Use typed
namespaces for norm/const/virtual tensors. graph[] maps external ports via
right and right_tensor_id. Legacy has 100 connections. Keep the JSON wrapper
and compiled subgraphs separate even for a single RKNN_OP_NNBG wrapper.

## Provenance metadata

JSON version, target_platform and ori_network_platform give e.g.
2.1.0+708089d1, [rk3566], ONNX in vad. Root strings 1,7,8,9 carry
RKNPU variant, compiler, target and source. 12/13 carry I/O JSON
(e.g. NHWC int8 in v2). 16 distinguishes static_shape and dynamic_shape
in inner 6. Preserve absent fields and conflicting values separately.

## Companion files and dependencies

No external data references observed. Reuse FlatBuffers, JSON and ELF.
No new general container required. See yannt-aia for the encryption boundary.

## Schemas

The existing data/fbs/rknn/schema.fbs and build.sh produce schema.bfbs
and schema.json via flatc and reflection.fbs. The Phase E schema keeps the
verified subset through Root 20 with file_identifier "RKNN". Root 4 and
20 both describe Section vectors. raw_* fields occupy unverified slots,
which remain opaque in the coverage map. Bounds checks use the same
reflection descriptors as the generic reader. Rebuild from the schema
directory with `bash build.sh`. Never feed a whole wrapper to flatc.

## Inferences and test vectors

E4 outer coverage is 100% **mapped**, including opaque ranges. Known %
below is a conservative lower bound counting magic, version, D, JSON length
and JSON only, plus the second JSON and both extra lengths in resize.
It excludes payloads even where tensor ranges were verified. This is a lab
measurement, not parser coverage. Counts include empty table entries.
T/N pairs are inner tensors/nodes per graph. Each compiled or RV file
also has one outer node. Matches compare kind 4/5 id 12 to section length.

|Id|T/N|Sections / total vector bytes|Matches|Known %|
|---|---|---|---|---:|
|legacy|92/49 JSON|42 constants / 11702112|42/42 JSON|0.3725|
|resize|2/1 JSON|custom block above|—|5.6114|
|v2|144/33|145 / 4365536|59/59|0.0249|
|v6|11/7|5 / 2064|2/2|14.9070|
|dual_residual_custom|11/7|5 / 8640|0/2|8.4794|
|multiple_input_demo|13/5|7 / 13288|4/4|5.8553|
|mobilenet_v2|178/60, 175/59 twice|345 / 4651480|108,54,54 of 108 each|0.0216|
|mobilenet_v2_for_rk3562|180/60, 177/59 twice|351 / 4700416|108,54,54 of 108 each|0.0211|
|vad|359/145|206 / 1218972|185/188|0.1551|
|v4099|unknown|opaque|—|0.0218|
|v4100|unknown|opaque|—|0.0244|

## Phase E validation

The synthetic model is original data from `tests/labs/rknn/tiny.json`.
Run `python3 -I generate.py` there with flatc to rebuild the 681-byte fixture.
For optional tests, place the manifest files under their ids with suffix
`.rknn` in RKNN_LAB. Run `python -m pytest tests/unit/test_rknn_parser.py
tests/unit/test_load_order.py tests/unit/test_load_limits.py -k rknn`.
All eleven digest-pinned files passed. Tests compare stored ranges to the
input bytes, check graph counts and mismatches and scan both resize ELF children.
The workspace SenseVoice encoder also loaded with 3535 tensors in one graph.

`coverage()` subtracts the union of opaque and encrypted ranges from the
extraction size. Count classified ELF slices as embedded. The known total
includes the framing, JSON, verified table fields and constant data regardless
of whether the user has loaded its bytes. Constant classification does not
establish the unpacking rule. All gaps remain named, including unused table
slots and unconfirmed alignment bytes. All files are 100% mapped.

|Manifest id|Known bytes as % of extraction|
|---|---:|
|legacy|100.0000|
|resize|88.8543|
|v2|99.6793|
|v6|80.5404|
|dual_residual_custom|77.2935|
|multiple_input_demo|80.3702|
|mobilenet_v2|89.3653|
|mobilenet_v2_for_rk3562|88.3568|
|vad|79.1821|
|v4099|96.7204|
|v4100|99.7179|

The supported metadata budget is 50,000 referenced tables, 250,000 vtable
slots, one million scalar vector elements, 16 MiB of strings, rank 64
and 256 bytes per vtable. Byte vectors are deferred. Each JSON block is
limited to 4 MiB, 64 levels, 50,000 containers and 250,000 separators.
These are implementation limits. Unrecognized payload layouts and versions
stay opaque. CYPTRKNN bodies are marked encrypted.
Bare RKNN support was tested with an extracted synthetic payload only.
RKNX and standalone VPMN are outside the verified parser.

## Open questions / next session

The task and relocation sections below account for the verified command
ranges. A trace from the pinned RK3566 compiler or board runtime could
establish what its one-byte auxiliary descriptor means. Independently
vary Slice and ReduceMean arguments to trace lowered records beyond
Node slot 8. RKNX and NBG layouts require independent samples.

## RV1106 task packages and register commands (yannt-547)

The offsets in this section are relative to the compiled payload at file
offset 64. The local Toolkit2 2.3.2 x86-64 compiler exported the same
single-convolution ONNX on RV1106, RK3562 and RK3588. The lab uses a fixed
random calibration input and tests a repeat export, a one-coefficient
change and stride 1 versus 2. See `tests/labs/rknn/export_conv.py`. The
two older, digest-pinned RV1106 files are listed above. Register names
and bit interpretations were cross-checked against the MIT
[open-rknpu register reference](https://github.com/dnhkng/open-rknpu/blob/main/docs/registers.md)
(accessed 2026-12-17). Its runtime container has its own layout.

|Payload offset|Width|Field|Evidence|
|---|---:|---|---|
|0|4|Metadata length M|E4. In 0x1003, Base64 JSON at 64. In 0x1004, the terminal FlatBuffer begins at payload size minus M.|
|4|4|Task table span T|E3. Equals round-up(task count × 40, 64) in all measured RV files.|
|8|4|Task count|E3. All entries point to bounded nonoverlapping command slices.|
|12|4|Command block span R|E3. Contains the extents of all referenced command slices.|
|16–63|48|Unknown header words and reserved bytes|E1. Some words appear to describe runtime buffers and can exceed the file size.|

Task table offset is round-up(64+M,64) in 0x1003 and 64 in 0x1004.
Commands start T bytes after the task table. Each descriptor is ten LE
u32 words. In 0x1003, zero-based words 0 and 2 are command count and
byte offset relative to the command block, with the high offset word at
position 3. In 0x1004 these are words 6, 8 and 9. See the descriptor
field mapping below. Unreferenced bytes remain opaque.
Each referenced command is eight bytes, LE `<HIH` holding register,
value and target tag. Preserve unfamiliar tags and registers.

CNA tag 0x0201 writes 0x1014, 0x1028 and 0x102c with values 9, 16, 256
for stride 1 and 18, 8, 64 for stride 2. These agree with the reference's
stride, output width and output pixel count. The same first task writes
0x1030 = 288 (weight bytes) and 0x1110 = 0xac0. In the tiny exports the
288-byte hardware weight read starts at command block start + 0xac0
(0xbc0). Changing one source coefficient changes one byte at 0xc4d in
that range and two later bytes (0xd0c, 0xd0d) in bias storage. The repeated and weight-only
exports have identical task command bytes. This demonstrates separate
weight storage for this convolution. The weight change also affects data
outside its weight range, and no universal file-address translation is
assumed. The older 0x1003 model uses another base. For all 428 register
writes recorded by WEIGHT task bindings, register value minus tensor
offset equals T+R. In those files the weight data base is thus task table
start + T+R. Of 126 WEIGHT descriptors, 122 physical shape products fit
between the next weight offset and the end of the payload. Three shapes
concatenate two dimension lists and the final range is 24 bytes short.

The 0x1004 terminal metadata reuses the RKNN FlatBuffers identifier and
some graph fields. Its Root compiler/target/source are slots 5/6/7.
Its tensor slots 8 and 9 store the byte length and relative storage
offset. The default offset is zero. In the tiny model the declared weight
extent is 320 bytes, which includes 32 bytes beyond the hardware weight
read. Bias has relative offset 320 and extent 128. The command operands
at CNA 0x1110 and EW 0x5020 independently yield the same storage base
when the tensors' respective relative offsets are subtracted and the
command block start is added. All 29 convolution weight/bias pairs in
the Mobilenet sample match command writes using this same calculation
(E3). The parser accepts the calculation when the first computing op is
a three-input Conv, both registers in the first task agree, and all
resulting extents are nonoverlapping and bounded by terminal metadata.
The ordinary v6 schema uses different fields. RV1106 reflection data
comes from `rv1106.fbs` in the same packaged schema directory.

|RV sample|Tasks|Graph tensors|Operators|Lazy constant ranges|
|---|---:|---:|---:|---:|
|0x1003 YOLOv5|284|500|86|122|
|0x1004 Mobilenet|53|99|33|60|
|0x1004 single Conv, baseline|4|8|3|2|

Use `Rknn.tasks()` for descriptors and `Rknn.commands(task_index)`
to iterate register writes. Set `RKNN_CONV_LAB` to the directory
containing the controlled exports to run the differential test. Generate
each member there with `python -I /path/to/export_conv.py TARGET VARIANT TARGET-VARIANT`
using Python 3.11, Toolkit2 2.3.2 and its CPU dependencies. The export
outputs are local and may contain variable metadata. The checks compare
verified storage and command bytes.

### Dynamic storage and graph follow-up

Controlled RK3562 and RK3588 dynamic exports use a populated weight
section for the first graph and empty sections for the next two.
Every observed 0x1110 write is zero across these graphs, including the
first graph, so those values do not identify a file range. Matching names,
shape, and zero-valued command operands are insufficient to identify a
runtime alias. The explicit file-level declaration described below
resolves the stored weights independently of runtime relocation. The same evidence requirement
applies to exSecondary producers and the untyped operator tables.

### Task scheduling and auxiliary tensors (yannt-9pn)

The Rockchip kernel's
[rknpu_task declaration](https://github.com/rockchip-linux/kernel/blob/develop-5.10/drivers/rknpu/include/rknpu_ioctl.h)
(accessed 2026-12-17, vendor kernel ABI) identifies the layout corresponding
to the ten u32 words in a 0x1004 descriptor. Words 0–7 correspond to flags,
operator index, enable mask, interrupt mask, interrupt clear, interrupt
status, register count and register offset. In the file, words 8–9 encode
the command-block-relative displacement, with a zero high word in the
observed model files. The register-offset field at word 7 is separate
from this displacement. It is zero throughout the observed descriptors.
In 0x1003 the kernel-shaped fields are reordered. The sequence of word
positions for the same labels is 4,5,6,7,8,9,0,1,2,3. The enable and
interrupt values corroborate the field order in both variants. The 0x1003
JSON task bindings can count or group tasks differently. Only 199 of
284 operator/task pairings from the JSON match the descriptor's operator
index in the YOLOv5 sample, so this field is not used to join that graph.

In the 0x1004 MobileNet sample, writes for each of 29 lowered convolution
nodes agree with the descriptor operator index and the output tensor's
runtime-relative offset. In the tiny 0x1004 Conv models, the first Conv's
CNA feature address at 0x1070 and DPU output address at 0x4020 yield the
same feature arena base after subtracting the corresponding tensor offsets.
CNA register 0x1014 encodes stride and dilation for the observed Conv
profile (see the open-rknpu reference above). At stride 1 and 2 the
compiled words are 9 and 18, respectively. The parser exposes standard stride fields with unit dilation for the
observed plain Conv profile. Other operator encodings and variable task
values stay opaque. These attributes describe the lowered operator.

The baseline Conv's `y_exSecondary` tensor has no serialized producer,
but its consumer OutputOperator's task writes to the matching arena
address. MobileNet tensor 91 has the same pattern within exSoftmax13.
The stride-2 Conv and MobileNet tensor 93 have offset zero, where unrelated
tasks can reuse the same address. MobileNet tensor 96 has no matching
output-address write under this test. A task write is therefore reported
as an observation with task and command offset. Graph edges continue to
use the serialized producer table. Unknown operator attribute tables are
kept opaque.

No NPU device was available on the analysis host. Toolkit2 2.3.2 loads
the exported dynamic file but rejects CPU simulator initialization from
`load_rknn`. The SDK guide's older multi-model weight sharing example
describes a master/slave API, and the 2.3.2 runtime has an explicit
diagnostic rejecting the SHARE_WEIGHT_MEM flag for a dynamic model.
These APIs give no runtime addresses for the shared sections. The
file-level aliases were later verified using the declaration below.

### Dynamic shared weights

Toolkit2 2.3.2 exposes inner v6 Root slot 18 (vtable byte offset 40) as
`ShareWeights`, a FlatBuffers vector of strings. Its Python reader in
`rknn.base.from_compiler.rknn.fbs.Model` was used as an independent oracle
outside pparse. This corrects the old schema's provisional `names` label.

The controlled exports in `tests/labs/rknn/export_dual_conv.py` use two
differently seeded FP16 Conv weight tensors with identical [8,8,3,3]
logical shapes. RK3562 and RK3588 dynamic exports, including reversed
shape order and one-coefficient variants, list both names. The list order
can change when a coefficient changes. Names identify weights, while list
position and the zero CNA address do not. Each graph has a distinct
section index. The populated profiles store 1152 bytes per weight and
the other profiles store empty vectors. Independent 16, 24 and 32 pixel
static builds have no shared names and reproduce the corresponding
1152-byte payloads. The two MobileNet dynamic specimens each list exactly
54 names. Every listed weight is present in graph 0 and empty in graphs
1 and 2, while the other 54 constants are populated in each graph (E3).

An empty byte vector for a listed constant can therefore reference the
unique populated constant with the same name in another graph. Require
compatible dtype, layout, shape, declared size and quantization fields,
and a source vector whose length equals the declared size.
Duplicate participants in one graph, multiple populated sources, missing
vectors, inconsistent metadata and unlisted empty sections remain
unresolved. The result retains the local section index and stored range,
and exposes a separate lazy reference to the source's bytes. The verified
relationship is between file sections. Runtime DMA addresses still depend
on relocation.

The same SDK reader names Root slot 17 (vtable byte offset 38)
`DynamicShapes`. It is a vector grouped by input. Each entry has a
slot-zero vector of shape tables, each with a slot-zero signed i32
dimension vector. In both orderings of the controlled input, the stored
single-input profile order is [32, 24, 16] square, matching the graph
input tensors. The MobileNet oracle gives [256, 224, 160]. The metadata
view preserves this input-major ordering.

To reproduce the differential checks, use Python 3.11 and Toolkit2 2.3.2.
For each target, place dynamic runs under <target>-base, <target>-a,
<target>-b and <target>-reverse in RKNN_DUAL_LAB. Supply 16 24 32 to the
first three runs and 32 24 16 to the reverse run. Put independent static
runs under <target>-16, <target>-24 and <target>-32, with one size argument.
For the one-coefficient controls, use <target>-a-<size> and
<target>-b-<size>. Run the RKNN parser test with RKNN_DUAL_LAB set.

### Controlled operator tables and RV1106 local transfers

The Toolkit2 2.3.2 lab script `tests/labs/rknn/export_ops.py` compiles small
ONNX graphs with asymmetric stride, dilation and padding, followed by
optional Transpose or Softmax. The RV1106 builds use a fixed calibration
input and optimization level 0. RK3562 and RV1106 use different Node slot-8
layouts. For inner v1/v6 RKNN FlatBuffers, slot 8 follows a normal relative
pointer to an operator-specific FlatBuffers table. The following fields
were verified by comparing independently compiled inputs, associated
geometry and, for RV1106, the open-rknpu register descriptions.

|Operator|Nested slot|Field and encoding|
|---|---:|---|
|Conv|0|Auto pad mode, FlatBuffers string with value NOTSET in controlled cases|
|Conv|1|Dilation, two LE i32 values in height/width order|
|Conv|3|Kernel shape, two LE i32 values in height/width order|
|Conv|4|Effective padding, four LE i32 values in top/left/bottom/right order|
|Conv|5|Stride, two LE i32 values in height/width order|
|Transpose|0|Permutation, FlatBuffers vector of LE i32|
|exSoftmax13|0|Axis, LE i32|

Conv slot 2 and associated raw data remain opaque. The compiler can
normalize trailing padding when stride is 2, so these are lowered
attributes. In RV1106 command streams, asymmetric dilation changed
0x1014 from 9 to 0x10009 (width) and 0x200009 (height). The verified
0x1068 byte fields are leading padding, low byte top and next byte left.
0x1038 encodes kernel width in bits 31–24 and height in 23–16, with
output channels in the low half. The controlled 1x1, 3x3, 1x3 and 3x1 cases and independent MobileNet
tensor geometry corroborate these values.

For RV1106 0x1004, a same-operator task sequence can verify a local
auxiliary transfer. In explicit Transpose and OutputOperator exports,
a task reads a serialized input at 0x5018 and writes the auxiliary base
at 0x4020. A later task reads that base before the next write. This
works for offset zero when the dual-anchored feature arena resolves it.
The tapped intermediate demonstrates intentional address reuse between
two different operator task groups. Keep these producer/consumer task
observations distinct from graph edges. They establish buffer-base
accesses, without claiming the full tiled byte extent or an extra graph op.

An exSoftmax13 third input of kind 8 and name ending `_rs_weight` is
compiler-generated FP16 weight storage in the tested 0x1004 files.
Its physical shape product matches the declared length. For both
controlled softmax axes and MobileNet, a task belonging to the reading
operator writes CNA 0x1110 with R + tensor relative offset. The file span
starts at command block start + R + relative offset. Expose it only
when its read, size and nonoverlap with ordinary weights are corroborated.
This excludes the separate DynamicCMD_StackBuf tensor, also kind 8.


The standalone Reshape and flattened Reshape controls both use a local
temporary between tasks 1 and 2. The Softmax-to-Reshape control instead
reads the primary tensor and writes the declared result in one task,
with no matching auxiliary transfer. MobileNet tensor 93 has the latter
pattern: task 52 reads tensor 92 and writes tensor 94, with no read or
write for tensor 93's shared address. A small declared size or missing
task reference alone does not establish a placeholder rule. Keep those
inputs unresolved. MobileNet tensor 91 has a chained local transfer from
tensor 90 through tasks 38 and 41 and into task 42. Tensor 96 is the
verified generated weight. This pass covered 99.4908% of the file before
the relocation records were mapped, with 60 lazy constant ranges.

To reproduce this pass, run `export_ops.py TARGET VARIANT OUTPUT` with
Toolkit2 2.3.2. Use folders named TARGET-VARIANT below RKNN_OP_LAB.
The optional controlled-operator pytest comparison exercises the required
variant names and accesses only locally generated outputs.

## Command sections, relocation references and additional operators (yannt-1q3)

Sources checked 2026-12-17. Toolkit2 2.3.2 (RKNN SDK License) generated the
RK3562 controls from the same input shape and calibration seed as
`export_ops.py`. The Netron MIT schema describes the graph, tensors and v1
Node slot-6 table vector with provisional field names.
[Toolkit2 2.3.2 distribution](https://github.com/airockchip/rknn-toolkit2/tree/59a913d172e7f5ff03c9076e2ec7b1b1288ffd08), [Netron schema](https://github.com/lutzroeder/netron/blob/dd82f5d/tools/rknn.fbs)

### Inner v1 command sections

Node slot 6 points to command-reference tables. In the pinned v2 MobileNet,
all 51 tables belong to Conv operators. Entry slot 0 matches an unnamed
kind-7 tensor, whose slot 18 selects a section in Root slot 4 (E3). All
51 spans start with the four register setup writes to 0x1004, 0x2004,
0x3004 and 0x4004, each with value 14. Each write is an eight-byte LE
record with two u16s followed by a u32. The second halfword is the register
offset. Section lengths are 1056 (44), 224 (2) and 176 (5) bytes. Keep the
first halfword as a raw tag and preserve other command-reference slots.
This layout differs from the later eight-byte register encoding.

The final exSoftmax13, Reshape and OutputOperator have empty command
reference vectors. OutputOperator tensor 92 has declared size 1 and
slot 13 = 1024. OutputOperator's slot-9 vector contains 16 zero bytes. The
serialized graph and these sections give no task-reference evidence for a
producer or consumer of tensor 92. The rebuild comparison in yannt-5ev
documents the CPU path in the adjacent Toolkit2 releases.

### Inner v6 and RV1106 0x1004 command sections

In inner v6, a graph's kind-9 tensor named `regcmd` and kind-10 tensor
named `task` identify the two sections through Tensor slot 18. This holds
per profile in both dynamic MobileNet samples and the RK3562/RK3588 controls.
A 40-byte task record contains ten LE u32s. As with the later RV descriptor,
word 1 identifies the graph-local operator, word 6 gives the number of
eight-byte register writes and words 8–9 give the byte displacement from
the register-command section. Command words use `<HIH` (register, value,
tag). Checked task ranges against the matching sections and independently
located each trailer via the PC register writes for all 424 Silero tasks
and the controlled exports (E3). Descriptor order can revisit a command
range. In RK3588 MobileNet there are 234 descriptors and 208 distinct
command ranges. The workspace RK3588 SenseVoice encoder has 31,796 descriptors
and 15,172 distinct ranges. In each model the distinct ranges plus their
trailers are disjoint. Return every task that references a reused command
range. Keep trailers, gaps and nonverified descriptor bit semantics opaque.

In inner v6, Graph slot 7 points to relocation tables. The RV1106 0x1004
terminal FlatBuffer uses Graph slot 5 for the same reference shape (E3).
Each table has a slot-0 tensor-name string and a slot-1 vector of 8-byte
pairs of LE u32s. The first word is a displacement within the named
tensor's buffer. The second word is an index of an 8-byte command from
the start of `regcmd` (v6) or the packed command block (0x1004). Some v6
rows also have slot 2 with value 4. Its meaning remains open. All 1051
Silero entries select distinct in-task command words. Their values match
the stored displacement. In RV1106, entries for feature tensor 91
have command values equal to its arena address plus the pair displacement.
In the RK3576 custom residual example, two output values also contain
bits beyond the stored displacement, so keep both values.

On RK3566 Silero, outputs at DPU 0x4020 write auxiliary tensor 307 in
tasks 322–324 (operator 105), and CNA 0x1070 reads it in task 325.
Tensor 313 is written by task 328 and read through 0x5038 in task 329
(operator 110). Tensor 315 is written in tasks 330–331 and read through
0x1070 in task 332 (operator 111). The name-keyed references distinguish
these accesses even when the unrelocated addresses are equal. Keep
serialized graph edges and unresolved input reports intact.

The RV1106 MobileNet relocation table contains 25 references for auxiliary
tensor 91 and none for tensor 93. Controlled ordinary and flat Reshape
each have two references for their auxiliary tensor (write in task 1,
read in task 2). Softmax-to-Reshape's auxiliary is absent from the table
despite its declared size of 5120 bytes, while MobileNet tensor 93 is
absent with declared size 1. Its absence is evidence about the serialized
command map. Placeholder semantics remain open. RV1106 Tensor slot 10
matches the zero-based non-sentinel tensor row ordinal in both MobileNet
and the controlled models, including the tapped Transpose where the
apparent interpretation as a sibling tensor index fails.

### Additional Node slot-8 attributes

The following fields were compared against independently varied RK3562
Toolkit2 2.3.2 exports and their lowered tensor shapes (E3). Slots 1
and 2 in AveragePool are omitted for zero. MaxPool stride uses a different
slot. The compiler encodes Concat axis 0 with an empty parameter table.

| Operator | Nested slots and encoding |
| --- | --- |
| Concat | 0 axis, signed i32 |
| Split | 0 axis, signed i32. 1 split lengths, i32 vector (checked against shape and independent split tensor) |
| AveragePool | 0 auto pad, string. 1 ceil mode, i32. 2 count include pad, i32. 3 kernel, 4 pads, 5 strides, i32 vectors |
| MaxPool | 0 auto pad, string. 1 ceil mode, i32. 2 dilation, 3 kernel, 4 pads, 6 strides, i32 vectors |

The MaxPool dilation control changed slot 2 from `[1, 1]` to `[2, 1]`
and reduced the output height from 8 to 7. Reproduce these controls with
`export_ops.py rk3562 VARIANT OUTPUT` using the variants in
`test_rknn_additional_operator_controls`. The Slice and ReduceMean
controls lower their arguments through other records. Those layouts and
other operator-specific tables remain open.

Use `tasks(graph=0)` and `commands(task_index, graph=0)` to inspect
these sections without loading their byte vectors. `command_bindings`
in the graph result lists the referenced file words, their tensor
displacements and their task indices. The observed section layouts and
register roles describe stored commands. Runtime DMA addresses and
descriptor bit semantics outside the verified fields require a runtime trace.

## Compiler evidence for bypassed auxiliary buffers (yannt-5ev)

Rebuilt Rockchip's public quantized MobileNet V1 TFLite model for RK3566
with Toolkit2 1.4.0 and 1.5.0, and for RV1106 with Toolkit2 2.2.0 and
2.3.2. Run `python export_mobilenet_qat.py TARGET SOURCE OUTPUT` from
`tests/labs/rknn` with the matching SDK and capture its output. The
script uses the example's mean/std values of 128, QAT weights
(`do_quantization=False`), and `RKNN_LOG_LEVEL=5`. The source SHA-256 is
`ecc3a67c47c5a609ec35f6a58a7d97532834e43df4cb7d3f1204a8164b7d20dd` in both the older
and current SDK repositories. The compiler's memory-statistics pass lists
named tensor ranges with start, end and size. The Toolkit2 API reference
limits already exported models to a hardware runtime. Its accuracy
analysis runs after a build and reports intermediate tensor results.
Sources were checked on 2026-12-17. [Toolkit2 1.4.0](https://github.com/airockchip/rknn-toolkit2/tree/v1.4.0),
[Toolkit2 1.5.0](https://github.com/airockchip/rknn-toolkit2/tree/v1.5.0),
[Toolkit2 2.2.0](https://github.com/airockchip/rknn-toolkit2/tree/v2.2.0),
[Toolkit2 2.3.2 API reference](https://github.com/airockchip/rknn-toolkit2/blob/59a913d172e7f5ff03c9076e2ec7b1b1288ffd08/doc/03_Rockchip_RKNPU_API_Reference_RKNN_Toolkit2_V2.3.2_EN.pdf)

### RK3566 compiler comparison

The pinned model reports Toolkit2 1.4.2 and compiler 1.4.1b22
(`6bc11d36a`). The public Toolkit2 1.5.0 rebuild has outer version 4
and inner version 1. It matches all 51 pinned Conv command payloads in
operator order, with 47,792 bytes total, and all 59 indexed constants by
payload at identical tensor indices (E3). The concatenated command payload SHA-256 is
`d8f96eb443b91aeb54994273405d97512d123275ef4f7e73fd75ea82ecd12e8b`.
The compiler assigns exSoftmax13, Reshape and OutputOperator to the CPU.
It reports the primary Reshape storage at `[0x400, 0x7f0)` and the final
output at `[0, 0x400)`. Those offsets and sizes agree with pinned tensors
90 and 91. OutputOperator takes only tensor 91 in the 1.5.0 export.

The Toolkit2 1.4.0 rebuild retains both serialized inputs of the CPU
OutputOperator, including the named auxiliary at tensor 92. Its stored
size and offset are both zero. The compiler memory plan lists the primary
output only, at `[0, 0x3f0)`. This build matches 44 of the 51 pinned Conv
payloads and uses the earlier CPU Softmax op. The adjacent releases
bracket the pinned lowering and corroborate a CPU output path. The
runtime interpretation of the pinned size-1, offset-1024 pair remains
unverified. The public RK3588 MobileNet from the identical compiler has
size 1 and offset 0 for both its Reshape and OutputOperator auxiliaries.
Both operators have empty command-reference vectors in that specimen.
Keep the serialized auxiliary record and unresolved status.
[Rockchip Android MobileNet specimens](https://github.com/airockchip/rknn-toolkit2/tree/59a913d172e7f5ff03c9076e2ec7b1b1288ffd08/rknpu2/examples/librknn_api_android_demo/model)

The legacy rebuilds used Python 3.8 with CPU TensorFlow 2.6.2. On this host
the 1.4.0 wheel's local version separator needed normalization in the
extracted package metadata. The CPU ONNX Runtime 1.10 wheel also needed
its executable-stack flag cleared in the temporary copy.

### Matching RV1106 compilation

The 2.2.0 RV1106 rebuild and the pinned SDK specimen have identical task
tables (2,176 bytes), command blocks (55,360 bytes), weight regions, and
all 188 relocation pairs in 94 named records. The outer metadata differs
and the rebuild's folded shape constant has a different generated suffix.
The task table SHA-256 is
`f2b304bb2adc0f1530fa7182310aef495b94ca875a87c1b30461d5c02635aeeb`.
The command-block SHA-256 is
`1fb3c3a313fa9facaa90102f731b4d42956b5ac351ff38c383f50161b8b83ca1`.

The compiler reports one NPU task for Reshape operator 31. The memory
plan lists tensor 91 at `[0x43f640, 0x443dc0)` and primary input 92
at `[0x443dc0, 0x4441b0)`. The plan omits the serialized auxiliary
tensor 93. The matching relocation lists bind task 52's read of 92
(register 0x5018, file offset 0xe070) and write of 94 (register 0x4020,
file offset 0xdeb8). Tensor 93 has no relocation record (E3).

The 2.2.0 controlled Softmax-to-Reshape build confirms a separate case.
The planner lists its auxiliary tensor 10 with 5,120 bytes reserved at
`[0x14ec0, 0x162c0)`. Its single Reshape task 333 still reads primary
tensor 9 and writes output 11 directly, with no relocation for 10.
The ordinary Reshape control plans a 12,800-byte auxiliary range and
has two tasks that each reference it. Thus the direct task route can
occur with or without an allocation. The graph view reports
`auxiliary_bypasses` from the named command references and task grouping
and retains each serialized input, size and graph consistency result.
