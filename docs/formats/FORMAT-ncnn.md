# FORMAT: ncnn

Resolution: "ncnn" is Tencent's ncnn inference framework. The model is a **companion pair**: a graph file (`.param`, text, or `.param.bin`, binary) plus a headerless weights file (`.bin`) holding the weight buffers of all layers in layer order. The extension list in `ident/extensions.py:498-499` (`.param .bin .cfg.ncnn .weights.ncnn .ncnnmodel`) is exactly Netron's registration (`source/view.js:7310`), not an ncnn list: only `.param`, `.param.bin` and `.bin` are named by the ncnn sources; `.cfg.ncnn` / `.weights.ncnn` / `.ncnnmodel` appear only in Netron (see "Extensions" below). The "memory variants" are not model files in their own right: `ncnn2mem` turns a `.param`/`.bin` pair into `X.param.bin` (binary graph, same layout as the Netron `.ncnnmodel` case), `X.id.h` (C++ name-to-index constants, text) and `X.mem.h` (C++ source with both binaries as `unsigned char[]` hex literals). `.id.h` carries no model data; `.mem.h` embeds the two binaries as text (`embedded:` C array, needs a C-array decoder, not a container).

Status: complete   Updated: 2026-12-22
(text and binary graphs, weights and PNNX graphs are parsed; the sections below this line up to "Implementation" are the original source research, and "Implementation" says what was confirmed on bytes and corrects it where needed)
Blocked: none (no container, no encryption; the pair is needed together to extract tensors, the `.param` alone gives the graph)
Producer(s): ncnn tools (`ncnn2mem`, `ncnnoptimize`, `onnx2ncnn`, `caffe2ncnn`, `mxnet2ncnn`, `darknet2ncnn`), PNNX (PyTorch/ONNX to ncnn, `*.ncnn.param` + `*.ncnn.bin`), hand editing; latest release tag seen 20261020        Extensions: .param, .param.bin, .bin (also Netron-only: .cfg.ncnn, .weights.ncnn, .ncnnmodel; related: .id.h, .mem.h)        Backlog: TASK-50

Priority note: Phase A: status=identified schema=none netron=yes samples=public blockers=none family=Companion-file sets effort=M

## Sources

Access date for all web sources and the local Netron checkout: 2026-12-04. Fetches are raw files saved under `/tmp/claude-1000/s/807194241304/scratchpad/ncnn-src/` (ncnn `master`, release 20261020 was latest on the access date); line numbers below are of those fetches.

| Id | Source | Kind | Covers | Notes |
| --- | --- | --- | --- | --- |
| S1 | https://raw.githubusercontent.com/Tencent/ncnn/master/src/net.cpp (3611 lines) | official (reference implementation) | `Net::load_param` text magic (1561-1575), `Net::load_param_bin` (1959-2257: magic, counts, per-layer reads, 2050-2057 and 2100-2170), `Net::load_model` (2361-), mem loaders `load_param(const unsigned char*)` / `load_model(const unsigned char*)` (2703-2716) | BSD-3-Clause (S6). Line numbers are of this fetch. |
| S2 | .../src/paramdict.cpp (829 lines) | official | text params (`load_param`, ~440-660), binary params `load_param_bin` (663-829), param type codes (27-34), `NCNN_MAX_PARAM_COUNT 32` (paramdict.h:10) | |
| S3 | .../src/modelbin.cpp (450 lines) | official | weight buffer flag words and layouts (115, 152, 189, 223, 255-296, 331-372) | |
| S4 | .../tools/ncnn2mem.cpp (500 lines) and wiki https://github.com/Tencent/ncnn/wiki/param-and-model-file-structure | official | text-to-binary conversion rules, `.id.h` / `.mem.h` output (`fprintf` at 180-181, 265, 303, 326, 384, 417), usage `[ncnnproto] [ncnnbin] [idcpppath] [memcpppath]` (485), param bin written to `<param>.bin` (494); wiki: file structure prose | Wiki read via fetch (a summary), so its constants are quoted only where S1-S3 agree. |
| S5 | Netron `source/ncnn.js` (1223 lines), `source/ncnn-metadata.json` (597 `"name"` lines), registration `source/view.js:7310` (local checkout `/tmp/claude-1000/s/807194241304/scratchpad/netron`, commit dd82f5d) | third-party reader, validated on real files | `match` (11-104), text reader (943-989), binary param reader (991-1036), weights reader `BlobReader.load` (1086-1121), per-layer weight order (`ncnn.Node`, 346-860), layer type index table (metadata `identifier`) | MIT, Copyright Lutz Roeder. Facts only. |
| S6 | https://raw.githubusercontent.com/Tencent/ncnn/master/LICENSE.txt | licence | "ncnn source code is licensed under the BSD 3-Clause License, except for the third-party components listed" (line 4) | Models produced by users carry their own licences. |
| S7 | https://raw.githubusercontent.com/Tencent/ncnn/master/src/CMakeLists.txt (lines 62-70) and `src/layer_type.h`, `src/layer_type_enum.h.in` | official | Layer type ids are generated at build time from the order of `ncnn_add_layer(...)` calls (`AbsVal` first, then `ArgMax`, `BatchNorm`, ...); `CustomBit = (1 << 8)` | The id counter logic itself (line 62 `__LAYER_TYPE_ENUM_INDEX 0`) was not read past line 70: unconfirmed that ids are append-stable across releases. |
| S8 | https://raw.githubusercontent.com/Tencent/ncnn/master/examples/squeezenet_v1.1.param (8881 bytes) and `.bin` (4942088 bytes) | samples (public, in-repo) | fingerprint check (first/last 4 KiB only) | |
| S9 | `src/thirdparty/pparse/ident/extensions.py:497-509` | project seed | exts, maintainer Tencent, links ncnn.tencent.com and github.com/Tencent/ncnn, note ".param + .bin binary files" | The note is imprecise: `.param` is usually text; the binary graph form is `.param.bin`. |

Netron reader: yes, `source/ncnn.js` (also reads PNNX text/zip variants). pparse today: no parser (`lazy/` has no ncnn dir, no `view/ncnn.py`); ident has only the extension entry (S9); no local samples (`find` by name for `*.param`, `*.param.bin`, `*ncnn*`, `*.id.h`, `*.mem.h` under `tests/` found nothing).

## Versions

| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| Param magic: the ASCII digits `"7767517"` in the text graph, the bytes `DD 85 76 00` (0x007685DD) in the binary one | all ncnn that still load it; older graphs are rejected with "param is too old, please regenerate" (S1:1575-1577) | The magic is a format generation, not a per-release version; there is no minor-version field. Text parser in `master` additionally accepts string values and float array elements (S2 ~507-560); binary params gained string records (id <= -23400, S2:695-751), which Netron ignores (S5). | squeezenet_v1.1 (S8) |
| Weight buffer flags | | `0x01348B83` (bfloat16, S3:152) and `0x01306B47` (float16, S3:115) are newer than the plain f32/quant flags; Netron has no bf16 branch (S5:1096-1112), so it would misread such buffers (unconfirmed on a real file) | none local |

Netron's text header test also accepts a `.param` whose first line is just `<layers> <blobs>` with no `"7767517"` line (S5:25-33, 943-955); ncnn itself requires the magic (S1:1575). Treat that as legacy/lenient behaviour, not a version.

## Samples

| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| squeezenet_v1.1.param | not computed (only head/tail Range reads taken) | 8881 | magic ASCII `"7767517"`, 75 layers, 83 blobs (line 2 of the head) | https://raw.githubusercontent.com/Tencent/ncnn/master/examples/squeezenet_v1.1.param | BSD-3-Clause repo (model weights' own licence not stated: unconfirmed) | caffe2ncnn output (name style `fire9/concat`; unconfirmed) |
| squeezenet_v1.1.bin | not computed | 4942088 | f32, first buffer flag 0 | same dir, `.bin` | same | same |

Fingerprint-check reads were saved to `/tmp/claude-1000/s/807194241304/scratchpad/ncnn-samples/` (head 4096 B of each; tails `param.tail` = bytes 4785-8880, `bin.tail` = last 4088 B). Local samples: none. Other public pairs are in the ncnn repo `examples/` and `benchmark/*.param` (not fetched). Smallest generation path: any tiny net through `onnx2ncnn model.onnx m.param m.bin`, then `ncnn2mem m.param m.bin m.id.h m.mem.h` for the three memory-variant files (S4). `.cfg.ncnn` / `.weights.ncnn` / `.ncnnmodel` samples: none found.

## Schema and family

- Schema: none. There is no `.proto`/`.fbs`; the layout is defined by C++ code (S1-S3) and per-layer `load_param` / `load_model` implementations (e.g. `src/layer/convolution.cpp`: `weight_data = mb.load(weight_data_size, 0)`, `bias_data = mb.load(num_output, 1)`, int8 scales via `load(.., 1)`). The per-layer parameter-id table is in the ncnn wiki "operation-param-weight-table" (not read) and, as a usable machine-readable copy, Netron `source/ncnn-metadata.json` (MIT; attribute names, defaults, enum names). Shippable: ids/names as facts, the table would have to be re-derived rather than copied.
- Netron reader: yes (`source/ncnn.js`).
- Family (§4 catalog): "Companion-file sets" (claim by name via the scanner `Claim`, `lib/identify.py`). Closest content parsers to copy: a new small text tokenizer for the `.param` text (no existing text-graph parser; `lazy/xml` is the nearest text-structure parser), and `lazy/gguf`/`lazy/safetensors` style tensor tables for the weights, except that the tensor table must be derived by walking the graph (as darknet's cfg+weights pair, see `FORMAT-darknet.md`).

## Identification

- Magic / signature:
  - Text `.param`: first line is `"7767517"` (S1:1575, S5:25). Newlines separate the header lines; line 2 is `<layer_count> <blob_count>` (S1:1581-1583). Observed on the sample: E3 (source-stated and seen on bytes).
  - Binary graph (`.param.bin` / `.ncnnmodel` in Netron): little-endian int32 `0x007685DD` at offset 0 (S1:1985-1989, S5:15-19), bytes `DD 85 76 00`; then int32 layer_count, int32 blob_count. Not seen on a real file (no public binary sample fetched): E5 from source only, unconfirmed on bytes.
  - `.bin` weights: **no magic**. Offset 0 is the first buffer's 4-byte flag word, which is `0x00000000` for plain f32, `0x01306B47` f16, `0x01348B83` bf16, `0x000D4B38` int8, `0x0002C056` f32 (with extra scaling), anything else = quantised-table (S3:115, 152, 189, 223, 255). But layers whose weights use load type 1 write no flag, so a file may start directly with float data (S3:331-372, S5:1121). Sample: first flag 0, then plausible f32 (0.257, 0.359, ...): E1.
- Cheap structural checks (<=4 KiB head, optional tail):
  - Text: line 1 == `"7767517"`; line 2 is two non-negative integers; subsequent lines each `<Type> <name> <nbottom> <ntop> <nbottom names> <ntop names> [k=v ...]`, with the token count >= 4 + nbottom + ntop (S5:956-985). In the sample, all blob names appear before use and the last layer is `Softmax prob`.
  - Binary graph: layer_count and blob_count in 1..1000000 (`max_net_count`, S1:30, 1587), every bottom/top index in [0, blob_count) (S1:2128-2160), each layer's param list ends with int32 `-233` (S2:693, 678).
  - Weights vs graph (needs the whole pair): sum of the per-layer buffer sizes (derived from the graph) must equal the `.bin` size; Netron rejects a mismatch with "Invalid weights data size" (S5:1123-1130). This is the E3/E4 check to build (and it has a Netron whitelist exception for one file, which tells you the size equality is not universal).
- Distinguish from: a `.bin` is also claimed by coreml, mslite, kann, om, onnx, openvino, pickle, pytorch (`ident/extensions.py:149, 340, 470, 563, 590, 605, 631, 643`), so a bare `.bin` is only ncnn through its neighbour `.param` (Netron resolves `X.bin` to `X.param`, `X.weights.ncnn` to `X.cfg.ncnn`, trying `X.param.bin` when `X.param` is absent: S5:149-173). `.param` also names MXNet-style `.params` files in spirit, but `.params` (plural) is a different extension; a text `.param` starting with `"7767517"` is unambiguous. Netron rejects `.bin` buffers whose first 64 KiB contain `0xDEADBEEF` (Core ML) before accepting ncnn flags (S5:88-92). PNNX output (`*.pnnx.param` text, `*.pnnx.bin` ZIP of tensors, plus `*.ncnn.param` / `*.ncnn.bin`) shares the text header; Netron discriminates PNNX by layer lines starting `pnnx.`, `nn.`, `F.`, `torch.`, `Tensor.` in the first 32 lines (S5:41-55).
- Probe design: Rank.MAGIC for text `.param` (line-1 `"7767517"`) and for binary graph (int32 at 0); for `.bin` Rank.EXTENSION only, upgraded to STRUCTURE by the scanner claiming it through a sibling `.param`/`.param.bin` whose graph yields a consistent total size. Weak signals for `.bin` alone: flag word in the known set at offset 0, then finite floats in (-20, 20) (S5 uses this heuristic, lines 76-86).

## File map

Not covered in breadth pass beyond the following, all from sources (unconfirmed on bytes except where noted):

| Offset | Length | Name | Type/Encoding | Evidence | Parsed? |
| --- | --- | --- | --- | --- | --- |
| `.param` (text) 0 | 8 incl. `\n` | magic `"7767517"` | ASCII line | seen on sample | no |
| `.param` (text) next | to `\n` | `layer_count blob_count` | ASCII ints | seen | no |
| `.param` (text) rest | n lines | one layer per physical line | ASCII | seen | no |
| `.param.bin` 0 | 4 | magic | i32 LE 0x007685DD | source only | no |
| `.param.bin` 4 / 8 | 4 / 4 | layer_count / blob_count | i32 LE | source only | no |
| `.param.bin` 12.. | per layer | type, nbottom, ntop, bottoms[], tops[], param records, `-233` | i32 LE, see Structures | source only | no |
| `.bin` 0.. | per weight-bearing layer, in layer order | weight buffers | see Tensors | source only | no |
| `.bin` end | 0 | no trailer in the sources read | | | |

Padding: only inside buffers (to 4 bytes after f16/bf16/int8/quant data), see Tensors. File length is the sum of layer buffers for a consistent pair (Netron `validate`, S5:1123).

## Structures

All from S1-S3 and S5 (unconfirmed on bytes unless noted). All binary fields are little-endian 32-bit (big-endian hosts byte-swap on load, S1:1962-1976).

Layer record in `.param.bin` (S1:2050-2170): `i32 type_index`, `i32 bottom_count`, `i32 top_count`, `bottom_count x i32 blob_index`, `top_count x i32 blob_index`, then param records until `i32 -233`. Blob indices are positions in a 0..blob_count-1 array (no names); layers carry no names either (Netron synthesises the layer index as name, S5:1000-1004). Names survive only in the text `.param` and in the `.id.h` constants (S4:265, 303). `type_index` is a build-time layer enum (S7); `type_index & CustomBit(256)` marks custom layers whose index is local to the `ncnn2mem` run (S4:248, 258, 324-328); Netron's metadata `identifier` column is the table to use (e.g. `AbsVal` 0, `ArgMax` 1, `BatchNorm` 2, `BinaryOp` 40, `Input` 16 per `ncnn.js:244`); table drift across releases is unconfirmed.

Param record, binary (S2:663-829):
| Field | Rule |
| --- | --- |
| id | i32; `id == -233` ends the layer's list |
| `id <= -23400` | string: real id = `-(id+23400)`; then i32 len (0..255), then len bytes padded to a multiple of 4 |
| `-23400 < id <= -23300` | array: real id = `-(id+23300)`; then i32 len, then len x 4-byte elements (int or float, bit-pattern; the file does not say which) |
| otherwise | scalar: one 4-byte value, int or float depending on how the layer reads it |
| id range | 0..31 (`NCNN_MAX_PARAM_COUNT 32`) after decoding |

Param record, text (S2 ~440-560, S5:956-985): `key=value` tokens; key is the id (0..31) or `-23300-id` for arrays; array value is `count,e0,e1,...`; floats need `.` or an exponent to count as float; string values (letters/quotes) allowed in master. Text-only extras seen in Netron: key `30` (a shape hint `rank,d0,d1,...` per top blob, S5:211-233 and `load_shape_hints` in S1:1493, called at 1786 and in the binary path), keys starting `#` (`#<blob>=(d,d,d)f32`, S5:926-929) and `$` (blob-name labels), written by pnnx/ncnnoptimize; their authoritative definition was not read (open question).

Counts: `blob_count` is >= layers' total top count; on the text side the blob list is by name, on the binary side by index (S4:290-305: index assigned in order of appearance as a top).

Text-to-binary: scalars are written as i32 for int-typed and as f32 for float-typed params (S4:129-140); older ncnn wrote the same 4 bytes, and Netron reads every scalar with `int32()` (S5:1028), so its float scalars from `.param.bin` are wrong (unconfirmed observation from code reading).

## Tensors

- Metadata: the `.bin` has none. Names, dtypes and shapes are derived from the graph: each layer type defines which buffers it loads, in which order and with what element count (e.g. Convolution: `weight_data` of `weight_data_size` elements via `load(w,0)`, then optional `bias_data` of `num_output` via `load(w,1)`; BatchNorm: slope, mean, variance, bias, each `channels` floats via type 1, S5:333-345 and the layer sources). Shapes are reconstructed by Netron per op (S5:346-860) from param ids (e.g. conv `0=num_output 1=kernel_w 6=weight_data_size`; sample line `Convolution conv1 1 1 data conv1 0=64 1=3 2=1 3=2 4=0 5=1 6=1728`: 1728 = 64*3*3*3). The tool must therefore carry a per-layer-type table (Netron's `ncnn.Node` switch is the readable reference).
- Data lives in the companion `.bin`; buffers are concatenated in layer order, no table of offsets; offsets are computed by walking the graph. Offsets are from file start of the `.bin` (or from the extraction start if the `.bin` is embedded, e.g. inside `.mem.h`).
- Buffer layout for load type 0 (weights; S3:104-296 and wiki): 4-byte flag, then
  - `0x00000000`: `w` x f32 follow, no padding (S3:296-330);
  - `0x0002C056`: `w` x f32 ("raw data with extra scaling"), no padding (S3:223-253);
  - `0x01306B47`: `w` x f16, padded to a multiple of 4 bytes (S3:115-150);
  - `0x01348B83`: `w` x bf16, padded to 4 bytes (S3:152-187);
  - `0x000D4B38`: `w` x int8, padded to 4 bytes (S3:189-221);
  - any other flag: `256` x f32 lookup table, then `w` x u8 indices padded to 4 bytes; value = table[index] (S3:255-296; Netron models this as `uint8` with `lookup` quantization, S5:1114-1120). The wiki's statement "any other value means quantized int8" is the same case.
- Load type 1 (bias, scales, BN stats): `w` x f32, **no flag**, no padding (S3:331-372).
- Load types 3, 4, 6, 8 exist in `ModelBinFromDataReader::load` (S3:368-), with 1-byte elements padded to 4 bytes per the shown `alignSize(w, 4)`; which layers use them was not read.
- dtype registry mapping (decision-2): F32, F16, BF16, I8 (flag `0x000D4B38`, scales are separate type-1 buffers in the int8 conv layers), U8 + 256-entry F32 lookup table (palette quantisation). No per-tensor scale/zero point inside the buffer; int8 activation/weight scales are separate f32 buffers of their own layers (S5:366-420 `int8_scale_term`, and `convolution.cpp` lines 120-126 as fetched).
- Packed byte length: f32 `4w` (+4 flag for type 0); f16/bf16 `4 + align4(2w)`; int8 `4 + align4(w)`; palette `4 + 1024 + align4(w)`.

## Graph

- Node record: text: `Type name nbottom ntop bottoms... tops... params...`; binary: type index instead of type and name (above). The layer-type vocabulary is ncnn's built-in layers plus custom layers (name in text, `CustomBit` index in binary). Netron's metadata lists 597 `"name"` lines (types and attributes together).
- Edges: by blob name (text) or blob index (binary); a blob has exactly one producer (`blob.producer = i`, `blob.consumer = i`: S1:2141, 2166), but the same blob name may appear as a bottom of several layers in text (split layers `Split` are inserted by converters for fan-out: unconfirmed).
- Graph inputs: layers of type `Input` (id 16 in Netron's table) with params `0=w 1=h 2=c`; outputs are blobs with no consumer (no explicit output list in the sources read; Netron reads `pnnx.Input` / `pnnx.Output` layers for PNNX only, S5:245-250).
- Subgraphs / control flow: none in the sources read (a flat layer list, topologically ordered by construction). `If`/`Loop`-like layers: not seen.
- Constants/initializers: only weights loaded via `.bin`; some layers (e.g. `MemoryData`) load their data from `.bin` too, others embed small arrays in params.

## Provenance metadata

None in the format: no producer string, no timestamp. The only strings are layer/blob names (text) and, in the `.mem.h`, the C identifiers derived from the file paths by `ncnn2mem` (`path_to_varname`, S4:178-181, 384, 417). PNNX provenance: not read.

## Companion files and dependencies

- `X.param` + `X.bin` (same basename; Netron S5:121-128, 149-166), `X.param.bin` + `X.bin` (S5:134-146: strips the 10-char `.param.bin` suffix, adds `.bin`), `X.cfg.ncnn` + `X.weights.ncnn` (S5:123-125, 153-156; origin of this naming is not in ncnn sources: Netron convention, unconfirmed), PNNX: `X.pnnx.param` + `X.pnnx.bin` (a ZIP of per-tensor entries, S5:64-68, so zip64-capable `lazy/zip` is the container, already done) and `X.ncnn.param` + `X.ncnn.bin`.
- ncnn loads the `.param`/`.bin` separately (`load_param`, `load_param_bin`, `load_model`, S1:1561, 1959, 2361); the pair relationship exists only by convention and name.
- Memory variants: `.mem.h` is C++ text with two `static const unsigned char name[] = { 0x..,...};` arrays (graph binary first, then weights; S4:384-420, 16 bytes per line, `0x%02x,`); decoding gives the same `.param.bin` and `.bin` bytes. `.id.h` is `namespace <var>_id { const int LAYER_<name> = <idx>; const int BLOB_<name> = <idx>; ... }` (S4:180-328): a name table (layer and blob names) that can give back the names the binary graph drops.
- Containers without a pparse parser: none (no HDF5, no protobuf-text). The `.mem.h` C-array decoder and the `.param` text tokenizer are format-specific code, not `pparse-cont` tasks. No `pparse-cont` task is needed for ncnn.

## Schemas

None to ship (no official schema). Candidate data file to author (not copied): layer type id table and param-id table per layer type, derived from ncnn sources/wiki and checked against Netron metadata.

## Inferences

| Claim | Evidence | Counter-evidence checked |
| --- | --- | --- |
| Text `.param` starts with `"7767517"` then `75 83` (layers, blobs) | E3: source states the magic (S1:1575), sample bytes show it (S8 head) | Netron also accepts header-only form (not seen) |
| `.bin` of the pair begins with flag `0x00000000` followed by f32 weights | E1: sample first 4 bytes `00 00 00 00`, next 16 bytes decode to floats in (-0.1, 0.36) (source of fingerprint check, bytes 0-19) | only first/last 4 KiB read, so buffer tiling (E4) not tested |
| `.bin` last 16 bytes are f32 plausible (conv10 bias, 1000 floats, no flag) | E1: tail floats ~0.03-0.06; graph tail shows `Convolution conv10 ... 6=512000` then `ReLU`, `Pooling`, `Softmax` (no weights) | not computed: 4 + 4*512000 + 4*1000 for conv10 plus the earlier layers must equal 4942088 (E3 check to run in Phase B, whole file) |
| conv1 weight count `6=1728` = 64*3*3*3 | E3: arithmetic on the param line | only one layer |

Negative findings: no binary-graph sample was fetched, so the `0x007685DD` binary magic and the `-233` terminators are source-only. The brief's "ident says `.param + .bin binary files`": the `.param` text form is what the public examples use; contradiction recorded under Versions/Sources S9.

## Implementation (2026-12-22)

Code: `lazy/ncnn` (graph, text and binary), `lazy/ncnn/weights` (the `.bin`), `lazy/ncnn/meta.py` (`weight_plan`: the buffers of each layer type), `lazy/ncnn/layers.py` (layer ids and parameter names, generated by `tests/labs/ncnn/gen_layers.py` from an ncnn checkout), `view/ncnn.py`, `pparse ncnn view|weights`. Tests: `tests/unit/test_ncnn_parser.py`; the test model is written by `tests/labs/ncnn/make_samples.py`.

Confirmed on public files (Netron `test/models.json` links, ncnn `master` as of 2026-12-22; not committed):

- **The weight plan accounts for every byte (E4) of 18 distinct pairs**: centerface, ch_recv4.ncnn, test_nn_Conv1d/Conv3d/MultiheadAttention.ncnn, darknet_yolov2.cfg.ncnn, encoder_jit_trace-pnnx.ncnn (139191256 bytes), faces_wider_squeezenet, frozen.pb.cfg.ncnn, joiner_jit_trace-pnnx.ncnn.int8, mnet.25, mnet-opt, mobilefacenet, MobileNetSSD_deploy, det3, rnn-lstm-gru, squeezenet_v1.1, v5lite-i8e. The sum of the buffers equals the file size, and no flag word is unexpected.
- Netron whitelists the encoder pair as a size mismatch. It is not one: sherpa-ncnn's custom layer `SimpleUpsample` has a weight buffer (`mb.load(num_channels, upsample, 0)` in sherpa-ncnn `simpleupsample.cc`), which the plan includes.
- Binary graphs (`squeezenet_v1.1`, `MobileNetSSD_deploy`, `mnet.25`): magic, counts, layer records and `-233` terminators as described above; the last record ends the file. Layer type ids are append-only positions in `src/CMakeLists.txt`.
- Weight flags seen on real files: 0 (F32), `0x01306B47` (F16), `0x000D4B38` (I8).
- Text: positional parameters without a magic line are real (`ssdmobilenet.param`); `nanodet_m.param` has text after the last layer (kept as an opaque region).

From source only, exercised by the generated model but not by a real file: flags `0x01348B83` (BF16) and `0x0002C056`, 256-entry lookup tables, binary string and array records, and block-quantized (4/6/8-bit) Gemm, Embed and MultiHeadAttention weights.

Behaviour worth knowing:

- A binary graph stores raw 32-bit words. The parser keeps signed integers; the view turns those that the layer table calls floats into floats.
- An unknown layer type is taken to have no weights (`custom_layers`). If that is wrong the next flag word is usually impossible; the layout then stops with `unsupported`, and the rest is one opaque region. If the wrong bytes happen to read as a known flag, later tensors are misplaced: `status()["unaccounted_bytes"]` is then almost never 0.
- A last line without a newline is reported as truncated. ncnn would accept it, but a cut file cannot be told apart, and no sample lacks the newline.
- A `.bin` without its graph is only identified by a non-zero flag or an `.ncnn.bin` / `.weights.ncnn` name; the scanner pairs same-stem files.
- PNNX tensor bytes are read from the companion zip with `Ncnn.pnnx_data(name)`; the scanner parses `.pnnx.bin` as an ordinary zip.

Not done: `.mem.h` / `.id.h` (C++ text); restoring names of a binary graph from `.id.h`; unpacking bit-packed rows to numbers.

## Open questions / next session

- A real BF16, lookup-table or 4/6/8-bit block-quantized pair, to confirm those layouts on bytes (`ncnnoptimize` / `ncnn2int8` / the LLM quantizer of a current ncnn build would write them).
- Origin of `.ncnnmodel`, `.cfg.ncnn`, `.weights.ncnn` (the two latter are written by 00liujj/gen-ncnn-models; no `.ncnnmodel` sample found).

## Test vectors

| Pair | Layers / blobs | Tensors | `.bin` bytes | Covered |
| --- | --- | --- | --- | --- |
| tests/data/ncnn/tiny (generated; text and binary graph) | 15 / 16 | 23 | 1940 | 100% |
| squeezenet_v1.1 (.param.bin sha256 5d63029c3c471350..., .bin d0f7370ab3c16377...) | 75 / 83 | 52 | 4942088 | 100% |
| mnet-opt (F16; .bin 542ad41eae5b97c2...) | 91 / 109 | 114 | 854664 | 100% |
| v5lite-i8e (I8; .bin e3c5fbcd24593317...) | 190 / 214 | 345 | 960348 | 100% |
| encoder_jit_trace-pnnx (F16; .bin 35390708cdae1a26...) | 2109 / 2616 | 547 | 139191256 | 100% |

## What this doc adds

No existing pparse parser or notes for ncnn. This doc resolves the artifact identity (graph file + headerless weights file, binary graph as `.param.bin`, `.mem.h`/`.id.h` as generated C++), records the exact flag words and padding rules from the reference loader, and lists the gaps in Netron's reader (bf16, string params, int/float scalars) so Phase B does not copy them.
