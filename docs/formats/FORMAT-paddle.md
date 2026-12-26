# FORMAT: paddle (Baidu PaddlePaddle)

Status: implemented (P1-P5)   Updated: 2026-12-23
(Layouts confirmed on bytes, end to end, for P1, P2, P3, P4 and P5 meta_version 2. pparse implements P1-P4 (parsers `paddle.tensors`, `paddle`, protobuf/pickle options, views `PaddleModel`/`PaddleTensors`/`PaddleProgram`/`PaddleStateDict`/`PaddlePirProgram`, CLI `pparse paddle`). P5 (`.nb`, yannt-l10.1): parser `paddle_lite`, view `PaddleLite`, CLI `pparse paddle lite`.)
Blocked: none. Open but not blocking: the legacy Paddle Lite naive buffer (`__model__.nb`/`param.nb`, deprecated; kept opaque), P5 meta_version 1 (no real sample; read from a generated one), and P2 LoD records (no sample with `lod_level > 0`).
Producer(s): PaddlePaddle 1.8 to 3.2 (`paddle.static.save_inference_model`, `paddle.jit.save`, `paddle.save`, `paddle.static.save`); Paddle Lite `opt` 2.9.1
Extensions: `.pdmodel`, `.pdiparams`, `.pdiparams.info`, `.pdparams`, `.pdopt`, `.json` (PIR), `__model__`, `__params__`, `model`, `params`, per-variable files (no extension), `.pbtxt`, `.nb`   Beads: yannt-l10

## Resolution: "paddle" is a family of five file formats

`ident/extensions.py` (`'paddle'`) treats Paddle as one format. On disk it is five formats that are saved together. pparse should treat them as separate parsers or views, plus one group parser that pairs a program with its parameters:

| # | File(s) | What it is | pparse building block |
| --- | --- | --- | --- |
| P1 | `.pdmodel`, `__model__`, `model`; text dump `.pbtxt` | protobuf `paddle.framework.proto.ProgramDesc` (proto2). The `.pbtxt` is the same message in text format | `lazy/protobuf` (+ `lazy/protobuf_text`) |
| P2 | `.pdiparams`, `__params__`, `params`, per-variable files, `paddle.save(t, use_binary_format=True)` | concatenated DenseTensor records: a fixed LE header, a protobuf `TensorDesc`, then raw data. The combined file stores **no names** | new (small layout); `TensorDesc` via `lazy/protobuf` |
| P3 | `.pdparams`, `.pdopt`, `.pdiparams.info` | Python pickle (protocol 2 or 4 seen) of a dict of numpy arrays plus bookkeeping keys | `lazy/pickle` |
| P4 | `.json` (Paddle >= 3.0 PIR programs, e.g. `inference.json`) | JSON, `base_code.magic == "pir"`. Replaces P1 for the program; weights stay in P2 | `lazy/json` |
| P5 | `.nb` (Paddle Lite) | binary header + FlatBuffers `ProgramDesc` + parameter records (meta_version 1 or 2), or the deprecated naive buffer | `lazy/flatbuffers` (meta_version 1 and 2) |

All five share the dtype enum `VarType.Type` (see Tensors).

Directory layouts (Paddle writer sources, `static/io.py` 593-600, `static/pir_io.py` 739-765, `jit/api.py`; also tried in this order by Netron `paddle.js` 170-280):

- `<prefix>.pdmodel` + `<prefix>.pdiparams` (+ `<prefix>.pdiparams.info` from `paddle.jit.save`).
- PIR: `<prefix>.json` + `<prefix>.pdiparams` (the `paddle.jit.save` default in 3.x; confirmed on a 3.2.0 sample).
- legacy: `__model__` + `__params__` (or `model` + `params`), or `__model__` + one P2 file per variable, named after the variable (confirmed on a sample).
- training: `<prefix>.pdparams` + `<prefix>.pdopt` (+ `<prefix>.pdmodel` from `paddle.static.save`).
- a tar of per-variable P2 files (sample `recognize_digits_multilayer_perceptron_weights.tar`). The tar parser handles the archive; each member is P2.

## Sources

Web sources accessed 2026-12-04 (Phase A) and 2026-12-14 (Phase B).

| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| Paddle `v3.4.0` (commit `9ec620dd44571852155d520574fb32ee04c4ec8d`) `paddle/fluid/framework/framework.proto` | official schema, Apache-2.0 | P1, P2 `TensorDesc`, `VarType.Type` | **Pinned version.** Identical to `develop` on 2026-12-14. Diffs against older releases: see Versions |
| Paddle `v1.8.5` `framework.proto` | official schema | `ProgramDesc.op_compatible_map = 3` (`OpCompatibleMap`, `CompatibleInfo`) | field 3 is `reserved` from 2.x on. 1.8 files carry it (see Inferences) |
| `paddle/phi/core/framework/dense_tensor_serialize.cc` (v3.4.0, lines 21-120) and `paddle/fluid/framework/tensor_util.cc` `TensorToStream` | official source | exact P2 record layout, LoD element type `size_t` | |
| `paddle/fluid/pir/serialize_deserialize/src/ir_serialize.cc` (v3.4.0, `WriteParameterOP` 180-241), `include/schema.h` (`PARAMETEROP "p"`, line 85), `src/interface.cc` (lines 23-65) | official source | P4 keys, parameter op attribute order | |
| `python/paddle/static/io.py` (449, 593-600, 1221, 1635), `python/paddle/static/pir_io.py` (409 `for name in sorted(save_var_map.keys())`, 739-765), `python/paddle/jit/api.py` (1438-1457), `python/paddle/framework/io.py` (105, 207), `io_utils.py` (239-293) | official source | file naming, **sorted-name parameter order**, `.pdiparams.info`, `StructuredToParameterName@@`, `UnpackBigParamInfor@@` | |
| Paddle-Lite `develop` (commit `8c07d68f8508b722b903f366dc6a84efb2e086ef`) `lite/model_parser/model_parser.cc` (441-540, 722-790), `lite/model_parser/flatbuffers/{framework,param}.fbs`, `flatbuffers/io.cc` (25-150) | official source, Apache-2.0 (repo LICENSE; the `.fbs` files have no header) | P5 header, params block, FlatBuffers schemas | `framework.fbs` says "Generated from framework.proto" |
| Netron `source/paddle.js`, `paddle-proto.js`, `paddle-schema.js` (commit dd82f5d, read 2026-12-03); `test/models.json` (main, 2026-12-14) | RE reader, MIT | match rules, pairing, dtype table, PIR reader, public sample list | No local checkout now. Phase B used the official sources and the samples instead |
| Paddle 3.2.0 CPU wheel (lab oracle, `tests/labs/paddle/gen/`) | primary evidence | generated samples: PIR pair, legacy pair, state dicts, binary tensors in 8 dtypes | out of tree |

## Versions

| Format version | Producer versions | Differences | Samples |
| --- | --- | --- | --- |
| P1 `ProgramDesc.version.version` (int64) | `major*1_000_000 + minor*1_000 + patch`: 1008000 (1.8.0), 1008003, 2002000 (2.2.0), 3002000 (3.2.0); 0 or an empty `Version` message in some 2.0-era exports | 1.8: `op_compatible_map` (field 3) present. 2.x+: field 3 reserved, `op_version_map` (5) added. 3.x: `LOD_TENSOR`→`DENSE_TENSOR`, `lod_level`→`legacy_lod_level` (field numbers unchanged), `FP8_E4M3FN/E5M2` (32/33), `UINT16/32/64` (36-38, develop/3.4) | all P1 samples |
| P2 record `version` / `tensor_version` (u32) | always 0 (writer constant `kCurTensorVersion`) | none known | all P2 samples |
| P3 pickle protocol | `paddle.save` default is **4** in 3.2.0 (Phase A guessed 5 from develop: wrong for 3.2.0); `.pdiparams.info` uses 2; protocol 2 encodes array bytes as `_codecs.encode(str, "latin1")` | numpy 1: `numpy.core.multiarray._reconstruct`; numpy 2: `numpy._core.multiarray._reconstruct` | `emb.pdparams` (p4, np1), `tiny_p2.pdparams` (p2, np2), `tiny_p4.pdparams` (p4, np2) |
| P4 `base_code.version` | 1 (2024 samples), 3 (Paddle 3.2.0) | version-patch machinery on load (`interface.cc` 87-100); key set seen is the same for 1 and 3 | `if_net.json` ... `tiny.json` |
| P5 meta_version 0 / 1 / 2 | Lite `opt`; 2 is the default (`model_parser.cc` 478-487) | 1: one `CombinedParamsDesc` after the topology. 2: a params header and per-param FlatBuffers records | `squeezenet1.1.nb` (v2, opt `v2.9.1`) |
| P5 legacy naive buffer (`__model__.nb` + `param.nb` in a directory) | old Lite | non-FlatBuffers. Netron reports it as deprecated | `lite_naive_model_opt.nb` |

## Samples

Public samples (Netron `test/models.json`). Licences are unknown (user attachments; the PaddleOCR models are Apache-2.0 upstream, but this copy is unconfirmed). They are **not committed**: `tests/labs/paddle/fetch_public_samples.sh DIR` downloads them. They were never uploaded anywhere.

| File | sha256 (first 16) | Size | Kind / version | Source |
| --- | --- | --- | --- | --- |
| `inference.pdmodel` | a520f4dd4270fd23 | 834719 | P1, version 0 (empty) | `files/8748319/ch_ppocr_mobile_v2.0_det_infer.zip` |
| `inference.pdiparams` | 511d512db1dba99f | 2296317 | P2, 256 records | same zip |
| `inference.pdiparams.info` | de72f051b618e03d | 25128 | P3 p2, 256 keys | same zip |
| `paddle_example.pdmodel` / `.pdparams` / `.pdopt` | 27e7ff7e4772f969 / fc66c0d063c33fc1 / c3d343d108eb32b2 | 90512 / 2122205 / 363 | P1 2.2.0 / P3 p4 / P3 p4 | `files/8548969/paddle_example.zip` (`paddle.static.save`) |
| `emb.pdparams`, `adam.pdopt`, `critic.pdparams` | f4fdb0908b1c3af4 / - / - | 618 / 101 / 136250 | P3 p4 | `files/8882903`, `8882900`, `8748332` |
| `recognize_digits_multilayer_perceptron_model/{__model__, fc_*.{w,b}_0}` | - | 20074 + 6 files | P1 1.8.0 + 6 per-variable P2 | `files/4985730` |
| `recognize_digits_multilayer_perceptron_weights.tar` | - | 735259 | tar of 6 per-variable P2 | `files/5551009` |
| `tranformer_base/__model__` | - | 1514293 | P1 1.8.3, 2 blocks, a LoD-level-1 var | `files/5160568` |
| `with_dummy_tensor_type/__model__`, `without_tensor_type/__model__` | - | 5114 / 4892 | P1, version 0 | `files/3021210`, `3021211` |
| `if_net.json`, `empty_list.json`, `ir_model.json`, `for_net.json`, `while_net.json`, `model_pylayer.json` | deb96dbb262b5005 / 41d6e1fea620d056 / ... | 2.5-11.6 KB | P4 v1; `ir_model`/`model_pylayer` have `p` ops but no `.pdiparams` | `user-attachments/files/181051xx`, `18213718` |
| `squeezenet1.1.nb` | - | 5051638 | P5 meta_version 2, opt v2.9.1 | `files/7272515` |
| `lite_naive_model_opt.nb/{__model__.nb,param.nb}` | 2eea6c152c5011ff / 827ac0e177e1e94c | 4583 / 200084 | P5 legacy naive buffer | `files/7084134` |
| `ckpt_precompile_20.nb`, `det_monitor.nb` | - | 15150 / 470156 | **not Paddle**: magic `VPMN` (OpenVX NBG, see FORMAT-rknn) | `files/8932893`, `8886768` |
| `assign.pbtxt`, `fluid.pbtxt` | - | 432 / 2315 | P1 text (not examined in Phase B) | `files/5485296`, `user-attachments/19405445` |

Generated samples (committed, about 10 KB, made by us): `tests/labs/paddle/samples/`, produced by `tests/labs/paddle/gen/` (Paddle 3.2.0 CPU, numpy 2.4.1, Docker `python:3.11-slim` + `libgomp1`, run with `--network none`). Each has an `*.oracle.json`.

| File | Size | Kind | Produced by |
| --- | --- | --- | --- |
| `pir/tiny.json` + `pir/tiny.pdiparams` | 4675 + 336 | P4 v3 + P2 (8 records) | `paddle.jit.save(Linear-BN-ReLU-Linear)` |
| `legacy/tiny.pdmodel` + `legacy/tiny.pdiparams` | 5183 + 192 | P1 3002000 + P2 (4 records) | `FLAGS_enable_pir_api=0`, `paddle.static.save_inference_model` |
| `sd/tiny_p2.pdparams`, `sd/tiny_p4.pdparams`, `sd/tiny_default.pdparams`, `sd/tiny.pdopt` | 1097 / 796 / 796 / 47 | P3 | `paddle.save(state_dict, protocol=2/4/default)`, Adam state before any step |
| `bin/t_{float32,float16,bfloat16,int8,int64,bool,uint8,complex64}.bin` | 32-74 | P2, one record each | `paddle.save(t, use_binary_format=True)` |

## Schema and family

- Schema: **official**. P1/P2: `framework.proto` (proto2, Apache-2.0, header kept). It can be shipped as `data/proto/paddle_framework.proto` with a compiled `paddle_framework.pb`, like `onnx.pb` and `om.pb`. P5: Paddle-Lite `framework.fbs` + `param.fbs` (Apache-2.0 by repo licence), shippable as `data/fbs/paddle_lite/`. P4: no schema (key names in `schema.h`; structure from source and samples). P3: none needed.
- Netron reader: yes (`source/paddle.js`, `paddle-proto.js`, `paddle-schema.js`).
- Family (SKILL §4): "Protobuf graph (+ weights beside)" for P1+P2, with a companion-file group. P3 is a pickle dict of numpy arrays; P4 is a JSON program; P5 is FlatBuffers.
- Parsers to copy: `lazy/protobuf` (with schema options, like ONNX) for P1; `lazy/gguf` state structure (one record per state; avoid its §9 pitfalls) for P2; `lazy/pickle` for P3; `lazy/json` for P4; `lazy/flatbuffers` (tflite/mnn/rknn pattern) for P5; `lazy/darknet` `claim()` for the program+params group; `view/gguf.py` for regions and coverage.

## Identification

- **P1** (E3): no magic. Offset 0 is tag `0a` (`blocks`, LEN) with a varint length that fits the file. Inside the first block the first bytes are `08 <idx>` then `10 <parent_idx>` (block 0: `08 00 10 ff ff ff ff ff ff ff ff ff 01`, parent -1 as a 10-byte varint). Seen in all 7 P1 samples.
  - Distinguish from TensorFlow `GraphDef`, which also starts `0a`, but its first `NodeDef` starts `0a` (name) where Paddle has `08`. ONNX starts `08` (`ir_version`). Caffe and MindIR are protobuf too. Use the name together with the structure.
  - Names: `.pdmodel`, `__model__`, `model` (the last only with a `params`/`__params__` sibling).
- **P2** (E4): bytes 0-3 `u32 0`, 4-11 `u64 lod_level` (0 in every sample), then per level `u64 byte_size` + data, `u32 0`, `i32 desc_size` (4-11 in the samples), then a `TensorDesc` starting `08 <dtype>`.
  - The no-LoD head is 16 zero bytes followed by `desc_size`. This is Netron's test; it matches every P2 sample.
  - A cheap probe check: `lod_level <= 8`; `0 < desc_size <= 4096`; the desc decodes to a known `VarType.Type`; `numel * itemsize` fits the remaining size. For a single-record file (per-variable, `use_binary_format`) the record end equals the file size (E4).
  - No name requirement, but the content is weak (zeros). Use STRUCTURE only when the first record decodes fully and fits, and in addition either a second record header follows or the first record ends exactly at EOF.
- **P3** (E3): `80 02`/`80 04` PROTO, top-level dict. Discriminators: `numpy.core.multiarray`/`numpy._core.multiarray` `_reconstruct` globals, and the keys `StructuredToParameterName@@` (`.pdparams`, `.pdopt`) or `structured_name` (`.info`). `lazy/pickle` already matches all P3 samples (Rank.MAGIC). Paddle only needs a label.
- **P4** (E3): the JSON object's first key is `base_code` with `"magic":"pir"` within the first 64 bytes in every sample (compact and pretty-printed). `lazy/json` already matches all P4 samples.
- **P5** (E4 for v2):
  - bytes 0-1 `u16 meta_version` in {1,2}; bytes 2-17 the `opt_version` NUL-padded ASCII starting `v` (`v2.9.1`); bytes 18-25 `u64 topo_size`; a FlatBuffers root at 26 (`u32` root offset, small; no file identifier, bytes 30-33 zero).
  - **Reject `VPMN` at offset 0** (OpenVX NBG files also use `.nb`; 2 of the 3 public `.nb` samples are this).
  - The legacy naive buffer has no header: `u64 1, u64 8, "fc_0.w_0"` (E1), so it gets EXTENSION at most.
- Current pparse (2026-12-14 scan of all samples): `.pdparams`, `.pdopt`, `.info` → pickle (MAGIC); PIR `.json` → json (MAGIC); `.pdmodel`, `.pdiparams`, `__model__` and per-variable files → unmatched.
- Probe design: P1 STRUCTURE (name + block header); a bare `.pdmodel` gets EXTENSION. P2 STRUCTURE by content (any name); `.pdiparams`, `__params__` and `params` alone get EXTENSION. P3 and P4: label refinements of the existing matches. P5 v1/v2 STRUCTURE; legacy `.nb` EXTENSION.

## File map

Every byte is accounted for in each layout below (E4/E5 on the samples listed).

**P1 `.pdmodel`** (protobuf top level; `inference.pdmodel`, 834719 B):

| Offset | Length | Name | Encoding | Evidence |
| --- | --- | --- | --- | --- |
| 0 | 4 + 834094 | `blocks[0]` (BlockDesc) | tag `0a` + varint len | E5 |
| 834098 | 2 + 2 | `version` (Version) | tag `22` | E5 |
| 834102 | 3 + 614 | `op_version_map` (33 pairs) | tag `2a` | E5 |
| = 834719 | | end | | whole file decodes; re-serialises byte-identical |

The other samples: `paddle_example.pdmodel` has blocks[0] at 0 (4+88969), version at 88973, op_version_map at 88979 (75 pairs). `tranformer_base/__model__` has blocks at 0 (4+658964) and 658968 (4+853581), unknown field 3 (`op_compatible_map`) at 1512553 (3+1731), version at 1514287. `legacy/tiny.pdmodel` has blocks at 0 (3+3644), version at 3647, op_version_map at 3654 (76 pairs).

**P2 record** (repeat until the end of the range):

| Offset in record | Length | Name | Type | Evidence |
| --- | --- | --- | --- | --- |
| 0 | 4 | version (= 0) | u32 LE | E5 source, E4 samples |
| 4 | 8 | lod_level | u64 LE | E5 source; 0 in all samples |
| 12 | per level: 8 + byte_size | `u64 byte_size`, then `byte_size/8` offsets (`size_t`, 8 bytes on 64-bit writers) | u64 LE | E5 source only (no sample) |
| a | 4 | tensor_version (= 0) | u32 LE | E5, E4 |
| a+4 | 4 | desc_size | i32 LE | E5, E4 |
| a+8 | desc_size | `VarType.TensorDesc`: `data_type`=1 (enum varint), `dims`=2 (repeated int64, **unpacked**, -1 as 10-byte varint) | protobuf | E5 (re-serialises byte-identical) |
| a+8+desc_size | numel × itemsize | raw data, contiguous, little-endian | bytes | E4: 256 records of `inference.pdiparams` tile 2296317 B exactly; every generated stream tiles |

`inference.pdiparams`: record 0 at 0 (FP32 [24], data 24..120), record 1 at 120, last record (255) at 2142686 (FP32 [480,80,1,1], data 2142717..2296317 = EOF). With no LoD, the data starts `20 + desc_size` bytes after the record start.

**P3 pickle**: the whole file is one pickle; `STOP` is the last byte in all 11 P3 samples (E4 by the pickle VM). Array payloads are `BINBYTES`/`SHORT_BINBYTES` (protocol 4: 99.98% of `paddle_example.pdparams`) or `BINUNICODE` latin-1 text inside `_codecs.encode` (protocol 2).

**P4 PIR JSON**: one JSON value spanning the whole file.

**P5 meta_version 2** (`squeezenet1.1.nb`, 5051638 B, E4 + E5):

| Offset | Length | Name | Type | Evidence |
| --- | --- | --- | --- | --- |
| 0 | 2 | meta_version (= 2) | u16 LE | E3 |
| 2 | 16 | opt_version `v2.9.1` + NULs | char[16] | E3 |
| 18 | 8 | topo_size (= 102336) | u64 LE | E4 |
| 26 | topo_size | FlatBuffers `paddle.lite.fbs.proto.ProgramDesc` (1 block, 61 vars, 41 ops, version 2001003) | FlatBuffers, no file id | E5 (`flatc --json` decodes) |
| 102362 | 2 | params version (= 0) | u16 | E3 |
| 102364 | 2 | meta_size (= 0) | u16 | E3 |
| 102366 | 2 | header_size (= 6) | u16 | E3 |
| 102368 | 2 | param count (= 52) | u16 | E3 = number of records walked |
| 102370 | 4 | max_tensor_size (= 2048000) | u32 | E1 |
| 102374 | per param `4 + total_size` | `u32 total_size`, then `total_size` bytes = `u32 fb_offset` (= 4) + FlatBuffers `ParamDesc` (`total_size - 4` B) | | E4: 52 records end exactly at EOF; E5: each `ParamDesc` decodes |

The params header is written in two calls (`flatbuffers/io.cc` `ParamSerializer::WriteHeader` then `ForwardWrite`): `u16 version` (must be 0), `u16 meta_size` and `meta_size` reserved bytes, then `u16 header_size` and `header_size` bytes whose first 6 are `u16 count, u32 max_tensor_size`. A record is `u32 total_size, u32 fb_offset`, then `fb_offset - 4` skipped bytes, then `total_size - fb_offset` bytes of `ParamDesc` (`ParamDeserializer::ForwardRead`); the writer always uses `fb_offset = 4` (E5 source; E4 on squeezenet: all 52 records). pparse accepts any `fb_offset` in `[4, total_size - 8]` and maps the skipped bytes as part of the record.

**P5 meta_version 1** (source; `PADDLE_LITE_MODEL_VERSION1` set at `opt` time): after the topology, one FlatBuffers `CombinedParamsDesc` written with `buffer.size()` bytes and nothing after it (`model_parser.cc` 518-523). No field gives its length, so pparse finds it by walking the buffer's objects (`view/fbs.extents`): the end of the last object, rounded up to the 4-byte alignment the builder pads to when those bytes are zero (E3 on the generated `tiny_v1.nb`: the last object is a 5-byte string, then 3 zero bytes to EOF). A walk that runs past the available bytes is treated as a cut file (resumable); bytes after the buffer are an opaque region. There is no real sample.

## Structures

The authoritative structures are in the shipped schemas (`framework.proto`, `framework.fbs`, `param.fbs`). Notes beyond the schemas:

- `ProgramDesc`: `blocks`=1, `version`=4 (`Version.version` int64), `op_version_map`=5 (`OpVersionMap.pair[]` {`op_name`, `op_version.version` int32}). Field 3 is `op_compatible_map` in 1.8 files (`OpCompatibleMap.pair[]` {`op_name`, `compatible_info` {`version` string, `type` enum}}, `default_required_version` string). It is `reserved 2, 3` in 2.x+.
- `BlockDesc`: `idx`=1, `parent_idx`=2 (int32, -1 for block 0), `vars`=3, `ops`=4, `forward_block_idx`=5.
- `VarDesc`: `name`=1, `type`=2 (`VarType`), `persistable`=3, `need_check_feed`=4, `is_parameter`=5, `stop_gradient`=6, `attrs`=7. proto2 defaults apply when absent (`persistable=false`).
- `VarType`: `type`=1 (enum), `selected_rows`=2, `dense_tensor`=3 {`tensor`=1 TensorDesc, `legacy_lod_level`=2}, `tensor_array`=4, `reader`=5, `tuple`=7, `string`/`strings`/`vocab`/`sparse_coo`/`sparse_csr` = 8-12.
- `OpDesc`: `inputs`=1/`outputs`=2 (`Var` {`parameter` slot, `arguments` names}), `type`=3, `attrs`=4 (`Attr`: `name`, `type` AttrType, then one of `i` int32, `f` float, `s` string, `ints`, `floats`, `strings`, `b`, `bools`, `block_idx`, `l` int64, `blocks_idx`, `longs`, `float64s` (repeated double), `var_name`, `vars_name`, `float64` (double), `scalar`/`scalars`), `is_target`=5.
- AttrType counts seen in the samples: BOOLEAN, FLOAT, FLOATS, INT, INTS, LONGS, STRING, STRINGS. FLOAT64, FLOAT64S, SCALAR(S), BLOCK(S) and VAR(S) were not seen. The schema still requires the I64 (double) wire type and nested messages for them.
- P4 op object: `#` = `<dialect id>.<op name>` (0 builtin, 1 pd_op, 2 cf, 3 custom_op, 4 pd_dist) or `p` (parameter op); `I` operand list, `O` result list or object (`%` value id, `TT` type), `A` attributes, `OA` result attributes, `DA`/`QA` (on `p` ops), `regions` (nested control flow). Type `TT = {"#":"0.t_dtensor","D":[{"#":"0.t_f32"}, dims, layout "NCHW", lod [], offset 0]}`; `0.t_vec` for vectors.
- P4 parameter op `p`: `A = [is_distributed, is_parameter, need_clip, parameter_name]`, positional (E5 `ir_serialize.cc` 213-241; E3 samples). `O` is a single result object with the parameter's type.

## Tensors

- **Metadata**:
  - P1 graph variables: `VarDesc.type.dense_tensor.tensor` (dtype, dims; -1 = dynamic).
  - P2 records: `TensorDesc` per record (dtype, dims; never -1 in the samples).
  - P3: numpy dtype string and shape in the `_reconstruct`/`BUILD` sequence.
  - P4: `p` op `O.TT.D` = [dtype, dims, ...].
  - P5: FlatBuffers `ParamDesc` {`name`, `variable` {`lod`, `dim`, `data_type`, `data` [ubyte]}}.
- **Data**:
  - P2 inline after its desc, at `record_offset + 20 + desc_size` when lod_level is 0. In general it is at `record_offset + 12 + Σ(8 + byte_size_i) + 8 + desc_size`. The length is `numel × itemsize`, which equals the record extent (E4).
  - P3 inline in the pickle bytes op (exact offset = opcode position + opcode/length header; it can be deferred).
  - P5 inline in the `ParamDesc.data` vector.
  - P1 and P4 hold no data.
- **Name mapping (P2 has no names)**: the `.pdiparams` records are the program's persistable variables (block 0), excluding `FEED_MINIBATCH`/`FETCH_LIST`/`RAW`, **sorted by name** (Python `sorted`, i.e. code point order).
  - Evidence E3 + E5. Source: `static/io.py:449,1221`, `static/pir_io.py:409`.
  - `inference` pair: 256 names ↔ 256 records, 0 dtype/dims mismatches over 56 distinct shapes. Program order gives 248 mismatches.
  - Generated legacy pair: 4/4 match. Generated PIR pair: the 8 `p` op names sorted ↔ 8 records, 0 mismatches; program order mismatches.
  - Paddle Lite v2 also writes sorted names (52 sorted `ParamDesc.name`s = persistables minus `feed`/`fetch`).
  - Netron instead uses only persistables that are op inputs (`paddle.js` 148-168). This gave the same set on the samples, but it is not the writer's rule.
- **dtype mapping** (`VarType.Type` → registry name; enum values confirmed on bytes where marked ✓, by generated binary tensors whose length tiles):

| Paddle | value | registry | itemsize | bytes |
| --- | --- | --- | --- | --- |
| BOOL | 0 | BOOL | 1 | ✓ |
| INT16 | 1 | I16 | 2 | |
| INT32 | 2 | I32 | 4 | |
| INT64 | 3 | I64 | 8 | ✓ |
| FP16 | 4 | F16 | 2 | ✓ |
| FP32 | 5 | F32 | 4 | ✓ |
| FP64 | 6 | F64 | 8 | |
| SIZE_T | 19 | U64 | 8 | |
| UINT8 | 20 | U8 | 1 | ✓ |
| INT8 | 21 | I8 | 1 | ✓ |
| BF16 | 22 | BF16 | 2 | ✓ |
| COMPLEX64 | 23 | C64 | 8 | ✓ |
| COMPLEX128 | 24 | C128 | 16 | |
| FP8_E4M3FN | 32 | F8_E4M3 | 1 | |
| FP8_E5M2 | 33 | F8_E5M2 | 1 | |
| UINT16 | 36 | U16 | 2 | |
| UINT32 | 37 | U32 | 4 | |
| UINT64 | 38 | U64 | 8 | |


- Any other `VarType.Type` in a `TensorDesc` (e.g. `DENSE_TENSOR` 7) is not a dtype: keep the record's data opaque with `nbytes=None`. `lib/tensor.py` today knows I8-U64, F16 (numpy only), F32, F64 and BOOL. BF16, C64/C128 and FP8 names are missing (shared registry, `pparse-dtypes`).
- P4 dtype names: `0.t_f32`, `0.t_i32`, `0.t_i64`, ... (`t_<short>`).
- Quantisation: none in the file formats. Quantised models use INT8 tensors plus scale ops and attributes.
- Big parameters in P3 protocol 2/3: `UnpackBigParamInfor@@` {key: {`OriginShape`, `slices`: [`key@@.0`, ...]}} (source only, no sample).

## Graph

- P1: `blocks[i].ops[j]` with `type`, `inputs`/`outputs` (slot name → argument variable **names**), and typed `attrs`. Edges go by name. Names are not SSA: an output name can be rewritten (Netron renames repeats).
  - Program inputs and outputs are the `feed`/`fetch` ops with attr `col`, over `FEED_MINIBATCH`/`FETCH_LIST` vars.
  - Persistable vars are initialisers.
  - Sub-blocks: `Attr.block_idx`/`blocks_idx` (control-flow ops) and `BlockDesc.parent_idx`. `tranformer_base` has block 1 (parent 0, 341 ops) used by a `while` op.
  - Op counts: `inference` 167 ops / 13 types; `paddle_example` 53 / 19 (a training program: `*_grad`, `sgd`); `tiny` (legacy) 7 ops / 12 vars.
- P4: `program.regions[].blocks[].ops[]`; ops nest `regions` (`if`, `while`, `pylayer`). Edges are numeric value ids (`%`) in `I`/`O`. Parameters are `p` ops. `tiny.json` has 16 ops including 8 `p`.
- P5: FlatBuffers `ProgramDesc.blocks[].ops` (same shape as P1; `squeezenet1.1.nb`: 41 ops).
- Feeds the shared Graph view (`pparse-graph`): name edges for P1/P5, id edges for P4, subgraphs by block index (P1/P5) or containment (P4).

## Provenance metadata

- P1: `version.version` (encodes the Paddle version, see Versions), `op_version_map` (per-op versions), 1.8 `op_compatible_map.default_required_version`. Per op, the attrs `op_callstack` (Python source paths and lines of the exporting code), `op_namescope`, `op_device`, `with_quant_attr`.
- P3: `.pdiparams.info` {param name: {`structured_name`, `stop_gradient`, `trainable`}}; `StructuredToParameterName@@` in `.pdparams`/`.pdopt`.
- P4: `base_code.version`, `base_code.trainable`.
- P5: `opt_version` string; `ProgramDesc.version` (2001003 = Paddle 2.1.3 in the sample).

## Companion files and dependencies

- Pairs: `<stem>.pdmodel` or `<stem>.json` (PIR) + `<stem>.pdiparams` (+ `.pdiparams.info`); `__model__`/`model` + `__params__`/`params`; `__model__` + per-variable files (role = variable name); `.pdparams` + `.pdopt` (+ `.pdmodel`).
- A missing `.pdiparams` leaves the program parse unaffected. A missing program leaves the `.pdiparams` records unnamed (`#i`).
- Containers: zip, tar and gzip already exist in pparse. A tar of per-variable files needs no new container.
- No new `pparse-cont:` task is needed. VPMN `.nb` files belong to FORMAT-rknn (OpenVX NBG).

## Schemas

Shipped for P1/P2/P4 (P5 `.fbs` is still to do under yannt-l10.1):

- `data/proto/paddle/framework.proto`: Paddle v3.4.0 `framework.proto`, byte-identical to upstream (Apache-2.0 header kept).
- `data/proto/paddle/op_compatible_map.patch`: a local addition that restores `optional OpCompatibleMap op_compatible_map = 3;` and the `OpCompatibleMap`/`CompatibleInfo` messages from v1.8.5, and changes `reserved 2, 3;` to `reserved 2;`. With it, field 3 of 1.8 files decodes instead of becoming an unknown field.
- `data/proto/paddle_framework.pb`: built by `data/proto/build-paddle.sh` (copy the upstream file, apply the patch, `protoc --include_imports --descriptor_set_out=...`).
- `data/fbs/paddle_lite/{framework,param}.fbs`: Paddle-Lite develop `8c07d68f8508` `lite/model_parser/flatbuffers/`, unchanged (the files carry no header; the repository is Apache-2.0, `LICENSE.txt` beside them). `build.sh` renders `framework.json` (root `ProgramDesc`) and, because `param.fbs` declares two root types, one copy per root: `ParamDesc.json` and `CombinedParamsDesc.json`.
- The generic protobuf parser gained signed/zigzag varints, fixed-width and packed fields, enum names and surrogateescape strings for this schema; `PbImport` indexes enums.

## Inferences

| Claim | Evidence | Level | Counter-evidence checked |
| --- | --- | --- | --- |
| P1 files are `ProgramDesc` and contain nothing else | 7 samples decode with the v3.4.0 descriptor; 5 re-serialise byte-identical. The other 2 (Paddle 1.8) differ only by moving unknown field 3 | E5 | 1.8 field 3 is `op_compatible_map` (v1.8.5 schema) |
| `ProgramDesc.version` = major·1e6 + minor·1e3 + patch | known producer 3.2.0 → 3002000; 1.8-era → 1008000/1008003; paddle 2.2 file → 2002000 | E3 | 2.0-era exports write 0 or an empty message |
| P2 layout and tiling | `inference.pdiparams` 256 records end at EOF; 6 per-variable files, 6 tar members and 12 generated streams each tile exactly | E4 | LoD never non-zero in the samples |
| P2 dtype enum values | 8 dtypes generated: values 0,3,4,5,20,21,22,23, and length = numel × itemsize | E3 | |
| P2 record names = sorted persistables | 3 pairs (256, 4, 8 records), 0 mismatches. Program order mismatches (248/256) | E3 (+E5 source) | `.info` key order is neither (layer order); not used for mapping |
| `.pdparams` ∪ `.pdopt` keys = program persistables (`paddle.static.save`) | `paddle_example`: 6 + 4 = 10 persistables | E3 | |
| P3 tiles; array data in bytes opcodes | STOP is the last byte in all 11 pickles | E4 | protocol 2 uses `_codecs.encode` text, not bytes |
| P4 parameter op attr order | writer source + samples (`[0,1,1,"linear_0.b_0"]`) | E5/E3 | |
| P5 v2 layout | 52 param records tile to EOF; count field = 52; `flatc` decodes topology and every `ParamDesc`; data lengths consistent; names sorted | E4/E5 | |
| `VPMN` `.nb` is not Paddle | magic; FORMAT-rknn documents OpenVX NBG | E3 | |
| Legacy naive buffer (`param.nb`) starts `u64 1, u64 8, "fc_0.w_0"` | head only | E1 | not decoded |

## Open questions / next session

- Phase B is done for P1, P2, P3, P4 and P5 v2. Last tried: oracle walks on 24 public + 16 generated samples. Everything in Inferences holds.
- P2 with `lod_level > 0`: generate a 2.6 sample with a LoD tensor saved via `save_combine` to confirm the 8-byte offsets. Until then the parser reads `byte_size` and keeps the offsets as an opaque range when `byte_size % 8 != 0`.
- `SELECTED_ROWS`/`STRINGS`/`VOCAB` variables in `save_combine` streams: different payloads. They are not in the samples, so the parser should stop with an "unsupported record" error that keeps the earlier records.
- Done 2026-12-23 (yannt-l10.1): P5 meta_version 1 and 2 parsed (`lazy/paddle_lite`, view `PaddleLite`: header, records, tensors with data on demand, program graph through `PaddleProgram.graph`, metadata, regions, coverage). squeezenet1.1.nb: 52 FP32 params, 41 ops, coverage 100%, 0 unresolved names; the 52 persistables of the program equal the records in order, dtype and shape.
- P5 meta_version 1: only a generated sample (`PADDLE_LITE_MODEL_VERSION1=1 opt ...` would make a real one; no Lite toolchain here). The legacy naive buffer is undecoded (needs Paddle-Lite `naive_buffer/` sources): a `.nb` name gives Rank.EXTENSION and one opaque region; without the name it is refused.
- Lite `VarType_.Type` has no BF16/complex/FP8 values (framework.fbs stops at INT8 = 21); `SIZE_T` is read as U64.
- `.pbtxt` text ProgramDesc (`assign.pbtxt`, `fluid.pbtxt`): check with `lazy/protobuf_text` and the shipped schema.
- Pickle protocol 5 out-of-band buffers: not produced by `paddle.save` 3.2.0 (default 4); there is no sample.
- `UnpackBigParamInfor@@` (> 4 GiB params with protocol 2/3): source only.
- `.pdstates`, `.meta`, `.paddle` extensions: still not understood.

## Implementation notes (yannt-l10)

- Mapping of `.pdiparams` records to names is derived in the view (`PaddleModel.mapping()`) from finished records; states: `verified`, `partial`, `unverified` (first dtype/dims/count disagreement, only the verified prefix named), `unnamed`. Nothing is stored in the parser.
- Per-variable layouts are paired by file name (looked up from the program's persistable names; names with path separators are skipped). A missing file reports `missing`/`partial`.
- Pickle `bytes` payloads over 64 KiB are deferred (not loaded); protocol-2 array data (`_codecs.encode` latin-1 text) is held in memory. Numpy arrays are decoded statically; nothing is executed.
- Open: no sample of LoD > 0 records; SELECTED_ROWS/STRINGS/VOCAB records stop the stream with an unsupported error that keeps earlier records.
- Tests: `test_paddle_tensors_parser.py`, `test_paddle_state_dict.py`, `test_paddle_parser.py`, `test_protobuf_scalars.py` (all synthetic or lab samples; the public samples are not needed).

## Test vectors

| Sample | Key facts | Records / tensors | Ops | Coverage target |
| --- | --- | --- | --- | --- |
| `labs/paddle/samples/legacy/tiny.pdmodel` + `.pdiparams` | version 3002000; blocks[0] at 0 (3+3644); records at 0, 36, 110, 142 (data at 24, 62, 134, 168) | 4 records, sorted names `fc_0.b_0, fc_0.w_0, fc_1.b_0, fc_1.w_0` | 7 ops, 12 vars, 76 op_version pairs | 100% both files |
| `labs/paddle/samples/pir/tiny.json` + `.pdiparams` | base_code.version 3 | 8 records at 0, 36, 72, 108, 144, 180, 254, 286 (data at +24/+26) | 16 ops, 8 `p` | 100% |
| `labs/paddle/samples/bin/t_*.bin` | one record each; dtype enums 0/3/4/5/20/21/22/23 | 1 | - | 100% |
| `labs/paddle/samples/sd/tiny_p{2,4}.pdparams` | protocol 2 / 4, `numpy._core.multiarray` | 7 arrays (fc1.weight ... fc2.bias) | - | 100% (pickle) |
| `inference.pdmodel` (public) | blocks[0] 0..834098, version 834098, op_version_map 834102..EOF | 256 persistable dense tensors | 167 ops, 13 types, 522 vars | 100% |
| `inference.pdiparams` (public) | record 0 FP32 [24] data 24..120; record 255 at 2142686, data ..EOF | 256 | - | 100% |
| `squeezenet1.1.nb` (public, sha256 80cc4894e9ba..., 5,051,638 B; `PPARSE_PADDLE_SAMPLES=DIR` runs `test_squeezenet`) | meta 2, `v2.9.1`, topo 26..102362, params header 102362 (12 B), 52 records to EOF; first data at 102458 (256 B) | 52 named FP32 params, sorted | 41 ops, program 2.1.3 | 100% (measured: 109,654 structure + 4,941,984 data) |
| `tests/data/paddle_lite/tiny_v2.nb` (generated by `tests/labs/paddle_lite/generate.sh`, sha256 9e0d01d9...) | meta 2, `v2.99.0`, topo 1472, records at 1510/1622/1770 with fb_offset 4/8/12 | fc.b F32 [2], fc.w F32 [4,2], q.scale I8 [3] | feed, fc, fetch | 100% |
| `tests/data/paddle_lite/tiny_v1.nb` (sha256 daaddf2a...) | meta 1, CombinedParamsDesc 1498..1810 (walked extent 1807 + 3 pad) | same 3 params | same | 100% |
| `lite_naive_model_opt.nb/{__model__,param}.nb` (public) | legacy naive buffer | - | - | 0% (one opaque region) |
| `ckpt_precompile_20.nb` (public, VPMN) | OpenVX NBG | not claimed by paddle_lite | - | - |
