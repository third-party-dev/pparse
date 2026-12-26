# FORMAT: espdl

Status: graph   Updated: 2026-12-23
(graph = checked on public esp-dl models, see Implementation; no encrypted sample)
Blocked: partly encrypted by design: an AES-128-CTR payload option exists with a key that is not in the file (see Companion files)
Producer(s): ESP-PPQ (`esp-ppq`, `esp_ppq/parser/espdl_exporter.py`, `espdl/helper.py` `save`), ESP-DL's `pack_espdl_models.py`        Extensions: `.espdl`        Backlog: TASK-98

Resolution: ESP-DL is Espressif's on-device inference library for ESP32-class chips; its model file is
`.espdl`. Three container generations share the extension: **EDL1** and **EDL2** (one model: a small header
and a FlatBuffers `espdl.Model` whose schema mirrors ONNX) and **PDL1/PDL2/PDL3** (a package of several
models, each an EDL model). The loader (`esp-dl/fbs_loader/src/fbs_loader.cpp`) selects the generation from the
first four ASCII bytes. Netron reads EDL2 only. Found missing by the Netron gap list (TASK-81).

Priority note: Phase A: status=researched schema=official netron=yes samples=none blockers=encrypted(optional payload) family=FlatBuffers (+16-byte header) effort=S

## Sources
| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| https://raw.githubusercontent.com/espressif/esp-dl/master/esp-dl/fbs_loader/espdl.fbs (accessed 2026-12-09; 3349 bytes, sha256 ac6aa1f327c9...) | official | schema `namespace espdl`, `root_type Model` (l.215), no `file_identifier`; enums `Version`, `AttributeType`, `TensorDataType`, `DataLocation`, `DimensionValueType`; tables `Model`, `Graph`, `Node`, `Tensor`, `ValueInfo`, `Attribute`, `TensorAnnotation`, `Function`, ...; `struct AlignedBytes (force_align: 16)` | esp-dl repo license MIT (GitHub API, last push 2026-12-04) |
| https://raw.githubusercontent.com/espressif/esp-ppq/master/esp_ppq/parser/espdl/helper.py (accessed 2026-12-09), functions `save` (l.682-694) and `aes_encryptor`/`aes_decryptor` (l.660-680) | official (the writer) | the **EDL2 header**: `"EDL2"`, u32 encrypt flag, u32 data length, 4 zero bytes, then the data; AES-128 in CTR mode with the fixed IV bytes 16..31 and a random 16-byte key that is only logged | esp-ppq license: Apache-2.0 per its LICENSE file (head read) |
| https://raw.githubusercontent.com/espressif/esp-dl/master/esp-dl/fbs_loader/src/fbs_loader.cpp (accessed 2026-12-09) | official (the reader) | format sniffing (`EDL1`, `PDL1`, `EDL2`, `PDL2`, `PDL3`, l.150-180), PDL3 header offsets (l.66-73), AES-CTR decrypt with mbedTLS/PSA, per-model offset lookup (`get_model_offset_by_index`, l.183-) | only the header-related parts were read |
| https://raw.githubusercontent.com/espressif/esp-dl/master/esp-dl/fbs_loader/pack_espdl_models.py (accessed 2026-12-09) | official (the packer) | PDL3 package layout and the SHA-256 rule (l.96-166); EDL2 models padded to a multiple of 16 bytes (l.67-69) | |
| Netron `source/espdl.js` (403 lines), `source/espdl-schema.js` (329), `source/espdl-metadata.json` (local checkout 280e6cc7, accessed 2026-12-09) | RE (third-party reader) | detection: extension `.espdl` and `EDL2` in the first 4 bytes of >= 16 (`espdl.js:5-21`); FlatBuffers opened at offset 16 (l.27); ONNX-like model/graph/node construction | MIT. Registered `['.espdl']`, signature `/^EDL2/` at `view.js:7343`. Netron ignores the encrypt flag |
| esp-dl `docs/en/api_reference/flatbuffers_api.rst` and `tools/agents/skills/espdl-quantize/...` | official | listed in the repo tree, **not read** | |

Netron reader: yes.

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| `EDL1` | older ESP-PPQ | layout not read; the loader treats EDL1 and PDL1/PDL2 headers as word-indexed with `model_num` at word 1 and entries from word 2 (`fbs_loader.cpp` l.127-148), so EDL1 is probably a package-like header: **unconfirmed** | none |
| `EDL2` | ESP-PPQ current | 16-byte header; data padded to 16 bytes by the packer; the FlatBuffers raw tensor data is 16-byte aligned (`AlignedBytes`) | none |
| `PDL1`, `PDL2` | ESP-DL packages | same word-indexed header as above (`model_num` at byte 4, entries from byte 8, 3 words each): **unconfirmed** | none |
| `PDL3` | current packer | 60-byte header with package version string, size and SHA-256 | none |

`Version` enum in the schema: `_START_VERSION = 0`, `IR_VERSION_2023_12_22 = 1`; `Model.ir_version` carries it (Netron shows `ESP-DL v<ir_version>`).

## Samples
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| none local; none located | | | | | | |

The ESP-DL repo and Espressif's model collections ship pre-built `.espdl` files (not located or checked here). Generate small ones by quantizing a tiny ONNX/PyTorch model with ESP-PPQ (`esp_ppq` `espdl_quantize_*` API, see `esp_ppq/samples/quantize_torch_model_espdl.py`; PyTorch CPU wheel only). ESP-PPQ also writes `<name>.info` (printable graph) and `<name>.json` (quantization config) next to the model when `export_config` is on (`espdl_exporter.py` l.300-330): handy oracle files.

## Schema and family
- Schema: official `.fbs`, MIT, shippable under `data/fbs/espdl/` (3349 bytes). ONNX-shaped: `Model{ir_version, opset_import, producer_name, producer_version, domain, model_version, doc_string, graph, metadata_props, functions}`.
- Netron reader: yes.
- Family (§4): FlatBuffers with a fixed header in front (the FlatBuffers root is at +16, so every FlatBuffers offset is relative to the buffer start, not the file start: use `source_window(...)`, §8.3); package variants are a partitioned container (`lazy/om` pattern).

## Identification
- Magic / signature (source-stated): ASCII `EDL2` (also `EDL1`, `PDL1`, `PDL2`, `PDL3`) at offset 0.
- Cheap structural checks (<=4 KiB head), EDL2: u32 at 4 is 0 or 1 (encrypt flag); u32 at 8 equals `file_size - 16` (writer's `len(data)`; the packer may pad: then `<=`); if the flag is 0, a FlatBuffers root offset u32 at 16 in range. PDL3: u32 at 20 equals the package size, `model_num` at 56, each model entry's offset 16-byte aligned and inside the file.
- Distinguish from: other `.espdl`-less FlatBuffers files by the ASCII magic; EDL2 vs PDL3 by the magic.
- Probe design: Rank.STRUCTURE for `EDL2` with the length check; `EDL1`/`PDL*` as MAGIC until their layouts are confirmed. `.espdl` extension as a weak signal.

## File map
EDL2 (from `helper.py:682-694`; unconfirmed on a sample):

| Offset | Length | Name | Type/Encoding | Evidence | Parsed? |
| --- | --- | --- | --- | --- | --- |
| 0 | 4 | magic | ASCII `EDL2` | source | no |
| 4 | 4 | encrypted | u32 LE, 1 if the data is AES-encrypted | source | no |
| 8 | 4 | data_length | u32 LE, `len(data)` | source | no |
| 12 | 4 | reserved | the writer emits 4 zero bytes (`struct.pack("x") * 4`); never read by the loader as far as seen | source; bytes unconfirmed | no |
| 16 | data_length | model | FlatBuffers `espdl.Model` (flag 0) or ciphertext of it (flag 1) | source | no |
| after data | rest | trailing bytes | when the packer pads to 16, the pad value is not stated in what was read | unknown | no |

PDL3 (from `pack_espdl_models.py` l.96-166 and `fbs_loader.cpp` l.66-73): `magic` `PDL3` at 0; `package_version` char[16] at 4 (NUL-terminated, max 15 chars); `package_size` u32 at 20; `package_sha256` 32 bytes at 24 (SHA-256 of `package[0:package_size]` with these 32 bytes treated as zero); `model_num` u32 at 56; then `model_num` entries of 12 bytes from offset 60: (`model_data_offset` u32, 16-byte aligned; `name_offset` u32; `name_length` u32); then the names, then fill up to the first model, then each model as a complete EDL2 image. The fill value is a `struct.pack("x")` zero in the packer source; keep it opaque until a sample confirms.

## Structures
FlatBuffers tables from `espdl.fbs` (field order as in the file): `Model` (root): ir_version:int32, opset_import:[OperatorSetId], producer_name, producer_version, domain, model_version:int64, doc_string, graph:Graph, metadata_props:[StringStringEntry], functions:[Function]. `Graph`: node:[Node], name, initializer:[Tensor], doc_string, input:[ValueInfo], output:[ValueInfo], value_info:[ValueInfo], quantization_annotation:[TensorAnnotation], test_inputs_value:[Tensor], test_outputs_value:[Tensor]. `Tensor`: dims:[int64], data_type:TensorDataType, float_data, int32_data, string_data, int64_data, name, doc_string, **raw_data:[AlignedBytes]**, external_data:[StringStringEntry], data_location:DataLocation (DEFAULT 0, EXTERNAL 1), double_data, uint64_data, **exponents:[int64]**.

## Tensors
- Metadata and data in `Graph.initializer` (`Tensor`), ONNX-style: dims, `data_type` (`TensorDataType`: UNDEFINED 0, FLOAT 1, UINT8 2, INT8 3, UINT16 4, INT16 5, INT32 6, INT64 7, STRING 8, BOOL 9, FLOAT16 10, DOUBLE 11, UINT32 12, UINT64 13; no int4/bf16 in this schema), data in `raw_data` (a vector of 16-byte aligned 16-byte blocks: so the payload length is a multiple of 16 and the true byte length must be computed from dims x dtype size) or typed arrays.
- Quantization: `exponents:[int64]` on `Tensor` and `ValueInfo` (ESP-DL quantizes with power-of-two scales: the exponent is the scale; semantics beyond that are not researched), `Graph.quantization_annotation`.
- External data: `data_location == EXTERNAL` with `external_data` key/value entries (ONNX convention: location, offset, length); whether ESP-DL files ever use it is not known.

## Graph
- ONNX-shaped: `Node{op_type, input, output, attribute, name, domain, ...}` (see `espdl.fbs` l.80-89), edges by **tensor name**, graph inputs/outputs as `ValueInfo`, subgraphs through `Attribute` graph types and `Function`.
- Operators are ESP-DL's set (Netron resolves `op_type` against `espdl-metadata.json`); the set is documented in esp-dl's `operator_support_state.md` (listed, not read).
- `test_inputs_value`/`test_outputs_value` embed reference tensors used for on-device self-test.

## Provenance metadata
`producer_name`, `producer_version`, `domain`, `model_version`, `doc_string`, `metadata_props` (key/value; Netron lists them), `ir_version`; PDL3 `package_version` and SHA-256.

## Companion files and dependencies
- **Encryption**: flag 1 means AES-128-CTR with a fixed IV (bytes 16..31) and a 16-byte key printed at export time and compiled into the firmware. The key is not in the file and is not public: treat the payload as `encrypted` (opaque), never attempt recovery (§3). Record the case on TASK-8 (`pparse decryption`) when this is implemented.
- Sidecars written by ESP-PPQ: `<name>.json` (quantization config) and `<name>.info` (text graph dump): not part of the model, useful as oracles.
- Containers: none missing (FlatBuffers parser exists). PDL packages need a small package-table state (children are EDL2 images, to be re-identified by the scanner).

## Schemas
Not shipped in this pass. Proposed: `data/fbs/espdl/espdl.fbs` from esp-dl master (pin a tag) plus rendered `schema.json`.

## Inferences
| Claim | Evidence | Counter-evidence checked |
| --- | --- | --- |
| EDL2 = 16-byte header + FlatBuffers `espdl.Model`, header `EDL2 | flag | length | 4 zero bytes`. | E5-from-source: writer (`helper.py`) and Netron (`espdl.js:27`, FlatBuffers at 16) agree; not seen on bytes. | Netron never reads the flag or the length |
| The payload can be AES-CTR encrypted with an out-of-file key. | E5-from-source: writer `aes_encryptor`, loader `fbs_loader_aes_crypt_ctr`. | none |

## Open questions / next session
- Get an EDL2 sample (public Espressif model or one built with ESP-PPQ) and confirm: flag, length (== size - 16 or padded?), bytes 12..15, FlatBuffers root at 16, the first 4 KiB.
- EDL1 / PDL1 / PDL2 layouts: read `fbs_loader.cpp` `get_model_offset_by_index` and the older ESP-PPQ writer.
- `.espdl` files that mix several models: how common are PDL packages versus single models in the wild?
- `Tensor.exponents` semantics and whether `raw_data` is stored in an ESP-DL specific layout (channel-last, padded to the vector width): read the esp-dl docs and `espdl_exporter` layout patterns.
- Does the packer pad EDL2 data, and with which byte? (Needed for a coverage figure.)

## Test vectors
Public esp-dl test and release models (MIT), read from `ESPDL_SAMPLE_DIR`; packages written by the official
`pack_espdl_models.py`. Results are under Implementation. Not covered: encrypted payloads, producer-written EDL1/PDL1.

## Implementation (2026-12-22)

Code: `lazy/espdl` (EDL1/EDL2 header + FlatBuffers model, PDL1/2/3 package table), `view/espdl.py`,
`data/fbs/espdl/` (official `espdl.fbs`, MIT); CLI `pparse espdl view`.

Confirmed on public esp-dl test and release models (MIT; `ESPDL_SAMPLE_DIR`), upgrading the source-only claims:
- EDL2: `magic, u32 0, u32 file_size - 16, four zero bytes`, FlatBuffers at 16 (E3, 8 files).
- `raw_data` is a vector of 16-byte structs; the tensor is its first `prod(dims) x width` bytes. Tensor bytes
  reported by pparse equal the file bytes.
- `producer_name` is absent in those files.
- **Open:** two `RotaryEmbedding_*_sin/cos_cache` tensors in `ltdetrv2_s_512` store 80 bytes for a 65,600-byte
  shape. They are reported with `stored_bytes` and no data.
- PDL2/PDL3 checked on packages written by the official `pack_espdl_models.py`; EDL1/PDL1 only from
  `fbs_loader.cpp` (test builds an EDL1 header by hand). No encrypted sample; flag 1 gives an `encrypted` region.

Shared change: `lazy/flatbuffers` now reads a vector of structs that hold one fixed byte array as a byte blob
(deferred above `defer_bytes`); before, it raised on this schema.
Weight layout (`doc_string` "layout ==> ...") is not converted. PDL SHA-256 is checked by `verify_package()`.
