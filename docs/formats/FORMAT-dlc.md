# FORMAT: dlc

Status: graph   Updated: 2026-12-22
(identified = magic/container confirmed on one sample's first/last 4 KiB; structures from sources only)
Blocked: none (container is ZIP/ZIP64, already parsed by `lazy/zip`); schema is reverse-engineered only
Producer(s): Qualcomm SNPE / QAIRT converters (`snpe-onnx-to-dlc`, `snpe-tflite-to-dlc`, `snpe-tensorflow-to-dlc`, `snpe-pytorch-to-dlc`, `qairt-converter`), post-processors (`snpe-dlc-quant`, `snpe-dlc-quantize`, `qairt-quantizer`, `snpe-dlc-graph-prepare`)        Extensions: .dlc (archive); `model`, `model.params` (bare members)        Backlog: TASK-32

Resolution: the `.dlc` *file artifact* is the Qualcomm **Deep Learning Container**
(SNPE, now shared with QAIRT/QNN). TASK-32's description and the `dlc` entry in
`ident/extensions.py:190-203` say "DLC (DeepLabCut)", and that is wrong.
DeepLabCut is abbreviated "DLC", but it has no `.dlc` model file. It
exports TensorFlow `.pb`, checkpoints or PyTorch `.pt` plus YAML project
config (DeepLabCut docs, see Sources). Those artifacts belong to the TF/PyTorch
tasks. The extension list `['.dlc', '.params']` and the commented
`/^model$/` in extensions.py are copied from Netron's SNPE DLC registration
(`source/view.js:7307`: `['.dlc', /^model$/, '.params']`), which confirms the
mix-up. Also, the `qnn` entry (`ident/extensions.py:657-669`) names "ARM" /
ComputeLibrary as maintainer. That is wrong as well: Netron's `qnn` reader is for Qualcomm AI
Engine Direct (QNN) JSON/`.bin`. QNN itself is TASK-58 and was not researched here.

Relation to QAIRT/QNN (TASK-58): Qualcomm says DLC was "originally introduced"
by SNPE and is now consumed by QNN through `libQnnModelDlc.so`
(`--dlc_path`). Qualcomm says a DLC from SNPE 2.15 should be used with QNN 2.15. `qairt-converter` emits
"a DLC file representing the QNN graph format". DLC v4 tensor dtype codes
are QNN `Qnn_DataType_t` values (see Tensors). The QNN context binary
(`.bin`/`.serialized`) is a different artifact and belongs to TASK-58.

## Sources
| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| Netron `source/dlc.js` (local checkout dd82f5d, accessed 2026-12-04) | RE-with-evidence (third-party reader, validated on test files) | detection (`dlc.Container.open` l.266-297, `_signature` l.641-667), zip members `model` / `model.params` / `dlc.metadata` (l.269-271), v3/v4 graph and params decode (l.378-620), v4 dtype codes (l.436-460), metadata text parsing (l.360-375), metadata keys (l.32-47) | MIT (Lutz Roeder). Throws on "undocumented DLC v2 data" (l.324, l.344) |
| Netron `source/dlc-schema.js`, `tools/dlc.fbs` (165 lines), `tools/dlc` (generator script) | RE | FlatBuffers schema, namespaces `dlc.v3` (Model, Node, Tensor, TensorData, Attribute, ModelParameters, NodeParameters) and `dlc.v4` (Model, Graph, Node, Attribute, Value, Tensor, TensorInfo/1/2/3, ModelParameters64, ModelParameters, GraphParameters, NodeParameters, TensorData, Buffer) | MIT. Many fields are named `unkN`/`i1`/`f1`. No `file_identifier`/`root_type` declared in the .fbs (grep). The identifier is checked in JS |
| Netron `source/dlc-metadata.json` | RE | op metadata for ~30 op types (Conv2d, DepthWiseConv2d, FullyConnected, Pool*, Softmax, ...) with input names | MIT |
| Netron `test/models.json:1872-1944` | RE | 9 public test files, see Samples | links to netron#640, #1037 |
| https://github.com/lutzroeder/netron/issues/640 (accessed 2026-12-04) | RE / folklore | sample list by version: v2 (mobilenet-SSD), v3 (yolov8n_op11_v1, inception_v3_quantized, dmonitoring_model_q), v4 (yolov8n_op11_v2, sample, mobile_mosaic_hta, model_front_mibokeh_video, mobilenet_edgetpu...), v4 NR64 (yolov8n). Contributor: "unable to find the format documentation" (2023-05-23) | version grouping per issue text (fetch summary) |
| https://docs.qualcomm.com/bundle/publicresource/80-63442-10/topics/SNPE_general_tools.md (accessed 2026-12-04) | official | tool list (snpe-/qairt-dlc-info, -diff, -viewer, qairt-dlc-manager, graph-prepare, quant), `--copyright_file` "added to the output model", `--model_version` "only first 64 bytes will be stored", "A DLC can include more than one cache record" (HTP), multi-graph DLCs ("If the DLC has multiple graphs, graph names are required") | public docs, no internal layout. Fetch summaries only |
| https://docs.qualcomm.com/bundle/publicresource/80-63442-10/topics/general_tutorial5.md (accessed 2026-12-04) | official | DLC in QNN: `libQnnModelDlc.so`, `QnnModel_composeGraphsFromDlc`, `--dlc_path`; version coupling SNPE 2.15 / QNN 2.15; ">2GB" models | fetch summary |
| https://docs.qualcomm.com/bundle/publicresource/80-63442-10/topics/api-rst_file_include_QNN_QnnTypes_h.md (accessed 2026-12-04) | official (QNN API reference) | `Qnn_DataType_t` values (e.g. INT_8=0x0008, UFIXED_POINT_8=0x0408, FLOAT_32=0x0232, UNDEFINED=0x7FFFFFFF); `Qnn_TensorType_t` (STATIC=4) | values as reported by the fetch tool. They match Netron dlc.js:438-458 code-for-code |
| https://deeplabcut.github.io/DeepLabCut/docs/maDLC_UserGuide, https://github.com/bonsai-rx/deeplabcut (via web search, 2026-12-04) | official / folklore | DeepLabCut exports `.pb` / `.pt`, `dlc-models` folders, no `.dlc` file | used only for the name resolution above |

Netron reader: yes (`source/dlc.js`, `dlc-schema.js`, `dlc-metadata.json`; registered at `source/view.js:7307`). Netron's `qnn` reader also registers `.dlc` (`view.js:7342`), but its `match` only tests `.bin`/`.serialized`/`.json` names (`source/qnn.js:17-26`).

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| v2 | old SNPE 1.x (unconfirmed) | "undocumented". Netron recognises header `D5 0A 02 00` and refuses it (dlc.js:324) | mobilenet-SSD.dlc (Netron test, 25 MB zip) |
| v3 | SNPE 1.x (unconfirmed) | `model` = bare FlatBuffers with identifier `NETD` at 4 (no 8-byte header), or with header major 3. `model.params` = `NETP`. Per-node weights (`NodeParameters.weights`) | inception_v3_quantized.dlc, dmonitoring_model_q.dlc |
| v4 | SNPE 2.x / QAIRT (sample: converter-version 2.7.0.4264) | 8-byte header `D5 0A 04 00 <minor u16> 00 00`, then FlatBuffers `NETD`. Multiple graphs. Tensors with QNN dtype codes and quant info. Params `NETP` per graph | sample.dlc (fingerprinted), yolov8n_op11_v2.dlc |
| v4 NR64 | later SNPE/QAIRT 2.x (unconfirmed, probably the ">2GB" support) | `model.params` identifier `NR64`: `ModelParameters64{buffers:[Buffer], params:[ubyte]}` wrapping a nested `NETP` buffer (dlc.js:572-584) | yolov8n.dlc |

Header bytes 2-5: Netron reads major = u16 LE at 2 and minor = u16 LE at 4, and requires bytes 3, 5 and 6 to be 0 (dlc.js:647-651). Byte 7 is not checked.

## Samples
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| sample.dlc (inside sample.dlc.zip) | a57518905551cb5c0b2635c8177ec1021a14c198674ae1b0b88a9739c6427290 (outer zip 92c8776c...cea17, 1548056 B) | 4681032 | v4.0 | https://github.com/lutzroeder/netron/files/12207883/sample.dlc.zip (Netron test set) | unknown (user upload to a Netron issue) | `snpe-tflite-to-dlc` 2.7.0.4264 + `snpe-dlc-quant` (from its `dlc.metadata`). Kept only in scratchpad, not committed |
| yolov8n_op11_v1.dlc / _v2.dlc | - | 11.7 MB zip each | v3 / v4 | Netron test set (files/10527011, 10527012) | unknown | not downloaded |
| inception_v3_quantized.dlc | - | 17.3 MB zip | v3 | Netron files/5615377 | unknown | not downloaded |
| yolov8n.dlc | - | 11.7 MB zip | v4 NR64 | Netron files/13344121 | unknown | not downloaded |
| mobilenet-SSD.dlc | - | 25.4 MB zip | v2 | Netron files/10528507 | unknown | not downloaded |
| dmonitoring_model_q (`model`, `model.params` bare), mobile_mosaic_hta/model.params, model_front_mibokeh_video.dlc | - | - | v3/v4 | Netron test/models.json:1872-1904 | unknown | not downloaded. Netron's own test expects an error for mibokeh (`dlc.v3.NETP ... Offset is outside the bounds`) |

Producing small samples needs the Qualcomm AI Engine Direct / SNPE SDK (free download after login,
proprietary license, Linux x86_64): e.g. `snpe-onnx-to-dlc -i tiny.onnx -o tiny.dlc`. Not available locally.

## Schema and family
- Schema: unofficial. Netron's reverse-engineered `tools/dlc.fbs` (FlatBuffers IDL, MIT) covers v3 and v4. Shippable under `data/fbs/` with attribution, but expect many `unk*` fields. No official schema is public. The `.fbs` lacks `file_identifier`/`root_type`, so root types are chosen per member + identifier (`NETD` -> `Model`, `NETP` -> `ModelParameters`, `NR64` -> `ModelParameters64`).
- Netron reader: yes (`source/dlc.js`).
- Family (§4 catalog): "FlatBuffers" members inside a ZIP (ZIP64) archive. Copy `lazy/flatbuffers` (TFLite/MNN/RKNN schema path) for `model`/`model.params`, and use `lazy/zip` for the outer container. v4 members have an 8-byte prefix before the FlatBuffer root, so the FlatBuffers state needs a base offset of 8.

## Identification
- Outer: ZIP local header `PK\x03\x04` at 0. On the sample: version-needed 0x2D (4.5, ZIP64), method 0 (stored), sizes `FFFFFFFF` with ZIP64 extra field. First member `dlc.metadata` (E3, sample head, see Inferences).
- Members: `dlc.metadata` (text), `model`, `model.params` (Netron dlc.js:269-271; all three present in sample central directory).
- `model` member data: `D5 0A` + major u16 LE + minor u16 LE + `00 00`, then FlatBuffer with root u32 at +8 and identifier `NETD` at +12 (v4). For v3 without header, `NETD` is at +4 (dlc.js:641-667).
- `model.params`: identifier `NETP` (v3/v4) or `NR64` (v4 64-bit) at the same position.
- Cheap checks: the head 4 KiB contains the first local header name `dlc.metadata` and usually the whole metadata text (`converter-command=` ...). The tail 4 KiB holds the central directory naming `dlc.metadata`, `model`, `model.params`, then ZIP64 EOCD record + locator + EOCD.
- Distinguish from: other ZIP-based model formats (PyTorch `.pt` with `data.pkl`, Keras v3, `.mar`, NNEF): the member set `{model, model.params, dlc.metadata}` is the discriminator. A bare `model` file: `D5 0A` + `NETD`. QNN context binaries (TASK-58) are not ZIPs.
- Probe design: Rank.MAGIC on ZIP + member name `model` whose data starts with `D5 0A` and/or has `NETD` identifier. Rank.STRUCTURE on member set. Rank.EXTENSION for `.dlc`. Bare `model`/`model.params` files are claimed by `D5 0A ?? 00 ?? 00 00` + identifier. Weak signal: `converter-command=snpe-`/`qairt-` in head.

## File map
From the sample's first and last 4 KiB only, plus the central directory:

| Offset | Length | Name | Type/Encoding | Evidence | Parsed? |
| --- | --- | --- | --- | --- | --- |
| 0x0 | 0x3E | local header `dlc.metadata` | ZIP64 local header | sample head (E3) | by lazy/zip |
| 0x3E | 0x708 | `dlc.metadata` | text `key=value\n` | sample head + CD size 0x708 | no |
| 0x746 | 0x37 | local header `model` | ZIP64 | CD local-offset 0x746 | by lazy/zip |
| 0x77D | 0x119B28 | `model` | 8-byte header + FlatBuffers `NETD` | sample head, CD size | no |
| 0x11A2A5 | ? + 0x35C908 | `model.params` | header + FlatBuffers (`NETP`/`NR64` not observed, outside 4 KiB) | CD local-offset 0x11A2A5, size 0x35C908 | no |
| ~0x476BEB | 0x... | central directory (3 entries) + ZIP64 EOCD + locator + EOCD | ZIP | sample tail | by lazy/zip |

## Structures
Not covered in breadth pass beyond pointers. Member layouts come from Netron's `tools/dlc.fbs` (lines 1-62 v3, 63-165 v4). Highlights (RE, unconfirmed):
- v4 `Model{graphs:[Graph]}`. `Graph{name, nodes:[Node], tensors:[Tensor]}`. `Node{name, type(string), inputs:[string], outputs:[string], attributes:[Attribute]}`. `Attribute{name, kind, flag, value:Value, tensor:Tensor}` (dlc-schema.js:103-147).
- v4 `Tensor{unk1, name, location, shape:[int], unk2, info:TensorInfo, dtype, output_dtype, unk6}`. `TensorInfo` holds quant params (`TensorInfo1` scale/offset-like floats, `TensorInfo2` list per axis), unconfirmed (dlc-schema.js:161-225).
- v4 params: `ModelParameters{graphs:[GraphParameters{name, tensors:[TensorData{name, bytes}], nodes:[NodeParameters{tensors}]}]}`. `ModelParameters64{buffers:[Buffer{bytes}], params:[ubyte]}` (dlc-schema.js:227-283).
- v3: `Model{unk1, nodes:[Node{index,name,type,inputs,outputs,attributes}], ...}`. Attributes use a typed union-like table (type 1 bool .. 11 nested list, dlc.js:390-414). Weights in `NodeParameters{name, weights:[Tensor{name, shape, data:TensorData{dtype, bytes|floats}}]}`.
- `dlc.metadata`: one `key=value` per line. Observed keys: `converter-command`, `converter-version`, `model-copyright`, `model-version`, `quantizer-command` (sample). Netron reads model-version, converter-command, converter-version and model-copyright (dlc.js:32-47).

## Tensors
- v4: metadata in `model` (`Graph.tensors`, plus tensors embedded in node attributes, `Attribute.kind==1`). Data in `model.params`, matched by graph name then tensor name. For NR64, data is matched by *order*: graph tensors with `location==4` are sorted by name, then node attribute tensors, and they consume `buffers[]` sequentially (dlc.js:596-628). `location==4` matches `QNN_TENSOR_TYPE_STATIC` (QnnTypes.h docs), inferred.
- v4 dtype codes = `Qnn_DataType_t`: 0x0008/16/32/64 int, 0x01xx uint, 0x0216 f16, 0x0232 f32, 0x0304..0x0332 signed fixed point (qint4..32), 0x0404..0x0432 unsigned fixed point, 0x0508 bool, 0x0608 string, 0x7FFFFFFF undefined (dlc.js:436-460, QnnTypes.h docs). The QNN header also defines INT_2/4, FLOAT_4/8, BFLOAT_16 (0x0226), FLOAT_64, which Netron does not map.
- v3: `TensorData.dtype` 6 = uint8, 9 = float32 (dlc.js:550-556). Data is in `bytes` or `floats` vectors.
- Quant params (scale/offset, per-axis) are in `TensorInfo*`, field meaning unconfirmed.
- Alignment of `bytes` vectors: FlatBuffers vector alignment only. Whether converters pad tensor data more is unknown.

## Graph
- Op type is a string (`Node.type`). v4 op names look like QNN op names (Conv2d, DepthWiseConv2d, ...), unconfirmed. Edges by tensor name strings (`inputs`/`outputs`). v3 graph inputs are nodes with type `Input` (dlc.js:116-118). v3 output shapes are in an `OutputDims` attribute (dlc.js:76-81).
- Multiple graphs per DLC (v4 `Model.graphs`; Qualcomm docs on multi-graph DLCs). No control flow known.

## Provenance metadata
`dlc.metadata` member (converter command line with all options, converter version, quantizer command, model-version (<=64 bytes per docs), model-copyright from `--copyright_file`). HTP cache records and their SoC/version info: location in the archive unknown (see Open questions).

## Companion files and dependencies
Self-contained archive. Bare `model` + `model.params` pairs also occur (Netron test dmonitoring_model_q), a companion-file set claimed by name. Container: ZIP/ZIP64 stored, which `lazy/zip` already handles (ZIP64 added in commit e1b19c8). No `pparse-cont:` task needed.

## Schemas
None shipped yet. Candidate: Netron `tools/dlc.fbs` (MIT) -> `data/fbs/dlc.fbs` + rendered schema.json, with attribution. It needs pparse-side field renaming as knowledge grows.

## Inferences
- Fingerprint check, sample.dlc (a5751890...), first and last 4 KiB only: ZIP local header at 0 (`PK\x03\x04`, version 0x2D, method 0, ZIP64 extra). Members `dlc.metadata` (0x708 B), `model` (0x119B28 B), `model.params` (0x35C908 B) in central directory. ZIP64 EOCD record + locator + EOCD present at tail, entry count 3. `model` data at 0x77D begins `D5 0A 04 00 00 00 00 00`, root offset 0x08, identifier `NETD` at 0x789. This matches Netron's v4 signature exactly. Evidence: E3 (central directory sizes/offsets agree with the local header positions seen in the head, and the identifier position agrees with the predicted 8-byte header). Counter-evidence checked: none found. `model.params` header not seen (outside 4 KiB window).
- Version byte: major 4 with converter-version 2.7.0.4264 supports "SNPE 2.x writes v4" (E1, one sample).
- v4 dtype codes equal `Qnn_DataType_t` (E3-like redundancy: two independent sources, Netron RE and the Qualcomm API docs, agree on every value Netron maps).

## Open questions / next session
- Where are HTP cache records stored ("A DLC can include more than one cache record")? Extra ZIP members, or inside `model`? Get a `*_cached.dlc` sample (e.g. mobilenet_edgetpu_224_1.0_htp.dlc from netron#640).
- Meaning of v4 header bytes 6-7, and of the minor version (0 in sample).
- `model.params` header: is it `D5 0A 04 00 ...` + `NETP`? Read the bytes at member offset 0x11A2A5 + 55.
- Netron `_params3` compares the signature *object* to `'NETP'` (dlc.js:528), so it always skips 8 bytes. v3 bare `NETP` offsets need checking on a v3 sample, and this may explain the mibokeh test error.
- v2 layout is undocumented everywhere found.
- `TensorInfo*` field meanings (scale/offset/bitwidth/axis), `unk*` fields, `Attribute.flag`.
- Is the archive always stored (method 0), or ever deflated? Do newer QAIRT DLCs add members?
- License of Netron-hosted samples is unknown. Ask before committing any as fixtures. Prefer generating with the SDK.

## Test vectors
not covered in breadth pass

Priority note: Phase A: status=identified schema=unofficial netron=yes samples=public blockers=none family=FlatBuffers effort=M

## Implementation (2026-12-22)

Code: `lazy/dlc` (ZIP handoff, or one member; NR64 nested buffer), `view/dlc.py`, `data/fbs/dlc/` (Netron
`dlc.fbs`, MIT, unchanged); CLI `pparse dlc view`.

Checked on five public Netron samples (not committed; `DLC_SAMPLE_DIR`): dmonitoring_model_q (v3), yolov8n_op11_v1
(v3), sample and yolov8n_op11_v2 (v4), yolov8n (v4 NR64). All parse; all 1,209 parameter tensors have
`nbytes == ceil(elements x bits / 8)` (E3).

- **NR64:** the nested `NETP` (`ModelParameters64.params`) lists every tensor name with empty `bytes`, graph
  tensors then node attribute tensors, and `buffers[]` follows that order (131 + 223 = 354 on yolov8n). pparse uses
  the file's order, not Netron's locale sort.
- The nested buffer has no member header. Member headers seen: `D5 0A 03 00` and `D5 0A 04 00`, so v3 members can
  carry the header too (correcting "v3 = bare FlatBuffers").
- `ident/extensions.py` still calls `.dlc` DeepLabCut; not changed here.

Fixtures in `tests/data/dlc` are built by `flatc` from the same RE schema, so they test the reader, not the schema.
Not done: DLC v2 (opaque), quantization fields (`TensorInfo*`, `unk*`), HTP cache records (no sample), tensor
aliasing. No coverage number.
