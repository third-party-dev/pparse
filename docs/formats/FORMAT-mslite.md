# FORMAT: mslite

Status: complete (layout; packed weights stay opaque)   Updated: 2026-12-22
(one public MSL0 model tiled byte for byte; MSL1, MSL2 and external weights checked on flatc-written files and official source)
Blocked: none for plain files (an optional AES-GCM encrypted wrapper and a model-obfuscation mode exist, see Companion files)
Producer(s): MindSpore Lite `converter_lite` (`--saveType MINDIR_LITE`, the default; `--outputFile x` gives `x.ms`), MindSpore Lite on-device training export        Extensions: `.ms`, `.msw` (weights; Netron also registers `.bin`)        Beads: yannt-9vm

Resolution: "MSLite" (`ident/extensions.py:469-482`) is the **MindSpore Lite model**,
a FlatBuffers file whose root table is `mindspore.schema.MetaGraph`, written by the
MindSpore Lite converter for on-device inference. It is **not** MindIR: MindIR
(`.mindir`) is a protobuf format (`mind_ir.proto`) with its own Netron reader
(`source/mindir.js`, registered at `view.js:7314`) and is the usual converter *input*
for `--fmk MINDIR`; it is a separate format and should get its own FORMAT doc.
The `notes` entry in `ident/extensions.py:480` ("`.ms` / `.mindir`") conflates the two;
the `.bin` extension comes from Netron's registration (`view.js:7313`), no source read
says the converter writes `.bin`. `ident/extensions.py` has no `mindir` entry and the
`om` entry (l.565) is a different, Huawei Ascend format.

Priority note: Phase A: status=identified schema=official netron=yes samples=public blockers=none family=FlatBuffers effort=S

## Sources
| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| https://raw.githubusercontent.com/mindspore-ai/mindspore/master/mindspore/lite/schema/model.fbs (accessed 2026-12-04; 2808 bytes, sha256 43c613dd...b483f; byte-identical to the `v2.3.0` tag copy) | official | `namespace mindspore.schema` (l.19), `file_identifier "MSL2"` (l.22), `file_extension "ms"` (l.24), `QuantParam` (l.26), `WeightQuantCompressType` (l.41), `ExternalData` (l.51), `Tensor` (l.58), `QuantType` (l.76), `Primitive` (l.86), `CNode` (l.90), `SubGraph` (l.100), `MetaGraph` (l.108), `root_type MetaGraph` (l.122) | Apache-2.0 header (l.1-15). Includes `ops.fbs`. Line numbers from the local raw copy |
| https://raw.githubusercontent.com/mindspore-ai/mindspore/master/mindspore/lite/schema/ops.fbs (19497 bytes, sha256 cf6060ed...b5e56d) and `ops_types.fbs` (2461 bytes, sha256 7ca52b7c...2600) | official | `union PrimitiveType` (l.20, 221 member tables by `grep -c`), per-op attribute tables, enums (`Format`, `ActivationType`, `PadMode`, ...), `Vec`, `Vec2D`, `Attribute` | Apache-2.0 headers. `gpu_cache.fbs` (959 bytes, same dir) is a separate GPU-cache schema, not read |
| https://raw.githubusercontent.com/mindspore-ai/mindspore/{v0.7.0-beta,v1.0.0,v1.1.0,v1.2.0,v1.3.0,v1.4.0,v1.5.0,v2.0.0,v2.3.0}/mindspore/lite/schema/model.fbs (all HTTP 200, 2026-12-04) | official | identifier history: no `file_identifier` in v0.7.0-beta and v1.0.0, `MSL1` in v1.1.0 (l.22), `MSL2` from v1.2.0 on; v1.0.0 `MetaGraph` has 8 fields (l.230-239 of that copy), no `subGraph`/`obfuscate` | tag-by-tag only checked for the `file_identifier` line and the v1.0.0/v1.1.0 `MetaGraph` |
| https://raw.githubusercontent.com/mindspore-ai/mindspore/master/mindspore/lite/src/litert/lite_model.cc and `include/model.h`, `src/litert/lite_model.h` (accessed 2026-12-04) | official | runtime loader: `flatbuffers::Verifier` + `schema::VerifyMetaGraphBuffer` (l.134-141, 474-475), buffer size limit 2 GiB (`kMaxModelBufferSize`, l.39, l.447), node/subgraph index checks (`NodeVerify`, l.145-), partial/tensor-list node handling (l.179, l.200), obfuscation hook under `ENABLE_MODEL_OBF` (l.399-412), version warning when model is newer than runtime (l.427-431) | |
| https://raw.githubusercontent.com/mindspore-ai/mindspore/master/mindspore/lite/src/common/decrypt.cc (2026-12-04) | official | encrypted-model wrapper parse: `iv_len, iv, cipher_len, cipher_data` as int32 + bytes (`ParseEncryptData`, l.65-100 of the local copy), AES with GCM mode and 16/24/32-byte keys (`GetEvpCipherCtx`), `MAGIC_NUM 0x7F3A5ED8` constant (l.48, use not found in this file) | requires OpenSSL build flag |
| https://raw.githubusercontent.com/mindspore-ai/mindspore/master/mindspore/core/mindapi/base/type_id.h (sha256 7648a564...53ef) | official | `enum TypeId`, the integer `Tensor.dataType` values; comment "New types should placed at the end of enum, in order to keep fit with the type of existing model on the lite side" | values derived by counting enumerators (see Tensors) |
| https://www.mindspore.cn/lite/docs/en/master/converter/converter_tool.html (accessed 2026-12-04) | official | `converter_lite` flags: `--fmk` MINDIR/CAFFE/TFLITE/TF/ONNX/PYTORCH/MSLITE, `--saveType MINDIR\|MINDIR_LITE` (default `MINDIR_LITE`, device side runs only MINDIR_LITE models), `--fp16`, `--outputFile` ("`.ms` suffix can be automatically generated"); ".ms ... supports the conversion tool and the higher version of the Runtime"; MindIR from MindSpore <= 1.1.1 needs a matching-version converter | page fetch is a summary; page says nothing on encryption flags |
| https://gitcode.com/openharmony/third_party_mindspore/blob/OpenHarmony-3.2-Release/mindspore/lite/schema/model.fbs (search hit, not fetched) | official mirror | MSL2 schema in OpenHarmony 3.2 | corroboration only |
| Netron `source/mslite.js`, `source/mslite-schema.js` (generated from the official `.fbs`, 4607 lines), `source/mslite-metadata.json` (3182 lines) (local checkout dd82f5d, accessed 2026-12-04) | RE (third-party reader) | detection and open (`mslite.js:6-43`), graph/tensor construction (l.46-180), quant params to scale/zero-point (l.182-201), string tensors (l.203-235), `TypeId` table (l.237-289). Registered `['.ms', '.bin']` with signatures `/^....MSL0/, /^....MSL1/, /^....MSL2/` at `view.js:7313` | Netron license MIT (Lutz Roeder). Netron opens only `MSL2` and rejects `MSL0`/`MSL1` as deprecated (`mslite.js:21-26`) |
| https://download.mindspore.cn/model_zoo/official/lite/mobilenetv2_openimage_lite/mobilenetv2.ms (HTTP Range read of bytes 0-4095 and the last 4096 on 2026-12-04) | sample | see Samples and Inferences | |

Netron reader: yes (`source/mslite.js`, `source/mslite-schema.js`, `source/mslite-metadata.json`).

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| "MSL0": FlatBuffers with **no file identifier** (bytes 4..7 are the vtable, not an identifier) | MindSpore Lite up to v1.0.0 (schema of v0.7.0-beta and v1.0.0 has no `file_identifier`) | v1.0.0 `MetaGraph` ends at `allTensors` (8 fields) | remote mobilenetv2.ms (1.0.0), see Samples |
| `MSL1` | v1.1.0 schema (`file_identifier "MSL1"`, l.22 of that copy) | adds the identifier (the schema comment says "This corresponds to the version") | none |
| `MSL2` | v1.2.0 through v2.3.0 / master (identical `model.fbs` in v2.0.0 and v2.3.0 and master; v1.2.0 to v1.4.0 and v1.5.0 copies differ in size, so the table fields were extended inside MSL2, content not diffed) | `MetaGraph.subGraph`, `obfuscate`/`obfMetaData`, `Tensor.externalData`, `weightQuantCompressType`, `QuantType` extensions arrived at some point inside MSL2 (not diffed) | none |

The `MetaGraph.version` string (for example `"MindSpore Lite 1.0.0"`, see Inferences) is
the producer version; Netron extracts a trailing `d.d.d` from it for the display name
(`mslite.js:51-52`). The runtime compares it with its own version and only warns
(`lite_model.cc:427-431`). 

**One schema does not read all versions** (checked 2026-12-22 on the tagged schemas; corrects the earlier note). The
`PrimitiveType` union has different members and numbers in MSL0/MSL1 and MSL2, so pparse ships three schemas and
picks by identifier. MSL1 extends MSL0 in place. Inside MSL2 the union grew at the end, but these tags were reused:

| Tag | Old meaning (releases) | Meaning since |
| --- | --- | --- |
| 32 | ControlDepend (1.2-1.4) | Attention |
| 89 | MatMul (1.2-1.5) | MatMulFusion (same leading fields) |
| 94 | Merge (1.2-1.5) | SwitchLayer (both without fields) |
| 167 / 171 | While / If (1.2-1.4) | LSTMGrad / ScatterNdUpdate |
| 201 | Attention (1.3-1.4) | AllGather |
| 202 / 203 | LSTMGrad / ScatterNdUpdate (1.4) | ReduceScatter / DynamicQuant |

The release in `MetaGraph.version` therefore decides the operator name (E5, union text of tags v1.2.0 to v2.3.0).

## Samples
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| none local (`find tests -iname "*.ms"` empty; no `.mindir` either) | | | | | | |
| remote `mobilenetv2.ms` (`.../lite/mobilenetv2_openimage_lite/`) | not computed (only first/last 4 KiB read; head `1dcf23ea...c7bc`, tail `f4598302...f7b9`) | 11,572,456 (Content-Length, Last-Modified 2020-10-13, ETag `5f856bb0-b094e8`) | MSL0, "MindSpore Lite 1.0.0" | download.mindspore.cn MindSpore model zoo | not stated on the download path | MindSpore Lite converter 1.0.0 from a MindSpore MobileNetV2 (op names like `features-SequentialCell/0-ConvBNReLU/...-op0` suggest MindIR input) |
| remote `mobilenetv2.ms` (`.../lite/quick_start/`) | not read | 13,988,384 | unknown | same site, used by the r1.2 `quick_start_cpp` demo (per search summary) | not stated | not read |

- Both public samples are over the 5 MB brief limit, so only HTTP Range reads were made; no sample was stored.
- Generate small MSL2 ones: build/install `mindspore_lite` (PyPI wheel `mindspore-lite`, version not checked) and run `converter_lite --fmk=ONNX --modelFile=tiny.onnx --outputFile=tiny` on a one-op ONNX or TFLite model; or write JSON for `MetaGraph` and use `flatc -b model.fbs` (schema is Apache-2.0).

## Schema and family
- Schema: official, FlatBuffers `.fbs` (`model.fbs` + `ops.fbs` + `ops_types.fbs`), Apache-2.0 headers (Huawei, 2019-2021), shippable under `src/thirdparty/pparse/data/fbs/mslite/` with headers kept and a pinned tag (v2.3.0 equals master as of 2026-12-04). Render `schema.json` with the same `flatc` + `reflection.fbs` recipe as the existing schemas (`data/fbs/README.md`). GitHub metadata: repo license Apache-2.0, last push 2026-10-28.
- Netron reader: yes (`source/mslite.js`).
- Family (§4 catalog): FlatBuffers. Parser to copy: `lazy/flatbuffers` (TFLite, MNN, RKNN schemas; `data/fbs/*/schema.json`). Existing probe: `lazy/flatbuffers/__init__.py:219-238` matches `TFL3` at `head[4:8]` and `.mnn` by name; an MSL2 case is a new `head[4:8] == b"MSL2"` branch. `PrimitiveType` is a union of ~221 tables: `lazy/flatbuffers/state.py:186-201,246` has union handling ("union of ... is not supported yet" error at l.201 for the non-object case), to be tested with this schema first.
- docs/notes/ in PKG were not read for this format (no pparse parser exists).

## Identification
- Magic / signature (E3 on one MSL0 sample, MSL2 from sources only): FlatBuffers root `uint32` offset at 0; **MSL2/MSL1: ASCII `MSL2`/`MSL1` at offset 4** (`model.fbs` l.22, Netron `view.js:7313` regex `/^....MSL2/`). MSL0: no identifier, bytes 4.. are the vtable (verified: `head[4:8]` = `14 00 18 00` is vsize 20, tsize 24).
- Cheap structural checks (<=4 KiB head, optional tail): root offset r = u32 at 0; r+4 <= file size; `soffset = i32 at r`, vtable at `r - soffset` has vsize >= 4 and even, tsize >= 4; slot offsets < tsize. For MSL0, `head[4:8]` parsed as a vtable header (vsize 4..~64, even, tsize >= 4). A file-end check: version string `MindSpore Lite x.y.z` is built first so it sits near the end of the file (seen at the end of the MSL0 sample).
- Distinguish from: TFLite `TFL3` and Circle `CIR0` (same root layout, different identifier at 4), MNN/RKNN (flatbuffers by extension), `.bin`-named formats (ncnn `.bin`, others: Netron lists `.bin` for mslite, `view.js:7313`), MindIR `.mindir` (protobuf; first tag byte, no root offset), `.om` (Huawei Ascend container, own magic).
- Probe design: Rank.STRUCTURE for `MSL2`/`MSL1` at 4 with plausible root; for MSL0 (no identifier) only extension `.ms` plus vtable plausibility, so a lower rank (EXTENSION + structure weak signals: root offset small, vtable at 4, `MindSpore Lite` ASCII near the end). Weak signals: `.ms` extension, `MindSpore Lite` string in tail.

## File map
Not covered in breadth pass beyond sources. Source-stated (unconfirmed) general shape: a single FlatBuffers buffer with root `MetaGraph`; tensor payloads are inline `[ubyte]` vectors (`Tensor.data`, `model.fbs` l.67) or, in newer files, referenced via `Tensor.externalData` (`ExternalData{checkSum, location, offset:int64, length:int64=-1}`, l.51-56), with `location` presumably a companion file name (unconfirmed). Observed on the MSL0 sample: root offset 24, vtable at 4 (len 20), root table at 24, `allTensors` vector starting at 48 within the first 4 KiB, `nodes` vector near 11,545,284, inputIndex/outputIndex and the version string in the last 100 bytes (E3 for these offsets, see Inferences).

## Structures
Source-stated (`model.fbs`, mirrored by Netron `mslite-schema.js:4380-4605`; unconfirmed on bytes except the MSL0 slot list):

| Table | Fields (vtable id order) |
| --- | --- |
| `MetaGraph` (root; `mslite-schema.js:4562`) | 0 name:string, 1 version:string, 2 fmkType:int (comment "0:tf,1:caffe"), 3 inputIndex:[uint], 4 outputIndex:[uint], 5 mempoolSize:uint, 6 nodes:[CNode], 7 allTensors:[Tensor], 8 subGraph:[SubGraph], 9 obfuscate:bool=false, 10 obfMetaData:[ubyte] |
| `CNode` (l.90) | name, nodeType:int (deprecated), primitive:Primitive (table with one `PrimitiveType` union), inputIndex:[uint], outputIndex:[uint], quantType:QuantType, deviceType:int=-1 (1 CPU, 2 GPU, 3 NPU, -1 unknown, comment l.97) |
| `Tensor` (l.58) | nodeType:int, dataType:int, dims:[int], format:Format(int enum), refCount:int, offset:int, data:[ubyte], quantParams:[QuantParam], quantClusters:[float], name, enableHuffmanCode:bool, weightQuantCompressType, externalData:[ExternalData] |
| `QuantParam` (l.26) | scale:double=1, zeroPoint:int, min, max:double, narrowRange:bool=true, numBits:int=8, inited:bool, varCorr, meanCorr:float, dstDtype:int=32, roundType:int=1, multiplier:int=1 |
| `SubGraph` (l.100) | name, inputIndices, outputIndices, nodeIndices, tensorIndices (all [uint]) |

Netron slot numbers (field byte offset in vtable = 4 + 2*id, e.g. `MetaGraph` name at 4, version 6, ..., `allTensors` 18, `subGraph` 20, `obfuscate` 22, `obfMetaData` 24: `mslite-schema.js:4578-4588`) agree with the order above. The v1.0.0 sample's vtable has 8 slots (ids 0-7), matching the v1.0.0 `MetaGraph`.

## Tensors
- Metadata: `MetaGraph.allTensors` (one flat list for weights, inputs, outputs, `model.fbs` l.116); each has `name`, `dataType`, `dims`, `format`, `quantParams`.
- Data: inline `Tensor.data` bytes, or `externalData` (location/offset/length, companion file; semantics unconfirmed) for newer producers. `Tensor.offset` (int, l.66) is unexplained in sources read: open question. Netron treats a tensor as an initializer iff `data` is non-empty (`mslite.js:76`) and does not read `externalData`. No alignment rule found: FlatBuffers vectors are only 4-aligned in general (unconfirmed for `[ubyte]`).
- `dataType` is mindspore `TypeId` (int). From counting enumerators in `type_id.h` (matches Netron `mslite.js:237-289` for 12 string, 30 bool, 32-35 int8..int64, 37-40 uint8..uint64, 42-45 float16/float32/float64/bfloat16, 48-49 complex64/128, 50 int4): 0 unknown, 11 number, 12 string, 17 tensor-type, 30 bool, 31 int, 32 int8, 33 int16, 34 int32, 35 int64, 36 uint, 37 uint8, 38 uint16, 39 uint32, 40 uint64, 41 float, 42 float16, 43 float32, 44 float64, 45 bfloat16, 46 double, 47 complex, 48 complex64, 49 complex128, 50 int4, 51 GLUInt (not in Netron). Netron names 19 "sparsetensortype" where the header has `kObjectTypeCOOTensorType` (header wins; Netron table is stale, minor). Registry mapping (decision-2): F32=43, F16=42, BF16=45, F64=44, I8=32, I16=33, I32=34, I64=35, U8=37, U16=38, U32=39, U64=40, BOOL=30, I4=50, C64=48, C128=49, STRING=12 (byte layout below).
- String tensors (Netron `mslite.js:213-230`, unconfirmed): `int32 count`, `count` int32 start offsets, then UTF-8 text, each string ends where the next starts, the last at the end of the data.
- Quantization: per-tensor `quantParams` entries (one per channel when per-channel; Netron emits scale/zeroPoint lists, `mslite.js:188-199`); `numBits`, `dstDtype`, `narrowRange`; `Tensor.weightQuantCompressType` enum NONE, INDEXING, SPARSE, FSE, BITPACKING, FSE_INT, FSE_INFER (`model.fbs` l.41-49) plus `enableHuffmanCode` and `quantClusters`: packed/compressed weight payloads whose byte layout is not documented in the schema (open question).
- Layout enum `Format` (`ops_types.fbs` l.40-60): NCHW, NHWC, NHWC4, ..., NC4HW4, NCDHW, NWC, NCW, NC8HW8.

## Graph
- Node: `CNode` with op type given by the `primitive.value` union member (221 table types, `ops.fbs` l.20); attributes are that table's fields. Netron derives the op name from the union table class name (`mslite.js:116-119`) and uses `mslite-metadata.json` for input/output names and attribute enums.
- Edges: by index into `allTensors` (`inputIndex`, `outputIndex`, `uint` vectors). Graph inputs/outputs: `MetaGraph.inputIndex/outputIndex`.
- Subgraphs: optional `MetaGraph.subGraph` list; each has its own input/output indices plus `nodeIndices` into `MetaGraph.nodes` and `tensorIndices` (Netron `mslite.js:91-104`). If absent (older files), the whole `MetaGraph` is one graph (`mslite.js:79-90`). Control flow in the runtime: `Partial` and tensor-list nodes are special-cased (`lite_model.cc:179,200`); `NodeVerify` checks that every index is in range (`lite_model.cc:145-`).
- Netron does not follow the device assignment (`deviceType`) or `quantType` per node.

## Provenance metadata
`MetaGraph.version` (producer, e.g. `MindSpore Lite 1.0.0`), `MetaGraph.name`, `fmkType` (source framework, comment lists only tf and caffe), `CNode.name` (original node names; the sample shows MindSpore cell paths), `Tensor.name`. `MetaGraph.mempoolSize` is a runtime memory-pool hint.

## Companion files and dependencies
- Weights may live in a companion file via `Tensor.externalData[].location` (Netron ignores it; `LiteModel` keeps a `model_path_` and a per-tensor external-data wrapper, `lite_model.h` l.341-346): how the path resolves and whether the checksum is verified is unconfirmed.
- Encryption: the runtime can decrypt a model buffer before loading when built with OpenSSL: the wrapper is `int32 iv_len, iv, int32 cipher_len, ciphertext` with AES-GCM (key length 16/24/32) (`decrypt.cc`). Key is supplied by the application, so such a file is `encrypted` (opaque) for pparse; the on-disk header (if any beyond this wrapper, and the use of `0x7F3A5ED8`) is not established. The converter flags that create it were not found in the docs page read.
- Obfuscation: `MetaGraph.obfuscate` + `obfMetaData` (`model.fbs` l.118-119) with a runtime hook `ENABLE_MODEL_OBF` (`lite_model.cc:399-412`): node/primitive data can be hidden and restored by a deobfuscator; format of `obfMetaData` unknown. Treat `obfuscate == true` files as partially opaque.
- Relation to MindIR: separate format (protobuf `mindspore/core/proto/mind_ir.proto`, 6625 bytes, HTTP 200 on 2026-12-04). `converter_lite --saveType MINDIR` writes MindIR, `MINDIR_LITE` (default) writes the `.ms` FlatBuffers; the runtime `ModelType_MindIR` / `kMindIR_Lite` enums (`model.h:30`, `lite_model.h:348`) name this split. Do not duplicate: create a separate FORMAT-mindir.
- Containers: none needed (plain FlatBuffers; `lazy/flatbuffers` exists). No `pparse-cont:` task created or updated.

## Schemas
Not shipped in this pass. Proposed: `data/fbs/mslite/{model,ops,ops_types}.fbs` from tag v2.3.0 (identical to master on 2026-12-04), plus a rendered `schema.json`; a second, older schema (v1.0.0 with no identifier) is probably unnecessary because FlatBuffers readers tolerate missing trailing fields.

## External weights and encryption (official source, v2.3.0)

- `.msw` (`tools/common/meta_graph_serializer.cc`): u32 `0x12345678`, zero up to 4096, then tensor bytes back to back
  without alignment. `ExternalData.location` is `<model>.msw`, `offset` is absolute in that file (first 4096).
  `checkSum` is `std::hash<char>` of the first byte only, so it proves nothing. Tensors of type 17 (control flow) stay inline.
- Encrypted model (`src/common/decrypt.cc`, buffer path): repeated chunks of u32 `0x7F3A5ED8`, 16-byte GCM tag, i32 block
  size, block. A block is i32 iv length, iv, i32 cipher length, cipher (AES-128-GCM). The two lengths must fill the
  block exactly (E4). The key is supplied by the application: the cipher text is an `encrypted` region.

## Implementation

`lazy/mslite` (kind detection, schema choice, encrypted chunks, `.msw`, claim `<stem>.ms` + `<stem>.msw`), `view/mslite.py`
(`Mslite(weights=None)`), `pparse mslite view PATH`. `location` is reported and never opened as a path: only the file beside
the model is used. Schemas in `data/fbs/mslite` (`build.sh`). Lab: `tests/labs/mslite`.

## Inferences
| Claim | Evidence | Counter-evidence checked |
| --- | --- | --- |
| The remote `mobilenetv2.ms` (11,572,456 bytes) is a FlatBuffers file with a root `MetaGraph` of the v1.0.0 schema and **no file identifier (MSL0)**. | E3: root offset u32 at 0 = 24; `i32` at 24 = 20, so the vtable is at 4 (`14 00 18 00` = vsize 20, tsize 24); vtable has 8 slots (id 0-7), the v1.0.0 `MetaGraph` has 8 fields; slot list `[0, 4, 0, 8, 12, 0, 16, 20]` = name absent, version, fmkType absent (default), inputIndex, outputIndex, mempoolSize absent, nodes, allTensors. The version string vector resolves to offset 11,572,428, length 20, text `MindSpore Lite 1.0.0`; 11,572,428+4+20+NUL = 11,572,453, padded to the file size 11,572,456 (end of file), so the version string is the last object. `allTensors` at 48 has length 327; `inputIndex` = [0]; `outputIndex` = [257] (E1: below 327). | `head[4:8]` is not `MSL0/1/2` ASCII: consistent with Netron's `identifier === ''` path (`mslite.js:21`) and the schemas without `file_identifier`. MSL1/MSL2 identifier placement is not yet seen on bytes. |
| FlatBuffers vectors/strings are built back to front, so the first-created strings (version) are last in the file. | E3 on the same sample (see above) | none |

## Open questions / next session
- Packed weights: layouts of `weightQuantCompressType` INDEXING/SPARSE/FSE/BITPACKING, `quantClusters`, `enableHuffmanCode`.
  Kept as raw bytes with `packing` set and no size check.
- `Tensor.offset` is unused in the sources read; `obfMetaData` layout is unknown (`obfuscated` is reported).
- No converter-written MSL1/MSL2 or encrypted file was available; those paths rest on flatc output and source.

## Test vectors
- `mobilenetv2.ms` (MSL0, 11,572,456 bytes, model zoo, not kept in git; `PPARSE_MSLITE_SAMPLE=<path>`): 327 tensors, 191 with
  data, every stored length equal to shape x dtype (E3); 135 operators, 144 edges, input 0, output 257, no index errors;
  structure 40,246 + data 11,531,984 + padding 226 bytes = file size, coverage 100 %.
- `tests/data/mslite/*.ms` (flatc): MSL2 with external bias, quantization and a subgraph; a 1.3.0 file with reused tags; MSL1.
