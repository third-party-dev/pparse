# FORMAT: qnn

Status: graph (converter output), identified (context binary)   Updated: 2026-12-22
(identified = the converter artifacts `_net.json` + weights `.bin` (tar) were confirmed on one public sample's first/last 4 KiB. The context binary is from sources only, so it stays at researched level.)
Blocked: the context binary (`.bin`/`.serialized.bin`) is undocumented: Qualcomm calls it an "internal"/"proprietary" format. The converter artifacts are not blocked (JSON and tar already have pparse parsers)
Producer(s): Qualcomm AI Engine Direct (QNN) SDK / QAIRT: `qnn-onnx-converter`, `qnn-tflite-converter`, `qnn-tensorflow-converter`, `qnn-pytorch-converter`, `qnn-model-lib-generator`, `qnn-context-binary-generator`, `qnn-net-run --retrieve_context`        Extensions: `_net.json`, `.bin`, `.serialized.bin`, `.cpp`, `.so`/`.dll` (`.dlc`: see FORMAT-dlc.md)        Backlog: TASK-58

## Resolution: what "qnn" is, and which artifacts are distinct formats

"QNN" here is **Qualcomm AI Engine Direct** (Qualcomm Neural Network SDK, now
part of QAIRT). Netron's `qnn` reader handles Qualcomm artifacts only
(`source/qnn.js`, registered at `source/view.js:7342` with
`['.json', '.bin', '.serialized', '.dlc']`). The entry in `ident/extensions.py:657-669`
is **wrong**: it says maintainer `'ARM'` and purpose "Quantized neural network
library for ARM devices", and its links point to ARM ComputeLibrary. The TASK-58
description repeats the error. The maintainer should be Qualcomm, and the links
should point to the QNN/QAIRT docs (Sources). The extension list was copied from Netron's
registration. `.dlc` belongs to the SNPE/QAIRT Deep Learning Container, which already has
**[FORMAT-dlc.md](FORMAT-dlc.md)** (TASK-32). QNN consumes DLCs through
`libQnnModelDlc.so`. That doc covers this, and it is not repeated here.

QNN workflow artifacts and whether each is a distinct file format:

| Artifact | Producer | Distinct format? | pparse target? |
| --- | --- | --- | --- |
| `<model>.cpp` | `qnn-*-converter` | No: C++ source, "a CPP file representing the model as a series of QNN API calls" (Qualcomm tools doc) | No (text source code). A graph is only recoverable by parsing C++. Out of scope |
| `<model>.bin` (converter weights) | `qnn-*-converter` ("a binary file containing static weights") | **No: a POSIX ustar tar** whose members are `<tensor-name>.raw` (Netron qnn.js:13-15, 43-45; fingerprint below) | Yes, via `lazy/tar` + companion `_net.json` |
| `<model>_net.json` | `qnn-*-converter` | **Yes, a QNN-specific JSON schema** (keys `model.cpp`, `model.bin`, `converter_command`, `copyright_str`, `op_types`, `graph{tensors, nodes}`) (qnn.js:10, 40, 77-84; sample) | Yes, primary graph + tensor-metadata source |
| `lib<model>.so` / `<model>.dll` | `qnn-model-lib-generator -c <m>.cpp -b <m>.bin` (targets e.g. `aarch64-android`, `x86_64-linux-clang`) | No: ordinary ELF / PE shared library (compiled `.cpp`). Whether the `.bin` weights are embedded in it is not stated in the docs | No (an ELF/PE parser is a separate topic). See Open questions |
| Context binary `<name>.bin` (`--binary_file`), often named `*.serialized.bin` | `qnn-context-binary-generator`, or apps through `QnnContext_getBinary` | **Yes: an opaque, undocumented, backend-specific serialized context** (HTP/DSP/GPU "serialized graphs" are this artifact) | Identify plus opaque region only. Metadata is described only through the API (`QnnSystemContext_BinaryInfo_t`) |
| Context binary as DLC cache (`--output_dlc`) | `qnn-context-binary-generator` | No: it is a DLC "carrier of the generated cache" | See FORMAT-dlc.md (HTP cache records, open question there) |
| Context binary embedded in ONNX (`EPContext` node, `ep_cache_context`, `embed_mode`) or sidecar `[model]_[ep].bin` | ONNX Runtime QNN EP | No: ONNX wrapper or a sidecar file holding the same context binary | ONNX parser + embedded opaque region |
| Context binary inside ExecuTorch `.pte` (`QnnBackend` delegate) | ExecuTorch Qualcomm backend | No: a 256-byte custom header (magic `0x5678ABCD`) + context binary | See FORMAT-executorch.md (TASK-35) |

## Sources
| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| Netron `source/qnn.js` (local checkout dd82f5d, accessed 2026-12-04) | RE-with-evidence ("Experimental", l.2) | detection of `_net.json` (`model.cpp` key + `graph`, l.9-11), weights tar (all members `*.raw`, l.13-15), context binary 16-byte signatures (l.17-28, refuses: "undocumented QNN serialized context", l.64), JSON graph/tensor decoding (l.88-219), tensor `type` 0 input / 1 output / 3 native / 4 static (l.109-131), quant `definition==1` + `scale_offset` (l.164-169), dtype codes (l.267-291), weights `<name>.raw` in tar (l.127), companion lookup `<base>_net.json` from weights (l.55-59), `model.bin` basename from JSON (l.40-45) | MIT (Lutz Roeder) |
| Netron `source/qnn-metadata.json` | RE | op metadata for 16 op types (Conv2d, DepthWiseConv2d, FullyConnected, PoolAvg2d, Pool, ...) with input names | MIT |
| Netron `test/models.json:5561-5583` | RE | 3 test entries: `mobilenetv2-12_net.json`, `qnn.serialized.bin` (expected error), `resnet18_fp32.bin` + `resnet18_fp32_net.json` | links netron#1283 |
| Netron `source/executorch.js:455-456, 1099-1122` | RE | ExecuTorch `QnnBackend` delegate: u32 magic `0x5678ABCD`, then u64 signature, u64 size. Reader not implemented | MIT |
| https://github.com/lutzroeder/netron/issues/1283 (accessed 2026-12-04) | folklore + vendor statement relayed | TFLite->QNN conversion yields serialized.bin, json, cpp, bin. Qualcomm (relayed 2024-12-17): "The QNN serialized bin is our internal format and we cannot provide detailed documentation", "proprietary file format ... protected under CCI" | fetch summary |
| https://docs.qualcomm.com/bundle/publicresource/80-63442-10/topics/general_tools.md (accessed 2026-12-04) | official | converters output a `.cpp` ("series of QNN API calls") + `.bin` ("static weights"), `--output_path`, `--copyright_file`. `qnn-model-lib-generator -c/-b/-o`, lib name defaults to name in `<model.bin>` else `qnn_model.so`, default targets `aarch64-android x86_64-linux-clang`. `qnn-context-binary-generator --binary_file` ("with .bin file extension"), `--output_dir` (default `./output`), `--output_dlc`. `qnn-net-run --retrieve_context` | public docs, very large page (1.8 MB). Only chars 0-200000 read through fetch summaries. Exact wording not verified on the raw text |
| https://docs.qualcomm.com/bundle/publicresource/80-63442-10/topics/api-rst_file_include_QNN_System_QnnSystemContext_h.md (accessed 2026-12-04) | official API reference | `QnnSystemContext_BinaryInfo_t` versions V1/V2/V3 (fields `backendId`, `buildId`, `coreApiVersion`, `backendApiVersion`, `socVersion`, `hwInfoBlob*`, `contextBlobVersion`, `contextBlobSize`, `contextTensors`, `graphs`, V2 `platformInfo`, V3 `contextMetadata`, `socModel`), `QnnSystemContext_GraphInfo_t` V1-V3, `getBinaryInfo` (deprecated) / `getMetadata`. "the context blob is not part of metadata. It is described by the metadata" | API structures only. **No on-disk layout** |
| https://docs.qualcomm.com/bundle/publicresource/80-63442-10/topics/api-rst_file_include_QNN_QnnTypes_h.md (via FORMAT-dlc.md) | official | `Qnn_DataType_t` values. `Qnn_TensorType_t` STATIC=4 | see FORMAT-dlc.md Sources |
| https://raw.githubusercontent.com/pytorch/executorch/main/backends/qualcomm/runtime/backends/QnnCustomProtocol.h (accessed 2026-12-04) | official (ExecuTorch, BSD-3) | ExecuTorch wrapper around a context binary: magic (4 B), signature (8 B), context_binary_size (8 B), padding (236 B), then the context binary (l.47-59). `magic_number_ = 0x5678ABCD` (l.87) | not the QNN format itself. Endianness not stated (native, presumably LE on targets, unconfirmed) |
| https://onnxruntime.ai/docs/execution-providers/EP-Context-Design.html (via web search 2026-12-04) | official (ORT) | `EPContext` node, `ep_cache_context` holds the blob (`embed_mode=1`) or a relative path (`embed_mode=0`). Sidecar naming `[model_name]_[ep].bin` | search-result summary only. Page fetch timed out |
| Public sample repo https://github.com/xLPMG/efficient-machine-learning (path `submissions/submission_24_06_05/11-1-GPU/model/`) | sample | `resnet18_fp32.bin`, `resnet18_fp32_net.json` (also Netron test files) | license not checked |

Netron reader: yes for `_net.json` + weights tar (graph, tensors, quant). It detects the context binary only and refuses to open it.

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| `_net.json` (no version field seen) | sample: `qnn-onnx-converter` (SDK version not recorded in the JSON head) | unknown. The sample also has `dataFormat`, `unquantized_data_type`, `src_axis_format`, `is_quantizable`, `param_map`, `macs_per_inference`, which Netron ignores | resnet18_fp32_net.json |
| Context binary signature variants | unknown | 4 Netron signatures (qnn.js:21-24): bytes 0-3 `00 00 00 02`. Bytes 4-7 `00 00 00 01`, `..02` or `..03`. Bytes 8-11 zero. Bytes 12-15 `04 00 00 00`, `0C 00 00 00`, `00 00 00 00` or `00 00 00 01`. Field meaning (version? backend id? endianness?) unknown | qnn.serialized.bin (16-byte stub) |
| `QnnSystemContext_BinaryInfo` V1/V2/V3 | QNN SDK 2.x API | V2 adds `platformInfo`. V3 drops `hwInfoBlob*`, adds `contextMetadata`, `socModel` | none |

## Samples
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| resnet18_fp32.bin (weights tar) | not computed (only 2x4 KiB read; head sha256 db857d5b...) | 46766080 | - | raw.githubusercontent.com/xLPMG/efficient-machine-learning/main/submissions/submission_24_06_05/11-1-GPU/model/resnet18_fp32.bin | unknown | `qnn-onnx-converter` (command line in the JSON) |
| resnet18_fp32_net.json | not computed | 126445 | - | same directory | unknown | `qnn-onnx-converter ... batch=32 ... out_names=['class_probs'] ...` |
| mobilenetv2-12_net.json | - | ? | - | https://github.com/user-attachments/files/15507409/mobilenetv2-12_net.json | unknown | not downloaded |
| qnn.serialized.bin (in qnn.serialized.bin.zip, 788 B) | 936a4892...fcf8a (16 B member). zip 72194bce...390b | **16** | signature 3 | https://github.com/user-attachments/files/17068533/qnn.serialized.bin.zip | unknown | truncated stub: only the 16-byte signature (`00000002 00000002 00000000 00000000`), plus a macOS `__MACOSX/._` resource fork. Not a real context binary |

No local samples in PKG/tests (searched by name). A real context binary needs the
QNN SDK (free after Qualcomm login, proprietary license) and, for HTP, a target SoC
setting: `qnn-onnx-converter` -> `qnn-model-lib-generator` ->
`qnn-context-binary-generator --backend libQnnHtp.so --model lib<m>.so --binary_file <m>`.
That chain is from the tools doc, unconfirmed. ONNX Runtime QNN EP or Qualcomm AI Hub
compiled models (`*.bin` "QNN context binary" downloads) are other public sources
to look for. Licenses vary.

## Schema and family
- Schema: **none official** for any QNN file. `_net.json` keys are known only from Netron + samples (unofficial, informal). Tensor/dtype enums match the official `QnnTypes.h` API docs. Context binary: none, and Qualcomm declines to document it.
- Netron reader: yes (`source/qnn.js`, `qnn-metadata.json`).
- Family (§4 catalog): **Companion-file sets** (`<m>_net.json` + `<m>.bin` tar of `<tensor>.raw`). Copy the scanner `Claim` pattern (`lib/identify.py`), reuse `lazy/json` and `lazy/tar`. The context binary is a separate opaque blob. Its closest row is "Partitioned proprietary container" (`lazy/om`), but nothing beyond 16 header bytes is known.

## Identification
- `_net.json`: JSON object whose top level has `"model.cpp"` and `"graph"` (Netron qnn.js:10). In the sample the head 4 KiB starts `{\n\t"model.cpp": "...cpp",\n\t"model.bin": "...bin",\n\t"converter_command": "qnn-onnx-converter ...`. Rank.STRUCTURE on those keys. Weak signal: `converter_command` starting `qnn-`.
- Weights `.bin`: ustar tar (`ustar\0` + `00` at 257, sample E3). Every member name ends `.raw` (Netron qnn.js:14). Rank.STRUCTURE on "tar + all `.raw`" + companion `<base>_net.json` (qnn.js:55-59). In the opposite direction, the JSON's `model.bin` basename names the tar (qnn.js:40-42).
- Context binary: first 16 bytes equal one of 4 Netron signatures (qnn.js:21-24, only on `.bin`/`.serialized` names). E1 at best: the only public sample is a 16-byte stub. Rank.MAGIC is risky because 16 bytes of mostly zeros are generic. Gate it on extension plus a minimum size.
- ExecuTorch-wrapped: u32 `0x5678ABCD` at 0 of a `QnnBackend` delegate payload, then context binary at +256 (QnnCustomProtocol.h:47-59, 87). Handled from FORMAT-executorch.md.
- Distinguish from: other `.bin` files (OpenVINO weights, raw weights, OM). The tar check and the context signature separate them. Other `.json` files: the `model.cpp` key. `.dlc` is a ZIP (FORMAT-dlc.md). A context binary is not a ZIP.

## File map
Context binary: not covered in breadth pass (undocumented). Converter weights `.bin` (sample, first/last 4 KiB):

| Offset | Length | Name | Type/Encoding | Evidence | Parsed? |
| --- | --- | --- | --- | --- | --- |
| 0x0 | 0x200 | tar header `conv1_weight.raw` (mode 0000644, size octal 0111400 = 37632) | ustar | sample head (E3) | by lazy/tar |
| 0x200 | 37632 | `conv1_weight.raw` | raw little-endian float32 (dtype per `_net.json`, unconfirmed) | sample head | no (tensor) |
| ... | ... | further `<tensor>.raw` members | ustar | - | by lazy/tar |
| end-4096 | 4096 | end-of-archive zero blocks / record padding | zeros | sample tail all zero. File size 46766080 = 4567 x 10240 (tar record size) | by lazy/tar |

## Structures
`_net.json` (from Netron + sample, unconfirmed beyond those):
- top level: `model.cpp`, `model.bin` (absolute paths on the producer host, a provenance leak), `converter_command` (string of `key=value` options), `copyright_str`, `op_types[]`, `graph{tensors{}, nodes{}}`.
- tensor: `id`, `type` (Qnn_TensorType_t: 0 app-write/input, 1 app-read/output, 3 native, 4 static; qnn.js:109-131), `dataFormat`, `data_type` (Qnn_DataType_t, e.g. 562 = 0x232 float32, 306 = 0x132 uint32), `unquantized_data_type`, `axis_format` (`NHWC`, `ANY`, ...), `src_axis_format`, `quant_params{definition, encoding, is_overridden, scale_offset{bitwidth, minimum, maximum, scale, offset, is_symmetric}}` (`2147483647` = undefined), `dims[]`, `is_quantizable`, optional inline `data[]`.
- node (keyed by name): `package` (`qti.aisw`), `type` (QNN op name), `tensor_params{name:{tensorName: tensor}}`, `scalar_params{name:{"<dtype code>": value}}`, `param_map`, `input_names[]`, `output_names[]`, `macs_per_inference`.
Context binary: none public.

## Tensors
- Converter flow: metadata in `_net.json` `graph.tensors`. Static (type 4) tensor data in the weights tar member `<tensor name>.raw` (qnn.js:126-128), or inline `data[]` for small tensor params. Offset/length come from the tar header. Alignment is 512 (tar blocks).
- dtypes: `Qnn_DataType_t` codes, the same table as DLC v4 (see FORMAT-dlc.md Tensors). Quantization: scale/offset per tensor (`definition==1`). Per-axis encodings are not handled by Netron (open).
- Context binary: tensors are opaque. Graph I/O tensor descriptors are exposed only through `QnnSystemContext_GraphInfo_t` (API, not layout).

## Graph
`_net.json`: single graph. Nodes are a JSON object (insertion-ordered), and edges are tensor-name strings (`input_names`/`output_names`). Graph inputs/outputs come from tensor `type` 0/1. Op types are QNN op names under a package (`qti.aisw`). No subgraphs or control flow seen. The context binary may hold several graphs (`numGraphs` in BinaryInfo), opaque.

## Provenance metadata
`_net.json`: `converter_command` (full option list), `copyright_str` (from `--copyright_file`), and host paths in `model.cpp`/`model.bin`. Context binary: per the API, it records `buildId` (QNN SDK build), core/backend API versions, `socVersion`/`socModel`, `platformInfo` and `contextMetadata`, but where these sit in the bytes is unknown.

## Companion files and dependencies
`<m>_net.json` <-> `<m>.bin` (tar), linked by basename (qnn.js:40-45, 55-59), plus `<m>.cpp` (source) and `lib<m>.so` (built). A context binary stands alone, but can be wrapped by DLC (`--output_dlc`), ONNX `EPContext`, or ExecuTorch `.pte`. Containers: JSON, tar and ZIP (DLC) already have pparse parsers, so **no `pparse-cont:` task is needed**. ELF/PE (`.so`/`.dll` model libraries) are not model containers. They are not tracked as pparse-cont here (see Open questions).

## Schemas
None to ship. The `_net.json` key set could become a small JSON description under `data/` once Phase B has confirmed it.

## Inferences
- Weights `.bin` is a ustar tar of `<name>.raw` members: sample head shows member name `conv1_weight.raw` at 0, `ustar\0` + `00` at 0x101, data at 0x200. Tail 4 KiB is all zeros, and file size is a multiple of 10240. Agrees with Netron qnn.js:13-15. Evidence E3 (two independent signals: tar header layout + Netron matcher). Counter-evidence checked: none.
- `conv1_weight.raw` size 37632 = 64x3x7x7x4 (float32 ResNet-18 conv1). E2 (dims of that tensor were outside the JSON window read).
- `_net.json` key layout as in Structures: head and tail 4 KiB of the sample. `data_type` 562/306 decode to float32/uint32 under qnn.js:267-291. E3 for the key names that Netron also reads (`model.cpp`, `graph`, `tensors`, `nodes`, `type`, `input_names`, `output_names`, `scalar_params`, `tensor_params`, `quant_params`, `dims`, `data_type`), E1 for the others.
- Context binary stub (16 B) equals Netron signature 3 (qnn.js:23). E1, and circular: it is Netron's own test file.

## Open questions / next session
- Context binary layout: Qualcomm refuses to document it. The 16-byte prefix fields are unknown (are 4 words BE or LE? `00000002` = format/major? second word 1/2/3 = version? last word 4/12/0/1?). A real context binary (Qualcomm AI Hub download, ORT QNN EP sidecar) is needed for a head/tail check. Look for an embedded flatbuffer/protobuf, SoC strings and the graph names returned by `qnn-context-binary-utility`.
- Does `qnn-context-binary-utility` (`--json_file`) produce a JSON format worth a probe? Not checked.
- Does `qnn-model-lib-generator` embed the weights `.bin` into the `.so` (as a data symbol or section)? If yes, an ELF section walk would expose the tar. Decide whether ELF/PE belongs in pparse (not filed as pparse-cont).
- `_net.json`: per-axis quant (`definition`/`encoding` values other than 1), int4 packing (`pack_4_bit_weights`), multi-graph variants. Is there a version field in other SDK versions?
- Netron's `.dlc` registration under `qnn` (view.js:7342) is unused by `qnn.match`. Fix `ident/extensions.py`: drop `.dlc` from qnn and correct maintainer/links/purpose.
- Sample licenses unknown. Do not commit any of them.

## Test vectors
not covered in breadth pass

Priority note: Phase A: status=identified schema=none netron=yes samples=public blockers=undocumented:context-binary family=Companion-file sets effort=M

## Implementation (2026-12-22)

Code: `lazy/qnn`, `view/qnn.py`; CLI `pparse qnn view <m_net.json>` (`<m>.bin` tar found beside it).

- Converter pair checked against the public ResNet-18 sample (local only, license unknown, not committed; set
  `QNN_SAMPLE_DIR` to run that test): every static tensor has a `<name>.raw` member of the size its shape needs, and
  the graph resolves with no errors.
- `Qnn_DataType_t`: high byte is the kind, low byte reads in hex as the width (0x0232 = F32).
- Context binary: identified by Netron's six 16-byte signatures (and the ExecuTorch 256-byte wrapper). The payload is
  one opaque region. Tests use a synthetic stub: **no real context binary has been seen**.
