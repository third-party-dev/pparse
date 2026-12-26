# FORMAT: TensorRT

Status: graph
Updated: 2026-12-23
Beads: yannt-1b9, envelope yannt-1b9.2, payloads and graph yannt-1b9.3, follow-ups yannt-1b9.5; GPU work (optional, separate) yannt-pgot with
controlled SDK fixtures yannt-1b9.1 and timing caches yannt-1b9.4

No GPU is assumed (decision 2026-12-23). yannt-1b9 is finished from static evidence only: public plans,
exporter metadata, source models, and offline tools such as objdump, cuobjdump and nvdisasm. Everything that
needs a GPU host is in yannt-pgot, which yannt-1b9 does not wait for.
Producer: NVIDIA TensorRT builder, including `trtexec --saveEngine`
Extensions: `.engine`, `.plan`, `.trt`

Stage A established three identification cases: a raw `ptrt` record, an
`ftrt` container with a section directory, and an optional Ultralytics
metadata prefix in front of the engine. The public TensorRT SDK documents
producer-version bytes for one `ftrt` serialization revision. The compiled
network, weights, and timing cache still lack a public wire schema.
Phase B validated public samples from TensorRT 9.2 through 10.16, including
a naturally wrapped `ftrt` and a three-entry directory variant. These
samples support the baseline parser. A compatible NVIDIA GPU is needed
for the separate controlled SDK fixture builds, including TensorRT 11.x.

## Sources

Accessed 2026-12-17 unless otherwise noted. Licenses describe the source or
artifact listed, as indicated.

| Source | Kind | Coverage and license |
|---|---|---|
| [TensorRT 10.0 SDK sample](https://github.com/NVIDIA/TensorRT/blob/release/10.0/samples/common/sampleEngines.cpp), [10.13 SDK sample](https://github.com/NVIDIA/TensorRT/blob/release/10.13/samples/common/sampleEngines.cpp) | Official, Apache-2.0 | `printPlanVersion` reads a 28-byte prefix, gates on little-endian magic `0x74727466` and serialization revision zero, and prints four consecutive unsigned bytes beginning at +24. It supplies no directory schema. |
| [TensorRT v11.0 version reader](https://github.com/NVIDIA/TensorRT/blob/v11.0/samples/common/sampleEngines.cpp), [NVIDIA container releases](https://docs.nvidia.com/deeplearning/frameworks/container-release-notes/index.html) | Official, Apache-2.0 source and NVIDIA documentation | The 11.0 version reader also gates on `ftrt` revision zero and reads producer bytes at +24. It supplies no 11.x fixture or directory schema. |
| [TensorRT 10.13 trtexec source](https://github.com/NVIDIA/TensorRT/blob/release/10.13/samples/trtexec/trtexec.cpp), [NVIDIA trtexec options](https://docs.nvidia.com/deeplearning/tensorrt/latest/performance/benchmarking.html#trtexec) | Official, Apache-2.0 source and NVIDIA documentation | `--getPlanVersionOnly` is documented for 8.6+ plans and avoids deserialization. The 10.13 program still selects a CUDA device before reading the plan. Includes flags for engine generation and layer export. |
| [NVIDIA compatibility guide](https://docs.nvidia.com/deeplearning/tensorrt/latest/inference-library/engine-compatibility.html), [engine inspector](https://docs.nvidia.com/deeplearning/tensorrt/latest/inference-library/engine-tools.html), [refitting](https://docs.nvidia.com/deeplearning/tensorrt/11.5.0/inference-library/refitting-engines.html) | Official NVIDIA documentation | Version and device checks, embedded lean runtime, optimized layer and tensor metadata, weight stripping and refit. Inspecting a deserialized engine and rebuilding it require an appropriate SDK environment. |
| [NVIDIA timing-cache guide](https://docs.nvidia.com/deeplearning/tensorrt/11.5.0/performance/optimization.html), [ITimingCache API](https://docs.nvidia.com/deeplearning/tensorrt/latest/_static/c-api/classnvinfer1_1_1_i_timing_cache.html), [editable timing-cache sample](https://github.com/NVIDIA/TensorRT/tree/main/samples/sampleEditableTimingCache) | Official, NVIDIA documentation and Apache-2.0 sample | Cache serialization and compatibility, key enumeration and lookup, compiled code cache and independent build controls. The API exposes logical records. |
| [Netron TensorRT reader](https://github.com/lutzroeder/netron/blob/dd82f5d/source/tensorrt.js), [fixtures issue](https://github.com/lutzroeder/netron/issues/725) | Third-party reader with evidence, MIT source | Accepts both magics and a length-prefixed Ultralytics header. The reader stops at header inspection. Its generic length-prefixed FlatBuffers heuristic has no named producer or matching fixture in this pass. Local checkout checked. |
| [Ultralytics engine exporter](https://github.com/ultralytics/ultralytics/blob/main/ultralytics/utils/export/engine.py) | Official for that wrapper, AGPL-3.0 | Writes a signed little-endian 32-bit length then default `json.dumps` output encoded as UTF-8, then engine bytes. Default JSON ASCII escaping makes string length and byte length equal, also for metadata with non-ASCII input. |
| [HunyuanDiT engine card](https://huggingface.co/Tencent-Hunyuan/TensorRT-engine), [producer instructions](https://huggingface.co/Tencent-Hunyuan/TensorRT-libs/blob/802781f778519619e7d6c3a4568ec23399fabf7b/README.md) | Producer, Tencent Hunyuan Community license on engine repository | A100, RTX 3090 and RTX 4090 builds with a TensorRT 9.2.0.5 conversion toolchain. |
| [Depth Anything engine card](https://huggingface.co/ruffy369/Depth-Anything-2-Tensorrt-Engine) | Publisher-reported, repository marked Apache-2.0 | Producer reports TensorRT 10.8.0.43. Source model licensing is separate from the repository label. |
| [YOLOv8 export files](https://huggingface.co/loreleva/yolov8/tree/main/yolov8s/tensorrt) | Publisher, model card does not specify a license | Two Ultralytics exports with different input resolutions. |
| [PCB-Prune YOLO](https://huggingface.co/thangkt/PCB-Prune-YOLO-TensorRT-FP16), [GigaAM v4](https://huggingface.co/moonbox-dev/GigaAM-v4-TensorRT), [MobileSAM](https://huggingface.co/moonbox-dev/MobileSAM-TensorRT), [Whisper Small](https://huggingface.co/baseten/whisper_trt_small_260817_NVIDIA_RTX_PRO_6000_Blackwell_Server_Edition_1_3_0rc20) | Public sample publishers | PCB metadata declares AGPL-3.0 and Ultralytics 8.4.115. GigaAM and MobileSAM repository cards list MIT and Apache-2.0, respectively. Whisper has no license in its repository metadata. Producer versions below come from the plan header. |
| [Torch-TensorRT serialization](https://docs.pytorch.org/TensorRT/v2.12.0/contributors/export_serialization.html), [ONNX Runtime TensorRT execution provider](https://onnxruntime.ai/docs/execution-providers/TensorRT-ExecutionProvider.html#more-about-embedded-engine-model--epcontext-model) | Official for the wrappers | Torch-TensorRT embeds engine constants and ORT EPContext can store a relative cache path or inline engine bytes. These define packaging around an engine. |

## Versions

Offsets below are relative to the tag in their respective record.

| Record | Serialization revision at +4 | Producer evidence |
|---|---:|---|
| Raw `ptrt` | `0x60` | RetinaFace upload. SDK release unknown. |
| Raw or nested `ptrt` | `0` | Ultralytics uploads carry only exporter provenance. Tencent's nested example comes from its TensorRT 9.2.0.5 build workflow. |
| Outer `ftrt` | `0` | Present on 9.2.0.5, 10.8.0.43, 10.13.3.9, 10.15.1.29 and 10.16.1.11 samples. The producer tuple is separate from the serialization revision. |
| Nested `ptrt` inside `NGNE` | `0xEF` | Three Depth Anything 10.8.0.43 plans. This revision is absent from Netron's header switch. |
| Nested `ptrt` inside `NGNE` | `0xF0` | GigaAM and MobileSAM (10.13.3.9), Whisper Small (10.15.1.29) and wrapped PCB YOLO (10.16.1.11). |

NVIDIA's guidance for wider runtime or hardware compatibility concerns
loading engines. It does not define the file layout. TensorRT 11, TensorRT
for RTX, and automotive safety plans need independently sourced fixtures
before any of these structural rules can be applied to them.

## Samples and fingerprint results

The two Netron fixtures were read from their ZIP members. For Hugging Face
plans, the head observations use eight existing 4096-byte public prefixes
with source URLs in the legacy `tests/labs/model_tops/fmts/tensor_rt`
sample inventory. Full lengths come from the publishers' Hugging Face file
listings. Phase B fetched small suffix and section-boundary windows and verified
their `Content-Range`. The sample revisions and window SHA-256 values are
in [vectors.json](../../tests/labs/tensorrt/vectors.json). No full
Hugging Face engine was downloaded.

| File or repository-relative path | File bytes | Fingerprint |
|---|---:|---|
| [retinaface_1.trt](https://github.com/lutzroeder/netron/files/12022977/retinaface_1.trt.zip) | 2,327,635 | `ptrt` @0, rev `0x60`, body 2,327,611 B |
| [yolov8n.engine](https://github.com/user-attachments/files/16322456/yolov8n.engine.zip) | 4,706,808 | 1661 B of JSON, `ptrt` @1665, rev 0, body 4,705,119 B |
| [yolov8s-fp32-imgsz320.engine](https://huggingface.co/loreleva/yolov8/blob/main/yolov8s/tensorrt/yolov8s-fp32-imgsz320.engine) | 46,101,161 | `ptrt` @1665, rev 0, body 46,099,472 B |
| [PCB baseline model.engine, full file](https://huggingface.co/thangkt/PCB-Prune-YOLO-TensorRT-FP16/blob/97721f543731a8022bfa2f425972d11b56e02c1b/baseline/model.engine) | 7,839,964 | read in full for the tagged stream; SHA-256 `a77c5f33c77577fd385b4123aab2c92bcf972afdfc7354b5fcbccf3e4bf7f827` |
| [yolov8s-fp32-imgsz640.engine](https://huggingface.co/loreleva/yolov8/blob/main/yolov8s/tensorrt/yolov8s-fp32-imgsz640.engine) | 46,246,655 | `ptrt` @1665, rev 0, body 46,244,966 B |
| [engines/A100/model_onnx.plan](https://huggingface.co/Tencent-Hunyuan/TensorRT-engine/blob/main/engines/A100/model_onnx.plan) | 3,082,134,724 | `ftrt`; `NGNE` @56, length 3,082,134,664 B |
| [engines/RTX3090/model_onnx.plan](https://huggingface.co/Tencent-Hunyuan/TensorRT-engine/blob/main/engines/RTX3090/model_onnx.plan) | 3,081,638,524 | `ftrt`; `NGNE` @56, length 3,081,638,461 B |
| [engines/RTX4090/model_onnx.plan](https://huggingface.co/Tencent-Hunyuan/TensorRT-engine/blob/main/engines/RTX4090/model_onnx.plan) | 3,060,909,372 | `ftrt`; `NGNE` @56, length 3,060,909,309 B |
| [depth_anything_v2_vits-fp16.engine](https://huggingface.co/ruffy369/Depth-Anything-2-Tensorrt-Engine/blob/main/depth_anything_v2_vits-fp16.engine) | 55,091,292 | `ftrt`; `NGNE` @80, length 5,503,971 B; `THGW` @5,504,056, length 49,587,232 B |
| [depth_anything_v2_vitb-fp16.engine](https://huggingface.co/ruffy369/Depth-Anything-2-Tensorrt-Engine/blob/main/depth_anything_v2_vitb-fp16.engine) | 200,308,532 | `ftrt`; `NGNE` @80, length 5,643,710 B; `THGW` @5,643,792, length 194,664,736 B |
| [depth_anything_v2_vitl-fp16.engine](https://huggingface.co/ruffy369/Depth-Anything-2-Tensorrt-Engine/blob/main/depth_anything_v2_vitl-fp16.engine) | 676,479,188 | `ftrt`; `NGNE` @80, length 7,798,641 B; `THGW` @7,798,728, length 668,680,456 B |
| [PCB baseline model.engine](https://huggingface.co/thangkt/PCB-Prune-YOLO-TensorRT-FP16/blob/97721f543731a8022bfa2f425972d11b56e02c1b/baseline/model.engine) | 7,839,964 | 644 B of JSON, `ftrt` @648, declaring 7,839,316 B |
| [GigaAM v4 advance.engine](https://huggingface.co/moonbox-dev/GigaAM-v4-TensorRT/blob/d4ba3419dcb7982377489644171dd950920458b8/fp16/advance.engine) | 59,731,268 | `ftrt` @0, three entries, `qtrt` at +28 |
| [MobileSAM decoder.engine](https://huggingface.co/moonbox-dev/MobileSAM-TensorRT/blob/b8497cd4f7a37ea2396fb11ffbfad2d38d4d4dd0/fp16/decoder.engine) | 75,126,060 | `ftrt` @0, three entries, `qtrt` at +28 |
| [Whisper Small rank0.engine](https://huggingface.co/baseten/whisper_trt_small_260817_NVIDIA_RTX_PRO_6000_Blackwell_Server_Edition_1_3_0rc20/blob/87b8ccf1c138d398aa9ef9413b95d9f3808599f0/decoder/rank0.engine) | 278,946,212 | `ftrt` @0, two entries, `rtrt` at +28 |

Netron's RetinaFace upload has no stated sample license. The YOLOv8n JSON
reports AGPL-3.0 and Ultralytics 8.2.17. The two loreleva headers report
Ultralytics 8.1.35. These are exporter versions. Full sample SHA-256 values
for RetinaFace and YOLOv8n from the prior pass are
`4b7cdd0bf914e58cb30a34453102c238fcc4bbb71ff1466a4ac997ff85872874`
and `e1817058abc1f21db61cc086dd4ddabe405f7d91f3c48141693534ae9cf159bc`,
respectively. Publisher-reported full hashes are available in each Hugging
Face file listing. The ranged suffix SHA-256 values are
`5ea3b7d0d0aefdd9d8454b0237f57f9ab35cbff123a9335dd82bd971ba21ab57` for
RTX 3090 and `5e3af55b9546efd97e06a3b6deb9cae7cdf159fbf958180b6877dbb3c87ba865`
for ViT-S. For the tagged-stream work (2026-12-23) the 320-pixel YOLOv8s plan was downloaded in full:
SHA-256 `6e57ae09b6c5ae69850afa8aab6bb38e89c4f2eb86dd904eb852529e9561e400`. The source-graph check used Netron's
[yolov8n.onnx](https://github.com/lutzroeder/netron/files/15214443/yolov8n.onnx.zip) (SHA-256 of the member
`dd9f30ae17e46d00d4e3702a416cfe5079e3015772e51aeee91c39ee2f99deb8`). It is a separate Ultralytics export,
not the plan's own source, so it can confirm names and structure but not exact identity.

## Schema and family

- Schema availability is **none** for the full engine and timing cache. NVIDIA's
  public SDK source is useful for the outer tag and producer bytes. Netron
  recognizes headers and provides no tensor or compiled graph reader.
- The closest parser family for `ftrt` is a partitioned proprietary container
  such as `lazy/om`. The wrapper is a signed-length-prefixed JSON preamble.
- The target identifier here is the TensorRT plan. Netron tries its reader on
  several foreign extensions including `.onnx`, `.pt`, and `.uff`.
  Only `.engine`, `.plan`, and `.trt` are established plan suffixes in
  these samples. `.trtmodel` remains a filename hint from the identification
  table.

## Identification

- Raw plan magic is ASCII `ptrt` or `ftrt` at the plan start. For wrapped
  files, read a positive signed little-endian length at 0, check the JSON
  object span, and verify the tag at `4 + L` within the probe budget.
  Safetensors uses a different prefix width. An extension alone is weak
  evidence because OM and UFF can also use `.engine`.
- Rank the observed envelope as `STRUCTURE` when its size and layout
  checks pass within the probe budget. For `ftrt` revision 0, compare the
  declared size with the plan slice and validate the bounded directory.
  For standalone `ptrt` revisions 0 and `0x60`, compare the declared
  body length with the enclosing slice. A short or unfamiliar record
  with a verified signature can retain `MAGIC` rank. Treat the shared
  `.engine` suffix as an extension hint.
- The Netron FlatBuffers-shaped heuristic uses a u64 total size followed
  by a bounded root/vtable relationship. Its scope remains unconfirmed.
  Neither the verified `ftrt` nor `ptrt` sample family begins with that
  length word.

## File map and structures

All multibyte fields examined are little-endian. Regions below describe
sample observations and source evidence. The `tensorrt` parser reads
this envelope through the scanner and `pparse tensorrt view --print PATH`.
It preserves extraction-relative ranges for opaque payloads and exposes
verified `NAEL` PE images as scanner child extractions.

### Outer `ftrt`, revision 0

| Offset | Length | Candidate field | Evidence |
|---|---:|---|---|
| 0 | 4 | `ftrt` | SDK and ten prefixes |
| 4 | 4 | Serialization revision | SDK reads u32, all ten observations 0 |
| 8 | 8 | Section count, observed 1 to 3 | E3. First section begins at `32 + 24 × count` in all ten. Upper four bytes are zero. Whether they form a separate reserved field is unknown. |
| 16 | 8 | Total container size | E3. Equals the file length minus the plan start in all ten. The PCB wrapper provides evidence for a nonzero base. |
| 24 | 4 | Producer major, minor, patch, build, one byte each | SDK-derived. Tencent `09 02 00 05` and Depth Anything `0a 08 00 2b` agree with their published versions. |
| 28 | 4 | Raw tag | Eight `rtrt`, two `qtrt`. Field purpose unknown. |
| 32 | 24 per entry | Directory record | E3/E4. Four tag bytes, four zero bytes of unknown meaning, eight-byte offset relative to plan start, and eight-byte section length. |
| Directory end | Variable | Sections named by their tags | E3/E4. `NGNE` starts with `ptrt` in all ten. `THGW` is a distinct bounded region in the observed two- and three-entry samples. The three-entry variant starts with `NAEL`. Payload interpretation remains open. |
| Between and after sections | Variable | Alignment gaps | E3. Every section and the outer trailer start at the previous region end rounded up to 8 bytes, from the `ftrt` base. Range checks verified all nonempty gaps as zero-filled. |
| EOF minus 4 | 4 | Outer trailer marker | E3. All ten end in `99 8b 8d 8b`, the bytewise complement of `ftrt`. |

The directory records tile each observed plan with its header, padding and
footer (E4). The nested `NGNE` range includes the four-byte complement of
`ptrt`, `8f 8b 8d 8b`, in all ten (E3). It precedes the alignment gap or
the next section. The three wrapped standalone revision-zero samples
also have that marker at EOF. RetinaFace revision `0x60` ends with four
zeros, and its +20 word is `0x166CF9F6` (purpose unresolved). Marker
and alignment results apply to these samples.

Additional directory vectors use `(offset, length)` relative to `ftrt`.

| Sample | `NAEL` | `NGNE` | `THGW` | Zero gap following `NGNE` |
|---|---|---|---|---:|
| PCB baseline | — | (80, 1,698,681) | (1,698,768, 6,140,544) | 7 |
| GigaAM v4 | (104, 44,244,592) | (44,244,696, 2,843,877) | (47,088,576, 12,642,688) | 3 |
| MobileSAM | (104, 44,244,592) | (44,244,696, 10,421,580) | (54,666,280, 20,459,776) | 4 |
| Whisper Small | — | (80, 5,025,230) | (5,025,312, 273,920,896) | 2 |

In the wrapped PCB sample the absolute section starts are 728 and
1,699,416. In GigaAM and MobileSAM, `NAEL` is a Windows x86-64 PE DLL
with export name `nvinfer_lean_10.dll`. The static checks used
`objdump -f -h` on each prefix and ranged reads for the export and
certificate headers. Both DLLs have nine PE sections, including
`.nv_fatb` and `.nvFatBi`. The raw sections end at section-relative
44,234,240, where a 10,352-byte PE certificate table begins. The table
ends at 44,244,592, exactly the end of each `NAEL` entry (E4). The
certificate header declares the same size. Signature validity and code
contents were outside this check.

### Raw or nested `ptrt`

| Serialization revision | Header extent and size check | Evidence |
|---|---|---|
| 0 | 24-byte prefix. Words @+8 and +12 are retained as raw. u64 @+16 equals the enclosing `ptrt` span minus 24. | E3 on three independent Ultralytics exports and all three Tencent `NGNE` directory entries. |
| 0x60 | 24-byte prefix. u64 @+12 equals the span minus 24. u32 @+20 has unknown purpose. | E3 on RetinaFace. Netron suggests this order for 0x57, 0x59 and 0x61 as well, with those revisions still unverified. |
| 0xEF | 20-byte prefix supported by u64 @+8 equalling the `NGNE` length minus 20. Word @+16 is observed zero. | E3 on all three Depth Anything plans. The nested trailer confirms the declared record end. |
| 0xF0 | Same measured size relationship and zero word at +16. | E3 on GigaAM, MobileSAM, Whisper Small and PCB. The nested trailer confirms the declared record end. |
| 0x2B | Netron suggests the revision-zero order. | Unconfirmed on a sample. |

### Ultralytics prefix

Bytes 0–3 are the signed little-endian JSON length, bytes 4 through
`4 + L - 1` hold the JSON object, and the plan follows immediately. All four
sample wrappers agree with the writer. The PCB wrapper also confirms the
`ftrt` size and offsets use the plan start as their base. A verified
wrapper requires a complete JSON object and a plan tag at its declared
end. A plan tag found by a bounded search after an inconsistent length
would only be an identification hint.

The parser decodes a complete UTF-8 JSON object within pparse's 64 KiB
probe window using the standard JSON decoder. When selected explicitly on
a wrapper beyond that window, it checks for the plan tag at the declared
end and keeps the metadata span opaque.

## Compiled payload observations

Five complete modern `NGNE` sections were examined offline. The PCB file
was read in full (7,839,964 bytes); the other sources supplied just their
directory-bounded `NGNE` ranges and 64 KiB prefixes of `THGW`. The
[payload vectors](../../tests/labs/tensorrt/payload-vectors.json) pin
the examined `NGNE` hashes. No public plan was deserialized.

| Sample | `ptrt` revision | Tensor count word offset from `NGNE` | Tensor records | Dimension width | Tagged CUDA fatbinaries / bytes |
|---|---:|---:|---:|---:|---:|
| PCB baseline | 0xF0 | 530 | 128 | 8 B | 17 / 243,456 |
| GigaAM v4 | 0xF0 | 730 | 4 | 8 B | 3 / 304,208 |
| MobileSAM decoder | 0xF0 | 2,554 | 22 | 8 B | 15 / 3,359,784 |
| Depth Anything ViT-S | 0xEF | 3,360 | 58 | 4 B | 21 / 2,516,448 |
| Whisper Small decoder | 0xF0 | 3,322 | 446 | 8 B | 0 / 0 |

### Counted tensor metadata (inferred, E3/E4)

The offset in the table above points to tag `08 80 01 00`, followed by
a LE u64 count that matches all 658 record starts across the five
samples. A record starts with `9f 80 01 00 26 80 01 00` and ends with
`60 7f`. The next byte is the first byte of the next record marker,
or the first byte of `09 80 01 00` following the last record.

| Record offset | Width | Observed field |
|---|---:|---|
| 0 | 8 | Record marker |
| 8 | 12 | `07 80 01 00`, raw u32 and one raw four-byte tag |
| 20 | 26 | `18 80 01 00`, u64 byte length, `01 80 0c 80 01 00`, identical u64 byte length |
| 46 | Name length | UTF-8 name bytes |
| From end of name +17 | 4 | Tagged u32 dtype ID. Public SDK `DataType` numbers agree with known input types and the precision differences in the sample corpus. Raw ID is retained. |
| From end of name +28 | 76 | Tag `09 80 01 00`, u64 count 8, eight signed 64-bit values. Fixed contiguous examples agree with element strides. Keep the raw array. |
| From end of name +114 | 26 + rank × width + 2 | Shape tag, tagged u32 rank, `01 80`, element tag and identical u64 dimension count, signed values, and close tag. In 0xEF, use `11 80 01 00`, `07 80 01 00` and `ee 7f` with four-byte dimensions. In 0xF0, use `ea 80 01 00`, `09 80 01 00` and `15 7f` with eight-byte dimensions. |

The name lengths and rank counts independently agree. PCB's `images` is
`[1,3,640,640]` and `output0` is `[1,10,8400]`; MobileSAM's
`image_embeddings` is `[1,256,64,64]` and its `point_coords` is
`[1,-9,2]`, consistent with the publisher's dynamic axis. Keep the
negative raw values; report those axes as dynamic. The IDs observed are
0 (F32), 1 (F16), 2 (I8), 3 (I32), 4 (BOOL), and 8 (I64). The public
[TensorRT 10.13 header](https://github.com/NVIDIA/TensorRT/blob/release/10.13/include/NvInferRuntimeBase.h)
is the enum reference. The publisher shape references are the
[PCB model card](https://huggingface.co/thangkt/PCB-Prune-YOLO-TensorRT-FP16)
and [MobileSAM model card](https://huggingface.co/moonbox-dev/MobileSAM-TensorRT).
Record tails contain additional fields whose meanings are unresolved.
The optional `pparse tensorrt payload --print PATH` command reports the
decoded records and storage slots under `NGNE`. Tensor-to-slot
associations, exact stored length, and fused graph edges remain unresolved
in the production parser.

### Two weight arenas and slot table (inferred, E3/E4)

At `NGNE+218`, tag `09 80 01 00` introduces the LE u64 length of
the leading `THGW` arena. At +230, `e9 80 01 00 09 80 01 00`
introduces a u64 table byte length. The table begins at +246. Its
entries are LE pairs of u64 ID and offset into the second arena.
The entries are ordered by unique increasing ID and increasing offset.
When present, the first slot starts at offset zero. Each slot is
bounded by the next offset or the indexed arena end. Slot capacity can
include slack or other bytes.

A nonempty table ends in a 32-byte footer. Its u32 at +0 is the entry
count and its u64 at +4 is the indexed arena length. The last 20 bytes
remain opaque. Immediately after the table, a tagged block has
two copies of the indexed length in u64 fields at +24 and +36. The
copy of the length in the footer agrees when present. In every sample
the leading and indexed arena lengths sum to the outer `THGW` length.

| Plan | Leading arena bytes | Indexed arena bytes | Slots |
|---|---:|---:|---:|
| PCB baseline | 6,140,544 | 0 | 0 |
| GigaAM v4 | 0 | 12,642,688 | 13 |
| MobileSAM decoder | 318,592 | 20,141,184 | 122 |
| Depth Anything ViT-S | 5,926,944 | 43,660,288 | 174 |
| Whisper Small decoder | 193,203,712 | 80,717,184 | 151 |

A byte-for-byte comparison against the publisher's
[MobileSAM ONNX decoder](https://huggingface.co/moonbox-dev/MobileSAM-ONNX/blob/b9c04f7aa9855152521728def8ac956f8746ed03/fp16/decoder.onnx)
found 125 unique nonzero initializers of at least 32 bytes in the
engine's `THGW`. Their nonoverlapping ranges cover 15,176,832 of
20,459,776 bytes (74.18%). Of the matches, 106 begin at slot offsets
relative to the indexed arena, covering 14,104,192 bytes. All 106 fit
their slot capacities; 96 exactly fill them. The ONNX graph has 1,146
nodes and 136 initializers. It includes the source resize path that the
publisher removed from the engine. This cross-check verifies stored
bytes and selected I/O shapes. It supplies no mapping from slot IDs to
the fused graph. [Publisher engine notes](https://huggingface.co/moonbox-dev/MobileSAM-TensorRT)

### CUDA fatbinaries (inferred, E4)

In the four positive `NGNE` samples, each recognized bundle has a
four-byte big-endian length immediately before `50 ed 55 ba 01 00 10 00`.
That length equals 16 plus the fatbinary's own LE u64 payload size.
Entries tile the payload using their LE header length at +4 and padded
payload length at +8. A CUDA 12.4 `cuobjdump --list-elf` check on the
first three PCB bundles found one sm_75 cubin in each. The header layout
also agrees with the [LLVM producer](https://codebrowser.dev/llvm/clang/lib/Interpreter/DeviceOffload.cpp.html).
Standalone ELF signatures occur elsewhere in the samples, including in
Whisper. The signatures alone do not establish object boundaries.
The [CUDA fatbinary parser](FORMAT-cuda-fatbin.md) reads the extracted
bundles and preserves their compressed entries. Payload inspection also
checks the `.nv_fatb` section of each verified `NAEL` PE image for
bundles, which are attached to the PE extraction.

## Tagged stream and layer graph (2026-12-23)

Found statically, without a GPU or the SDK, in three complete public plans:

- yolov8n: raw `ptrt` revision 0
- YOLOv8s 320: raw `ptrt` revision 0
- PCB baseline: `ftrt` with an `NGNE` section holding `ptrt` revision 0xF0

The payload parser (`pparse tensorrt payload`, `TensorRTPayload.graph()`) reads it as follows:

- For raw revision 0, it walks the body after the 24-byte header.
- For `ftrt`, it walks the body of the first `NGNE` section after the nested header.
- In both cases the walk runs up to and including the `ptrt` trailer.

### Grammar (E4: the tokens tile each whole body to its trailer)

| Bytes | Meaning |
|---|---|
| `T 01 00`, T in 0x8002–0x8019 except 0x8018 | Typed scalar. Size by tag: 0x8002 u8, 0x8003 i8, 0x8006 u32, 0x8007 i32, 0x8008 u64, 0x8009 i64, 0x800a bool, 0x800b f32, 0x800c char, 0x8019 f64. |
| `18 80 01 00 n:u64` then `01 80 0c 80 01 00 n:u64` and n bytes | String. The two counts are equal in every case seen (E3). |
| `01 80 E 01 00 n:u64` | Array of n elements of tag E. Scalar elements are raw. Object elements have no opening tag, and each ends with `~E`. Arrays of arrays nest the same way. For an unknown E whose first element is not a token, the element size is the first of 4, 8, 1 or 2 bytes that lands on a token (0x80c1 is 4). |
| `T 01 00`, any other T | Object, closed by the 16-bit complement `~T` (e.g. `60 7f` closes 0x809f). |
| Same, never closed | Marker with no body, e.g. 0x800e, 0x800f, 0x8029. It ends when the complement of an enclosing object arrives. |
| `09 80 01 00 n:i64`, then bytes that are not a token, then a token at +n | Raw blob of n bytes. |

The NGNE tensor records documented above are objects of this grammar. Their fixed offsets are one instance of it.

The stream ends with a bool, then `06 80 01 00` and a u32 whose bytes are the `ptrt` trailer.

Walk results:

| Plan | Objects closed | Markers left open at the end | Tree nodes |
|---|---:|---:|---:|
| yolov8n | 10,197 | 189 | 39,717 |
| YOLOv8s 320 | 8,132 | 265 | 30,854 |
| PCB | 5,876 | 161 | 23,016 |

Each plan leaves two or three unclosed objects at the end, which suggests the top-level structure closes implicitly.

### Layer records (E3)

A layer is an object whose first items are:

```
u64 n, array<T>[n] inputs, u64 m, array<T>[m] outputs, string name, [string origin], marker 0x800f, i32, u64, ...
```

- The u64 counts equal the array counts in every record (E3).
- Each tensor element is: string name, then two int-list objects, then a close.
  - Each int-list object is i32 n followed by an array of n integers.
  - Revision 0 uses 0x806c elements with 0x8011 lists of i32. This agrees with the 0xEF layout.
  - 0xF0 uses 0x8069 elements with 0x80ea lists of i64.
- The second int list is the shape.
  - In PCB the input `images` is `[1, 3, 640, 640]`.
  - In yolov8n negative values stand for symbolic sizes. For example `images` is `[1, 3, -28, -29]`, and `output0` is split into `[1, 4, -78]` and `[1, 80, -169]`, which is 84 channels.
  - The first int list is not understood: it is often all zeros.
- The 0xF0 form adds an origin string after the name: `[ONNX Layer: a]` entries joined by 0x1E.
  - The parser keeps it raw and lists the node names.
  - Text of any other form is kept raw only.
- Layer kinds are object tags specific to the producer. A convolution is 0x8094 in revision 0 but 0x8082 in 0xF0.

| Plan | Layers (kinds) | Tensors | Edges | Graph inputs / outputs | In-place concat tensors | Edges against stream order |
|---|---:|---:|---:|---|---:|---:|
| yolov8n | 187 (13) | 149 | 228 | `images` / `output0` | 24 | 0 |
| YOLOv8s 320 | 263 (11) | 232 | 303 | `images` / `output0` | 19 | 0 |
| PCB | 158 | 128 | 195 | `images` / `output0` | 17 | 0 |

Notes on the table:

- In PCB, 128 tensors equals the 128 tensor records counted in the `NGNE` table above (E3).
  - 128 layers carry ONNX origins, naming 222 distinct nodes.
  - The other 30 layers are reformat copies with an empty origin.
- A tensor written by several layers is a concatenation done in place: each producer writes its own slice.
  - Stream order is execution order. Every single-producer edge agrees with it.
  - So a consumer is joined only to producers that come before it.
  - Which slice a consumer reads is not decoded.
  - One yolov8n edge (a later copy into `/model.14/Concat_output_0`) would otherwise point backwards.

Check of yolov8n against the source ONNX (local functions inlined, 212 nodes; E3):

- 78 layers cite ONNX node names, covering 188 distinct nodes.
- 71 of the 149 tensor names are ONNX tensor names.
- All 82 edges that map onto ONNX tensors run the same way as in ONNX.
- In 38 cases the plan's producer of an ONNX-named tensor differs from the ONNX producer. All 38 are concat outputs, and the plan's producer is a slice writer or a `copy` of a concat input.

### Weights and kernel code (E1–E3)

In revision 0 the weights and kernel code sit in one raw blob near the start:

- yolov8n: 3,442,692 bytes at body +0x6E.
- YOLOv8s 320: 44,657,360 bytes.

No per-tensor table into the blob has been located yet. In PCB the weights live in `THGW`, outside the stream.

Later in the yolov8n stream, kernels are byte arrays (0x8002):

- 13 are ELF cubins (`generatedNativePointwise`). Header e_flags 0x570557 means sm_87, i.e. Jetson Orin. `cuobjdump -elf` and `nvdisasm` decode all 13 (215–680 instructions each).
- 21 are a 1024-byte kernel name, e.g. `sm80_xmma_fprop_implicit_gemm_interleaved_i8i8_i8i32_f32_nch...` or `ampere_first_layer_filter3x3_imma_fwd_swish`, followed by a CUDA fatbinary at +1024.
- 1 is a name alone (1,032 bytes), apparently a reference to a library kernel.

Together these arrays hold 744,432 bytes. The parser reports them inside the walked tree but does not extract them yet.

### Coverage reported

`graph()["coverage"]` reports the following separately:

- Layers, distinct tensors and connections.
- Layers with origins.
- Blob bytes, which stay opaque.
- Whether the walk reached the trailer.

What is still missing:

- Tensor data types.
- The meaning of the first int list.
- The slice offsets inside concatenations.
- Any weight-to-tensor mapping.

### Bounds and failure behavior

- The walk is opt-in (payload view only). It runs once the whole plan is present, so resume is unaffected.
- It stops with a recorded error, never an exception, in these cases:
  - Bytes that are not a token.
  - A close with no matching open.
  - String counts that differ.
  - An array or string that runs past the body.
  - More than 4,096 levels of nesting.
  - More than 1,000,000 items, which is about 300 MB of tree. The largest sample has 40k.
- Envelope regions are the same with and without it.
- A plan whose body is not a stream (e.g. RetinaFace, revision 0x60, not walked) keeps its envelope result.

## Tensors, graph and provenance

The recovery goal is to extract original tensor and graph records wherever
the plan preserves them. When original records are unavailable, fused
tensor records and the compiled graph are valid results independently.
Measure coverage separately for tensor metadata, graph connections and
stored weight byte ranges. Record runtime-only values, stripped weights
and regions whose layout is unresolved.

- The directory locates `THGW` in the observed two- and three-entry plans. The tag
  and file spans do not establish tensor offsets, data types or packing.
  The SDK refitter can supply original names and prototypes for controlled
  builds. Build both a regular and stripped version of a model with a
  distinctive constant initializer and compare those outputs by byte
  extent, hash and name.
- The SDK engine inspector reads optimized layer metadata after
  deserialization. The detail depends on the build's profiling verbosity.
  Export its JSON from a trusted local build with detailed verbosity, and
  record the named I/O and profile shapes separately through the engine APIs.
  Use these as Phase B oracle outputs for the fused layers, tensor
  metadata and ordered input/output connections.
- `ftrt` supplies the producer version in the header. The plan also
  records compatibility information per NVIDIA, with byte positions still
  unknown. Ultralytics JSON may carry exporter version, date, author,
  classes, task and input size. Keep these separate from the SDK version.

## Companions, variants and tools

- Weight-stripped plans use the identical ONNX source or application-supplied
  named weights when refitting. NVIDIA documents no standalone refit weight
  wire format. An engine may package a compatible lean runtime or native
  plugins. The two PE fixtures above support identification of an embedded
  lean DLL through its own headers. Compare controlled builds to determine
  which options govern the presence of this entry and related header words.
- ONNX Runtime `EPContext` can refer to a relative cache path or embed the
  plan inline. Torch-TensorRT can package plan bytes in exported programs.
  Triton commonly uses `model.plan` alongside a model configuration. No
  new external container parser was identified for the baseline work.
- The build timing cache is separate from plans, calibration tables and
  TensorRT-RTX's runtime cache. Test an empty cache, a cache after a small
  build, and one build with compilation caching disabled. On SDKs with
  editable cache support, record enumerated keys and queried values as
  comparison evidence. The cache's magic and byte layout remain open.
- NVIDIA SDK use is approved for Phases A–D. The local host has no NVIDIA
  GPU, driver device or `trtexec`. NVIDIA's [11.0 sample archive](https://github.com/NVIDIA/TensorRT/releases/download/v11.0/tensorrt_sample_data_20260602.zip)
  has 48 ZIP directory entries and contains no `.plan`, `.engine` or `.trt`
  file. See the [lab recipe](../../tests/labs/tensorrt/README.md) for pinned
  releases, a fixed-shape MatMul and the producer capture procedure.

## Open questions and next experiments

1. Extend the baseline envelope only as more layouts are verified.
   Use bounded static reads for SDK binaries or compiled payloads as
   further layout questions arise.
2. Independently, build controlled fixtures on a GPU with pinned 10.8 and
   11.x SDKs under yannt-1b9.1 (optional GPU task yannt-pgot). Compare the directory, padding and trailers
   to the public vectors and capture `trtexec --getPlanVersionOnly` output.
   The 11.0 reader documents the revision-zero producer header. A byte-level
   test on a plan produced by 11.x is still pending.
3. Resolve the type or purpose of the high count word at +12, raw tag at
   +28, directory word at entry +4, the legacy `ptrt` words at +8
   and/or +12 and the modern `ptrt` word at +16. The legacy revision
   `0x60` word at +20 and Netron's `0x2B`, `0x57`, `0x59` and
   `0x61` layouts need independent samples.
4. Compare trusted builds with and without an embedded lean runtime to
   test the correlation between `NAEL` and the tag at +28 across SDK
   releases and platforms. Compare differential builds and stripped weights
   separately to infer `THGW` and the compiled graph record layouts.
6. Graph (done statically 2026-12-23; see "Tagged stream and layer graph"). Still open, tracked in yannt-1b9.5:
   - The first int list of a tensor.
   - Tensor data types inside the stream.
   - The concat slice offsets (probably the 0x804f/0x8068/0x804e objects after the shape in revision 0).
   - A weight-to-tensor table into the revision-0 blob.
   - Layer-kind names.
   - Whether the walker reads the remaining modern plans, which are only held as windows here.
   - RetinaFace (revision 0x60) has a different body, still opaque.
5. Give the cache an independent identification experiment. Confirm any
   relationship to Netron's unnamed FlatBuffers heuristic using positive
   and negative samples.

## Test vectors

[Replay instructions and pinned sample windows](../../tests/labs/tensorrt/README.md)
cover 14 plans. The parser reproduced the envelope coverage below on
all 14 using only those windows. Inter-section zero gaps on Depth Anything ViT-S, ViT-B
and ViT-L measure 5, 2 and 7 bytes. The trailing gap on the Tencent
samples is 0, 3 and 3 bytes for A100, RTX 3090 and RTX 4090 respectively.
The other `ftrt` samples have no outer trailing gap.

Known envelope bytes count the wrapper and bounded headers (including raw
words in them), directory, observed padding and confirmed markers. The
remainder of each plan is opaque at this level. With the payload view, the three complete plans
(yolov8n, YOLOv8s 320 and PCB) also give the layer graph in "Tagged stream and layer graph". Their counts are
pinned in `tests/unit/test_tensorrt_stream.py::test_public_samples`, which runs when `PPARSE_TENSORRT_SAMPLES`
names a folder holding the files.

| Sample | Envelope bytes | File coverage |
|---|---:|---:|
| RetinaFace | 24 | 0.001031% |
| YOLOv8n and YOLOv8s 320 / 640 | 1,693 each | 0.03597% / 0.003672% / 0.003661% |
| Tencent A100 / RTX 3090 / RTX 4090 | 88 / 91 / 91 | 0.00000286% / 0.00000295% / 0.00000297% |
| Depth Anything ViT-S / ViT-B / ViT-L | 113 / 110 / 115 | 0.0002051% / 0.00005492% / 0.00001700% |
| PCB baseline | 763 | 0.009732% |
| GigaAM v4 | 135 | 0.0002260% |
| MobileSAM | 136 | 0.0001810% |
| Whisper Small | 110 | 0.00003943% |
