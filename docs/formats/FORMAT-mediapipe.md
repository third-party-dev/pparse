# FORMAT: mediapipe

Status: complete (bundles and graph envelope; calculator options stay opaque in binary graphs)   Updated: 2026-12-22
Blocked: none
Producer(s): MediaPipe (Google, `google-ai-edge/mediapipe`): `mediapipe_binary_graph` / `text_to_binary_graph` (graphs), `mediapipe.tasks.python.metadata.metadata_writers` (`.task` bundles, tflite metadata), TFLite Metadata Writer / Model Maker        Extensions: .task, .binarypb, .pbtxt, .tflite (+ zip with `.tflite`/`.binarypb` members)        Beads: yannt-yr5

Resolution: "MediaPipe" is **not one file format**. The task text ("MediaPipe
files (.pbtxt)") and the `mediapipe` entry in `ident/extensions.py:404-415`
(`exts: ['.pbtxt']`, note "Models often in TensorFlow Lite / custom graph files")
cover only one of four artifacts, and `.pbtxt` itself is generic (see below).
What exists, from sources:

| Artifact | What it is | Distinct format? | Container around other formats? |
| --- | --- | --- | --- |
| `.pbtxt` graph | Text-format protobuf of `mediapipe.CalculatorGraphConfig` (`calculator.proto:237`). Netron reads it (`mediapipe.js`). | Yes (a protobuf-text message type), but extension is shared with every other `.pbtxt` | No (references models and subgraphs by name/option, does not embed them) |
| `.binarypb` graph | Same message, binary protobuf (`text_to_binary_graph.cc:65` serialises with `SerializeToZeroCopyStream`; Bazel rule emits `<name>.binarypb`, `mediapipe_graph.bzl:166`). `.binarypb` is only a naming convention: another member of a `.task` is a `.binarypb` that is not a graph config (see Samples) | Yes, but only by schema; no magic | No |
| `.task` model bundle | A **zip archive, all members stored uncompressed**, holding several `.tflite` models plus other files (`.binarypb`, optionally `manifest.pb`) | Yes (profile of zip) | **Yes: embeds TFLite flatbuffers (and binary protobufs)** |
| `.tflite` with metadata | An ordinary TFLite flatbuffer (`TFL3`) whose `Model.metadata` has an entry `TFLITE_METADATA` pointing to a second flatbuffer with identifier `M001` (TFLite Metadata schema), optionally followed by an appended zip of "associated files" | **No**: it is TFLite plus a metadata convention (the TFLite Metadata flatbuffer is a distinct schema, `metadata_schema.fbs`) | Contains a nested flatbuffer; may have a trailing zip |

So for pparse: `.task` = zip + embedded tflite/binarypb (parser to build on
`lazy/zip`, no new container), `.tflite` metadata = extra view/schema on the
existing TFLite parser (belongs with TASK-77), `.pbtxt`/`.binarypb` graphs =
protobuf (text/binary) with a MediaPipe schema. The `ident/extensions.py` entry
should list `.task` and `.binarypb` and mention the zip bundle; `.pbtxt` alone is
not a reliable claim (Netron decides by content: `mediapipe.js:7-9` requires a
`node` tag plus one of `input_stream`/`output_stream`/`input_side_packet`/
`output_side_packet`). Newer on-device LLM bundles are a different format, see
Open questions (`.litertlm`).

## Sources
| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| https://raw.githubusercontent.com/google-ai-edge/mediapipe/master/mediapipe/tasks/cc/core/model_asset_bundle_resources.cc (accessed 2026-12-04) | official | `.task` loading: whole buffer passed to `ExtractFilesfromZipFile` (l.79-83); lookup by member name `GetFile` (l.86); optional member `manifest.pb` parsed as `BundleManifest` (l.115-125) | Apache-2.0 (header l.1-14). Line numbers from local copy |
| https://raw.githubusercontent.com/google-ai-edge/mediapipe/master/mediapipe/tasks/cc/metadata/utils/zip_utils.cc (accessed 2026-12-04) | official | zip reader: members opened raw, method must be `Z_NO_COMPRESSION` else "Expected uncompressed zip archive." (l.60-75); members exposed as `string_view` into the buffer (l.145-154, bounds check l.145-151); data position from `unzGetCurrentFileZStreamPos64` (l.94) | Apache-2.0. Uses minizip's `unzOpen2_64`, i.e. standard zip (EOCD at end), zip64 capable |
| https://raw.githubusercontent.com/google-ai-edge/mediapipe/master/mediapipe/tasks/python/metadata/metadata_writers/model_asset_bundle_utils.py (accessed 2026-12-04) | official | bundle writer: `AlignZipFile` subclass, only `ZIP_STORED` allowed (l.37-53), default alignment 4 (`_ALIGNMENT`, l.23), zero padding written before each local header (l.40-47), requires >= 2 input files (l.71-72) | Apache-2.0 header |
| https://raw.githubusercontent.com/google-ai-edge/mediapipe/master/mediapipe/tasks/metadata/bundle_manifest.proto (accessed 2026-12-04) | official | `BundleManifest { publisher=1, bundle_id=2, license=3 }` (strings), "Manifest for *.task bundles" (l.23-33) | proto3, package `mediapipe.tasks`; Apache-2.0 header expected (header not in the lines read: unconfirmed) |
| https://raw.githubusercontent.com/google-ai-edge/mediapipe/master/mediapipe/framework/calculator.proto (accessed 2026-12-04) | official | `CalculatorGraphConfig` (l.237) with `Node` (l.239; name=1, calculator=2, input_stream=3, output_stream=4, input_side_packet=5, output_side_packet=6, options=7, node_options=8 `Any`, input_stream_handler=11, executor=14 ...), graph-level `node=1`, `input_stream=10`, `output_stream=15`, `input_side_packet=16`, `output_side_packet=17`, `packet_factory=6`, `status_handler=9`, `runtime_info=22` | field numbers read via grep of local copy (numbers only; unconfirmed beyond that). Proto3 (`syntax = "proto3"`), imports `calculator_options`, `mediapipe_options`, `packet_factory`, `packet_generator`, `status_handler`, `stream_handler` and `google/protobuf/any.proto`. Apache-2.0 (header l.1-14 of fetched file) |
| https://raw.githubusercontent.com/google-ai-edge/mediapipe/master/mediapipe/framework/tool/text_to_binary_graph.cc and `.../mediapipe_graph.bzl` (accessed 2026-12-04) | official | pbtxt to binarypb tool (TextFormat parse l.49, binary serialise l.65); Bazel macro `mediapipe_binary_graph` writes `<name>.binarypb` (l.166) | `.binarypb` is a naming convention, not a registered magic |
| https://raw.githubusercontent.com/google-ai-edge/mediapipe/master/mediapipe/tasks/metadata/metadata_schema.fbs (accessed 2026-12-04) | official | TFLite Metadata schema: `namespace tflite` (l.15), `file_identifier "M001"` (l.57), `file_extension "tflitemeta"` (l.74), `ModelMetadata` table (l.688), `root_type ModelMetadata` (l.732), `min_parser_version` (l.729) | 28 KB; Apache-2.0 header (l.1-13). Same schema family as the TFLite Support project (not compared) |
| https://raw.githubusercontent.com/google-ai-edge/mediapipe/master/mediapipe/tasks/cc/metadata/metadata_extractor.cc and `metadata_populator.cc` (accessed 2026-12-04) | official | buffer name `TFLITE_METADATA` (extractor l.41, populator l.37); identifier check `ModelMetadataBufferHasIdentifier` (extractor l.149); associated files = zip tried on the whole tflite buffer, failure "Unable to open zip archive." is tolerated (extractor l.189-197); populator appends zip members to the tflite (populator l.98-) | Apache-2.0 |
| Netron `source/mediapipe.js`, `source/view.js:7304` (`this.register('./mediapipe', ['.pbtxt'])`), `source/tflite.js:56,107-160` (local checkout dd82f5d, accessed 2026-12-04) | RE (third-party reader) | pbtxt graph reader: `match` by tags (`mediapipe.js:7-9`), hand-written text-proto object parser (`mediapipe.Object`, `mediapipe.js:205-`), no schema (`mediapipe.proto = {}` l.18); node `calculator` -> op type, `Calculator` suffix stripped (`mediapipe.js:119`), streams = `input_stream`/`output_stream`/side packets with `TAG:name` or `TYPE:TAG:name` splitting (`mediapipe.js:52-60`); tflite reader tries `zip.Archive.open` on the stream (`tflite.js:56`) and reads `TFLITE_METADATA` (`tflite.js:128-133`) | Netron MIT (Lutz Roeder). Netron has **no** reader for `.task` or `.binarypb`; it also special-cases `mediapipe.BoxDetectorIndex` binary protobufs only to avoid misdetecting them (`tf.js:102`, `onnx.js:1533`, `view.js:7588`) |
| https://developers.google.com/edge/mediapipe/solutions/vision/hand_landmarker (accessed 2026-12-04) | official docs | "uses a model bundle with two packaged models: a palm detection model and a hand landmarks detection model"; examples load `hand_landmarker.task` | confirms bundle concept; does not state it is a zip (the code does) |
| https://developers.google.com/edge/mediapipe/solutions/genai/llm_inference (accessed 2026-12-04) | official docs | page now serves **LiteRT-LM** (`.litertlm`, "File Builder (.litertlm)"), i.e. the old LLM Inference page was replaced | see Open questions |
| https://pypi.org/pypi/mediapipe/json (accessed 2026-12-04) | official | PyPI `mediapipe` 1.3.0, license field "Apache 2.0" | wheel not downloaded |
| https://github.com/google-ai-edge/mediapipe/blob/master/LICENSE (accessed 2026-12-04) | official | repo license Apache-2.0 | |

Netron reader: yes for the text graph only (`source/mediapipe.js`, no bundled schema: the commented-out `mediapipe-proto` require, `mediapipe.js:17-18`); no for `.task`/`.binarypb`; tflite metadata partially via `source/tflite.js` + `tflite-schema.js`.

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| `.task`: no version field known; bundle identity may be in optional `manifest.pb` (`BundleManifest.bundle_id`), `ver_made` of the zip entries is Unix/2.0 (`0x314`, Python `zipfile`) | Samples named `.../float16/1/...` in the public `mediapipe-models` bucket (`1` = model version in the URL, not a format version) | n/a | face_landmarker.task (public, see below) |
| `.tflite` metadata: `ModelMetadata.min_parser_version` string (`metadata_schema.fbs:729`) and the file identifier as the smallest compatible parser version (l.723-726 comment) | n/a | n/a | blaze_face_short_range.tflite |
| `.binarypb`/`.pbtxt`: proto3 schema evolves with MediaPipe releases; no explicit file version | MediaPipe PyPI 1.3.0 is current on 2026-12-04 | n/a | hand_tracking_desktop_live.pbtxt |

## Samples
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| none local for `.task`/`.binarypb`/`.pbtxt` (`find tests -iname "*.task" -o -iname "*.binarypb" -o -iname "*.pbtxt"` empty) | | | | | | |
| `tests/data/models/yolo/yolov5su_float32.tflite` (local, not MediaPipe-specific) | not computed | 36,832,425 | TFL3 | local | n/a | Ultralytics export (probable, unconfirmed); has a zip at the end (see Inferences) |
| `face_landmarker.task` (head/tail 4 KiB only) | head 4 KiB `32bf870d35a3cb9e...`, tail 4 KiB `e9aae5dff6d50cf0...` (whole file not downloaded) | 3,758,596 | n/a | https://storage.googleapis.com/mediapipe-models/face_landmarker/face_landmarker/float16/1/face_landmarker.task | model card licence per model (Apache-2.0 for MediaPipe models expected; unconfirmed) | Google, MediaPipe Model Maker/bundler (probable; `ver_made` 0x314) |
| `blaze_face_short_range.tflite` (head/tail 4 KiB only) | head 4 KiB `0b27d646233e51f7...` | 229,746 | TFL3 + `M001` metadata | https://storage.googleapis.com/mediapipe-models/face_detector/blaze_face_short_range/float16/1/blaze_face_short_range.tflite | per model card; unconfirmed | Google |
| `hand_tracking_desktop_live.pbtxt` | e7b52a20be98d1b74bf9d682bccf4a00794c10be0f4e8fe859ab25f2d11c7e53 | 1,475 (per repo tree) | n/a | https://raw.githubusercontent.com/google-ai-edge/mediapipe/master/mediapipe/graphs/hand_tracking/hand_tracking_desktop_live.pbtxt | Apache-2.0 (repo) | hand-written |
| `mediapipe/util/tflite/testdata/test_model.tflite` | 8dadb61d1ac4ceefc136533708615716009b6a3d47314e09f7117010930a362d | 416 | TFL3, no `TFLITE_METADATA` string | https://raw.githubusercontent.com/google-ai-edge/mediapipe/master/mediapipe/util/tflite/testdata/test_model.tflite | Apache-2.0 (repo) | repo test data |

- Public bundles: `https://storage.googleapis.com/mediapipe-models/<task>/<name>/<precision>/1/<file>.task`. Sizes (HTTP HEAD, 2026-12-04): hand_landmarker 7,819,105; pose_landmarker_lite 5,777,746; gesture_recognizer 8,373,440; face_landmarker 3,758,596. Only the last is under the 5 MB sample limit.
- Tiny tflite with metadata in the repo tree: `mediapipe/model_maker/python/vision/gesture_recognizer/testdata/metadata/custom_gesture_classifier.tflite` (6,872 bytes per repo tree; not read).
- Small graphs: 215 `.pbtxt` files in the repo tree (smallest `mediapipe/framework/tool/testdata/test.pbtxt`, 91 bytes). No `.binarypb` file in the repo tree (generated by Bazel).
- Small `.task` generator: `create_model_asset_bundle({name: bytes, ...}, path)` from `model_asset_bundle_utils.py` (needs >= 2 members); a stdlib `zipfile` call with `ZIP_STORED` reproduces the container.

## Schema and family
- Schemas, all official and Apache-2.0 (headers in the fetched files; shippable with the header kept, pin to a MediaPipe commit):
  - `metadata_schema.fbs` (TFLite metadata, FlatBuffers, `M001`).
  - `calculator.proto` (graph config; proto3). It imports several other MediaPipe protos and `any.proto`, and `node_options` are `Any`-typed with per-calculator option messages (hundreds of `*_options.proto`); a minimal shipped descriptor set could cover the graph envelope and treat `Any` payloads as opaque/unknown messages.
  - `bundle_manifest.proto` (3 string fields).
  - TFLite `schema.fbs` already in `data/fbs/tflite/`.
- Netron reader: text graph only (see Sources).
- Family (§4 catalog): `.task` = Compressed/archived wrapper (zip, stored); `.tflite` = FlatBuffers; graphs = Protobuf graph. Overall `none(zip bundle of tflite + protobuf)`, per artifact: parsers to copy `lazy/zip` (+ `lazy/flatbuffers`/`view/tflite.py` for members), `lazy/protobuf` for `.binarypb`.

## Identification
- `.task`: no magic of its own. Zip: `PK\x03\x04` at offset **2** (not 0) in the sample (E3: head bytes `00 00 50 4b 03 04 14 00 00 00 00 00`; EOCD `PK\x05\x06` found at 3,758,574 = size - 22 and `cdoff + cdsz + 22 == size`). The two leading zero bytes are the alignment padding of `AlignZipFile` (source-stated: padding before local headers, `model_asset_bundle_utils.py:40-47`). A probe that requires `PK` at offset 0 would miss `.task`; pparse's `lazy/zip/__init__.py:101-103` finds the EOCD in the tail instead, which works. Discriminator from other zips: all central-directory methods are 0 (stored) and members include `*.tflite` (+ `.binarypb`/`manifest.pb`); extension `.task` is the weak signal.
- Extensions: `.task` (bundle), `.binarypb`/`.pbtxt` (graph), `.tflite`.
- `.tflite` metadata: `head[4:8] == b"TFL3"` (E3, both samples) then the string `TFLITE_METADATA` in the `Model.metadata` names (found at head offset 92 of blaze_face, preceded by length `0f 00 00 00`; E3) and a nested buffer with identifier `M001` (found at head offset 496 of the same file, preceded by `1c 00 00 00` as a flatbuffers root offset: E3 for presence, nesting/consistency not walked). The string `TFLITE_METADATA` is **absent** from the first 4 KiB of the 416-byte repo test model and of the local yolov5su model (negative for metadata, expected). Metadata is not always within the head, so only a full flatbuffers walk is conclusive.
- Appended zip (associated files, e.g. label files): zip EOCD in the tail of a `.tflite` (`PK\x05\x06` at tail offset 4074 of the local yolov5su model, E3; blaze_face has none in its tail). Source: `metadata_extractor.cc:189-197`, populator appends a zip.
- `.binarypb`: no magic; first bytes are protobuf field tags. For a `CalculatorGraphConfig` the first field would typically be `node` = field 1, wire type 2 (tag `0x0a`) or `input_stream` = 10 (tag `0x52`) / `output_stream` = 15 (tag `0x7a`): derived from the field numbers above, unconfirmed on bytes. Must be told apart from other `.binarypb` payloads (e.g. a member of face_landmarker.task, name `geometry_pipeline_metadata_landmarks.binarypb`, 19,376 bytes, which is a different message type).
- `.pbtxt`: text protobuf; accept as MediaPipe when top-level `node {` plus a stream-declaration key are present (`mediapipe.js:7-9`). Confusable with Paddle/UFF/TF `.pbtxt` (`view.js:7281-7304` registers `.pbtxt` for onnx, coreml, caffe, caffe2, tf, uff, paddle and mediapipe).
- Probe design: `.task`: Rank.STRUCTURE on zip EOCD + all methods stored + at least one `.tflite` member; `.tflite` metadata: sub-probe inside the TFLite parser, not a new format id; `.binarypb`/`.pbtxt`: Rank.EXTENSION plus content check; weak signals above.

## File map
not covered in breadth pass, except the checked layout of the one `.task` sample (E3: central directory in the tail, all numbers from the EOCD/CD in the last 4 KiB; gaps computed assuming local-header extra length 0, local headers other than the first not read):

| Offset | Length | Name | Type/Encoding | Evidence | Parsed? |
| --- | --- | --- | --- | --- | --- |
| 0 | 2 | padding (zero) | alignment fill | E3 (bytes read) | no |
| 2 | 30+20 | local header `face_detector.tflite` (method 0) | zip | E3 | no |
| 52 | 229,746 | `face_detector.tflite` data | embedded:tflite (`TFL3` at 56, root offset `0x1c` at 52) | E3 (CD size, head bytes) | no |
| 229,798 | 2 | padding | fill | E1 (arithmetic from CD, unread) | no |
| 229,800 | 2,553,590 | local header + data `face_landmarks_detector.tflite` | embedded:tflite | E3 (CD) | no |
| next +3 | 19,376 | `geometry_pipeline_metadata_landmarks.binarypb` | embedded:binary protobuf (message type unknown) | E3 (CD) | no |
| next +3 | 955,312 | `face_blendshapes.tflite` | embedded:tflite | E3 (CD) | no |
| 3,758,272 | 302 | central directory (4 entries, all `ver_made` 0x314, method 0, no extra) | zip | E3 | no |
| 3,758,574 | 22 | EOCD (4 entries, no comment) | zip | E3 | no |

Central directory `lho` values: 2, 229,800, 2,783,453, 2,802,907 (read from the tail).

## Structures
not covered in breadth pass. Pointers: zip structures are handled by `lazy/zip`; TFLite by `lazy/flatbuffers` with `data/fbs/tflite/schema.json`; TFLite metadata tables `ModelMetadata` (`metadata_schema.fbs:688`) and `SubGraphMetadata`, `TensorMetadata` (name, description, content, process units, stats, associated files) are in the same file (line numbers not collected).

## Tensors
- `.task` and `.tflite`: tensors live only inside the embedded TFLite models (see FORMAT-tflite once TASK-77 writes it). Metadata adds per-tensor semantics (normalisation, label files) but no storage.
- dtype: whatever TFLite uses (the public bundles are named `float16`; `float16` and `int8`/uint8 quantised variants exist in the bucket naming: unconfirmed per file). The `.task` adds nothing to the dtype registry beyond TFLite's.
- Graph configs carry no tensors.

## Graph
- `.pbtxt`/`.binarypb`: a **dataflow graph of calculators** (not tensors): `Node { calculator, input_stream[], output_stream[], input_side_packet[], output_side_packet[], options/node_options }` and graph-level input/output streams and side packets (`calculator.proto:239-`, field numbers above). Edges are by **stream name strings** with `TAG:name` or `INDEX:TAG:name` prefixes, per Netron's parser (`mediapipe.js:52-60`) and the sample (`input_stream: "IMAGE:input_video"`). There is no explicit edge table; edges are matched by name equality.
- Subgraphs: a node's `calculator` may name another registered graph (the sample uses `HandLandmarkTrackingCpu`, which is defined in a separate `.pbtxt`, not in the file); resolution needs the other files/registry. Control flow: none in the config except stream handlers / gating calculators (nodes named `*GateCalculator`, `FlowLimiterCalculator` as ordinary nodes; back-edges are declared via `input_stream_info` (Node field 13) whose `InputStreamInfo.back_edge` bool is field 2, `calculator.proto:134-138` as read by grep; semantics not read further: unconfirmed).
- Node options: `node_options` are `Any` messages keyed by `type.googleapis.com/mediapipe.<Name>Options` (sample); in binary form they carry the serialised options message, needing the per-calculator option protos to decode fully.
- A `.task` is not a graph; the graph that runs a task is built in code, and the models inside are TFLite graphs.

## Provenance metadata
- `.task`: optional `manifest.pb` member: publisher, bundle_id, license (`bundle_manifest.proto:24-33`). Not present in the face_landmarker sample (members listed above). Zip `ver_made` 0x314 and timestamps in CD (not decoded).
- `.tflite`: `ModelMetadata` name/version/description/author/license (Netron reads these at `tflite.js:134-147`).
- Graph configs: comments only (pbtxt); nothing in binarypb.

## Companion files and dependencies
- `.task` members are the companions, in-file. `.tflite` may have a zip with associated files (labels etc.) appended: needs the zip parser to cope with a zip at the end of a flatbuffers file (how offsets inside that appended zip are based is not checked: open question).
- Graph `.pbtxt`/`.binarypb` reference models by option paths and subgraphs by name.
- Container parsers include `lazy/protobuf_text` for `.pbtxt` and the existing ZIP, FlatBuffers and binary protobuf parsers.

## Schemas
`data/proto/mediapipe/` (`build.sh`): `calculator.proto` with its imports, `bundle_manifest.proto` and the face geometry
protos, unchanged from commit 67251e976f74723d963cf9cc6f6b8f188ec7854f (Apache-2.0).

## Implementation
`lazy/mediapipe` and `view/mediapipe.py` (`MediaPipe`), CLI `pparse mediapipe view PATH`. Lab: `tests/labs/mediapipe`.

- **Bundle**: records are read front to back. `lazy/zip` cannot read these files alone: up to 4 zero bytes stand before every
  local header (a full 4 when already aligned, as the bundler computes `4 - x % 4`). Members become child extractions (slices).
  Deflated, encrypted or data-descriptor members are refused, as MediaPipe does.
- **Models** are found by `TFL3`, not by name, and opened with the TFLite view. Tensor offsets are given relative to the bundle.
- **Graph**: `node`, streams and side packets in one shape for text and binary. A port is `name`, `TAG:name` or `TAG:INDEX:name`
  (this order; the `INDEX:TAG` order noted above is wrong). `input_stream_info.back_edge` marks loops, matched by `TAG` or `TAG:INDEX`.
  Side packets without a producer are listed as `undeclared_side_packets`: the application supplies them (16 official graphs do).
- `.binarypb` kinds are told apart by content: `GeometryPipelineMetadata` begins with `Mesh3d` enum fields; a graph has calculator
  names and streams. A TensorFlow `GraphDef` also has `node` in field 1 but puts a message in `NodeDef` field 5.
- A binary or text graph cut exactly between two top-level fields is itself a valid message, so the cut cannot be detected.

## Inferences
| Claim | Evidence | Counter-evidence checked |
| --- | --- | --- |
| `face_landmarker.task` is a stored zip with 4 members, entries at the offsets above | E3: EOCD at size-22, `cdoff+cdsz+22 == size`, CD parsed (4 entries, method 0), first local header at offset 2 with `PK\x03\x04` and method 0; first member's `TFL3` at offset 56 | other members' local headers and contents not read (limit: first/last 4 KiB) |
| zero-padded leading bytes in `.task` come from the bundler's alignment logic | E1 (matches `model_asset_bundle_utils.py:40-47`, 2 bytes at offset 0, computed gaps of 2/3 bytes between entries) | the 2/3 gaps were not read on bytes |
| `blaze_face_short_range.tflite` is TFLite with MediaPipe/TFLite metadata | E3 for the strings `TFLITE_METADATA` (head offset 92) and `M001` (head offset 496, preceded by `1c 00 00 00`); no walk of `Model.metadata` -> buffer index | not confirmed that the `M001` bytes are the buffer that `TFLITE_METADATA` points to |
| local `yolov5su_float32.tflite` carries a trailing zip | E3: `PK\x05\x06` at tail offset 4074 and `PK\x03\x04` at tail offset 3083 | zip not parsed; producer attribution unconfirmed |

Fingerprint check result: success for `.task` (zip, stored) and for TFLite
(`TFL3`) + metadata strings; no check possible for `.binarypb` (no sample).
`ident/extensions.py` is contradicted in scope, not in fact: it lists only
`.pbtxt`.

## Open questions / next session
- TFLite Metadata (`M001`) is not decoded: yannt-43z.1.
- Binary `options` extensions and `Any` values need hundreds of per-calculator protos; they are kept as bytes or `_unknown_fields`.
- LLM bundles (`.task` with a tokenizer and model sections) were not available without a login; members are listed whatever they are.

## Test vectors
- `face_landmarker.task` (3,758,596 bytes): 4 members at 52 / 229,860 / 2,783,528 / 2,802,960; 164 + 471 + 182 operators; padding 10,
  zip structure 562, members 3,758,024 bytes; coverage 100 %. `geometry_pipeline_metadata_landmarks.binarypb` is a
  `GeometryPipelineMetadata`. `hand_landmarker.task` (7,819,105 bytes): 2 members, 272 + 165 operators, coverage 100 %.
  Not kept in git; tests use them when `PPARSE_MEDIAPIPE_SAMPLES` names their directory.
- All 215 `.pbtxt` files of the MediaPipe repository: the probe takes the 183 with a calculator and none of the other 32; 1,249
  nodes, equal per file to an independent brace count; 1,513 edges, 51 of them back edges.
- `tests/data/mediapipe`: text written for pparse, encoded by protoc.
