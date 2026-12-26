# FORMAT: pytorch

Resolution: "pytorch" covers a **family** of PyTorch artifacts, all built on Python `pickle`: (1) `torch.save` zip checkpoints (`.pt`/`.pth`/`.bin`, member `data.pkl` + `data/<n>` blobs), (2) the legacy non-zip `torch.save` stream (magic-number pickle, pre-1.6 default), (3) TorchScript `torch.jit.save` zips (same zip layer, plus `code/`, `constants.pkl`), (4) PyTorch Mobile `.ptl` (FlatBuffers `PTMF` per Netron; a zip form with `bytecode.pkl` is unconfirmed), (5) `torch.export` `.pt2` archives (zip with JSON graph + weights), (6) `torch.package`. ExecuTorch `.pte` and legacy Lua Torch7 `.t7` are *different* formats with their own docs (linked below). `ident/extensions.py:642-656` lists 40+ extensions under `pytorch` (e.g. `.h5`, `.t7`, `.trt`, `.tar`, `.zip`, `.pb`, `.params`); most are not PyTorch (`.t7` is Torch7, see FORMAT-torch.md; `.h5` is HDF5/Keras).

Status: complete for torch.save (zip and legacy), TorchScript, PyTorch Mobile (zip and FlatBuffers), torch.package tensors and torch.export   Updated: 2026-12-23
Blocked: none
Producer(s): PyTorch `torch.save` / `torch.jit.save` / `torch.export.save`, Ultralytics (local sample), Hugging Face `transformers` (`pytorch_model.bin`)        Extensions: .pt .pth .bin .ptl .pt2 (+ others, see Resolution)        Beads: yannt-7ay

Siblings (linked, not duplicated): [FORMAT-torch.md](FORMAT-torch.md) (legacy Lua Torch7 `.t7`, a different format), [FORMAT-executorch.md](FORMAT-executorch.md) (`.pte`, FlatBuffers), [FORMAT-transformers.md](FORMAT-transformers.md) (HF repo layout; `pytorch_model.bin` shards are this format), [FORMAT-numpy.md](FORMAT-numpy.md) (`.npy` object arrays share the pickle-parser gap).

Priority note: highest-value format in the set (checkpoints are the bulk of public model files) and a parser already exists; Phase B should first fix tensor metadata correctness (shape/stride/offset, dtype table incl. v3/untyped storages), then broaden pickle opcode coverage, then add the legacy stream and TorchScript/`.pt2` siblings. Phase A line is appended to TASK-80.

## Sources
| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| https://raw.githubusercontent.com/pytorch/pytorch/main/torch/serialization.py (main @ ff6cc28c8aa4, 2250 lines, accessed 2026-12-04) | official | constants `MAGIC_NUMBER` l.65, `PROTOCOL_VERSION` l.66, `STORAGE_KEY_SEPARATOR` l.67; legacy writer l.1090-1180; zip writer `_save` l.1195-1280 (members `data.pkl`, `.format_version`, `.storage_alignment`, `byteorder`, `data/<key>`); zip reader `_load` l.1982-2140; legacy reader l.1860-1905; TorchScript test `constants.pkl` l.2250 | BSD-3-Clause |
| .../caffe2/serialize/inline_container.{h,cc} (accessed 2026-12-04) | official | the C++ zip layer: 64-byte record alignment (`getPadding`, h:301, cc:265-290), zip64 writer (cc:771), `version` / `.data/version` choice (cc:203-207, 856-866), `byteorder` record (cc:869-878), `.data/serialization_id` (h:97, cc:930-950), old-preview magic `PYTORCH1` rejected (cc:149-157) | BSD-3-Clause |
| .../caffe2/serialize/versions.h (accessed 2026-12-04) | official | file format version history, min/max supported 1/10 (l.7-9), produced 10 (l.76), min produced 3 (l.81), bytecode versions (l.117-130) | BSD-3-Clause |
| .../torch/storage.py l.549-612 | official | which dtypes are legacy `<X>Storage` classes (`_dtype_to_storage_type_map`) and which are serialized as `UntypedStorage` + dtype (`_new_dtypes`) | BSD-3-Clause |
| .../torch/_utils.py l.252-300, 473 | official | `_rebuild_tensor_v2` / `_v3` / `_rebuild_qtensor` / `_rebuild_parameter` argument order | BSD-3-Clause |
| .../torch/_tensor.py l.496-530 | official | when a tensor pickles as v2 (typed storage) versus v3 (untyped storage + dtype) | BSD-3-Clause |
| .../torch/csrc/serialization.cpp l.236-340 | official | legacy per-storage record: optional `int64` element count then little-endian elements | BSD-3-Clause |
| .../c10/core/ScalarType.h l.105-153 (`AT_FORALL_SCALAR_TYPES_WITH_COMPLEX_AND_QINTS`) | official | full ScalarType enum with numeric ids 0-47 (see Tensors) | BSD-3-Clause |
| Netron `source/pytorch.js` (2815 lines, local checkout dd82f5d) | RE (third-party reader) | **Netron has a reader**: detection of Zip (l.1333-1395), legacy Pickle by 14-byte signature (l.1190-1200), legacy Tar `v0.1.1` (l.1162-1187), Mobile FlatBuffers `PTMF` (l.1301-1331), `model.json` (l.1397+), TorchScript IR text (l.1466), shard Index (l.1497), `.pt2`/ExportedProgram (l.1554+) | MIT. Bundled schema `source/pytorch-schema.js` (350 lines, FlatBuffers mobile module, identifier `PTMF` l.326-327), `pytorch-proto.js` (976 lines, protobuf for the old `model.json` form), `pytorch-metadata.json` |
| .../torch/csrc/jit/docs/serialization.md (accessed 2026-12-04, fetched summary only) | official | TorchScript archive: `code/` (Python-like source per qualified name, each with a `.debug_pkl`), `data.pkl` (module state without tensors), `constants.pkl` (tuple of tensor constants, referenced as `CONSTANTS.cN`, loaded first), `data/` (raw tensors) | BSD-3-Clause; `extra/`, `version`, `bytecode.pkl` are not described there |
| .../torch/csrc/export/pt2_archive_constants.h l.8-62 (raw, accessed 2026-12-04) | official | `.pt2` member names: `archive_format` = `pt2` (l.11-12), `archive_version` = `0` (l.14-15), `models/{name}.json` (l.27), `data/weights/` + `weight_` prefix + `{name}_weights_config.json` (l.33-36), `data/constants/` + `tensor_` / `custom_obj_` prefixes (l.39-46), `data/sample_inputs/` (l.48), `data/aotinductor/` (l.29), `data/executorch/` (l.54), `extra/module_info.json` (l.57), `xl_model_weights/` (l.61) | BSD-3-Clause |
| Existing pparse parser: `src/thirdparty/pparse/lazy/pytorch/`, `view/pytorch.py`, `lazy/pickle/`, `lazy/zip/`, `docs/notes/pytorch-view.md`, `docs/notes/model-attrs.md` | in-repo | what is already implemented (see Schema and family) | |

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| Legacy tar (`pytorch.Tar`, members `pickle`, `storages`, `tensors`) | torch 0.1.1 (Netron l.1162-1187 names it "v0.1.1") | oldest; unconfirmed beyond Netron's label | none |
| Legacy pickle stream (`pytorch.Pickle`) | torch 0.1.10 up to the zip switch (Netron l.1190-1217 label "v0.1.10"; `serialization.py` `_legacy_save` l.1090-1180) | magic + protocol + sys_info + object + key list + raw storages | none |
| Zip, record `version` (torch.save writes 3 via `kMinProducedFileFormatVersion`, versions.h:81) | torch >= 1.6 (default zip; version label unconfirmed, source for "1.6" not read) | members under `<archive>/` prefix, 64-byte aligned records | `tests/data/models/yolo/yolov5su.pt` (local) |
| Zip `.data/version` (written when file version >= 6, inline_container.cc:856-866) | TorchScript / `torch.package` (produced version 10, versions.h:76) | version record moved under `.data/` | none |
| Within zip: `.format_version` = "1" (serialization.py:1267) and `.storage_alignment` (l.1268-1270) | recent main only | comment l.1262-1266: v1 = storage order changed, v2 = storage_alignment record added; code still writes "1" (comment/code disagree, unresolved) | none |
| File format version history 1-10 | versions.h:30-76 | 4/5 op semantics, 6 `./data/version`, 7 upgrader design, 8-10 linspace/logspace/gelu | n/a |

## Samples
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| `tests/data/models/yolo/yolov5su.pt` (PKG-relative) | 054272ddbbb3035cea7ff6b97e5becea63d2cc57a4f06a2a8133f4d1a56e74ed | 18,581,255 | zip, 435 entries, zip64 EOCD | Ultralytics YOLOv5su (pickle header says `version 8.0.22`, license `AGPL-3.0`, date 2023-01-29) | AGPL-3.0 per the pickle header; do not redistribute | Ultralytics `torch.save` of a `DetectionModel` (full pickled model, protocol 2) |
| `tests/data/pytorch/branch.pt` | 09842570f84c27aa... | 3926 | TorchScript, `if` and `for` | generated here | ours | `tests/labs/pytorch/make_samples.py`, torch 2.7.1+cpu |
| `tests/data/pytorch/checkpoint.pt` | b57d71b751c452fe... | 6517 | model + optimizer dict | generated here | ours | `tests/labs/pytorch/make_samples.py`, torch 2.16.0+cpu |
| `tests/data/pytorch/checkpoint_p4.pt` | c18fb2240a4452a0... | 6266 | same, pickle protocol 4 | generated here | ours | `tests/labs/pytorch/make_samples.py`, torch 2.16.0+cpu |
| `tests/data/pytorch/dtypes.pt` | 94cb31cbf9f2bace... | 9321 | 29 dtypes | generated here | ours | `tests/labs/pytorch/make_samples.py`, torch 2.16.0+cpu |
| `tests/data/pytorch/export.pt2` | 6ab606684b853b95... | 18606 | torch.export | generated here | ours | `tests/labs/pytorch/make_samples.py`, torch 2.16.0+cpu |
| `tests/data/pytorch/export27.pt2` | db2ccd3c9b589fcd... | 9108 | torch.export of 2.7 (nested .pt) | generated here | ours | `tests/labs/pytorch/make_samples.py`, torch 2.7.1+cpu |
| `tests/data/pytorch/layouts.pt` | 164d96c035c992df... | 4229 | quantized, sparse, parameter | generated here | ours | `tests/labs/pytorch/make_samples.py`, torch 2.16.0+cpu |
| `tests/data/pytorch/lite.ptl` | d1d67d0c79ff700f... | 4863 | mobile zip | generated here | ours | `tests/labs/pytorch/make_samples.py`, torch 2.7.1+cpu |
| `tests/data/pytorch/lite_fb.ptl` | 3afe740775047613... | 7872 | mobile FlatBuffers | generated here | ours | `tests/labs/pytorch/make_samples.py`, torch 2.7.1+cpu |
| `tests/data/pytorch/module.pt` | 76c747c52cca4ae5... | 4558 | pickled module | generated here | ours | `tests/labs/pytorch/make_samples.py`, torch 2.16.0+cpu |
| `tests/data/pytorch/module_legacy.pt` | 1907038b66a49386... | 17565 | pickled module, legacy stream | generated here | ours | `tests/labs/pytorch/make_samples.py`, torch 2.16.0+cpu |
| `tests/data/pytorch/script.pt` | b754ab660817fe1d... | 11066 | TorchScript, extra file | generated here | ours | `tests/labs/pytorch/make_samples.py`, torch 2.7.1+cpu |
| `tests/data/pytorch/traced.pt` | 3c9e0d4bd7edb3b6... | 11377 | TorchScript, traced | generated here | ours | `tests/labs/pytorch/make_samples.py`, torch 2.7.1+cpu |
| `tests/data/pytorch/views.pt` | 3246819fa7a5c766... | 2819 | views of shared storage | generated here | ours | `tests/labs/pytorch/make_samples.py`, torch 2.16.0+cpu |
| `tests/data/pytorch/views_legacy.pt` | 3bdd1e8fd9eec050... | 1137 | same, legacy stream | generated here | ours | `tests/labs/pytorch/make_samples.py`, torch 2.16.0+cpu |

Also read, not copied: 144 `.pt`/`.pth`/`.ptl`/`.ff` fixtures of the PyTorch repository at 80451dcc395 (TorchScript versions 1 to 10, mobile bytecode
4 to 8, `PTMF`, `torch.package`), `yolov5su.torchscript`, a 438 MB BERT state dict, and the five `.bin` shards of `hf-internal-testing/tiny-random-bert-sharded`.

## Schema and family
- Schema: none for the main formats (pickle + zip are self-describing; the object classes are defined by Python code, not a schema). Unofficial/official sub-schemas: FlatBuffers `PTMF` mobile module (official `.fbs` in pytorch repo, mirrored as Netron `pytorch-schema.js`, MIT; not read in this pass), `torch.export` JSON schema (`schema_version`, `graph_module`; defined in `torch/_export/serde/schema.py`, not read in this pass), old protobuf `model.json` (Netron `pytorch-proto.js`).
- Netron reader: yes (`source/pytorch.js`, `pytorch-schema.js`, `pytorch-proto.js`).
- Family (§4 catalog): "Zip of pickles + `data/<n>` blobs". Parser to copy: `lazy/pytorch` (it already is that parser), `lazy/zip`, `lazy/pickle`.
- Parser: `lazy/pytorch` (`state.py` zip and legacy states, `walk.py` object walk, `meta.py` tables), `lazy/pickle` (all opcodes of
  protocols 0-5 except the out-of-band buffers), `lazy/flatbuffers` with `PYTORCH_MOBILE_OPTIONS`. Views: `view/pytorch.py`, `view/torchscript.py`.
- Root value: `kind`, `tensors`, `storages`, `aliases`, `problems`, and per container `zip`, `by_fname`, `pickles`, `pkl`, `nested`, `system`, `keys`.

## Identification
- Zip checkpoint magic: `PK\x03\x04` at 0 (local file header). Discriminator: a member named `data.pkl` or `<archive>/data.pkl` (STRUCTURE; as in the existing `probe`). The archive prefix is a single top-level directory: the reader takes it from the first entry's name up to the first `/` (`inline_container.cc:166-182`, error if the first entry is not in a subdirectory); the file writer uses the file's basename without extension (`basename`, cc:73-92; local sample: `yolov5su/`), and the in-memory/buffer writer uses the literal `archive` (cc:713).
- TorchScript: same zip plus `constants.pkl` and `code/` (`serialization.py:2250` tests `constants.pkl` in all records; Netron `pytorch.js:1374`). Netron treats `.data/version` without `archive_format` as `torch.package` (l.1352).
- `.pt2`: zip whose `archive_format` member is `pt2` (`pt2_archive_constants.h:11-12`; Netron `pytorch.js:1561-1566`), `archive_version` = `0` (h:14-15), `models/<name>.json`, `data/weights/`, `data/constants/`, `data/sample_inputs/`, optional `data/aotinductor/`, `data/executorch/`, `extra/module_info.json`; Netron additionally reads `byteorder` (l.1633). Netron's archive-prefix handling is for the zip reader; whether `.pt2` members sit under a top-level directory (constant `ARCHIVE_ROOT_NAME` = `package`, h:9) was not checked. Older single-model form: `serialized_state_dict.pt|.json`, `serialized_constants.*`, `serialized_example_inputs.pt`, `models/model.json` (l.1638-1642).
- Legacy non-zip: first pickle in the stream is the int `MAGIC_NUMBER = 0x1950A86A20F9469CFC6C` (`serialization.py:65`), written with `pickle.dump` protocol 2 by default (`DEFAULT_PROTOCOL = 2`, l.59): `80 02` (PROTO 2) `8a 0a` (LONG1, 10 bytes) `6c fc 9c 46 f9 20 6a a8 50 19`. Netron's signature is `80 ?? 8a 0a 6c fc 9c 46 f9 20 6a a8 50 19` (`pytorch.js:1192`, `view.js:6824`, `view.js:7144`), and `ident/extensions.py:645` has the same regex in a comment. The byte decoding (little-endian of the constant) is my arithmetic, matches Netron's signature.
- Mobile FlatBuffers: file identifier `PTMF` at offset 4 (Netron `pytorch-schema.js:326-327`, `pytorch.js:1301-1310`).
- Cheap structural checks: zip EOCD at the tail (or zip64 EOCD `PK\x06\x06` + locator `PK\x06\x07` since PyTorch writes zip64 universally, `inline_container.cc:771`); first LFH name ends with `data.pkl`; for local sample the LFH uses flag bit 3 (data descriptor), method 0 (stored), and an extra field padding the data start to a 64-byte boundary (see Inferences).
- Distinguish from: plain zip (no `data.pkl`), `.npz` (members `*.npy`, FORMAT-numpy.md), ONNX ext `.pt`/`.pth` collisions (ident lists `.pt`/`.pth` under `caffe`, `onnx`, `keras` too: `extensions.py:69, 353, 590`; a `.pt` Caffe `prototxt` is text), Torch7 `.t7` (FORMAT-torch.md), ExecuTorch `.pte` (FlatBuffers, `ET12`; FORMAT-executorch.md), HF `*.bin` that may be zip or legacy.
- Probe design: Rank.STRUCTURE for zip+`data.pkl` (exists); add Rank.MAGIC for the 14-byte legacy signature, Rank.STRUCTURE for `constants.pkl` (TorchScript), `archive_format`+`models/` (pt2), `PTMF` at 4. Weak signals: extension `.pt`/`.pth`/`.bin`/`.ptl`/`.pt2`.

## File map
Every byte is named (coverage 1.0) in all samples above. Zip kinds: local header, member, data descriptor, ..., central directory with zip64 records.

Legacy stream (E5, `serialization.py` `_legacy_save`; E4, the parts tile the file):
| Part | Content |
| --- | --- |
| pickle 1 | `MAGIC_NUMBER` |
| pickle 2 | 1001 |
| pickle 3 | system info dict |
| pickle 4 | the object |
| pickle 5 | list of storage keys, in file order |
| per key | `i64` element count, then the elements; the storage class in the persistent id gives the element size |

`PTMF`: FlatBuffers objects, 16-byte aligned storages, zero padding.

## Structures
- Zip LFH/CD/EOCD/zip64: handled by `lazy/zip` (not re-documented).
- `data.pkl` persistent-id tuple (zip format, `serialization.py:1180-1190`): `("storage", storage_type, storage_key, location, numel)` where `storage_type` is the class `torch.<X>Storage` (pickled as GLOBAL) for legacy dtypes, or `torch.UntypedStorage` for the new dtypes, `storage_key` a decimal string naming `data/<key>`, `location` e.g. `cpu`/`cuda:0`, `numel` the storage element count (bytes for untyped). The legacy stream adds a sixth element `view_metadata` (`l.1157-1166`).
- Tensor reduce: `torch._utils._rebuild_tensor_v2(storage, storage_offset, size, stride, requires_grad, backward_hooks[, metadata])` (typed storage) or `_rebuild_tensor_v3(storage, storage_offset, size, stride, requires_grad, backward_hooks, dtype[, metadata])` for dtypes in `_new_dtypes()` (`_tensor.py:502-509`, `_utils.py:252-300`). Quantized: `_rebuild_qtensor(storage, storage_offset, size, stride, quantizer_params, requires_grad, backward_hooks)` (`_utils.py:473-481`; `quantizer_params[0]` is the qscheme, per-tensor affine carries `scale, zero_point`; per-channel form not read). Parameters: `_rebuild_parameter(data, requires_grad, backward_hooks)` (`_utils.py:542`), `_rebuild_parameter_with_state` (l.552). Sparse (`_rebuild_sparse_tensor` l.378), nested (l.420), meta/no-storage (l.442), wrapper subclass (l.448), device tensors (l.424-439) also exist.
- Legacy stream (`serialization.py:1150-1180`, reader l.1880-1905): pickle(MAGIC_NUMBER); pickle(PROTOCOL_VERSION = 1001); pickle(`sys_info` dict: `protocol_version`, `little_endian`, `type_sizes{short,int,long}`); pickle(object, persistent ids as above); pickle(sorted list of storage keys); then for each key in that order the raw storage: `int64` element count (when `save_size`) then little-endian elements (`csrc/serialization.cpp:260-304, 324-344`). Whether the count is always present in torch.save: unconfirmed (reader passes `element_size` only).
- Sizes/extent: each zip record's offset+length come from the zip CD (stored, uncompressed); legacy storages are sequential after the key list, extent = 8 + numel*element_size.

## Tensors
- Metadata: in `data.pkl` as nested objects (top-level `dict`/`OrderedDict` state_dict, or a module tree: `_parameters`, `_buffers`, `_modules`), tensor name = dict key or dotted module path.
- Data: `<prefix>/data/<storage_key>`, raw little-endian (or big, see `byteorder` record: absent = little, `serialization.py:2000-2030`) elements, uncompressed, 64-byte aligned start. Several tensors may view one storage (`storage_offset`, `stride`); element byte offset = `storage_offset * itemsize`.
- dtype mapping, legacy storage class name -> registry dtype (`torch/storage.py:574-600`): `DoubleStorage` F64, `FloatStorage` F32, `HalfStorage` F16, `BFloat16Storage` BF16, `LongStorage` I64, `IntStorage` I32, `ShortStorage` I16, `CharStorage` I8, `ByteStorage` U8, `BoolStorage` BOOL, `ComplexDoubleStorage` (complex128: two F64 interleaved), `ComplexFloatStorage` (complex64), `QInt8Storage` (I8 payload + scale/zp), `QUInt8Storage` (U8 + scale/zp), `QInt32Storage` (I32 + scale/zp), `QUInt4x2Storage` (two 4-bit values per byte), `QUInt2x4Storage` (four 2-bit values per byte). The pparse map (`meta.py`) has only the first ten of these, minus complex and quantized.
- dtype list for the registry, serialized as `UntypedStorage` plus a `dtype` argument to `_rebuild_tensor_v3` (`storage.py:549-570`): `float8_e5m2`, `float8_e4m3fn`, `float8_e5m2fnuz`, `float8_e4m3fnuz`, `float8_e8m0fnu`, `float8_e5m3fnu`, `float4_e2m1fn_x2` (two 4-bit per byte), `bits8`, `bits16`, `bits1x8`, `bits2x4`, `bits4x2`, `complex32` (ComplexHalf), `bcomplex32`, `uint16`, `uint32`, `uint64`. Complete ScalarType ids from `ScalarType.h:105-153`: 0 Byte, 1 Char, 2 Short, 3 Int, 4 Long, 5 Half, 6 Float, 7 Double, 8 ComplexHalf, 9 ComplexFloat, 10 ComplexDouble, 11 Bool, 12 QInt8, 13 QUInt8, 14 QInt32, 15 BFloat16, 16 QUInt4x2, 17 QUInt2x4, 18 Bits1x8, 19 Bits2x4, 20 Bits4x2, 21 Bits8, 22 Bits16, 23 Float8_e5m2, 24 Float8_e4m3fn, 25 Float8_e5m2fnuz, 26 Float8_e4m3fnuz, 27 UInt16, 28 UInt32, 29 UInt64, 30-36 UInt1..UInt7, 37-43 Int1..Int7, 44 Float8_e8m0fnu, 45 Float4_e2m1fn_x2, 46 BComplex32, 47 Float8_e5m3fnu. The ids are in-memory enum values; they are not written in a `torch.save` checkpoint (the pickle stores class/dtype names; I did not check how `torch.dtype` is pickled in `_rebuild_tensor_v3`'s `dtype` argument: probably `torch.float8_e4m3fn` as a GLOBAL, unconfirmed).
- Decision-2 friction: needs F8 variants (e5m2, e4m3fn, e5m2fnuz, e4m3fnuz, e8m0fnu, e5m3fnu), F4x2, complex (C64/C128/C32), U16/U32/U64, sub-byte ints/bits, and "quantized tensor = storage dtype + qscheme + scale/zero_point (+ axis) metadata" as a separate concept, not just a dtype name.
- Quantization params: in the pickle (the `quantizer_params` tuple), not in the storage.

## Graph
- **Checkpoint, legacy, pickled module**: no operators in the file (`forward` is Python code elsewhere). `modules()` gives the module tree.
- **TorchScript and mobile zip** (`view/torchscript.py`): `code/<qualified name>.py` is parsed with `ast`, never run. From `forward`, calls to submodules and to
  functions in the archive are followed (what PyTorch calls inlining); every other call is a node. `if`/`for`/`while` are `prim::If`/`prim::Loop` nodes; the
  nodes of their bodies carry `parent` and `block`. Submodules whose name is no identifier are read as `getattr(self, "0")`.
- **torch.export**: `models/<name>.json` (2.8+) or `serialized_exported_program.json` (2.1 to 2.7). Edges are names (`as_tensor.name`); the signature maps graph
  inputs to parameter names. Subgraphs (`as_graph`) become nested nodes.
- **`PTMF`**: `Function` tables hold operators and `(op, X, N)` instructions of a stack machine. Operators are listed in program order; edges are not derived.

Loop-carried values: a body's first use of a variable refers to the value before the loop, not to a phi node.

## Provenance metadata
- `serialization_id` record `.data/serialization_id`: 40 decimal digits (20-digit hash of record names + 20-digit CRC32 combination), deterministic per content (`inline_container.cc:930-950`; sample has the record, value unread).
- `version` record (file format number + `\n`, `cc:856-866`), `byteorder` (`little`/`big`), `.format_version`, `.storage_alignment`.
- User metadata lives in the pickle (Ultralytics: `date`, `version`, `license`, `docs`; transformers: none by default). TorchScript: `code/` includes producer source; extra files under `extra/` (name from `_extra_files` option, not verified).

## Companion files and dependencies
- Sharded HF checkpoints: `pytorch_model.bin.index.json` + `pytorch_model-0000N-of-0000M.bin` (each a zip checkpoint); Netron `pytorch.Reader.Index` (`pytorch.js:1497-1553`) merges them, see FORMAT-transformers.md.
- `.pt2` nests zip-of-pickles inside the outer zip (`data/weights/model.pt`).
- Containers: zip (done, incl. zip64), pickle (done, with gaps). `.ptl` FlatBuffers `PTMF` needs the existing `lazy/flatbuffers` plus the `.fbs` schema. No new pparse-cont task needed from this format; ExecuTorch `.pte` has its own task (FORMAT-executorch.md).

## Schemas
`data/fbs/pytorch_mobile/schema.fbs` is `torch/csrc/jit/serialization/mobile_bytecode.fbs` at 80451dcc395 (BSD-3-Clause, unchanged); `build.sh` renders `schema.json`.

## Inferences
| Claim | Evidence | Counter-evidence checked |
| --- | --- | --- |
| `tests/data/models/yolo/yolov5su.pt` is a `torch.save` zip checkpoint of a full pickled model | E3: first 4 KiB: `PK\x03\x04` at 0, flags 0x0808, method 0, first member `yolov5su/data.pkl`, data start at 64, pickle header `80 02 7d 71 00 28 58 04 00 00 00 date ...` (PROTO 2, dict), GLOBAL `cultralytics.nn.tasks DetectionModel`, `torch._utils _rebuild_tensor_v2`, `torch HalfStorage`/`LongStorage`, `torch.nn.modules.*`. Last 4 KiB: EOCD `PK\x05\x06` at tail offset 4074 (entries 435, CD size 27309); preceded by zip64 EOCD `PK\x06\x06` and locator `PK\x06\x07` (76 bytes, the CD offset field 0x011b1bf8 + 76 + CD size + 22 = file size); CD names end `yolov5su/data/99`, `yolov5su/version`, `yolov5su/.data/serialization_id` | `byteorder` record not seen in the tail window (older torch writer or outside the window); no `.format_version`/`.storage_alignment` (older producer) |
| Alignment padding is a zip extra field in the LFH | E3: LFH extra length 17 at entry 0, data at offset 64; extra bytes are `46 42 0d 00` (header id 0x4246 = ASCII `FB`, data size 13) followed by 13 `Z` (0x5A) fill bytes; matches `getPadding` (`inline_container.cc:283-290`; the id/fill meaning is my reading of the sample, the source for the `FB` id was not read) | only entry 0 examined |
| Tensor sizes are stored in order (the older parser reversed them) and `stride`, `storage_offset` count elements | E5 `_utils.py`; E3 oracle hashes of transposed, strided, expanded and offset views | zip and legacy |
| A storage key names `<pickle>/<key>`; mobile `bytecode.pkl` from version 5 names `constants/<n>` in full; packages use `.data/<key>.storage` | E4 on the upstream fixtures: no missing member, sizes equal | versions 4 to 8 |
| PyTorch's zip writer leaves sizes to data descriptors (flag bit 3) | E4 all samples | the stored length is the descriptor's |
| A legacy class reference may be the persistent id `("module", class, file, source)` | E5 `serialization.py`; E3 `module_legacy.pt` holds the source text | |
| ident extension list over-claims | E3 by reading `extensions.py:643`: `.h5`, `.t7`, `.trt`, `.tar`, `.zip`, `.params`, `.pb` are not PyTorch zip checkpoints | none |

## Open questions / next session
- Edges for `PTMF`: needs the number of results of each operator, which the file does not store.
- `torch.package`: storages, pickles and TorchScript inside are read; `fx-generated` graphs and the package's Python modules are only listed by `sources()`.
- Legacy tar (torch 0.1.1) and `model.json` TorchScript (before 1.3): not identified, no sample.
- Tensors stored as numpy arrays inside a checkpoint are not listed.
- `.pt2` with `data/aotinductor/` payloads: the members are children of the archive for the scanner; no sample was read.
- dtypes `int1` to `int7` and `uint1` to `uint7`: PyTorch 2.16 refuses to save them.
- The `bytecode.pkl` operators of mobile zips are not listed (the `code/` source in the same file gives the graph).

## Test vectors
`tests/unit/test_pytorch_parser.py` compares every tensor of the generated samples with `NAME.oracle.json` (dtype, shape, SHA-256 of the elements).
- `yolov5su.torchscript`: 154 tensors, 209 nodes; the `aten::` counts equal `torch.jit.load(...).inlined_graph` (76 `_convolution`, 69 `silu_`, 17 `cat`, ...).
- `tiny-random-bert-sharded`: 88 tensors, bytes equal in the `.bin` and `.safetensors` shards.
- `yolov5su.pt`: 431 tensors, 262 modules, coverage 1.0.

