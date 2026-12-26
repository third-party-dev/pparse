# FORMAT: torch

Resolution: "torch" in `ident/extensions.py:791-805` (exts `.t7`, `.net`) is the legacy **Lua Torch7** object serialization (`torch.save` / `torch.load`, class `torch.File`), NOT PyTorch. Evidence: Netron has a separate `source/torch.js` that reads "Torch v7" (`torch.js:34`, registered for `.t7`/`.net` at `view.js:7288`) and a fingerprint check of two public Torch7 files (below) matched the Torch7 serializer. PyTorch (zip of pickles, `.pt`/`.pth`/`.bin`) is TASK-80 / ident key `pytorch` and is a different format. This task is NOT a duplicate of TASK-80, but the two overlap in two places: (a) `ident/extensions.py:643` also lists `.t7` under `pytorch` (inherited from Netron's `pytorch` registration, `view.js:7280`; Netron's `pytorch.js` has no `.t7`/Lua handling, grep found none), so the extension `.t7` alone must route to the Lua-serialization probe first; (b) the `torch` entry's notes (`extensions.py:802`, "Serialization format: .pt / .pth (TorchScript or state_dict)") and links (pytorch.org) are copy-paste from PyTorch and are wrong for this format; the `# TODO: Torch separate from PyTorch?!` at `extensions.py:791` is answered: yes, separate. Maintainer is not "Meta / PyTorch community": Torch7 is `torch/torch7` (Collobert, Kavukcuoglu, Farabet et al., `COPYRIGHT.txt`), declared "not in active development".

Status: complete   Updated: 2026-12-22
(both encodings, tensors and the module graph are parsed; the sections up to "Implementation" are the original source research, and "Implementation" says what was confirmed on bytes and corrects it where needed)
Blocked: none
Producer(s): Torch7 `torch.save(filename, obj [, 'binary'|'ascii'])` (Lua/LuaJIT) with packages nn, cunn/cudnn/cutorch, nngraph, optnet-style user classes; also `torch.serialize`        Extensions: `.t7` (also `.net`, per ident/Netron; both are convention only, any name works)        Backlog: TASK-65

Priority note: Phase A: status=identified schema=none netron=yes samples=public blockers=none family=none(Lua-object stream: tagged values, table/object back-references, nn module tree) effort=M

## Sources

Access date for all web sources and the Netron checkout: 2026-12-04. Line numbers of raw fetches are of the fetched file.

| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| https://raw.githubusercontent.com/torch/torch7/master/File.lua | official (reference serializer) | type tags 0-8 (l.15-23); `writeObject` (l.107-243) and `readObject` (l.245-377): number = double, string = int length + chars, boolean = int 0/1 (l.3-13), table/torch/function = int index first then body, back-reference = index only; torch object = int len + `"V <n>"` (+ int len + class name) then `write`/`read` method or a table of fields (l.332-360); `torch.save`/`torch.load` and the `referenced` option (l.380-412) | BSD 3-clause (`COPYRIGHT.txt`, Idiap/DeepMind/NYU/NEC). Repo README: "Torch is not in active development". |
| https://raw.githubusercontent.com/torch/torch7/master/generic/Tensor.c (l.1249-1296) and generic/Storage.c (l.237-260) | official | Tensor body: int nDimension, long[nDim] size, long[nDim] stride, long storageOffset+1 (Lua 1-based), then the Storage as a nested object (nil if none). Storage body: long size, then size raw elements | |
| https://raw.githubusercontent.com/torch/torch7/master/lib/TH/THDiskFile.c | official | binary vs ASCII (`isBinary`), native endianness default and `littleEndianEncoding`/`bigEndianEncoding` (l.280-304), `longSize` 0/4/8 (l.306-312, 376-404, 438-480), ASCII number formats `%d`, `%.9g` (float), `%.17g` (double), `%ld` (l.347-364, 485), auto-spacing (space between elements, trailing newline, l.108-123) | |
| https://raw.githubusercontent.com/torch/torch7/master/doc/serialization.md (l.11-57) | official | `torch.save` formats `ascii`/`binary` (binary is platform dependent, ASCII portable); `torch.load` modes `ascii`, `binary`, `b32`, `b64` ("saved on a 32/64 bit OS"); `referenced` default true and "files written with `referenced` at true cannot be loaded with `referenced` at false" | |
| Netron `source/torch.js` (940 lines; local checkout dd82f5d), registration `source/view.js:7288` | RE (third-party reader, tested) | detect (l.237-251); `T7Reader` class registry (l.253-605); object stream decoder `read`/`object`/`table`/`function` (l.618-745); binary and text readers (l.747-927); nn module to graph node mapping (l.80-143); `source/torch-metadata.json` (68 entries, categories only) | MIT (Lutz Roeder). Test list: 17 `torch` entries at `test/models.json:8879-8975`. Model is one nested "module tree" node per top-level object, no edges (see Graph). |
| https://raw.githubusercontent.com/bshillingford/python-torchfile/master/torchfile.py (15 KB) | RE (independent pure-Python reader, "mostly direct port of the Lua and C implementation", l.1-4) | same tag numbers (l.38-46); reads index for function types too (l.328-346); `force_8bytes_long` option (l.240, 279-290); Half tensors/storages NOT implemented (l.197-200); `tds.Vec` / `tds.Hash` handlers (l.206-228); binary only (l.28) | BSD 3-clause (`LICENSE`, Brendan Shillingford). |
| https://raw.githubusercontent.com/opencv/opencv/4.x/modules/dnn/src/torch/torch_importer.cpp (54 KB) | RE (C++ importer, `cv::dnn::readNetFromTorch(model, isBinary, evaluate)`, l.1357) | the caller must say binary or ASCII (`isBinary`, l.140-154); class-name parse (l.186-190); storage element types (l.256-291); maps ~28 `nn.*` classes to OpenCV layers, unknown ones parsed as custom (l.186-196 neighbourhood) | Header is the BSD-style "License Agreement For Open Source Computer Vision Library"; facts only. |
| https://github.com/torch/torch7 , https://github.com/torch/nn , https://github.com/torch/nngraph | official | packages whose classes appear in files; torch/nn module field names are the attribute names | Not read in detail (open question). |
| `src/thirdparty/pparse/ident/extensions.py:791-805` and `:643` | project seed | see Resolution | contradiction noted in Resolution |

## Versions

| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| Torch7 serialization, per-class version tag `"V <n>"` | Torch7 (all, 2011-2017+) | A class string with no `V ` prefix is "created before existence of versioning system" and read as version 0 (`File.lua:333-340`). Both fingerprinted samples carry `V 1` for `nn.Sequential` and `torch.CudaTensor`. Per-class `read(obj, file, version)` can differ by version (`File.lua:351`); not researched | all three samples |
| Encoding axis (not a version): binary native-endian / ASCII; `long` = 4 or 8 bytes (`b32`/`b64`) | n/a | Binary is platform dependent: byte order = writing CPU (default native, `THDiskFile.c:287-304`), `long` = `sizeof(long)` of the writing build when `longSize` is 0 (`THDiskFile.c:378`). Netron assumes 8-byte longs (`torch.js:774`); torchfile.py has a flag for it | ASCII: cunet, vgg_7. Binary 64-bit LE: inception |
| `referenced` on/off | n/a | With `referenced=false` objects are written in full every time and no memo is used (`File.lua:127,159-161`); readers that always memoise (Netron, torchfile) are unverified for such files | none |

## Samples

No Torch7 file in `tests/data` or `tests/labs` (find by name for `*.t7`, `*.net`). Public files (all from Netron `test/models.json:8879-8975` unless stated); only the first and last 4 KiB of the first three were read (HTTP Range; nothing stored in PKG):

| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| noise0_model.t7 (waifu2x cunet, art) | whole file not downloaded (head 4 KiB sha256 `01ad9a7bebd69816b34a3228f4654cef57a44b1741d942c72f1d4307b2c2c27e`) | 27,592,163 B | ASCII, `V 1` | https://raw.githubusercontent.com/nagadomi/waifu2x/master/models/cunet/art/noise0_model.t7 (Netron name `cunet_art_14l_scale2.0x_model.t7`) | repo licence not checked | waifu2x training (`torch.save`, cutorch tensors) |
| scale2.0x_model.t7 (waifu2x vgg_7, art) | not computed (head sha256 `d1b0d123d562a0587f840174285a1acea497a80116863280f7499c3873b1adea`) | 4,426,510 B | ASCII, `V 1` | https://raw.githubusercontent.com/nagadomi/waifu2x/master/models/vgg_7/art/scale2.0x_model.t7 | repo licence not checked | same (the only one under 5 MB found) |
| inception.t7 (cpra/fer-cnn-sota) | not computed | 9,797,518 B | binary, 64-bit little-endian, `V 1` | https://raw.githubusercontent.com/cpra/fer-cnn-sota/master/models/inception.t7 | repo licence not checked | Torch7 `torch.save` of an `nn.Sequential` with CudaTensors |
| other Netron-listed: 2ch_notredame.t7, 2ch2stream_liberty.t7, siam_liberty.t7 (cvpr15deepcompare), apple2orange.t7 (CycleGAN), bedrooms_4_net_G.t7, celebA_25_net_G.t7 (dcgan.torch, git-lfs), Helen_8x.t7 (FSRNet, 21.8 MB), net_kitti2015_{fast,slow}_-a_train_all.t7 (netron issue 269), openface.nn4.small2.v1.t7, rnnTracker_r300_l1_n1_m1_d4.t7, vgg.t7 | not fetched | various | Torch v7 | `test/models.json:8879-8975` | unstated | - |

Small generator: Torch7 itself (`luarocks`/torch-distro, needs a C/Lua toolchain; not installed locally, unchecked): `th -e "torch.save('x.t7', nn.Sequential():add(nn.Linear(2,2)), 'binary')"` is the expected way to emit a tiny file (command from the documented API, not run).

## Schema and family

- Schema: none (no formal schema; the grammar is the Lua/C source above; class field names come from the nn/cunn Lua sources). Shippable: nothing to ship; a pparse reader is hand-written.
- Netron reader: yes (`source/torch.js`, `source/torch-metadata.json`; metadata = category per class only).
- Family (§4 catalog): no row fits (`none(Lua-object stream ...)`). Structurally nearest is `lazy/pickle` (typed object graph walked, never executed, with memoised back-references and storage-backed tensors, so the tensor extraction ideas of `lazy/pytorch` apply), but there is no zip and no pickle opcode set; the grammar is a 9-tag recursive value stream. Nothing existing to copy for the byte layer; `lazy/json` or `lazy/pickle` for the "tree of named values" view.

## Identification

- Magic / signature: none, but both encodings are tightly constrained (E1 on 3 samples; grammar from source):
  - Binary (native-endian int32 tags): first int32 is a tag 0-8; normally 4 (torch object) or 3 (table). Little-endian: `04 00 00 00 | 01 00 00 00 (index 1) | 03 00 00 00 | 'V 1' | 0d 00 00 00 | 'nn.Sequential' ...`. Sample inception.t7 first 16 bytes: `04 00 00 00 01 00 00 00 03 00 00 00 56 20 31 0d` (E3: lengths 3 and 13 equal the strings that follow, same in 4 more places in the head). Netron's test: bytes 1-3 of the first 4 are 0 and byte 0 <= 8 (`torch.js:239`). That is weak (a big-endian file would start `00 00 00 04`, which Netron rejects, so BE files are not supported by it).
  - ASCII: lines. First line `4`..`3` etc., second byte is `\n` (`torch.js:244-246`: byte 1 == 0x0a and byte 0 in '0'-'8'). Samples start `4\n1\n3\nV 1\n13\nnn.Sequential\n3\n2\n11\n2\n13\nw2nn_channels\n1\n3\n` (waifu2x cunet; E3 with the same length-equals-string checks).
- Cheap structural checks (<=4 KiB head, optional tail): decode a few tokens with the source grammar: tag 4, index >= 1, version string starting `V `, class name matching `^[A-Za-z_][\w.]*$` with a known prefix (`nn.`, `torch.`, `cudnn.`, `nngraph.`, ...), then tag 3 (table) with count; strings fully inside the buffer. Tail: the last object is closed with no trailing bytes (sample tails end exactly after the last value: binary `... _type, 'torch.CudaTensor'`; ASCII `train 5 0` + newline).
- Distinguish from: PyTorch zip (`PK\x03\x04`, or legacy pickle `80 02/80 04`, extension overlaps `.t7`), TorchScript, ExecuTorch (`....ET12`), and any ASCII integer-per-line text. A Lua bytecode blob can appear inside a Torch7 file as a function (`LuaFunction`: int size + `string.dump` bytes, `\x1bLJ`/`\x1bLua` header, not verified here).
- Probe design: Rank.STRUCTURE for a successful decode of the first object with a plausible class name; `.t7`/`.net` is a weak extension signal (`.net` is generic). Both encodings must be tried; endianness and `long` width (4/8) cannot be known from a header, only inferred from the first tensor (nDimension small, long fields plausible) - the first-object trace above is the discriminator.

## File map

Not covered in breadth pass beyond what the sources state (unconfirmed except where marked). A file is one top-level `readObject` value; there is no header, footer or alignment (File.lua:245-377; sample tails end exactly after the last value, E1):

| Offset | Length | Name | Type/Encoding | Evidence | Parsed? |
| --- | --- | --- | --- | --- | --- |
| 0 | rest of file | one serialized object (typically a torch object, e.g. `nn.Sequential`, or a table of several) | tagged value stream, see Structures | E3 for the first ~40 bytes of 3 samples | no |

Whole-file tiling (every object, storage payload) awaits Phase B.

## Structures

From `File.lua` and the C sources (unconfirmed on bytes beyond the sample prefixes). `int` = 4 bytes, `long` = 8 (or 4 for `b32` files), `double` = 8; binary integers use the writer's byte order; ASCII mode writes every scalar as text on its own line and array items space-separated on one line:

- value := int tag, then by tag: 0 nil (nothing); 1 number (double); 2 string (int length, then bytes; may contain NUL); 5 boolean (int 0/1); 3 table; 4 torch object; 6 function (legacy); 8 recursive function (7 legacy alias) (`File.lua:15-23,145-153`).
- table := int index, then (if index unseen) int count, count x (key value) pairs (l.153-170,224-237,361-373). A seen index means "reference to the earlier object" (l.159-162), so graphs may share and cycle. A table whose keys are 1..n is a Lua list (Netron converts, `torch.js:692-726`).
- torch object := int index, string `"V <n>"` (or, version 0, the class name directly), if versioned: string class name, then the class `read` body (l.332-360). Classes with no custom `read` store one table of fields (`writeObject(var, typename)`, l.211-220): that is how every `nn` module is stored (a table of its Lua fields: `weight`, `bias`, `modules`, `train`, scratch buffers such as `output`, `gradInput`, `_type`).
- function (type 8/7): int index, int size, `size` bytes of `string.dump` bytecode, then an upvalue table (l.172-200,296-331). Opaque bytes to pparse; never load. Type 6: the reference reader reads size/bytes with no index (l.273-284), but Netron/torchfile/OpenCV read an index first (`torch.js:728`, `torchfile.py:328-346`); the writer never emits 6 (`File.lua:43-44`), so this is a legacy quirk (open question).
- `torch.<X>Tensor` body: int nDimension, long[n] size, long[n] stride, long storageOffset (stored 1-based; subtract 1), then a value (the Storage object, or nil) (`Tensor.c:1249-1296`). Netron `torch.js:311-319`.
- `torch.<X>Storage` body: long size, then size raw elements (`Storage.c:237-260`); binary = contiguous element bytes in writer byte order; ASCII = one line of space-separated numbers (uint8 storages are special-cased in Netron as raw bytes then a line, `torch.js:916-925`; unverified against the C source).
- Memo indices are assigned in write order, one counter for tables, torch objects and functions together (`File.lua:164-171`); a Tensor and its Storage are separate objects, many Tensors can share one Storage (views).

## Tensors

- Metadata and data are inline in the stream: each Tensor object holds dims, strides, offset and a Storage reference; the Storage object holds the data (first occurrence), later occurrences are back-references by index.
- Data offset+length: element count `size` x item size is known only after reading the Storage header (`long size`); item size from the class name. In binary mode data span = `size * itemSize` bytes right after the `long size`, giving a seekable offset (E0, from source). Tensor data position in storage = `storage_offset + sum(i_k * stride_k)`; Netron ignores strides and slices `[offset, offset+prod(size))` (`torch.js:195-206`), which is wrong for non-contiguous tensors (unverified).
- dtype mapping (class name -> element type; Netron `torch.js:489-598`, torchfile): `ByteTensor/ByteStorage` uint8, `CharTensor` int8, `ShortTensor` int16, `IntTensor` int32, `LongTensor` int64, `FloatTensor` float32, `DoubleTensor` float64, `HalfTensor/HalfStorage` float16 (exists in the C sources; not handled by Netron; torchfile raises NotImplemented, l.197-200). `Cuda*` variants (`CudaTensor`, `CudaByteTensor`, ...) are the same encodings with the GPU class name; `torch.CudaTensor` = float32 (`torch.js:512`). Netron maps `torch.CudaFloatStorage` to float64/8 bytes (`torch.js:592-596`), which looks like a Netron bug (unconfirmed; nothing in the samples used it).
- No quantization, no bf16. Layout: row-major with explicit strides.

## Graph

- The "model" is a nested object tree, not an edge list: containers (`nn.Sequential`, `nn.Concat`, `nn.ConcatTable`, `nn.Parallel*`, `nn.DataParallelTable`, ...) hold child modules in a `modules` table; data flow is implied by container type (sequence / branch / merge), as Netron shows with a single nested node (`torch.js:55-76,80-143`). Layer parameters are fields (`weight`, `bias`, `running_mean`, `kW`, `kH`, `dW`, ...) with `_updateSize`/`_updateBox` helpers folding `kW`/`kH`-style pairs (`torch.js:145-171`).
- `nngraph` models (`nn.gModule`) serialise graph objects (`nngraph.Node`, `graph.Edge`, `graph.Graph`); Netron registers these names (`torch.js:448-451`) but shows them as generic nested objects, so edge recovery from `gModule` fields (`forwardnodes`, `fg`, `bg`, `inputs`, `outputs`: names from the nngraph source, not read here) is open.
- A file can hold several objects as a Lua list whose last item is not a class (`torch.js:23-31`, an unverified heuristic) or arbitrary user tables (waifu2x stores `w2nn_*` fields on the root `nn.Sequential`: `w2nn_channels`, `w2nn_scale_factor`, `w2nn_arch_name`, `w2nn_offset`, `w2nn_resize`, from the three sample heads). Training scratch (`output`, `gradInput`, `finput`, ...) is saved too and is Netron-hidden (`torch.js:86-104`).
- Control flow: none in the format; dynamic behaviour lives in the Lua class code that is NOT in the file (unknown classes need the original Lua modules; Netron reports unsupported types via a callback, `torch.js:15-20`). Custom Lua closures (`LuaFunction`) are opaque bytecode.

## Provenance metadata

Class names with a package prefix (`nn.`, `cudnn.`, `cunn`, project prefixes like `w2nn.`, `onmt.`), per-class `V <n>`, and user fields (`w2nn_arch_name`, ...). No producer/version/timestamp header. `_type` string on modules records the tensor type used when saved (`torch.CudaTensor` in all samples).

## Companion files and dependencies

None. No pparse container is needed (plain stream, no zip/HDF5/protobuf), so no pparse-cont task. Embedded blobs: Lua bytecode in `LuaFunction` objects (opaque). Sibling: PyTorch zip checkpoints are TASK-80 (FORMAT-pytorch.md is not written yet); ExecuTorch is [FORMAT-executorch.md](FORMAT-executorch.md); Julia-side BSON analogue [FORMAT-flux.md](FORMAT-flux.md) has the same "never evaluate, only walk" stance. Lua 5.1 / LuaJIT bytecode inside functions has no sibling doc and no task (named under Open questions).

## Schemas

None shipped. A class-name to category/attribute table could be derived from Netron's `torch-metadata.json` (MIT; 68 entries, categories only) or from nn sources (BSD).

## Inferences

| Claim | Evidence | Counter-evidence checked |
| --- | --- | --- |
| The three public samples are Torch7 serialization (two ASCII, one binary 64-bit little-endian, all `V 1`) | E3: framing lengths equal the following string lengths (binary: 3/13/5/9/16 in the first 0xB0 bytes and again in the tail; ASCII: 3, 13, 13, 17 etc.); sequence tag 4 / index 1 / `V 1` / `nn.Sequential` / tag 3 / index 2 / count (binary count 5, ASCII 11 and 9) is exactly the grammar of `File.lua:285-360`. Scope: the first/last 4 KiB only, and that the tails end at a value boundary (E1) | The count and index fields were not cross-checked across the whole file; not a PyTorch/pickle file (no `80 0x`, no `PK`) |
| Top-level object in all three samples is `nn.Sequential` with a table of fields (`gradInput`, `train`, `_type`, `output`, `modules`, ...) | E1 from heads | Netron `test/models.json` entries are the same kind of file |
| `.t7` ASCII mode exists in the wild as a deliverable (waifu2x ships ASCII) | E1 (two samples) | Netron's own heuristic for ASCII (`torch.js:244-246`) matches the sample first two bytes `4\n` |

## Implementation (2026-12-22)

Code: `lazy/torch7` (named after the framework so that it is not mistaken for PyTorch; the ident key stays `torch`), `view/torch7.py`, `pparse torch7 view`. Tests: `tests/unit/test_torch7_parser.py`; the test files are written by `tests/labs/torch7/make_samples.py`, a Python transcription of the writer in `File.lua` / `THDiskFile.c` (Torch7 itself was not run).

Confirmed on public files (Netron `test/models.json` links; not committed): **all 14 decode from the first tag to exactly the last byte (E4)**, 193.6 MB in total, 11 binary (little-endian, 8-byte `long`) and 3 ASCII. Every tensor lies inside its storage, and the values of all weights and buffers are finite.

Answers to the questions of the first pass:

- **ASCII framing**: every `write` call prints its elements separated by spaces and then one newline; a call with no elements prints nothing, not even the newline. Byte and Char data (so strings and Byte/Char storages) are raw bytes also in ASCII files, followed by the newline.
- **Width of `long`**: not recorded. The parser settles it at the first tensor, because what follows the longs must be the storage (tag 4 and an index already seen, or `V <n>`); a bare storage must fit in the file. Until then `long_size` is `None` and read as 8. A 4-byte file whose first `long` belongs to a bare storage that starts with a zero element looks like a truncated 8-byte file: pass `long_size=4`.
- **Byte order**: the first tag (0-8) shows it. Only checked on generated big-endian and 4-byte files; no public one was found.
- **`referenced=false`**: the writer still writes a fresh index for every object (`File.lua`, `writeObject`), so nothing special is needed.
- **Type 6 functions**: read with an index, as Netron, torchfile and OpenCV do. No sample has one. `net_kitti2015_fast` has a type 8 function.
- **Netron's `torch.CudaFloatStorage` = float64** is not followed: no such class exists in cutorch (`torch.CudaStorage` is the float one); if it appears it is read as F32.
- **Strides** are honoured; Netron ignores them. No public sample has a non-contiguous tensor.
- **tds**: `tds.Hash` / `tds.Vec` are a `long` count and then the elements (tds `hash.lua`, `vec.lua`); generated data only.

Graph: the file holds a module tree. The view connects the leaf modules the way the containers run them: `Sequential` and `SpatialLPPooling` (a `Sequential` subclass) in a chain; `Concat`, `DepthConcat`, `ConcatTable` as branches; `Parallel`, `ParallelTable` per input; `Inception` through its `module` field; `gModule` through `forwardnodes`, `children`, `mapindex` and `selectindex` (`gmodule.lua`, `runForwardFunction`). This resolves all 14 samples without errors, two of them nngraph models (Helen_8x, rnnTracker). Any other container is listed with its children but without edges, and is named in `errors`. Shared modules can make a small file describe an exponential tree, so nodes, links and depth are capped.

Tensors are named by path (`modules.1.weight`). `scratch` marks buffers that a module fills while running (outputs, gradients), by field name.

Not done: decoding Lua bytecode (opaque; never run); a class-to-category table.

## Open questions / next session

- A public file from a 32-bit or big-endian machine, and one with a type 6 function, `tds` or `Half` data.
- Containers whose flow is not modelled (`nn.MapTable`, `nn.Bottle`, `nn.Sequencer`, `nn.Recursor`, `nn.DataParallelTable`): their Lua sources define it, no sample has them.

## Test vectors

| File | sha256 (first 16) | Bytes | Objects | Tensors | Graph nodes / edges |
| --- | --- | --- | --- | --- | --- |
| 2ch2stream_liberty.t7 | 476d24b1da8da134 | 10215229 | 229 | 120 | 30 / 29 |
| 2ch_notredame.t7 | b763126a1b106c28 | 3660621 | 73 | 39 | 10 / 9 |
| apple2orange.t7 | 9d4b34559d4d8350 | 23026590 | 1286 | 752 | 100 / 108 |
| bedrooms_4_net_G.t7 | b1950fd39a6a9f31 | 14328096 | 128 | 68 | 15 / 14 |
| celebA_25_net_G.t7 | 1f7c9f7bc0845cfc | 14328096 | 128 | 68 | 15 / 14 |
| cunet_art_14l_scale2.0x_model.t7 (ASCII) | 430d95be87e59efe | 27592163 | 742 | 310 | 90 / 99 |
| Helen_8x.t7 (nngraph) | 182d3148ec73211c | 21765279 | 5604 | 2473 | 394 / 438 |
| inception.t7 | 166459e6038db9d7 | 9797518 | 1703 | 989 | 150 / 170 |
| net_kitti2015_fast_-a_train_all.t7 (ASCII) | cc43b4cebbdcb6be | 1518843 | 97 | 60 | 9 / 8 |
| net_kitti2015_slow_-a_train_all.t7 (ASCII) | 7b581da473feb38c | 11775056 | 184 | 118 | 18 / 16 |
| openface.nn4.small2.v1.t7 | 9b72d54aeb24a64a | 31510785 | 1636 | 1037 | 144 / 160 |
| rnnTracker_r300_l1_n1_m1_d4.t7 (nngraph) | 0e079cf519f0acdb | 1567381 | 917 | 112 | 38 / 38 |
| siam_liberty.t7 | bbf88b64146b2814 | 8335922 | 173 | 90 | 24 / 23 |
| vgg.t7 | b7712b53c0e3e619 | 14227779 | 340 | 210 | 38 / 37 |
| tests/data/torch7/tiny.t7, tiny_ascii.t7, gmodule.t7 | generated | 2532, 1739, 2384 | 45, 45, 50 | 10, 10, 1 | 6 / 6, 6 / 6, 3 / 2 |
