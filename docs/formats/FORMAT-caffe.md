# FORMAT: caffe

Resolution: "caffe" here means BVLC Caffe (the original, `caffe.proto`, package `caffe`), not Caffe2 (separate task / separate `caffe2` entry in `ident/extensions.py`). The artifacts are two serializations of the same protobuf message `caffe.NetParameter`: `.caffemodel` (binary protobuf, "binaryproto", weights plus the whole net definition) and `.prototxt` (protobuf text format, net definition without weights). Related Caffe protobuf artifacts: solver `.prototxt` (`SolverParameter`), `.solverstate` (`SolverState`), mean file `.binaryproto` (`BlobProto`). Sources: [S1] [S2] [S3].

Status: graph   Updated: 2026-12-23
2026-12-18 implementation: the official `caffe.proto` and BSD license are
shipped (schema SHA-256 `ce91ef2dea9acc73d6bee6cd960604e47d2a3472339269b8709f0d2a2a0eda43`).
The binary/text views project V0/V1/V2 layers, sequential in-place graph edges
and float/double blobs. Both public OpenCV binary samples and their text
companions parse; all five blob shapes and values match a separately generated
`protoc` reader. Synthetic tests cover V0/V1 and legacy four-dimensional
double blobs. A temporary HDF5 file with the upstream `Net::ToHDF5` layout
(`/data/<layer>/<index>`) was generated with h5py and its dataset shape and
bytes verified using the existing HDF5 view. V0/V1 producer samples and
phase-specific graph filtering remain future coverage.
(graph = tensors and layer edges checked against `protoc` on two public samples; V0/V1 on synthetic files only)
Blocked: none for `.caffemodel` or `.prototxt`. The readers are `lazy/protobuf` and `lazy/protobuf_text`. The optional HDF5 weight variant is tracked under pparse-cont: HDF5.
Producer(s): Caffe (BVLC, C++ `caffe train`, pycaffe `net.save`), forks and converters (OpenCV test-data generator, others unconfirmed)        Extensions: .caffemodel, .prototxt (also .pbtxt, .pt, .txt, .binaryproto, .solverstate, .caffemodel.h5)        Backlog: TASK-23

Priority note: Phase A: status=identified schema=official netron=yes samples=public blockers=none family=Protobuf graph (+ weights inside or beside) effort=S

## Sources

Access date for all web sources and the local Netron checkout: 2026-12-04.

| Id | Source | Kind | Covers | Notes |
| --- | --- | --- | --- | --- |
| S1 | https://raw.githubusercontent.com/BVLC/caffe/master/src/caffe/proto/caffe.proto | official | The schema: `proto2`, `package caffe`; BlobProto, NetParameter, LayerParameter, V1LayerParameter (+ LayerType enum), V0LayerParameter, SolverParameter, SolverState, Phase | Field numbers quoted below come from here, cross-checked against S4. License of the repo: see below. |
| S2 | https://caffe.berkeleyvision.org/tutorial/net_layer_blob.html | official | `.prototxt` = plaintext protobuf net definition; `.caffemodel` = binary protobuf ("binaryproto"); blob axes N,K,H,W row-major, offset `((n*K+k)*H+h)*W+w`; says the model format is defined by `caffe.proto` | |
| S3 | https://github.com/BVLC/caffe (repo `tools/`) | official | `upgrade_net_proto_binary.cpp`, `upgrade_net_proto_text.cpp`, `upgrade_solver_proto_text.cpp` exist (upgrade V0 -> V1 -> current layer messages) | File names only, from the GitHub contents API; semantics of the upgrade tools not read. Last push to the repo 2024-07-31, not archived. |
| S4 | Netron `source/caffe.js`, `source/caffe-proto.js`, `source/caffe-metadata.json` (local checkout `/tmp/claude-1000/s/807194241304/scratchpad/netron`, commit dd82f5d) | RE / third-party reader, validated on real files | Reader + generated schema decoder for `NetParameter` (binary and text), V0/V1/V2 layer detection, tensor shape rules, graph construction, per-layer metadata (inputs/outputs/attributes) | MIT, Copyright Lutz Roeder (`LICENSE` line 1-3 of the checkout). Facts only. |
| S5 | https://github.com/opencv/opencv_extra/tree/4.x/testdata/dnn/layers | third-party samples | Tiny `.caffemodel` + `.prototxt` pairs (see Samples) | License not confirmed (repo has no LICENSE file at its root; README not read). |
| S6 | `src/thirdparty/pparse/ident/extensions.py:68-80` | project seed | exts `.caffemodel .pbtxt .prototxt .pt .txt`, maintainer BVLC, links | |

Netron reader: yes (`source/caffe.js`, bundled schema `source/caffe-proto.js`, layer metadata `source/caffe-metadata.json`). Netron registers it for `.caffemodel .pbtxt .prototxt .pt .txt` (`source/view.js:7286`).

Caffe repo license: the LICENSE file at the repo root has BSD 2-clause terms (two conditions, standard disclaimer), copyright "Regents of the University of California" and "the respective contributors" (fetched text; GitHub API reports `NOASSERTION`, so treat as BSD-2-Clause, unconfirmed by SPDX).

## Versions

There is no file-level version number or magic. The layer-message generation is detected from which `NetParameter` field is populated:

| Layer generation | Where layers live in `NetParameter` | Layer message | Detection in Netron | Citation |
| --- | --- | --- | --- | --- |
| V2 (current) | `layer` = field 100, repeated | `LayerParameter`, `type` is a string (field 2) | `net.layer.length > 0` -> "Caffe v2" | S1, `caffe.js:156-166` |
| V1 (deprecated) | `layers` = field 2, repeated | `V1LayerParameter`, `type` is the enum `LayerType` (field 5) | `layers` present, not all have nested `layer` -> "Caffe v1" | S1, `caffe.js:156-166` |
| V0 (older) | `layers` = field 2, each V1 message holding a nested `V0LayerParameter` in field 1 (`layer`) | `V0LayerParameter` (string `type`, flat params like `num_output`, `kernelsize`) | every `layers` entry has `layer` -> "Caffe v0" | S1, `caffe.js:156-166` |

Producer versions per generation are unknown to me from sources (unconfirmed: old model-zoo `.caffemodel` files are commonly V1). Upgrade tools in S3 convert old layer messages to the current one. Old (pre-`shape`) blobs carry `num/channels/height/width` (fields 1-4) instead of `BlobProto.shape` (field 7); Netron handles both (`caffe.js:486-510`).

## Samples

Fingerprint check used these two, downloaded 2026-12-04 into `/tmp/claude-1000/s/807194241304/scratchpad/caffe-samples/` (private, not uploaded, not in PKG). Both are V2 layer-style files.

| File | sha256 | Size | Version | Source | License | Produced by |
| --- | --- | --- | --- | --- | --- | --- |
| layer_batch_norm.caffemodel | c4cf88b9486ba41b504176b5834f98396d2e27120f5ce90c8b3b5518463e0ae7 | 193 B | V2 (`layer`=100) | https://raw.githubusercontent.com/opencv/opencv_extra/4.x/testdata/dnn/layers/layer_batch_norm.caffemodel | unconfirmed (opencv_extra) | unknown tool (OpenCV test-data generator, unconfirmed); has explicit `phase` field |
| layer_batch_norm.prototxt | 03d78c3383bff2eb51bdeed7e42ad99bd528dd583b1aa822cfc7775bfc47621c | 175 B | text | same dir | unconfirmed | companion text of the above |
| layer_convolution.caffemodel | a405c51e1fbe807246693f85acbace3d4a01c92b34756b7405c8115b520726b6 | 2119 B | V2 | same dir | unconfirmed | as above |
| layer_convolution.prototxt | 3ef321cb615d9c20aebb1862dac88676d88e31df1c94c021299aedd5ee0f47fb | 473 B | text | same dir | unconfirmed | as above |

Other public candidates (not downloaded): the same directory holds about a dozen more tiny `.caffemodel` files (282 B to 344 KB, e.g. `conv_2_inps`, `layer_prelu`, `layer_deconvolution`, `layer_inner_product`) and 15 deploy `.prototxt` files in `testdata/dnn/` (GitHub contents API listing, S5). Large model-zoo files (BVLC CaffeNet etc., hundreds of MB) were not looked at; a V1 sample is still needed to cover the V1/V0 paths (none found tiny; SqueezeNet v1.1 is a ~5 MB candidate, unverified). No local Caffe samples in `PKG/tests/data` or `PKG/tests/labs` (searched by name `*.caffemodel`, `*.prototxt`, `*caffe*`).

Small samples can be generated with pycaffe / `caffe` binary (not installed here), or by hand-encoding with the shipped schema.

## Schema and family

- Schema: official. `caffe.proto`, `syntax = "proto2"`, `package caffe` (S1). Text form `.proto`. License BSD-2-Clause-like (see above), shippable with attribution of the license text (unconfirmed; check before shipping). Layer-specific parameter messages are numerous (LayerParameter has `*_param` fields 100-148, S1); the schema is plain proto2 with defaults, enums, repeated packed floats.
- Netron reader: yes (`source/caffe.js`; schema `source/caffe-proto.js`; metadata `source/caffe-metadata.json`).
- Family (SKILL §4): "Protobuf graph (+ weights inside or beside)". Parser to copy: `lazy/protobuf` driven by a shipped descriptor, as ONNX does (`lazy/onnx/__init__.py` says ONNX is parsed by the protobuf parser with the `onnx.pb` schema; `view/onnx.py` is the view; descriptors generated with `protoc --descriptor_set_out`, `lazy/protobuf/meta.py:182`). Existing pparse parser dirs for caffe: none (`lazy/` has no caffe, `view/` has no caffe.py).

What this doc adds: nothing existed in the PKG for Caffe except the extension entry (S6) and the task text (TASK-23 "Plan to be written later").

## Identification

- Magic / signature: none for `.caffemodel`. It is raw protobuf wire format starting with field tags. Netron matches by extension only (`.caffemodel` -> `caffe.pb`, `caffe.js:9-11`). In both local samples the first byte is `0x0a` (field 1, length-delimited = `NetParameter.name`) followed by the name string (E4 for samples, below).
- Cheap structural checks (head <= 4 KiB, optional tail): walk top-level wire tags; every tag must be a valid wire type (0, 1, 2, 5) and the length-delimited fields must tile the file exactly; top-level field numbers must be in `{1, 2, 3, 4, 5, 6, 7, 8, 100}` (NetParameter, S1). Field 100 (V2 layers) or 2 (V1/V0 layers) with an inner message containing field 1/2 or 4/5 strings (layer `name`/`type`) is the strong signal; V2 layer `type` is a printable ASCII string such as `Input`, `Convolution`. A caffemodel from a large net will not tile within 4 KiB (a single layer message holds the weights), so for large files check the first tags and that the first top-level length-delimited field fits within the file size.
- Distinguish from: ONNX (`ModelProto`: field 1 is `ir_version`, a varint, tag `0x08`, vs. Caffe tag `0x0a` string); Caffe2 `NetDef` (`.pb`; schema in Netron `source/caffe2-proto.js`, field numbers not compared here, so the discriminating tag is unconfirmed); TensorFlow GraphDef (field 1 `node`, repeated messages); other protobuf files. The discriminator is top-level field 100 `layer` / 2 `layers` plus layer-message field shapes. Text form: `.prototxt` / `.pbtxt` shared with Caffe2 and TF GraphDef text; Netron uses top-level tags `layer` / `layers` -> caffe net, `net` / `train_net` / `net_param` -> solver (`caffe.js:17-22`), and explicitly excludes `saved_model.pbtxt`, `predict_net.*`, `init_net.*` (`caffe.js:12-16`).
- Probe design: binary: Rank.STRUCTURE (extension `.caffemodel` as weak signal, EXTENSION only; the structural walk above as the upgrade). Text: Rank.EXTENSION on `.prototxt`/`.pbtxt` plus content tokens `layer {` / `layers {` / `input_dim` / `name:`; weak signals: ext `.prototxt`, first non-comment token is `name:`, `layer`, `input` or `input_dim`. Extensions `.pt` and `.txt` listed in S6 are shared with PyTorch / generic text and should not be trusted alone.

Fingerprint check (2026-12-04): see "Inferences".

## File map

Not covered in breadth pass beyond the top-level shape: a `.caffemodel` is a single protobuf message, `NetParameter`, with no header, footer or padding in the two samples (the top-level fields tile each sample exactly, see Inferences). Regions are therefore protobuf fields, not file sections.

| Offset | Length | Name | Type/Encoding | Evidence | Parsed? |
| --- | --- | --- | --- | --- | --- |
| 0 | file | `caffe.NetParameter` | protobuf wire format, proto2 | E4 (two samples) | no (research only) |

## Structures

Facts from S1 (field numbers) and confirmed in S4 decode code; all "unconfirmed" on bytes except where noted in Inferences.

`NetParameter` (S1; S4 `caffe-proto.js:362-420`): `name`=1 string; `input`=3 repeated string; `input_shape`=8 repeated BlobShape; `input_dim`=4 repeated int32; `force_backward`=5; `state`=6 NetState; `debug_info`=7; `layer`=100 repeated LayerParameter; `layers`=2 repeated V1LayerParameter.

`LayerParameter` (S1): `name`=1, `type`=2 (string), `bottom`=3, `top`=4, `phase`=10, `loss_weight`=5, `param`=6 (ParamSpec), `blobs`=7 (BlobProto, the weights), `include`=8, `exclude`=9 (NetStateRule), `propagate_down`=11; layer-specific parameter messages `transform_param`=100 ... `clip_param`=148 (S1 lists 100-148; next free 149 per comment). Samples show `input_param`=143, `convolution_param`=106 on real bytes.

`BlobProto` (S1): `shape`=7 (BlobShape, `dim`=1 packed int64), `data`=5 packed float, `diff`=6, `double_data`=8, `double_diff`=9, deprecated 4D `num`=1, `channels`=2, `height`=3, `width`=4.

`V1LayerParameter` (S1): `bottom`=2, `top`=3, `name`=4, `type`=5 (enum LayerType), `blobs`=6, `include`=32, `exclude`=33, `blobs_lr`=7, `weight_decay`=8, `loss_weight`=35, `layer`=1 (nested V0), layer-specific params at 9-42 (e.g. `convolution_param`=10, `inner_product_param`=17). LayerType enum names and numbers: S1 (NONE=0 ... DECONVOLUTION=39; list in S1, 39 values; not repeated here). `V0LayerParameter`: S1 (flat fields 1-65, `blobs`=50, `blobs_lr`=51, `weight_decay`=52).

Sibling messages: `SolverState` (`iter`=1, `learned_net`=2, `history`=3 repeated BlobProto, `current_step`=4); `SolverParameter` has `snapshot_format`=37 with enum `HDF5`=0, `BINARYPROTO`=1 (default BINARYPROTO) (S1, S4 `caffe-proto.js:565,789-790`).

## Tensors

Not covered in breadth pass (from sources, unconfirmed):
- Metadata and data are both inside the layer: each `LayerParameter.blobs` (V2: field 7; V1: field 6; V0: field 50) is a `BlobProto`; there is no separate tensor table and no tensor name (blobs are positional, per layer: e.g. convolution weight then bias). Netron assigns them as layer inputs after bottoms by position with names from `caffe-metadata.json`.
- Shape: `BlobProto.shape.dim` (int64) if present, else the old `num, channels, height, width` with dims equal to 1 dropped by Netron (`caffe.js:486-510`) (a Netron presentation choice, not a file rule). S2 says blobs are row-major N,K,H,W.
- Data: `data` (field 5, packed float32) or `double_data` (field 8, packed float64); `diff`/`double_diff` carry gradients. Data is inline in the protobuf (length-delimited packed field), so a tensor's byte range is the field payload offset + length, readable on demand. Protobuf may in principle emit unpacked repeated floats (one tag per element); Netron's decoder accepts both through `reader.floats(..., tag)` (S4). Sample blobs use the packed form (field 5 length 24 = 6 floats, field 5 length 4 = 1 float).
- dtype mapping for decision-2: F32 (`data`), F64 (`double_data`). BVLC `caffe.proto` has no integer, half or quantized blob fields (S1/S4: no such fields in BlobProto), so no quantization types in the base format. Forks that add fp16/int8 fields (not checked) would need schema additions.
- Byte length = element count (product of shape) x 4 or 8, equals the packed field length (E3 check to run in Phase B).

## Graph

Not covered in breadth pass (from sources, unconfirmed):
- Node = layer: `name`, `type` (string in V2; enum in V1, mapped through LayerType; V0 string), ordered layer-specific params. Edges are by name: `bottom` (input blob names) and `top` (output blob names). Because a layer may reuse a blob name for its `top` (in-place layers such as ReLU), edges must be resolved in layer order with versioning of blob names; Netron suffixes names with the layer index to disambiguate (`caffe.js:210-220`).
- Graph inputs: `Input` layers with `input_param.shape` (S4 `caffe.js:256-265`), or `NetParameter.input` + `input_shape` / `input_dim` (4 values per input) (`caffe.js:278-298`), or the single unconsumed bottom as a fallback (`caffe.js:311-313`). Outputs are not declared; they are blobs never consumed (Netron does not compute them).
- Phases: layers carry `include`/`exclude` NetStateRules (and sometimes `phase`, field 10); Netron emits one graph per phase found (TRAIN=0, TEST=1), or one unnamed graph (`caffe.js:177-195`). Friction for decision-3: one file can yield several graphs (phase variants over one shared layer list), no subgraphs/control flow.
- Op set: layer `type` strings; attribute schemas per type in S4 metadata json; the per-type `*_param` message gives attributes (convolution kernel/stride/pad, etc.).

## Provenance metadata

Not covered in breadth pass. Sources show only `NetParameter.name` (field 1), `state` and `debug_info`; no producer/version fields (S1). Solver and snapshot files carry `SolverState.learned_net` (file name) and `iter`.

## Companion files and dependencies

- A `.prototxt` (net definition, no weights) usually accompanies a `.caffemodel`, but each is self-contained: the `.caffemodel` also stores the full layer list (confirmed on samples, where layers with `input_param`, `convolution_param` appear in the binary). Name-based pairing (`foo.prototxt` + `foo.caffemodel`) is by convention only (unconfirmed). Solver `.prototxt` points to a net by `net` / `train_net` path or embeds `net_param` (Netron `caffe.js:88-110`). Mean files `.binaryproto` as a bare `BlobProto` is unconfirmed (from memory of Caffe usage, not from a fetched source).
- Text format: `lazy/protobuf_text` reads `.prototxt` field occurrences, nested messages and scalar tokens. The Caffe reader will interpret those fields as `NetParameter` or `SolverParameter`.
- Optional HDF5 variant: `SolverParameter.snapshot_format = HDF5` makes Caffe write weights in HDF5 (S1/S4); file naming (`.caffemodel.h5`) and internal layout were not checked. pparse has no HDF5 parser: noted on the `pparse-cont: HDF5` task.
- No compression/encryption; no nested container.

## Schemas

Not shipped in this pass. Plan: ship `caffe.proto` as `data/proto/caffe.proto` plus a generated `caffe.pb` descriptor (same recipe as `onnx.pb`, `lazy/protobuf/meta.py:182`), keeping the `.proto` as the editable source (SKILL §2.4). License text must travel with it.

## Inferences

Fingerprint check, 2026-12-04, on `layer_batch_norm.caffemodel` (193 B) and `layer_convolution.caffemodel` (2119 B), read with `python -I` and a throw-away schema-less wire walker in the scratchpad (`/tmp/claude-1000/s/807194241304/scratchpad/caffe-scripts/walk.py`):

| Claim | Evidence | Level | Counter-evidence checked |
| --- | --- | --- | --- |
| A `.caffemodel` is a bare protobuf message with no magic or header; first bytes `0a 0e "test_BatchNorm"` = field 1 string, length 14 | no header; `xxd` of whole 193-byte file | E4 | n/a |
| Top-level length-delimited fields tile the whole file with no gaps or trailing bytes (193/193 B and 2119/2119 B) | walker ended exactly at EOF in both samples, all lengths in range | E4 | The files are tiny; large files not tested |
| Top-level fields observed: 1 (name), 3 (input, conv sample), 100 (layer) | walk output; matches S1 `NetParameter` numbering | E4 (E5 would need a full schema decode) | No field 2/V1 layers present, so V1/V0 paths unverified |
| `LayerParameter` numbering in S1/S4 holds: name=1, type=2, top=4, blobs=7 containing `shape`=7 and `data`=5, `phase`=10, `input_param`=143, `convolution_param`=106 | inner walk: `Input` layer with field 143 -> `shape.dim` packed bytes `02 06 4b 71` = 2,6,75,113, equal to the `input_dim` values in the companion `.prototxt`; blobs of 24 B data (6 floats) with `shape.dim=[6]`; conv layer field 106 present | E3 (value appears in two places: binary vs `.prototxt`) | Only two layer types seen |
| Weights are inline packed float32 | blob `data` field 5 length 24/4 inside `blobs` | E3 | No `double_data` or unpacked sample seen |

Negative findings: none against the sources. The V2 layers in these files include an explicit `phase` field (10) even on layers without `include` rules (tool-specific, unconfirmed).

## Open questions / next session

1. Obtain at least one V1 (`layers`=2) and one V0 sample (old model zoo) to verify the V1/V0 detection and the LayerType enum path; check `blobs` field 6 / 50.
2. Verify the 4D (`num/channels/height/width`) blob form on a real file.
3. Check whether any common model-zoo file uses unpacked repeated floats or `double_data`.
4. Confirm license of `opencv_extra` test files and of `caffe.proto` for shipping (SPDX not reported by GitHub for Caffe).
5. HDF5 snapshot (`.caffemodel.h5`) layout, and the real file naming Caffe uses for HDF5 snapshots: not checked.
6. Decide whether the Caffe graph view should yield a graph without tensors for a weights-free `.prototxt`.
7. Check forks (e.g. NVIDIA Caffe, Ristretto) for extra `BlobProto`/`LayerParameter` fields (fp16, quantization): not researched.
8. In-place layer name resolution rule (edges when `top == bottom`): derive the versioning rule from Caffe's net construction, not just Netron's presentation.

## Test vectors

Not covered in breadth pass. Seed (from the fingerprint check, E3/E4): `layer_batch_norm.caffemodel`: 193 B, top-level fields: name, 2 x `layer` (Input with `input_param.shape=[2,6,75,113]`, BatchNorm with 3 blobs of 6/6/1 floats); `layer_convolution.caffemodel`: 2119 B, name, input, one `layer` of 2090 B (Convolution, 2 blobs of 1931/55 payload bytes, `convolution_param` field 106). Expected coverage target: 100% (no opaque regions).
