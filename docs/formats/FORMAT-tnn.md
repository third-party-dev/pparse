# FORMAT: tnn

Resolution: "tnn" is Tencent's TNN inference framework (https://github.com/Tencent/TNN), a sibling of ncnn (see `FORMAT-ncnn.md`). The model is a **companion pair**: `X.tnnproto` (graph, a *custom quoted-CSV text*, NOT protobuf text despite the name) plus `X.tnnmodel` (binary, per-layer weight resources, no offset table). `.tnnproto` alone gives the graph; `.tnnmodel` alone is unparseable without the layer types in the `.tnnproto` (the model file carries its own layer type string and name per resource, but the *layout of each resource* is per-layer-type code). Therefore **no pparse-cont: protobuf-text task applies** (TASK-18.2 is not needed). `tools/tnn2mem` additionally emits a C++ header embedding both files as `unsigned char[]` literals (`embedded:` C-array, not a container). `ident/extensions.py:778-790` (`.tnnproto`, `.tnnmodel`, maintainer Tencent) agrees with Netron's registration (`source/view.js:7311`); its purpose string has a typo ("ightweight").

Status: complete   Updated: 2026-12-22
Blocked: none (no container, no encryption; pair needed together for tensors, `.tnnproto` alone gives the graph)
Producer(s): TNN converters `convert2tnn` / `onnx2tnn` / `caffe2tnn` / `tf2tnn` / `tflite2tnn` (flags `-half`, `-int8`, `-optimize`, `-v`), C++ `ModelPacker`; repo last commit seen 2025-03-25, latest tag v0.3.0        Extensions: .tnnproto, .tnnmodel (related: `tnn2mem` C header)        Beads: yannt-4nf

Priority note: Phase A: status=identified schema=none netron=yes samples=public blockers=none family=Companion-file sets effort=M

## Sources

Access date for all web sources and the local Netron checkout: 2026-12-04. Raw files saved under `/tmp/claude-1000/s/807194241304/scratchpad/tnn-src/` (TNN `master`; line numbers below are of those fetches).

| Id | Source | Kind | Covers | Notes |
| --- | --- | --- | --- | --- |
| S1 | https://raw.githubusercontent.com/Tencent/TNN/master/source/tnn/interpreter/tnn/model_interpreter.cc (493 lines) | official (reference loader) | `.tnnproto` parse `InterpretProto` (174-244, line layout and `layer_cfg_start_id`), inputs v1/v2 (246-300), outputs (302-313), layer line (315-398), `.tnnmodel` parse `InterpretModel` (400-476: optional leading magic, header, per-layer headers, constant map) | BSD-3-Clause (S9). |
| S2 | .../source/tnn/interpreter/tnn/model_interpreter.h (136 lines) | official | `layer_cfg_start_id = 5` (28), `input_layer_cfg_count = 2` (30), `res_header` (33-47, `layer_cnt & 0x1FFFFFFF`), `layer_header` (49-78: i32 type, string type_str, string name; string lookup overrides the numeric type) | |
| S3 | .../source/tnn/interpreter/tnn/objseri.h (221 lines) | official | magics `0x0FABC0002` / `0x0FABC0004` (29-30); `Serializer::PutRaw` (57-77) and `Deserializer::GetRaw` (141-167) = raw buffer record; string = i32 len + bytes (99-110, 192-205); all ints host-endian (little-endian on supported targets, unconfirmed on big-endian) | |
| S4 | .../source/tnn/interpreter/tnn/model_packer.cc (353 lines) | official (writer) | text line layout written by `PackProto` (82-189); model written by `PackModel`/`PackLayers`/`PackResource` (191-351): magic, header, resources in layer order with BlobScale resources interleaved, then optional constant map | |
| S5 | .../source/tnn/interpreter/tnn/layer_interpreter/{conv_layer,conv_3d_layer,inner_product_layer,batch_norm_layer,instance_norm_layer,add_layer,scale_layer,prelu_layer,gather_layer,blob_scale_layer,const_layer,lstm_layer,layer_norm_layer}_interpreter.cc (saved as `li_*.cc`) | official | per-layer-type `InterpretProto` param order and `InterpretResource` buffer order (e.g. conv 57-94; const 34-40) | Only the 15 files fetched, of ~85 `*_interpreter.cc` in that directory (directory listing via GitHub HTML). |
| S6 | .../source/tnn/core/layer_type.h (252 lines), `layer_type.cc` (284 lines), `include/tnn/core/common.h` | official | `LayerType` enum (header comment "pls do not change the existing numbers", `LAYER_NOT_SUPPORT = 0`, `LAYER_CONVOLUTION = 1`: lines 30-32), string-to-enum map (`layer_type.cc`: `"Convolution"` 27, `"BatchNormCxx"` 30, `"Const"` 109, `"BlobScale"` 184, `GlobalConvertLayerType` 272-278), `DataType` enum `FLOAT=0 HALF=1 INT8=2 INT32=3 BFP16=4 INT64=5 UINT32=6` (common.h:36-48) | |
| S7 | https://raw.githubusercontent.com/Tencent/TNN/master/tools/tnn2mem/tnn2mem.cpp (121 lines); docs `doc/en/user/convert_en.md` (flags `-half` 133/163, `-int8` 146/175: "Only Conv, LSTM, MatMul are quantized") | official | `tnn2mem [tnnproto] [tnnmodel] [memcpppath]` writes one C++ header with `static const unsigned char <proto>[]`, `<model>[]` and `_length` ints (33-108) | Variable names are the sanitised file names (non-alnum to `_`, 15-31). |
| S8 | Netron `source/tnn.js` (633 lines), `source/tnn-metadata.json` (94 layer entries), registration `source/view.js:7311` (local checkout `/tmp/claude-1000/s/807194241304/scratchpad/netron`, commit dd82f5d) | third-party reader | `match` (6-34), text reader `TextProtoReader` (376-466), binary reader `LayerResourceReader` (468-623), per-layer weight shapes (225-341) | MIT, Copyright Lutz Roeder. Facts only. Incomplete vs S1/S5 (see Open questions). |
| S9 | https://github.com/Tencent/TNN (LICENSE, saved as `LICENSE`, UTF-16): "TNN is licensed under the BSD 3-Clause License, except for the third-party components listed below" | licence | | Models produced by users carry their own licences. |
| S10 | `src/thirdparty/pparse/ident/extensions.py:778-790` | project seed | exts, maintainer Tencent, links tkestack.com/tnn and github.com/Tencent/TNN | Consistent with S8. |

Netron reader: yes, `source/tnn.js` + `source/tnn-metadata.json` (op names, attribute names/order, an `identifier` per op that does **not** match S6; see Versions). pparse today: no parser (`lazy/` has no tnn dir, no `view/tnn.py`; ident has only the extension entry S10). Local samples: none (`find tests -iname '*.tnn*'` found nothing).

## Versions

| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| v1 text header: 4th token of line 1 is `"4206624770"` (= `0xFABC0002`); binary magic `0xFABC0002` | older TNN converters; still loadable | input line is `name n c h w` (no dim count, no dtype, so dtype is float) (S1:253-270). Raw buffer records have **no dims block** (S3:150) | squeezenet_v1.1 (S11 below) |
| v2: `"4206624772"` (= `0xFABC0004`) | current `ModelPacker` (S4:27-29 returns `g_version_magic_number_v2`) | input line is `name ndims d0..dn-1 dtype` (S1:271-293); raw buffer records carry `i32 ndims` + `ndims x i32` dims before the data (S3:57-77, 149-155). Layer resources then carry shapes | none public fetched |
| No-magic legacy | very old producers | proto header may be just `1 <blobs> 1 ,` (3 tokens; Netron accepts, S8:17; the official `InterpretInput` then rejects with "Do not support tnn proto type", S1:294-297: i.e. the two disagree); a `.tnnmodel` need not start with a magic: the loader peeks 4 bytes and seeks back to 0 if it is not a known magic (S1:416-420) | none |
| Layer type id | | The numeric `type` int in each `.tnnmodel` layer header is **not authoritative**: the loader replaces it with the id looked up from the type string (S2:68-73). Observed: sample conv has id `0` in the file; S6 says `LAYER_CONVOLUTION = 1`; Netron metadata says Convolution `identifier` 6 (S8 metadata). Three tables, three values: ids drifted between producer versions | squeezenet_v1.1 |

Op and attribute sets change with releases (209 `LAYER_*` lines in S6 vs 94 entries in Netron's metadata); a parser must treat the type **string** as the key.

## Samples

| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| squeezenet_v1.1.tnnproto | not computed (two Range reads, bytes 0-4095 and 3964-8059, jointly cover the whole file) | 8060 | v1 (`"4206624770"`), 65 layers, 67 blobs | https://raw.githubusercontent.com/Tencent/TNN/master/model/SqueezeNet/squeezenet_v1.1.tnnproto | repo BSD-3-Clause; weights' own licence not stated (blob names `squeezenet0_conv0_fwd` suggest a Gluon/MXNet zoo origin: unconfirmed) | an old `onnx2tnn` (unconfirmed) |
| squeezenet_v1.1.tnnmodel | not computed (head 4096 B, tail 4096 B only) | 4944546 | v1 magic, 26 resources | same dir | same | same |

Fingerprint reads saved in `/tmp/claude-1000/s/807194241304/scratchpad/tnn-samples/` (`proto.head`, `proto.tail`, `model.head`, `model.tail`). Other public pairs: the TNN README/model zoo scripts (`model/download_model.sh`), not fetched. Smallest generation path: `convert2tnn onnx -in tiny.onnx [-half] [-int8]` (S7 docs). `.tnn2mem` header sample: none.

## Schema and family

- Schema: none. Layout is defined by C++ (S1-S5), no `.proto`/`.fbs`. The per-layer param order and resource order live in one `*_interpreter.cc` per layer type (S5); Netron's `tnn-metadata.json` (MIT) is a usable, partly stale machine-readable copy. Shippable: names/orders as facts, re-derive rather than copy the table.
- Netron reader: yes (`source/tnn.js`).
- Family (SKILL §4 catalog): "Companion-file sets" (claim by name through the scanner `Claim`, `lib/identify.py`; sibling: `FORMAT-ncnn.md`, `FORMAT-darknet.md` for the same "derive tensor table by walking the graph" problem). Content parsers to copy: none for the text graph (a quoted-CSV tokenizer is new; `lazy/xml` is the nearest text-structure parser); tensor walking like gguf/safetensors tables except the table must be derived from the graph.

## Identification

- Magic / signature:
  - `.tnnproto`: first line is `"1 <blob_count> 1 <magic> ,"` with the quotes, where `<magic>` is ASCII digits, `"4206624770"` (0xFABC0002, v1) or `"4206624772"` (0xFABC0004, v2) (S4:82-89, S8:15-17). Seen on sample: E3.
  - `.tnnmodel`: `02 00 BC FA` (v1) or `04 00 BC FA` (v2) at offset 0 = u32 LE `0xFABC0002` / `0xFABC0004` (S3:29-30, S8:27). Seen on sample (v1): E3. May be absent in legacy files (S1:418-420).
- Cheap structural checks (<=4 KiB head, optional tail):
  - Text: every physical line starts with `"` and ends with `,"`; line 1 token 2 (blob count) equals the number of names on line 3; line 5 holds the layer count and equals the number of layer lines that follow (sample: 67 blobs, 65 layers, both match: E3). Line 3 is the blob-name list (Netron skips it; S1 reads lines 2 and 4 only), line 4 the output blob names.
  - Binary: after the magic, `i32 layer_cnt` (low 29 bits; official rejects `>= 10000`, S1:425) then per resource `i32 type`, `i32 len` + type string, `i32 len` + name. In the sample layer_cnt = 26 = number of `Convolution` lines in the proto (the only resource-bearing type there): E3. Whole-file closure check, buildable: walk all resources and land exactly on EOF (Netron requires this, S8:574-576). On the sample the last 4012 bytes are `02 00 BC FA | 00000000 | A00F0000 | 4000 bytes` = a v1 float32 buffer of 1000 elements, ending exactly at EOF (1000 = output_channel of the last conv `conv25`): E3, no trailer and no constant map there.
- Distinguish from: ncnn (`"7767517"` magic text; `FORMAT-ncnn.md`), and the generic `.proto`/`.model` extension claimants for the `.tnnmodel` suffix (none seen: `.tnnmodel` is unique in `ident/extensions.py`, grep). `.tnnproto` is not protobuf: do not route it to the protobuf parser.
- Probe design: Rank.MAGIC for `.tnnproto` (quoted first line with 4206624770/2 token) and for `.tnnmodel` (u32 magic at 0, only when an extension matches, since the magic is 4 bytes); legacy no-magic `.tnnmodel` is Rank.EXTENSION only. Pair claim: `X.tnnproto` + `X.tnnmodel` (Netron resolves one from the other by replacing the suffix, S8:40, 52).

## File map

Not covered in breadth pass beyond the following (E3 on the sample unless "source only").

`.tnnproto` (text, one physical line per record, each wrapped `"...,"`):

| Line | Content | Evidence |
| --- | --- | --- |
| 1 | `1 <blob_count> 1 <magic> ,` | seen |
| 2 | inputs: v1 `name d0 d1 .. : name2 ..`; v2 `name ndims d0.. dtype : ..` | seen (v1); v2 source only |
| 3 | all blob names, space separated | seen |
| 4 | output blob names | seen |
| 5 | layer count | seen |
| 6.. | `<Type> <name> <nin> <nout> <in blobs> <out blobs> <type-specific ints/floats> ,` | seen; type-specific order from S5 |

`.tnnmodel` (binary):

| Offset | Length | Name | Type/Encoding | Evidence | Parsed? |
| --- | --- | --- | --- | --- | --- |
| 0 | 4 | magic | u32 LE `0xFABC0002` / `0xFABC0004` (optional in legacy) | seen | yes |
| 4 | 4 | layer_cnt | i32, `& 0x1FFFFFFF` | seen (26) | no |
| 8 | per resource | resource | layer header + per-type buffers | seen (first header) | no |
| ... | optional | constant map | `u32 magic, i32 n, n x (string key, raw buffer)` (S1:462-471); written only if non-empty (S4:230-240) | source only | no |

Resource order is layer order, with `BlobScale` resources for a quantized layer's input blobs before and for its output blobs after the layer's own resource (S4:260-316). Layers with no resource write nothing and are not counted in `layer_cnt`.

## Structures

All from S1-S5 (source only, except where noted). Integers are 32-bit host-endian (little-endian in all observed bytes).

- String: `i32 len`, `len` raw bytes, no terminator, no padding (S3:99-110).
- Raw buffer record (S3:57-77, 141-167): `u32 magic` (`0xFABC0002` v1 or `0xFABC0004` v2), `i32 data_type` (S6 DataType: 0 f32, 1 f16, 2 i8, 3 i32, 4 bf16, 5 i64, 6 u32), `i32 length_in_bytes`; if `length <= 0` nothing follows; else v2 only `i32 ndims` + `ndims x i32` dims; then `length` raw bytes. Number of elements = length / element size (not stored). Seen (v1): sample last buffer = `magic, 0, 4000, 4000 bytes`; first buffer `magic, 0, 6912` (64*3*3*3 f32 = 1728 elements): E3.
- Layer header in `.tnnmodel` (S2:49-78): `i32 type`, string `type_str`, string `name`. Seen on first resource: `00000000`, `Convolution`, `squeezenet0_conv0_fwd`: E3.
- Resource body by layer type (S5; S8 agrees where it covers the type):
  - `Convolution`, `Deconvolution`(+DepthWise variants share the conv interpreter) and `Conv3D`: string `name` (equal to the header name; Netron asserts equality), `i32 has_bias`, raw `filter`, raw `bias` if has_bias; if filter dtype is int8: either `[scale]` (old) or `[zero_point(int8 raw), scale(f32 raw)]` (new), told apart by the dtype of the first extra buffer (S5 conv 72-92). Netron reads only the old form: unconfirmed mismatch on new int8 files.
  - `InnerProduct`: string `name`, raw `weight`, raw `bias`, and for int8 weight the same old/new scale/zero-point pair.
  - `PReLU`: string `name`, raw `slope`. `Scale`: string `name`, `i32 has_bias`, raw `scale`, raw `bias` if has_bias (S5 scale 39-48). `Gather`: `i32 data_in_resource`, [raw data], `i32 indices_in_resource`, [raw indices], int8 data adds scale buffer (S5 gather 31-41). `Const`: raw `weight` only (S5 const 34-40).
  - `BatchNormCxx`, `InstBatchNormCxx` (name-less): raw `scale`, raw `bias` (bias length 0 means zeros). `Add`/`Sub`/`Mul`/`Div`/`MatMul`: raw `element` (name-less, one buffer). `BlobScale`: first buffer decides old/new (scale or zero_point+scale), as for conv.
  - `LSTMONNX`, `LayerNorm`: `InterpretResource` reads nothing (S5), so these carry no resource record. `GroupNorm`, `HdrGuide`, others in the ~85 interpreter files: not read, see Open questions.
- Text layer param groups (S5 conv 25-55): `Convolution` = `group in_ch out_ch k_h k_w s_h s_w pad_h pad_w bias pad_type dil_h dil_w [activation]` (the proto stores h,w; the loader reverses into `[w,h]`). Observed 13 tokens in both the first and last sample conv line, i.e. the trailing `activation_type` is absent in this old sample: how the loader treats a missing token (macro `GET_INT_1`, `layer_interpreter_macro.h`) was not read. Other layers: see S5 per file; Netron's `tnn-metadata.json` has attribute names in order (note its Convolution entry misnames `pad_w ` with a trailing space and lists kernel as h,w).

## Tensors

- Metadata: layer-resource buffers carry dtype, byte length and (v2) dims; **names are the layer name + the role fixed by the layer type** (`filter`, `bias`, `scale`, `zero_point`, `slope`, `element`, `weight`, ...). v1 buffers have no shape: shapes are reconstructed from layer params (Netron: conv `[num_output, len/(num_output*kh*kw), kw, kh]`, S8:232-236 -- note it reads param keys by position that the official order may not match; treat as unconfirmed).
- Data lives in `.tnnmodel` right after each raw header; offsets are computed by walking resources in order. Alignment: none stated (no padding in S3 serializer). Offset base: file start of the `.tnnmodel` (or of the embedded array in a `tnn2mem` header).
- dtype mapping (decision-2): 0 F32, 1 F16, 2 I8, 3 I32, 4 BF16 in the files Netron reads (S8:600); S6 also defines 5 I64 and 6 U32 (Netron throws for >4: S8:587); presence in real `.tnnmodel` unconfirmed. Quantization: int8 weights come with separate f32 scale buffer and (new) int8 zero-point buffer, per-layer (conv/InnerProduct/BlobScale/Gather); `-int8` is dynamic-range quantization of Conv/LSTM/MatMul (S7 docs); `Quantized*` layer type string prefixes in `.tnnproto` mark quantized layers (S1:370-378).
- Packed byte length: `length` field is bytes, so no per-dtype formula needed; element count = length / {4,2,1,4,2}[dtype].

## Graph

- Node: one text line (type string, name, input/output counts, blob names, type-specific param tokens); no numeric op id in the proto (the type string is the key; `.tnnmodel` carries a type id only as a hint, see Versions).
- Edges: by blob name; ordered input and output lists. Inputs with shapes (and v2 dtype) on line 2; outputs on line 4; blob list on line 3 (a superset: every layer input/output name).
- Constants: weights live in the `.tnnmodel` by layer name; `Const` layers hold tensors as resources, and the optional trailing constant map holds named raw buffers (S1:462-471).
- Flat layer list, in file order (execution/topological order is not checked in sources read); no subgraphs or control-flow container seen in the sources read (S6 enum not scanned for control-flow ops: unconfirmed). Decision-3 fit: a flat Graph view with named-blob edges.

## Provenance metadata

Not in the files as far as the sources read: no producer/version/timestamp field in `.tnnproto` header or `.tnnmodel` header (S1-S4). The magic number doubles as the format generation. The converter `-v` option stores a model version only in the packer (`SetVersion`, S4:50-52); where it is written was not found (open question).

## Companion files and dependencies

`X.tnnproto` and `X.tnnmodel` are paired by file name (Netron replaces the 9-char suffix, S8:40, 52). `tnn2mem` header embeds both (`embedded:` C array; needs a hex-literal decoder, not a container). No pparse-cont tasks needed (no HDF5/protobuf/etc. involved).

## Schemas

None to ship. A table of layer type strings with param order and resource order would have to be derived (S5 plus Netron metadata), see Schema and family.

## Inferences

| Claim | Evidence | Level | Counter-evidence checked |
| --- | --- | --- | --- |
| `.tnnproto` is the quoted-CSV text of S1/S4, header `1 67 1 4206624770 ,` for the public SqueezeNet file | full file (8060 B) parsed: 5 header lines + 65 layer lines, blob count 67 equals the names on line 3, layer count 65 equals the layer lines, last layer line is `Reshape` with output `squeezenet0_flatten0_reshape0` = line-4 output | E3 (source-stated, consistent on bytes) | not an ncnn/protobuf text: first byte is `"` |
| `.tnnmodel` v1 begins `02 00 BC FA`, layer_cnt 26, first resource = Convolution `squeezenet0_conv0_fwd` | head 4096 B: magic, count, type id 0, `Convolution`, name, name again, `has_bias=1`, raw buffer `magic, dtype 0, length 6912` | E3 | 26 = proto Convolution count |
| File ends with a v1 f32 raw buffer of 1000 elements and nothing after it | tail 4096 B: record at EOF-4012 is `magic, 0, 4000` + 4000 B | E3 | consistent with `conv25` output_channel 1000; no constant map or trailer in this sample; the interior of the file was not walked (E3 only for the two ends) |
| The `type` id inside `.tnnmodel` headers is not stable across producers | sample id 0 vs S6 `CONVOLUTION = 1` vs Netron identifier 6; loader overrides by string (S2:68-73) | E3 (source + one byte) | |

## Implementation

`lazy/tnn` reads either file on its own (`meta.py`: resource layouts, parameter names, type strings), `view/tnn.py` (`Tnn`) joins the
pair by file stem or the `companion` argument, CLI `pparse tnn view PATH`. Lab: `tests/labs/tnn` (TNN's own loader and packer).

Settled on 2026-12-22:
- **Resource closure (E4)**: all 26 resources of the public `.tnnmodel` tile the file to its last byte: 52 tensors, 4,941,984 bytes of
  data and 2,562 of structure. Repacked by TNN as version 2, the tensors and derived shapes are identical.
- **Every layout of `InterpretResource`** in the source (`meta.RESOURCES`) is implemented. TNN loads the fixture holding 14 of
  them, quantized forms included, and writes the graph back byte for byte. Not in the fixture: BiasAdd, Scale, ConstantOfShape,
  DetectionPostProcess, HDRGuide, Scatter, Conv1D/3D and Deconvolution (source only); BlobScale is tested on a hand-written record.
- **Parameters** (`meta.PARAMS`): order from `InterpretProto`; a missing trailing parameter takes a default, so old files that stop
  early are normal. The view leaves missing ones out and puts surplus words in `extra`.
- The loader strips every quote and newline and splits at commas; it ignores the layer count. The parser does the same, and the
  view reports a count that differs.
- An empty batch-norm bias means zeros. Dynamic-range layers store the scale only; quantized layers store zero point, then scale.
- Files of version 1 have no shapes. The view derives convolution (OIHW) and inner-product shapes from the graph when they fit the
  element count (`shape_source: graph`); others stay flat.
- A layer type without a known layout ends the walk: the rest is one opaque region and `unsupported` says why.

## Open questions / next session

- `layer_cnt` top 3 bits: masked by the loader, unexplained; reported as `count_flags`.
- The `SetVersion` value of the packer is never written to a file in the current source.
- Files whose resource header has no type string (the loader then uses the number): no sample; read as unsupported.
- Deconvolution filters of version 1 stay flat: the order of input and output channels was not checked.
- `tnn2mem` headers (both files as C arrays) are not decoded.

## Test vectors

- squeezenet_v1.1.tnnproto: 8,060 bytes; 65 layers (26 Convolution, 26 ReLU, 8 Concat, 4 Pooling, 1 Reshape), 72 edges, 67 blobs; input `data`
  1x3x224x224; output `squeezenet0_flatten0_reshape0`.
- squeezenet_v1.1.tnnmodel: 4,944,546 bytes; 26 filters and 26 biases; coverage 100 %.
- `tests/data/tnn/packed.*`: 16 layers, 14 resources, 2 constants, written by TNN's packer; coverage 100 %.
