# FORMAT: mxnet

Resolution: "mxnet" = Apache MXNet saved models. It is a **file set**, not one file: `<prefix>-symbol.json` (nnvm graph as JSON) + `<prefix>-<epoch:04d>.params` (a binary NDArray list: dmlc-stream serialisation, magic `0x112`). Related wrappers: `.mar` = MXNet Model Server / TorchServe model archive (a zip, any framework inside); in MXNet 2.0 numpy mode `.params` can instead be an NPZ (see Open questions). ident/extensions.py (l.483-496) lists `.json` and `.params` and has `.mar` commented out (l.485); this is right but incomplete: `.json` is far too generic to claim alone, `.params` is also used by other frameworks (not checked here), and `.mar` is a real, relevant container (the sample below is one). The project (apache/mxnet) is **archived** (GitHub API `archived: true`, last push 2023-10-25, fetched 2026-12-04), so the format is frozen.

Status: graph   Updated: 2026-12-16
Blocked: none
Producer(s): MXNet 0.x - 1.x (`mx.model.save_checkpoint`, `HybridBlock.export`, `mx.nd.save`, `Block.save_parameters`), MXNet 2.0 master (`export` / numpy mode)        Extensions: -symbol.json, -NNNN.params, .params, .mar        Backlog: TASK-49

Priority note: Phase A: status=identified schema=none netron=yes samples=public blockers=none family=none(sequential binary NDArray list + JSON graph companion) effort=M

## Sources
Access date for all web sources and the local Netron checkout: 2026-12-04. Upstream line numbers are from the `master` files fetched that day (repo archived, so stable). Netron = local checkout at commit dd82f5d.

| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| Netron `source/mxnet.js` (817 l.) | RE reader, widely used | json match (l.8-16), params signature `12 01 00 00 00 00 00 00` (l.18-20), companion-name guessing (l.31-44, 192, 210), MAR manifest handling (l.56-157), graph build (l.266-433), NDArray list and NDArray record reader V1/V2/legacy (l.663-766), dtype names (l.624-639) | MIT (Lutz Roeder). Gaps: V3 magic throws (l.701-703), sparse storage throws "Not implemented" (l.724-726), size table only covers dtype 0..6 (l.699), so bool/int16/uint16/uint32/uint64/bfloat16 give size 0. |
| Netron `source/mxnet-metadata.json` | RE | operator names, inputs, attributes | MIT |
| https://raw.githubusercontent.com/apache/mxnet/master/src/ndarray/ndarray.cc (2718 l.) | official source | NDArray magics V1/V2/V3 (l.1856-1863), `NDArray::Save` (l.1865-1940), `LegacyTShapeLoad` (l.1942-1957), `LegacyLoad` (l.1959-1996), `Load` (l.1998-2125), list header magic `kMXAPINDArrayListMagic = 0x112` and list `Save`/`Load` (l.2128-2148) | Apache-2.0. The authoritative layout. |
| https://raw.githubusercontent.com/apache/mxnet/master/include/mxnet/tuple.h | official source | `Tuple::Save/Load`: `int ndim_` then `ndim` values of `DType` (l.738-768, ndim_ is `int` at l.392); `TShape : Tuple<dim_t>` (l.440) | Apache-2.0. `dim_t` typedef itself not fetched; Netron reads 8-byte dims (mxnet.js:799-806). |
| https://raw.githubusercontent.com/apache/mxnet/master/include/mxnet/base.h | official source | `Context::Save/Load`: `dev_type` then `int32 dev_id` (l.147-162); device enum kCPU/kGPU/kCPUPinned=3/kCPUShared=5 (l.93-96); `MXNET_VERSION = major*10000+minor*100+patch`, master = 2.0.0 (l.60-66) | Apache-2.0 |
| https://raw.githubusercontent.com/apache/mxnet/master/3rdparty/mshadow/mshadow/base.h | official source | dtype enum kFloat32=0 ... kBfloat16=12 (l.352-364), `mshadow_sizeof` (l.1804) | Apache-2.0 / BSD-style (mshadow); license of this file not checked |
| https://raw.githubusercontent.com/apache/mxnet/master/include/mxnet/ndarray.h | official source | storage type enum `kUndefinedStorage=-1, kDefaultStorage, kRowSparseStorage, kCSRStorage` (l.62-65) | Apache-2.0 |
| https://raw.githubusercontent.com/apache/mxnet/master/src/nnvm/legacy_json_util.cc | official source | symbol upgrade path keyed on `attrs.mxnet_version` (l.189-217): versions 0.9.0, 0.9.4, 0.9.5 upgraders, `MXNET_VERSION` fix-parsing | Apache-2.0 |
| https://raw.githubusercontent.com/apache/mxnet/master/src/c_api/c_api_symbolic.cc | official source | `g.attrs["mxnet_version"] = MXNET_VERSION` (l.58): the version is stored in the JSON top-level `attrs` | Apache-2.0 |
| https://raw.githubusercontent.com/apache/tvm/v0.8.0/nnvm/src/pass/saveload_json.cc (322 l.) | official source (nnvm, where MXNet's graph JSON comes from; this is the TVM v0.8.0 copy, MXNet's own vendored copy not fetched) | node fields `op`, `name`, `inputs`, `attrs`/`attr` (alias), `control_deps`, `subgraphs`, legacy `param`, `backward_source_id` (l.101-138); graph fields `nodes`, `arg_nodes`, `node_row_ptr`, `heads`, optional `attrs` (l.167-184) | Apache-2.0 |
| https://raw.githubusercontent.com/apache/mxnet/master/python/mxnet/gluon/block.py | official source | `HybridBlock.export` writes `<path>-symbol.json` and `<path>-<epoch:04d>.params` with `arg:`/`aux:` key prefixes (l.1506-1574); `save_parameters` writes unprefixed keys via `ndarray.save` or, in numpy mode, `npx.savez` (l.376-378, 1572); `Block.save(prefix)` writes `<prefix>-model.json` + `-model.params` (l.579-603) | Apache-2.0 |
| https://raw.githubusercontent.com/awslabs/multi-model-server/master/model-archiver/README.md | official docs | `.mar` = single archive of model artifacts; `MAR-INF` reserved folder with manifest; `model-name` must match the symbol/params prefix for MXNet models (l.19, 90-91, 167) | Apache-2.0. Does not itself say "zip"; the sample confirms it (below). |
| https://mxnet.apache.org , https://github.com/apache/mxnet | official | project home (already in ident/extensions.py) | |

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| NDArray record "legacy" (no magic: first u32 is `ndim`, dims are u32) | MXNet before the V1 record (exact versions not stated in what we read) | shape = `u32 ndim`, `ndim x u32`; then context, dtype, data (ndarray.cc l.1947-1956 + 1959-1996) | squeezenet_v1.1 params (fingerprint below) |
| NDArray V1, magic `0xF993FAC8` | 1.x (comment: "with int64_t mxnet::TShape", ndarray.cc l.1855) | shape via `TShape::Load` (i32 ndim + int64 dims) | dense-v1.params (synthetic, verified against MXNet) |
| NDArray V2, magic `0xF993FAC9` | 1.x (current default writer unless numpy semantics are on, l.1869-1874) | adds `i32 stype` + sparse support | tiny-0000.params |
| NDArray V3, magic `0xF993FACA` | MXNet 1.6+/2.0, only under numpy shape semantics (l.1863, 1866-1870); dense only | rank-zero scalar, signed unknown dims | scalar-v3.params |
| Symbol JSON, legacy (`param` key, `backward_source_id`, no `node_row_ptr`, no `attrs`) | pre-0.9 style (upgraders at 0.9.0/0.9.4/0.9.5 exist, legacy_json_util.cc l.189-194) | node attrs under `param` | squeezenet_v1.1 symbol (fingerprint below) |
| Symbol JSON, current | 1.x-2.0 | `attrs` per node; top-level `attrs.mxnet_version = ["int", 10901]`-style (Netron decodes major=v/10000, minor=v/100%100, patch=v%100, mxnet.js:45-55); `node_row_ptr`; `subgraphs` | tiny-symbol.json |
| MAR manifest 1.0 | MMS 1.0 | `specificationVersion`, `model.modelName`, `engine.engineName/engineVersion`, `handler` (see sample manifest) | squeezenet_v1.1.mar |

## Samples
Public lab samples from the Model Server examples referenced in the model-archiver README (l.131-132):

| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| squeezenet_v1.1-symbol.json | 665482eaf1d4f657e90e2dc122b2afc85f3cb85d65d238ab4d7495711f51a153 | 28707 B (Content-Length) | legacy symbol JSON | https://s3.amazonaws.com/model-server/model_archive_1.0/examples/squeezenet_v1.1/squeezenet_v1.1-symbol.json | not stated (MAR manifest says "Apache 2.0" for the archive) | MXNet Model Zoo export; tool/version not stated |
| squeezenet_v1.1-0000.params | 9aa4cc99fafd99974092f706a63b7e9e4ef70617853e91c7e44f2f8e8cc0efbe | 4945062 B | legacy NDArray records, 52 arrays | same dir, `squeezenet_v1.1-0000.params` | as above | as above |
| squeezenet_v1.1.mar | 0bcf83db386f26364977cf812177141ff3b50a2280e9853bb7fbb349ba3e75b3 | 4613149 B | MAR manifest 1.0 | https://s3.amazonaws.com/model-server/model_archive_1.0/squeezenet_v1.1.mar | as above | `model-archiver` (README l.163-173) |

All three public samples have Last-Modified 2020-10-16. The test vectors
below include tiny CPU-produced checkpoints and a V1 loader fixture.

## Schema and family
- Schema: **none** for the binary params (layout only in C++ source, see Structures); **none** formal for the symbol JSON (nnvm's DMLC JSON helper; field list in Sources). No `.proto/.fbs`. Nothing to ship; the layout is hand-written.
- Netron reader: yes (`source/mxnet.js`, `source/mxnet-metadata.json`).
- Family (SKILL §4): none fits. Closest: "Companion-file sets" (the pair is claimed by name, scanner `Claim`, `lib/identify.py`) for the symbol+params relation, with `lazy/json` for the symbol file; the params file is a sequential, un-indexed binary stream (no offset table), closest in spirit to `lazy/om` for its hand-written versioned records, and the `.mar` is a "Compressed/archived wrapper" handled by `lazy/zip`.

## Identification
- `.params` magic: `12 01 00 00 00 00 00 00` at 0 = u64le `0x112` (kMXAPINDArrayListMagic, ndarray.cc l.2128; Netron mxnet.js:18, 669); u64le `0` reserved at 8 (ndarray.cc l.2133, 2144-2145; Netron l.672). **Confirmed** on the squeezenet params head: bytes 0-15 = `12 01 00.. | 00 x8` (E3, one sample).
- Cheap structural checks (<=4 KiB head): u64 at 16 = array count N (52 in the sample); then N NDArray records; then u64 name count (0 or N, ndarray.cc l.2145; Netron requires equal, l.686) and per name `u64 len` + ASCII bytes. Tail check (last 4 KiB): the file ends with the name table: repeated `u64 len, bytes` where bytes are like `arg:fire7_squeeze1x1_bias` (confirmed on the sample tail: `19 00 00 00 00 00 00 00 "arg:fire7_squeeze1x1_bias"` is the last entry, so the file has no trailer after the last name; E3). Name keys carry `arg:` / `aux:` prefix for checkpoint-style files (block.py l.1561, 1567; sample), none for `save_parameters`.
- `-symbol.json`: JSON object with top-level `nodes` (array), `arg_nodes` (array), `heads` (array) (Netron mxnet.js:13). Netron additionally rejects files whose nodes contain `op == "tvm_op"` (those are TVM graph JSON, l.13, 175-177). Confirmed on the sample head (`{"nodes":[{"op":"null","param":{},"name":"data","inputs":[],"backward_source_id":-1}, ...`) and tail (`"arg_nodes": [...], "heads": [[120, 0]]` with no `node_row_ptr`/`attrs`).
- `.mar`: ordinary zip (`PK\x03\x04` at 0; first entry `MAR-INF/`, then `MAR-INF/MANIFEST.json`), confirmed on the sample head; tail EOCD `50 4b 05 06 ... entries=13 cd_size=0x483 cd_offset=0x465f84` and `cd_offset+cd_size+22 == file size 4613149` (E4). MANIFEST.json (deflate, decompressed from the head 4 KiB) has `specificationVersion "1.0"`, `engine.engineName "MXNet"`, `model.modelName`, `model.handler "mxnet_vision_service:handle"`, `license`, `publisher`. The archive carries Python handler files (`model_handler.py`, `mxnet_model_service.py`): **never execute**.
- Distinguish from: other `.json` (Keras config, TVM graph JSON `tvm_op`, ONNX-ish JSON), NPZ (`PK` zip of `.npy`) when `.params` was written by `npx.savez`, other `.params` users, other `.mar` (TorchServe uses the same extension and a `MAR-INF/MANIFEST.json` layout; unconfirmed here). Discriminator for `.params`: first 8 bytes == `0x112` and u64 at 8 == 0. For `.mar`: MANIFEST `engine.engineName`/`Model-Format`/`.symbol` entries (Netron l.63-123).
- Probe design: params `Rank.MAGIC` (16-byte check above); symbol `Rank.STRUCTURE` (JSON with nodes/arg_nodes/heads, no `tvm_op`) with `-symbol.json` name as `Rank.EXTENSION` weak signal; `.mar` identified as zip then by manifest member; pairing by prefix: `<prefix>-symbol.json` + `<prefix>-<4 digits>.params` (block.py l.1551, 1568; Netron's default guess `-0000.params`, mxnet.js:192; note Netron's token test `/[a-zA-Z0-9]*/` matches anything, l.37, so do not copy that).

## File map
An independent walk confirms all 52 SqueezeNet tensors are legacy F32. The name table begins at 4943360, contains 52 names, and ends at byte 4945062 (E4). The symbol has 121 nodes, 54 argument slots, and one head, [120, 0]. All 52 names match variable nodes. Both graph and params are deflated in the MAR Zip (E4). Little-endian throughout, with no alignment padding.

`.params`: `u64 0x112`, `u64 0`, `u64 N`, N x NDArray record, `u64 Nn`, Nn x { `u64 len`, `len` bytes } (ndarray.cc l.2128-2148; Netron l.663-693). dmlc `vector` write = u64 count then elements (as used at l.2136-2137; the dmlc-core serializer itself not fetched).

Sample check: first record at 24: `u32 ndim=1`, `u32 dim=192`, `i32 dev_type=1`, `i32 dev_id=0`, `i32 dtype=0`, data at 44 for `192*4 = 768` bytes, next record at 812 starts `u32 ndim=1, u32 dim=16` (E3: length arithmetic predicts a sane next header).

## Structures
- NDArray record, V2 (ndarray.cc l.1865-1940 Save, l.1998-2125 Load; confirmed with 1.9.1 CPU producer): `u32 magic 0xF993FAC9`, `i32 stype` (0 dense, 1 row-sparse, 2 CSR; aux count 0/1/2), [if sparse: storage shape], shape, [if shape ndim==0: record ends, "none" array], context (`i32 dev_type`, `i32 dev_id`), `i32 type_flag`, [if sparse: per aux `i32 aux_type` + aux shape], data (`sizeof(dtype) * prod(shape or storage shape)` raw bytes, contiguous), [if sparse: aux data blobs]. Shape = `i32 ndim` then `ndim x i64` (tuple.h l.738-768; Netron reads u32 ndim + u64 dims, mxnet.js:799-806). V3 magic `0xF993FACA` is dense with NumPy shape semantics: rank zero is a scalar and has context, dtype and one element. An unknown shape (signed rank -1 or a dimension of -1) ends the record according to the V3 reader. V1 `0xF993FAC8`: no storage tag; shape uses i64 dims; then context, dtype, data. The 1.9.1 C++ reader loaded the synthetic V1 fixture and reproduced its array exactly (E5).
- Legacy record: the first u32 is `ndim` (no magic), then `ndim x u32` dims, then context, dtype, data (l.1947-1956; Netron mxnet.js:747-759; matches the sample). A legacy record is told apart from V1/V2/V3 only by its first u32 not being one of the three magics.
- Symbol JSON node: `op` ("null" for variables/inputs/params), `name`, `inputs` = list of `[node_id, output_index, version]` (third element: Netron uses only the first two, mxnet.js:291; third not verified here), `attrs` (aliases `attr`, legacy `param`; values are strings, Netron parses them by operator metadata), optional `control_deps`, `subgraphs`, legacy `backward_source_id` (saveload_json.cc l.101-138). Top level: `nodes`, `arg_nodes` (indices of null nodes), `heads` (`[node_id, output_index, ...]` outputs), optional `node_row_ptr`, optional `attrs` with `mxnet_version` (l.167-184).

## Tensors
- Where metadata lives: inside each NDArray record (shape, dtype, context) in `.params`; names are a separate table at the end of the file (index i of the name table pairs with record i; Netron l.689-691). Name table may be empty (0 names) per ndarray.cc l.2145: unnamed list. Symbol JSON carries optional per-variable `__shape__` / `__dtype__` attrs for graph inputs without data (Netron l.364-373, string form like "(64, 3, 3, 3)" and the numeric dtype flag).
- Where data lives: inline in each record, directly after the header; offset known only by walking records in order (no index, no alignment stated); length = `sizeof(dtype) * prod(shape)`; for sparse, storage-shape-based plus aux blobs.
- dtype map (mshadow base.h l.352-364, flags are `i32`) to registry names: 0 F32, 1 F64, 2 F16, 3 U8, 4 I32, 5 I8, 6 I64, 7 BOOL, 8 I16, 9 U16, 10 U32, 11 U64, 12 BF16. Netron implements only 0-6 (mxnet.js:628-634). Element sizes for 7-12 are the C types' (assumed 1,2,2,4,8,2 bytes), not independently confirmed.
- Layout: row-major contiguous; `Save` asserts contiguity (`CheckContiguous`, ndarray.cc l.1924). No quantized/packed types in the format (MXNet int8 models store ordinary int8 arrays plus calibration attrs in the symbol; not read, unconfirmed).
- Data is written by host byte order raw `memcpy`; little-endian assumed (`dev_type` etc. written as raw ints) - unconfirmed for big-endian producers.

## Graph
- Node record: operator name string (`op`), attributes as string dict, operator inventory in `mxnet-metadata.json` (Netron) and the MXNet operator registry (not enumerated here).
- Edge encoding: indices, `inputs: [[node_id, out_idx, version], ...]` in operator argument order; a node can have several outputs, referenced by `out_idx`. Variables are `op: "null"` nodes; weights/biases/aux states are bound **by name** to the null nodes (Netron l.357-361), `aux:` vs `arg:` is only encoded in the params key prefix.
- Graph inputs/outputs: inputs = null nodes in `arg_nodes` that have no params entry; outputs = `heads` (Netron l.322-331). `node_row_ptr` is a prefix-sum of per-node output counts (name from saveload_json.cc l.169; meaning not verified).
- Subgraphs/control flow: node `subgraphs` field exists (saveload_json.cc l.117, 133); which operators use it (`_foreach`, `_while_loop`, `_cond`) is from memory and unconfirmed; Netron's reader ignores `subgraphs`.

## Provenance metadata
- Symbol: `attrs.mxnet_version` (`["int", N]`) when present (c_api_symbolic.cc l.58; Netron l.172-174). Absent in the legacy sample.
- MAR: `MAR-INF/MANIFEST.json` fields `description`, `license`, `modelServerVersion`, `engine.engineName/engineVersion`, `publisher.author/email`, `model.modelName/modelVersion/handler` (sample, and Netron mxnet.js:56-130 for the older `Model`/`Model-Archive-Version` manifest dialect with `Model.Symbol`, `Model.Parameters`, `Model.Signature`).
- `.params`: none (no header fields beyond the two magics).

## Companion files and dependencies
- `.params` without `-symbol.json` is only a weight dictionary (Netron then groups names by `_`/`.` separators into pseudo-nodes, mxnet.js:404-431). `-symbol.json` without `.params` is a graph without weights. Pairing: shared prefix, `-symbol.json` / `-NNNN.params` (epoch zero-padded to at least 4 digits; block.py l.1551, 1568. The scanner selects the newest recognized numeric epoch). `Block.save` pair is `<prefix>-model.json` + `<prefix>-model.params` (block.py l.603, a different JSON, a nested Block dict; not covered).
- Optional MMS `signature.json` (input/output `data_name`/`data_shape`), referenced from the manifest (Netron l.131-139, 304-313).
- Containers: zip (`.mar`) and json both already have pparse parsers; no new `pparse-cont:` task needed. NPZ-in-`.params` would need an `.npy` reader (no such parser; see Open questions).

## Schemas
None to ship.

## Inferences
- Fingerprint check (2026-12-04, HTTP Range reads of the first and last 4 KiB only, nothing else downloaded; files in `/tmp/claude-1000/s/807194241304/scratchpad/mxnet-samples/`): 
  - `.params` magic and reserved u64 match the candidate (`0x112`, `0`); N=52 at offset 16; first record parses as the **legacy** form (ndim, u32 dims, dev_type, dev_id, dtype, 768 data bytes) and predicts the next record header at 812 (E3, one sample); the tail is the name table, last name `arg:fire7_squeeze1x1_bias` ends exactly at EOF (E3). The name count and the middle records were not read, the full walk on 2026-12-16 confirmed the count and tiling.
  - Negative/surprising: the sample is **not** V2; it is the legacy record format, and its symbol JSON uses the old `param` / `backward_source_id` dialect. The later CPU and loader fixtures cover V1 through V3.
  - `-symbol.json` head/tail matches the nodes/arg_nodes/heads structure (E3).
  - `.mar` is a zip: EOCD arithmetic closes on the file size (E4); manifest decompresses as JSON.
- Claim: `.params` can be NPZ in MXNet 2.0 numpy mode. Evidence: block.py l.376, 1572 (`npx.savez`) (E4-equivalent from source; no sample).

## Open questions / next session

- Find an original V1 producer sample and identify its release. The V1 reader
  has confirmed the synthetic file.
- Add a real MXNet 2.0 NPZ-mode sample. The published API specifies NPZ, and
  synthetic NPZ coverage uses the existing static NumPy reader. Sparse
  arrays carried by a ZIP convention beyond ordinary NPY members require
  separate sample evidence.
- The `Block.save` nested Block JSON and nonconventional MAR manifest
  names are separate layouts. Conventional checkpoint pairs inside MAR
  are grouped by the scanner's ZIP listing.

## Test vectors

Generated with CPU MXNet 1.9.1 and NumPy 1.23.5 using
`tests/labs/mxnet/generate.py`. Authoritative 1.9.1 source:
[ndarray.cc](https://github.com/apache/mxnet/blob/1.9.1/src/ndarray/ndarray.cc).
The 2.0-era
[NumPy guide](https://mxnet.apache.org/api/python/docs/tutorials/packages/np/np-vs-numpy.html)
documents NPZ archives.

| File | SHA-256 | Coverage and evidence |
| --- | --- | --- |
| tiny-0000.params | 4a4eee20e660eb4db26f4237e64723945c40ba03c1a6ec5243bba86150244e98 | 393/393 bytes, V2 dense, row-sparse and CSR with raw-value oracle hashes |
| tiny-symbol.json | 1548fb270164eb243111ba9b88ece2baa14ce9575e232594350db2defbdd54c5 | 407/407 bytes, three nodes, two argument slots and one head |
| scalar-v3.params | 631ac7cab15b88a7026e6edaa43dfe9481138db4217a7c90c2dba7d45c48f5b7 | 60/60 bytes, scalar I32 = 42; unnamed |
| dense-v1.params | a2b1b7fbed9677fe13e3998936dd3891f88c0a80d72894bbef64edd015ac5a65 | 92/92 bytes, synthetic V1 with CPU loader oracle; unnamed |
| SqueezeNet | see Samples | 4945062/4945062 params bytes, all 52 names and extents verified |
