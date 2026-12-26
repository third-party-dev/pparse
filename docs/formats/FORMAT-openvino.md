# FORMAT: openvino

Status: graph   Updated: 2026-12-22
(identified = XML IR head/tail and `.bin` head confirmed on one public sample; everything else from sources only)
Blocked: none for IR (`.xml` + `.bin`); compiled blobs are device/version-specific (see Distinct artifacts)
Producer(s): `openvino.convert_model` + `openvino.save_model` / `ov::serialize` / `ov::pass::Serialize` (current), Model Optimizer `mo` (legacy, up to 2023.x), `optimum-cli export openvino` (Hugging Face), `ovc`; compiled blobs: `ov::CompiledModel::export_model`, the model cache (`CACHE_DIR`), `compile_tool`        Extensions: `.xml` + `.bin` (IR); `.blob` (compiled)        Backlog: TASK-56

Resolution: `ident/extensions.py:604-617` has `'openvino': exts ['.xml', '.bin']`, note "IR files (.xml + .bin)", and a
commented `TODO: Intel OpenVINO image DNN format?` (l.216) that is unrelated. "OpenVINO" is **three** distinct file artifacts, only the first of which
the task covers:

1. **OpenVINO IR** = `<name>.xml` (topology, XML root `<net version="10|11">`) + `<name>.bin` (headerless
   raw constant data addressed by `offset`/`size` from the XML). This is a **companion-file set**, one logical model,
   two files. The `.xml` alone is a complete graph (Netron opens it without the `.bin`, `openvino.js:108-114`).
2. **Compiled-model blob** (`.blob`; cache entries, `export_model()` output, `compile_tool -o`): device-specific, version-locked, produced by a plugin
   (CPU, GPU, NPU, HETERO). **Not IR.** It is a different, plugin-defined container: the CPU one wraps an IR-like XML + weights
   with a small binary header; a new `HSM` container (magic `OVBLS`/`OVWSH`) exists in master. Netron has no reader for it.
   Treat as a separate follow-up format (see Open questions).
3. **ONNX/TF/PyTorch/etc. inputs** that OpenVINO reads directly (`ov::Core::read_model`) are other formats with their own tasks, not OpenVINO artifacts.

Netron registers `['.xml', '.bin']` for OpenVINO (`source/view.js:7322`); `.bin` is claimed by a content heuristic, not a signature, so it is
the weakest identifier in this family (see Identification).

Priority note: Phase A: status=identified schema=none netron=yes samples=public blockers=none family=Companion-file sets effort=M

## Sources
| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| https://raw.githubusercontent.com/openvinotoolkit/openvino/master/docs/articles_en/documentation/openvino-ir-format.rst (accessed 2026-12-04, 163 lines) | official | IR = `.xml` topology + `.bin` weights; `<layer>`/`<edge>` tags; example with `<net name= version="10">` (l.~30-110), `Const` refers to the `.bin` by `offset`/`size` "in bytes relative to the beginning of the file"; `<meta_data>` with `MO_version`/`cli_parameters`; ports carry precision and dims, no data nodes | the doc's own example says `version="10"`; the example is partly legacy (`<meta_data>`) vs what the serializer emits now (`<rt_info>`) |
| https://raw.githubusercontent.com/openvinotoolkit/openvino/master/docs/articles_en/documentation/openvino-ir-format/operation-sets/available-opsets.rst (2026-12-04) | official | opset1..opset16 with the OpenVINO release that introduced each (opset16: 2026.0, opset15: 2024.5, opset14: 2024.0, opset13: 2023.2, opset12: 2023.1, opset11: 2023.0, opset10: 2022.3, opset9: 2022.2, opset8: 2022.1, opset7: 2021.4 ...) | per-op specs live in `.../operation-specs/` (not read) |
| https://raw.githubusercontent.com/openvinotoolkit/openvino/master/src/frontends/ir/src/frontend.cpp (2026-12-04) | official source | IR detection: root element name `net` (case-insensitive) and `version` attribute (`get_ir_version`, l.40-50); only the first 512 bytes are parsed first (`HEADER_SIZE_LIM`, l.53), whole stream as fallback (l.78-80); supported iff `version >= 10 && version <= 11` (l.147); weights found by replacing the `.xml` extension with `.bin` if it exists (l.214-219); mmap or buffered read of the whole `.bin` (l.223-254) | Apache-2.0 |
| https://raw.githubusercontent.com/openvinotoolkit/openvino/master/src/core/xml_util/src/xml_deserialize_util.cpp (2026-12-04, 1424 lines) | official source | reader: `<layers>/<layer>` (l.949), `<edges>/<edge from-layer from-port to-layer to-port>` (l.965-966), Const requires `element_type`, `shape`, `offset`, `size` (l.890-897), range check `offset <= bin_size && size <= bin_size - offset` (l.153-154, 897), size must be >= `ceil(shape_size*bitwidth/8)` (l.903-911), string tensors decoded from the region (l.900-905), `dim` values must be >= -1 (l.1150-1158), input ports have **no** precision on read (l.1166-1170), TensorIterator/Loop `port_map`/`back_edges`/`body` (l.517-680), `rt_info` (l.1075-1082), per-layer `version` = opset name (l.1180) | Apache-2.0 |
| https://raw.githubusercontent.com/openvinotoolkit/openvino/master/src/core/src/xml_util/xml_serialize_util.cpp (2026-12-04, 1232 lines) | official source | writer: `<net name version>` (l.935-938), `<layers>`, layer `id/name/type/version` (l.995-1004), `<data>`, `<input>/<output>` `<port id precision names>` and `<dim>` (l.1016-1100), `<edges>` (l.1147-1172), `<rt_info>` (l.1179-1184, skips `version` and `__weights_path`), Const `offset`/`size` attributes (l.744-759), precision names `UNSPECIFIED/BOOL/BIN/FP16/FP32/BF16/FP64`, others upper-cased type name (`get_ir_precision_name`, l.1196), TensorIterator/Loop port maps (l.480-575) | Apache-2.0. `.bin` is written through `ConstantWriter` |
| https://raw.githubusercontent.com/openvinotoolkit/openvino/master/src/core/src/xml_util/constant_writer.cpp (2026-12-04, 162 lines) | official source | `.bin` layout: no header; each Const appended at the next multiple of its element size (`pad_to_alignment`, l.28-35, l.65; zero padding); the XML `offset` is "aligned position minus the blob start offset" (l.66-67); identical constants are **deduplicated** by hash + memcmp and share one `offset` (l.49-63, only when compression/dedup is enabled); optional fp16 compression of f32/f64 constants (l.124-160) | Apache-2.0. Facts: unaligned `bool`/`u1`/`i4` sizes use `src_type.size()`; not checked for sub-byte types |
| https://raw.githubusercontent.com/openvinotoolkit/openvino/master/src/inference/src/dev/compilation_context.cpp (2026-12-04) | official source | cache blob header: one text line `<compiled_blob ie_version= file_info= runtime_info= header_size_alignment=/>` + `\n`, then zero padding to `header_size_alignment` (l.186-231, 253-268) | Apache-2.0 |
| https://raw.githubusercontent.com/openvinotoolkit/openvino/master/src/inference/src/dev/core_impl.cpp (2026-12-04) | official source | cache read/write: header write (l.1961-1975), `is_hsm_blob` (l.401-412), HSM branch skips the XML header (l.2008-2018), blob file name `<hash>.blob` (`cache_manager.hpp:37`) | Apache-2.0 |
| https://raw.githubusercontent.com/openvinotoolkit/openvino/master/src/inference/dev_api/openvino/runtime/hsm_format.hpp (2026-12-04) | official source | HSM container: 32-byte header (`OVBLS`/`OVWSH` magic, version u16+u8, sizes, manifest offset), 32-byte manifest entries, tags model_id/model/runtime_requirements/weights/compile_options; devices cpu=1 gpu=2 npu=3 hetero=4 | Apache-2.0. Brand new (format version 1.0); contract only |
| https://raw.githubusercontent.com/openvinotoolkit/openvino/master/src/core/include/openvino/pass/serialize.hpp (2026-12-04) and `src/core/src/pass/serialize.cpp` `StreamSerialize::run_on_model` (l.186-259) | official source | single-stream model layout used by the CPU plugin blob: `[DataHeader][custom data][blobs][IR XML]`, `DataHeader` = six `size_t` (custom_data_offset/size, consts_offset/size, model_offset/size) | Apache-2.0. `size_t` width = platform width (8 on 64-bit) |
| https://raw.githubusercontent.com/openvinotoolkit/openvino/master/src/plugins/intel_cpu/src/compiled_model.cpp (l.428-452) and `src/utils/graph_serializer/serializer.{hpp,cpp}` | official source | CPU `export_model`: legacy form = runtime-requirements header (`u64 0x4F564350555F5252` "OVCPU_RR", `u32` version 1, `u64` size, ASCII string `meta=1.0;ov=<maj.min.patch>;isa=...`) then `StreamSerialize` with custom data `<cnndata><outputs/></cnndata>`; HSM form when `exportHsmFormat` | Apache-2.0. Weightless cache mode omits weights |
| Netron `source/openvino.js` (867 lines) and `source/openvino-metadata.json` (318 `"name"` entries) (local checkout dd82f5d, 2026-12-04); registered at `view.js:7322` | RE (third-party reader) | detection (`openvino.js:6-96`), XML parse into layers/edges/blobs (l.158-226), TensorIterator body/port_map (l.195-218), legacy layer-level `<blobs>` (l.186-193) and `precision` on layers (IR <= v6, comment at l.460), Const -> blob conversion (l.279-305), element types incl. `f4e2m1 f8e4m3 f8e5m2 f8e8m0 bf16 nf4 i2 i4 u1 u2 u4 bin string dynamic` (`TensorType`, l.783-822), `itemSize` table (l.641-655) | MIT. Opens `.bin` only with a sibling `.xml` (l.117-127) |
| https://huggingface.co/thenlper/gte-small/tree/main/openvino (HTTP Range reads of first and last 4 KiB, 2026-12-04) | sample | see Inferences | MIT model card |
| `ident/extensions.py:604-617` | seed | extension list, maintainer, links | see Resolution |

Netron reader: yes (`source/openvino.js`, `source/openvino-metadata.json`; no schema file, the IR is XML). Netron also contains an OpenVINO *delegate stub*
in ExecuTorch (`source/executorch.js:461-462, 1283-1294`, "OpenVINO backend not implemented"), unrelated to IR.

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| IR v10 (`<net version="10">`) | producer release range not found in sources (unconfirmed: 2020.x-2022.x era MO); still accepted by the reader (`frontend.cpp:147`) | per-op `version="opsetN"` attribute on layers, ports with `precision` on outputs, `element_type`/`shape`/`offset`/`size` on Const `<data>` (doc example, `irfmt.rst`) | none |
| IR v11 (`<net version="11">`) | producer release range not found in sources (unconfirmed: 2022.1+); current default (`ovc`/`save_model`; serializer defaults to V11 when unspecified: `src/core/src/pass/serialize.cpp:71-72, 209-210`) | Netron's note says IR <= v6 had layer-level `precision` and `<blobs>`; v10/v11 on-disk differences were not diffed | `thenlper/gte-small` (written by 2024.4.1: `Runtime_version value="2024.4.1-16618-..."`) |
| IR v2..v7 (legacy: `<net batch= name= version=>`, `<layers>`, per-layer `<blobs><weights offset size/>`) | older Model Optimizer / Inference Engine (release range unconfirmed) | Netron still reads them (`openvino.js:186-193, 460`); modern runtime does **not** (supported range is 10..11) | none |
| Compiled-blob header line (`<compiled_blob ...>`) | OpenVINO model cache (introduction version not determined) | text header, blob must match `ie_version` (runtime refuses blobs from a newer build, `core_impl.cpp:2048-2050`) | none |
| HSM v1.0 (`OVBLS`) | OpenVINO master 2026.x (first release containing it not determined) | magic-led binary container replacing the XML cache header | none |

The opset used by each layer is the `version` attribute (`opset1`..`opset16`); the file does not carry a global opset number. Release->opset mapping is in the available-opsets table (Sources).

## Samples
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| none local (`find tests -iname "*.xml" -o -iname "*.blob" -o -iname "*openvino*"` finds only unrelated Rust `.bin` files under `tests/labs/rust/`) | | | | | | |
| remote `openvino/openvino_model.xml` (thenlper/gte-small, repo sha `17e1f347...`) | not computed (first/last 4 KiB read only) | 363,114 | IR v11, "Model9274", OV 2024.4.1 | https://huggingface.co/thenlper/gte-small/resolve/main/openvino/openvino_model.xml | MIT (model card `license: mit`) | optimum-intel 1.20.1, optimum 1.23.3, transformers 4.46.2, pytorch 2.5.1 (from the XML `<rt_info>`) |
| remote `openvino/openvino_model.bin` (same repo) | not computed (head/tail read only) | 132,852,896 | FP32 weights | same | MIT | same |
| remote OpenVINO tokenizer pairs `openvino_tokenizer.xml/.bin`, `openvino_detokenizer.xml/.bin` in HF repos such as `OpenVINO/TinyLlama-1.1B-Chat-v1.0-int4-ov` (Apache-2.0 per API `cardData`) | not read | not measured | IR with extension ops (string tensors) | HF | Apache-2.0 | `openvino_tokenizers` |

- The gte-small `.bin` is 132 MB, over the 5 MB brief, so only 4 KiB Range reads were made; nothing was stored.
- Small samples: `python -c "import openvino as ov; ..."` building a one-op model and `ov.save_model(model, "t.xml")` gives a tiny `.xml` + `.bin`; or `optimum-cli export openvino` on a tiny HF model. For the CPU blob: `compiled = core.compile_model(model, "CPU")` then `compiled.export_model()`. Neither toolchain was run in this pass.

## Schema and family
- Schema: **none** for IR (no `.xsd`/`.proto`; the XML structure is defined by the C++ reader/writer only). The *per-op attribute sets* are documented in the operation specs
  (`openvino-ir-format/operation-sets/operation-specs/`, one page per op, not read). Netron's `openvino-metadata.json` (MIT) lists 318 op/type entries
  with attribute and port names and is the only machine-readable table found. A human-readable description file (YAML/JSON) can be authored from the sources above; no shippable upstream schema.
- Netron reader: yes (`source/openvino.js`).
- Family (§4 catalog): **Companion-file sets** (`.xml`+`.bin`), with an XML front half. Closest existing parser: `lazy/xml` + `view/xml.py` (an XML state machine exists)
  for the `.xml`, and the scanner `Claim` mechanism (`lib/identify.py`) for pairing; `lazy/safetensors` is the model for a headerless raw-data companion that is only addressed by offset.
  There is no `lazy/openvino`. Caveat: the XML layer is large (hundreds of KB for a transformer, 363 KB for a 12-layer BERT), so the xml parser must stay lazy/progressive.
- Compiled blobs: **none(plugin-defined binary container)** - a different family; do not copy IR logic.

## Identification
- Magic / signature (IR `.xml`): none binary. Text: optional `<?xml version="1.0"?>` then root `<net name="..." version="11">`. Confirmed on the sample: first line `<?xml version="1.0"?>`, second `<net name="Model9274" version="11">` (E2, see Inferences). The reader matches the root element name `net` (lowercased) and `version` attribute (`frontend.cpp:40-50`), accepted values 10 and 11 (l.147). Netron matches any XML whose root tag set contains `net` (`openvino.js:91-94`, `tags.has('net')`).
- Cheap structural checks (<=4 KiB head): root `<net>`; `version` in {10, 11} (older: 2..7); first `<layers>` child; layers are `type="Parameter"` first in v11 files (sample: ids 2,1,0 in file order, the id order is not file order); the `<net>` start tag is within the first 512 bytes in practice (the C++ reader relies on that but falls back to a full parse).
- Cheap tail check (<=4 KiB tail): `</edges>`, `<rt_info>` ... `</rt_info>`, `</net>` (sample, E2). Legacy MO files end with `<meta_data>`/`<cli_parameters>` instead of `rt_info` (doc example).
- IR `.bin`: **no magic, no header** (sample: first 4 KiB are packed little-endian f32, E2). Not identifiable alone. Identify by pairing with `<stem>.xml` (`frontend.cpp:214-219`, Netron `openvino.js:117-127`), then check the XML's maximum `offset+size` against the `.bin` size (the reader enforces `offset <= bin_size && size <= bin_size - offset` per Const, `xml_deserialize_util.cpp:153-154, 897`; this equality is not required: padding and dedup mean `max(offset+size) <= bin_size`).
- Netron's solo `.bin` detection is a heuristic on the first 128 bytes (all zero, or floats within +-20 with no NaN, or int pattern) plus filename allow/deny lists (`openvino.js:6-96`, includes `googlenet-v1.bin` and `text-recognition-0012.bin` as hard-coded names) - **do not copy this**: pparse should claim `.bin` only by an adjacent matching `.xml`.
- Distinguish from: other `.xml`+`.bin` pairs: ncnn (`.param`+`.bin`), Core ML `.bin`, `pytorch_model*.bin`, llama2.c `stories*.bin`: Netron excludes those by filename regex or 4-byte signature scan (`0xdeadbeef` Core ML; `0x01306b47`, `0x000d4b38`, `0x0002c056` ncnn) (`openvino.js:22-30`). Other XML dialects lack a `<net>` root (not exhaustively checked). A `.xml` with root `<net>` and `version` 10/11 is OpenVINO IR with high confidence; `version` <10 means legacy IR.
- Compiled blob: `<compiled_blob ie_version=... file_info=... runtime_info=... header_size_alignment=.../>` as the first text line (file begins with `<`), or `OVBLS` / `OVWSH` at offset 0 (HSM), or for a direct CPU `export_model` stream (no cache header) the u64 `0x4F564350555F5252` ("OVCPU_RR", little-endian bytes `52 52 5F 55 50 43 56 4F`) at 0. Distinguish from IR by first byte (`<?xml` / `<net`).
- Probe design: Rank.MAGIC for HSM and for `OVCPU_RR`; Rank.STRUCTURE for XML with root `net` and `version` 10/11 (via the xml tag scanner), and for the `<compiled_blob` line; Rank.EXTENSION for `.bin` only after a sibling `.xml` was claimed. Weak signals: extension `.xml`, element names `layers`/`edges`/`rt_info`.

## File map
**IR `.xml`** (text, unconfirmed beyond head/tail of one sample): `<?xml?>`, `<net name version>`, `<layers>` (sequence of `<layer id name type version>` each with optional `<data .../>`, `<input>`/`<output>` ports, optional `<rt_info>`, for `TensorIterator`/`Loop`/`If` also `<body>`, `<port_map>`, `<back_edges>`), `<edges>` (`<edge from-layer from-port to-layer to-port/>`), `<rt_info>` (writer: `xml_serialize_util.cpp:1179-1184`). The doc example also shows `<meta_data>` (legacy MO). Source: `irfmt.rst`, `xml_serialize_util.cpp:935-1184`.

**IR `.bin`**: sequence of Const payloads in write order, each aligned to its element size with zero padding, no table of contents; the `.xml` is the index. Overlapping/shared ranges are possible when the writer deduplicated identical constants (`constant_writer.cpp:49-63`). Unreferenced regions (padding, constants dropped after serialization) should be reported as `padding`/`opaque`. (unconfirmed on a full sample: coverage computation needs the whole XML.)

**CPU compiled blob via `export_model`** (unconfirmed, source only; all multi-byte values little-endian by platform):
| Offset | Length | Name | Type/Encoding | Evidence | Parsed? |
| --- | --- | --- | --- | --- | --- |
| 0 | 8 | runtime-requirements magic | u64 `0x4F564350555F5252` "OVCPU_RR" | `compiled_model.cpp:430` + `graph_serializer/serializer.hpp:56` | no |
| 8 | 4 | version | u32 = 1 | `graph_serializer/serializer.hpp:57` | no |
| 12 | 8 | requirements size | u64 | `compiled_model.cpp:433` | no |
| 20 | N | requirements | ASCII `meta=1.0;ov=a.b.c;isa=...` | `serializer.cpp` (`build_runtime_requirements`) | no |
| 20+N | 48 | `DataHeader` | six `size_t` (custom_data_offset, custom_data_size, consts_offset, consts_size, model_offset, model_size), offsets relative to the DataHeader start (`use_absolute_offset()` false) | `serialize.hpp:68-75`, `src/core/src/pass/serialize.cpp:186-259` | no |
| +48 | custom_data_size | custom data | XML `<cnndata><outputs/></cnndata>` (CPU) | `graph_serializer/serializer.cpp:151-154` | no |
| consts_offset | consts_size | constants | same layout as IR `.bin` | `src/core/src/pass/serialize.cpp:224-232` | no |
| model_offset | model_size | IR XML | `<net ...>`; optionally encrypted via a user callback | `src/core/src/pass/serialize.cpp:234-244` | no |
The hidden alignment of the `DataHeader` start relative to the file when a cache header (`<compiled_blob>` line) precedes is determined by `header_size_alignment`. The CPU blob thus **embeds an IR** (XML plus consts), so an IR parser could be reused for the model part.

**Cache `.blob` file (non-HSM)**: `<compiled_blob .../>\n` + zero padding to `header_size_alignment`, then the plugin's `export_model` stream (`compilation_context.cpp:211-231`).
**HSM container**: Header (32 B) | section payloads | manifest (32-byte entries) (`hsm_format.hpp:10-14, 88-98, 318-345`).

## Structures
Sources describe these; none confirmed on bytes beyond the head/tail check.

HSM header (`hsm_format.hpp:88-98`): `magic[5]` at 0 (`OVBLS` single / `OVWSH` multi, l.60-61), `version_major` u16 at 5, `version_minor` u8 at 7, `container_size` u64 at 8, `manifest_offset` u64 at 16, `manifest_size` u64 at 24; `#pragma pack(1)`, native (little) endian. Valid iff manifest_size % 32 == 0, `manifest_offset >= 32`, `manifest_offset <= container_size`, `container_size - manifest_offset >= manifest_size` (`is_valid_header_fields`, l.373-377).
HSM manifest entry (32 B, `hsm_format.hpp:318-345`): `device` u8 at 0 (0 any, 1 cpu, 2 gpu, 3 npu, 4 hetero), `tag[3]` at 1 (bit 7 of `tag[0]`, i.e. entry byte 1, = inline flag; low 23 bits = id; `SectionTag::make`, l.204), `tag_reserved[4]` at 4, then pointer mode `offset` u64 at 8, `size` u64 at 16, `pointer_reserved[8]` at 24 or inline mode 24 payload bytes at 8. Core tags: model_id=1 (inline), model=2, runtime_requirements=3, weights=4, compile_options=5; device tags start at id 0x1000. Unknown (device, tag) must be skipped.

XML IR constant element (`<data>` of `Const`): `element_type` (e.g. `f32`, `i64`), `shape` (comma list; `?` for dynamic in parameters; Const shapes are static), `offset` (decimal, bytes), `size` (decimal, bytes) - `xml_deserialize_util.cpp:890-897`, `irfmt.rst`. Port: `id`, `precision`, optional `names`, `<dim>` children (`-1` = dynamic; l.1150-1172).

## Tensors
- Metadata: per `Const` layer `<data element_type shape offset size>` plus output `<port precision names>` with `<dim>`s. Parameters carry `element_type` + `shape` in `<data>` (sample, E2). Tensors of non-Const layers have no stored data, only a type/shape per port.
- Data: companion `.bin`; `offset` is **absolute within the `.bin`** (relative to the blob start; for plain IR the blob start is 0: `constant_writer.cpp:66-67`); alignment = element size (zero padded); dedup may share ranges; length = `size` (>= ceil(numel*bitwidth/8), `xml_deserialize_util.cpp:903-911`; the Const may be larger than its shape implies).
- In legacy IR (<= v7) Netron reads `<blobs><weights offset size/>` per layer (`openvino.js:186-193`); the layout is otherwise the same raw data.
- dtype names in the XML (`element_type` and port `precision`): from the writer `get_ir_precision_name` (`UNSPECIFIED` for dynamic, `BOOL`, `BIN` for u1, `FP16`, `FP32`, `BF16`, `FP64`, else upper-cased type name `I8 U8 I16 U16 I32 U32 I64 U64 I4 U4 ...`) and from Netron's `TensorType` (l.783-822: `f4e2m1, f8e4m3, f8e5m2, f8e8m0, f16, f32, f64, fp16, fp32, fp64, bf16, nf4, i2, i4, i8, i16, i32, i64, u1, u2, u4, u8, u16, u32, u64, bool, boolean, bin, string, dynamic, unspecified`). Note Netron maps `u1` to boolean and `bin` to a 1-bit type, while the writer emits `BIN` for u1 (inconsistent; check on a sample). `Const` element_type in `<data>` is lower-case (`f32`, sample).
- Sub-byte packing: `i4/u4/u1/i2/u2/nf4/f4e2m1` pack into bytes (Netron `itemSize` 0.5/0.125/0.25, l.642-655); nibble order not found in sources, mark unknown.
- Quantization: INT8 IR uses `FakeQuantize` layers (docs page `intermediate-representation-int8-inference.rst`, not read) plus `i8/u8` weights; NNCF weight compression stores `i4/u4/nf4` weights with scale/zero-point as separate Const layers + `Convert`/`Multiply`/`Subtract`; per-tensor quant params are therefore **graph nodes**, not tensor metadata (unconfirmed, not read in sources here).
- dtype registry (decision-2): needs int2/uint2/int4/uint4/uint1(bin), float8 (e4m3, e5m2, e8m0), float4 (e2m1), nf4, bf16, string.

## Graph
- Node: `<layer id name type version>`; `type` = op name (`Parameter`, `Const`, `Convolution`, `MatMul`, `Result`, `TensorIterator`, `Loop`, `If`, ... ) and `version` = opset (`opset1`..`opset16`) - the (type, version) pair selects the op spec. Attributes in the `<data>` element as strings (`xml_deserialize_util.cpp`, Netron `openvino.js:501-640`).
- Edges: `<edge from-layer from-port to-layer to-port>` by layer id and port id; ports are numbered across inputs then outputs within a layer (sample: Convert layer has input port 0 and output port 1) - port ids are per-layer unique across both lists (doc example: layer 2 has inputs 0,1 and output 2). Netron joins by `layer:port` keys (`openvino.js:162-171`).
- Graph inputs/outputs: layers `type="Parameter"` and `type="Result"`; order of Parameters/Results in the file = model input/output order (writer emits Parameters first, `xml_serialize_util.cpp:950-959`), while `id`s are not sequential (sample ids 2,1,0).
- Subgraphs/control flow: `TensorIterator`, `Loop` (body model inside `<body>`, with `<port_map>` and `<back_edges>`; l.517-680), `If` (`then_body`, `else_body`, `then_port_map`, `else_port_map`; l.714-716, 869). Bodies are full nested `<layers>/<edges>`. This matters for decision-3: a Graph view needs nested graphs, `Const` folding (Netron inlines single-use Consts into the consuming node's inputs, `openvino.js:279-358`), and stateful ops (`ReadValue`/`Assign` variables, `Variable` attr, `xml_serialize_util.cpp:704`).
- Dynamic shapes: `-1` dims in ports (sample), `?` in Parameter `<data shape>`.

## Provenance metadata
`<net name=...>` is the model's friendly name (writer may omit it in deterministic mode, `xml_serialize_util.cpp:935-937`). `<rt_info>` (net level) holds free-form keyed attributes: sample shows `Runtime_version value="2024.4.1-16618-643f23d1318-releases/2024/4"`, `conversion_parameters/framework`, `optimum/optimum_intel_version`, `pytorch_version`, `transformers_version` (E2). Legacy MO files carry `<meta_data><MO_version value=.../><cli_parameters>` (doc example, `irfmt.rst`). Per-layer and per-port `rt_info` carry attributes such as `fused_names`/precision hints (writer: `append_rt_info`, l.587-620; names not enumerated here).

## Companion files and dependencies
- `.xml` -> `.bin` by identical stem (`frontend.cpp:214-219`; the C++ API also accepts an explicit weights path, l.205-212). Netron likewise (`openvino.js:117-127`). The `.xml` is parseable alone; the `.bin` alone is not usable.
- Weights can be elsewhere: the writer skips and records `__weights_path` in memory only (`xml_serialize_util.cpp:1182`); "weightless" cache blobs omit constants and pull them from the original model on load (`cpu serializer.cpp`, `core_impl.cpp:2073`). In that case the `.blob` has no weights.
- Multi-model sets from one export share a prefix: `openvino_model`, `openvino_tokenizer`, `openvino_detokenizer`, `openvino_encoder_model`, `openvino_decoder_model` (HF repos), each a separate `.xml`+`.bin` pair; HF `config.json`, `tokenizer.json` etc. are separate artifacts.
- Containers: none needed for IR (plain XML + raw). XML is already parsed by `lazy/xml`. No `pparse-cont:` task is needed. (HDF5/protobuf-text are not involved.)

## Schemas
None shipped. Candidate (not created): a YAML/JSON description of the IR XML elements and the dtype-name table, derived from `xml_deserialize_util.cpp`/`openvino-metadata.json`.

## Inferences
| Claim | Evidence | Level | Counter-evidence checked |
| --- | --- | --- | --- |
| `thenlper/gte-small/openvino/openvino_model.xml` begins `<?xml version="1.0"?>` + `<net name="Model9274" version="11">` + `<layers>` (bytes 0-4095 read via HTTP Range, 2026-12-04) | observed first 4 KiB | E2 | none |
| Its tail ends `</edges>`, `<rt_info>` with `Runtime_version value="2024.4.1-16618-643f23d1318-releases/2024/4"`, `conversion_parameters`, `optimum`, `</net>` (bytes 359018-363113) | observed last 4 KiB | E2 | legacy `<meta_data>` not present in v11 files from this producer |
| First Const layer `self.embeddings.word_embeddings.weight`: `element_type="f32" shape="30522, 384" offset="0" size="46881792"`, and 30522*384*4 = 46,881,792 (arithmetic) | head of XML | E2 | `shape` uses `, ` separators with a space (parser must trim; Netron trims, `openvino.js:298`) |
| `.bin` has no header: first 4 KiB are little-endian f32 data (pairs like `00 c0 a3 bc` = -0.0199) starting at offset 0, last 4 KiB the same kind of data; file size 132,852,896 | `xxd` of head/tail, Content-Length | E2 | consistent with `offset="0"` for the first Const; full coverage not checked (needs whole XML) |
| Parameters are written first and not in id order (ids 2, 1, 0) and have `<data shape="?,?" element_type="i64"/>` with `<dim>-1</dim>` | head of XML | E2 | consistent with the writer's Parameter-first ordering (`xml_serialize_util.cpp:950-959`) |
| Input ports in the file carry `precision` although the C++ reader ignores it (`xml_deserialize_util.cpp:1166`) | head of XML (`<port id="0" precision="I64">` under `<input>`) | E2 | doc example shows input ports without precision (v10 style) |

## Open questions / next session
- **Sibling format to track (no task created):** OpenVINO compiled blobs (`.blob`): CPU (IR-in-stream, above), GPU (`ov::intel_gpu` binary cache, not researched), NPU (Level Zero graph blob, not researched), HETERO (embeds submodel blobs) and the new HSM container. These are version-locked to the producing build and almost certainly worth a separate FORMAT doc after the IR parser. This pass has not seen any real compiled blob (no sample) and did not verify the `OVCPU_RR` header, `DataHeader` widths or HSM on bytes.
- IR v10 vs v11 on-disk differences and which op attribute names changed; whether pre-v10 IR (v2..v7) is worth supporting (Netron only).
- Full-file check on a small IR pair: maximum `offset+size` vs `.bin` size, duplicate offsets (dedup), padding bytes, string tensors (tokenizer pairs: header format of the `string` Const region is only referenced in `xml_deserialize_util.cpp:900-905`, unread), sub-byte packing order (`i4`, `u4`, `nf4`, `u1`).
- Per-op attribute dictionary: use `openvino-metadata.json` or the op-spec pages; decide how much of it a Graph view needs (probably only `type`/`version`/`<data>` pass-through).
- NNCF quantized/weight-compressed IR (`FakeQuantize`, decompression subgraph) and `rt_info` keys: not read.
- Netron's solo `.bin` heuristic and hard-coded names (`googlenet-v1.bin`, `text-recognition-0012.bin`) show that `.bin` identification alone is unreliable; decide in the scanner whether to claim `.bin` only via a sibling `.xml`.
- `ident/extensions.py` check: `.bin` is listed by many formats besides openvino (grep `'.bin'`: l.149, 178, 340, 470, 498, 563, 590, 631, 643, 658, 671, 711, 737, 765, 871): the pair rule above is the only discriminator.
- Sibling-without-task note: ExecuTorch's `OpenvinoBackend` delegate payload (Netron stub) is a separate artifact; see `FORMAT-executorch.md`.

## Test vectors
None yet (no local sample). Planned: tiny IR pair generated with `openvino.save_model` on a one-layer model (E3 oracle: the `openvino` Python API), HF `gte-small` pair as a larger real-world vector (expected: Const #1 `offset=0 size=46881792`, `.bin` size 132,852,896, `<net version="11">`).

## Implementation (2026-12-22)

Code: `lazy/openvino` (XML delegated to `lazy/xml`), `view/openvino.py`; CLI `pparse openvino view <model.xml>`
(`.bin` found beside it). Oracle: openvino 2026.5.1 (`tests/labs/openvino/make_samples.py` -> `tests/data/openvino/`).

- Constant extents and hashes match what the framework reads back (f32, f16, i4, u1, string).
- `i4` packs the low nibble first; `u1` packs the high bit first (checked by evaluating `Convert` in the framework).
- String constants: u32 count, (count+1) u32 cumulative end offsets, bytes (observed on the sample).
- `If` bodies are nested `<layers>/<edges>` with `then_port_map`/`else_port_map`; constant offsets are global to the one `.bin`.
- Public gte-small IR (363 KB XML) loads with no graph or extent errors (not committed; its `.bin` was not fetched).

Not done: compiled `.blob` files (separate format); IR below v10 is reported at a lower probe rank and not checked;
`TensorIterator`/`Loop` are handled by the same body walk but have no sample.
