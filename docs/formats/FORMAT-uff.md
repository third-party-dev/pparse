# FORMAT: uff

Status: graph   Updated: 2026-12-22
(identified = one public 38-byte binary `.uff` and one public 536 KB `.pbtxt` checked against the Netron-derived layout; first/last 4 KiB only, see Inferences)
Blocked: none at the container level. The binary `.uff` schema and a realistic-size sample remain open. `lazy/protobuf_text` reads the text variant.
Producer(s): NVIDIA `uff` Python package (`convert-to-uff`, TensorFlow/Keras to UFF), TensorRT UFF parser consumer (deprecated)        Extensions: .uff (binary), .pb (binary, ambiguous), .pbtxt / .uff.txt (text)        Backlog: TASK-68

Resolution of the task text: "UFF" is **not** a TensorRT engine and not a
new binary container. The artifact is a serialized **protobuf message
`uff.MetaGraph`** (binary wire format for `.uff`/`.pb`, protobuf text format for
`.pbtxt`/`.uff.txt`) describing a framework-neutral graph. Source for this:
Netron `source/uff.js` l.9-24, 33-51 and `source/uff-proto.js` l.4-43.
Correction to `ident/extensions.py` entry `uff` (l.831-843): its extension list
`['.uff', '.pb', '.pbtxt', '.uff.txt', '.trt', '.engine']` matches Netron's
matcher only for `.uff`, `.pb`, `.pbtxt`, `.uff.txt` (uff.js l.9, 19); `.trt` and
`.engine` are TensorRT serialized engines (see FORMAT-tensorrt.md), not UFF.
Its note "Serialization format: .uff binary format" is true only in the sense
"protobuf binary".

Priority note: Phase A: status=identified schema=unofficial netron=yes samples=public blockers=none family=Protobuf graph (+ weights inside or beside) effort=S (low priority: deprecated since TensorRT 7.0; binary `.uff` is plain protobuf, so a hand-written `uff.proto` + the existing `lazy/protobuf` machinery suffices).

## Sources
| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| Netron `source/uff.js` (local checkout dd82f5d, accessed 2026-12-04) | RE-with-evidence | matcher: ext `.uff`/`.pb` + protobuf top-level tags 1,2 varint, 3,4 length-delimited, 5 optional length-delimited (l.9-16); `.pbtxt`/`.uff.txt` + keys `version`,`descriptors`,`graphs` (l.19-23); special ops `Input` (l.115, 125), `Const` (l.104), `MarkOutput` (l.129); `ref` fields resolved via `referenced_data` (l.71); dtype mapping (l.232-238); elided-blob marker `(...N bytes skipped...)` (l.221) | MIT. Netron has a reader and bundled proto decoder. |
| Netron `source/uff-proto.js` (same checkout) | RE (generated decoder for an unofficial `.proto`) | full message layout: `MetaGraph` (l.4-43), `Descriptor` (l.173-195), `Graph` (l.226-253), `Node` (l.328-358), `Node.FieldsEntry` (l.398-411), `Data` (l.490-548), `DataType` enum (l.610-618), `DimensionOrders` (l.627-685), list wrappers (`ListInt64` l.837, ...) | MIT; field numbers quoted below |
| Netron `source/uff-metadata.json` (same checkout) | RE | operator names and input-slot names for 54 `"name":` entries (Conv, BatchNorm, FullyConnected, Concat, `_NMS_TRT`, ...) | MIT |
| Netron `test/models.json` l.9046-9066 | RE samples | three public samples (see Samples), all "UFF v1"; issues lutzroeder/netron#593, #511 | |
| TensorRT OSS CHANGELOG https://raw.githubusercontent.com/NVIDIA/TensorRT/main/CHANGELOG.md (accessed 2026-12-04) l.674-687, l.1157 | official | "We had deprecated the Caffe Parser and UFF Parser in TensorRT 7.0" (l.1157, in the 8.0-era notes); 8.5.1 GA removed the UFF/Caffe samples (l.686-687) | the removal of the parser itself (reported by web search as TensorRT 9.0 / 10.0 EA notes) is **unconfirmed**: the 10.x release-notes page could not be fetched |
| NVIDIA docs "UFF Converter" https://docs.nvidia.com/deeplearning/tensorrt/archives/tensorrt-861/api/python_api/uff/uff.html | official | per search snippet only: converter output is "a serialized UFF MetaGraph (str)"; page itself not fetchable (redirect to archive.docs.nvidia.com, HTTP 403) | unconfirmed |
| TensorRT 8.5.3 `NvUffParser.h` docs (search snippet) | official | `UFF_REQUIRED_VERSION` 0.6.9 | unconfirmed (page not fetched) |

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| `MetaGraph.version` = 1, `descriptor_core_version` = 1 | `uff` converter for TensorFlow (resnet50 sample name says "tensorflow_1.6") | none known | all three Netron samples print "UFF v1" (models.json l.9050, 9057, 9064) |
| UFF package / parser version 0.6.9 | TensorRT 8.5.x `NvUffParser.h` | n/a | unconfirmed: this is the Python `uff` package version required by the C++ parser, a different number from `MetaGraph.version`. |

TensorRT lifecycle (CHANGELOG above): deprecated in TensorRT 7.0, still
functional in 8.x, samples removed in 8.5.1; parser removal unconfirmed.
The `uff` pip package / `convert-to-uff` tool was NVIDIA-distributed with
TensorRT and is not on public PyPI as far as checked (not verified).

## Samples
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| `resnet50_tensorflow_1.6.uff` (inside `resnet50_tensorflow_1.6.uff.zip`) | `51c7c1b40c0e1bacfa56af1c5288160f327c99ad22be70fc7184992abc1020f2` (inner file); zip `ba9c6bffce755036bfed1d936290b37878caedfc5d28bcf9a70c61d614586d9f` | 38 B inner (241 B zip) | v1 | https://github.com/lutzroeder/netron/files/7402208/resnet50_tensorflow_1.6.uff.zip | unknown (GitHub issue attachment) | name suggests TF 1.6 + `uff` converter; **the attachment is an empty-graph stub, not a ResNet-50** (see Inferences) |
| `tmp_v2_coco.pbtxt` (inside `tmp_v2_coco.zip`) | `793198e643ebdf3ccef2154d8b592606eec62ea9a50ed50a82cb57a1752a5194` (inner); zip `a40be20f29b2dc0a29c5d7191542885d39b564ce79825a0b58363e61e99f269a` | 536,391 B inner (16,381 B zip) | v1 | https://github.com/lutzroeder/netron/files/4741218/tmp_v2_coco.zip | unknown | SSD-MobileNetV2 (COCO) UFF text dump; blobs elided |
| `sample_unpruned_mobilenet_v2.tar.gz` | not fetched | not checked | v1 | https://nvidia.box.com/shared/static/8oqvmd79llr6lq1fr43s4fu1ph37v8nt.gz (models.json l.9054-9059, issue #511) | unknown | probably holds a real binary `.uff` with weights; size unknown, not downloaded |

Local samples: none under `tests/` (searched by name for `*.uff`, `*.uff.txt`).
Downloaded copies live only in the scratchpad (`.../scratchpad/uff-sample/`),
not in the repo. Generating a realistic one needs the NVIDIA `uff` package +
TensorFlow 1.x (toolchain blocker for differential work only).

## Schema and family
- Schema: unofficial. The only machine-readable form found is Netron's generated decoder (`uff-proto.js`), MIT. No official `.proto` located in public repos (NVIDIA's `uff` Python package ships a generated protobuf module, but it is distributed under NVIDIA's TensorRT licence, not read here). Shippable: write our own `data/proto/uff.proto` from the field numbers listed below (facts, not copied code) and compile to a descriptor set like `ge_ir.pb` / `onnx.pb`; record upstream = Netron dd82f5d.
- Netron reader: yes (`source/uff.js`, `source/uff-proto.js`, `source/uff-metadata.json`)
- Family (§4 catalog): Protobuf graph (+ weights inside or beside). Parser to copy: `lazy/protobuf` (ONNX: `ONNX_OPTIONS` with `init_msgtype` and `proto/onnx.pb` descriptor set, `lazy/protobuf/__init__.py:152-157`; om's `ge_ir.pb` is a second example).

## Identification
- Magic / signature: none (protobuf). Binary `.uff` begins with tags `08 <varint> 10 <varint> 1a ...`: field 1 `version` varint = tag 0x08, field 2 `descriptor_core_version` varint = tag 0x10, field 3 `descriptors` length-delimited = tag 0x1A (tag arithmetic from field numbers, uff-proto.js l.19-25). Checked on the 38-byte sample: `08 01 10 01 1a 18 ...` (E4, see Inferences).
- Cheap structural checks (<=4 KiB head, optional tail): walk top-level protobuf tags; Netron's rule: tags 1 and 2 present as varints, 3 and 4 present as length-delimited, 5 absent or length-delimited (uff.js l.11-16), all lengths consistent through the head. Text variant: keys `version`, `descriptors`, `graphs` (uff.js l.21). Optional discriminator: the first `descriptors` entry has `id` like `tensorflow_extension` / `custom` (observed in both samples, E1).
- Distinguish from: ONNX `ModelProto` (`08 <ir_version>` then field 2 `producer_name` is length-delimited, tag 0x12; UFF field 2 is varint, tag 0x10: `onnx.proto3` l.445, 460); TensorFlow `GraphDef`/`SavedModel` `.pb` (first tag `0a`/field 1 length-delimited, from FORMAT-tf.md; unconfirmed here); TensorRT engines `.engine`/`.trt` (magic `ptrt`/`ftrt`, FORMAT-tensorrt.md); text protobuf `.pbtxt` of other frameworks (UFF has top-level `descriptors` and `graphs`).
- Probe design: Rank.STRUCTURE for `.uff`/`.pb` when the Netron tag rule holds on the head and the second tag is 0x10; Rank.EXTENSION for `.uff` alone; weak signals: leading `08 01 10 01 1a`, descriptor id strings. `.pb` must stay below ONNX/TF unless the structure rule holds. For `.pbtxt`/`.uff.txt`, depends on TASK-18.2.

## File map
Layout-driven only by the protobuf wire format; no fixed header or footer. Top-level message fields repeat in field order as written by the producer: `version`, `descriptor_core_version`, `descriptors*`, `graphs*`, `referenced_data*` (observed order in the text sample, E1; protobuf permits any order). Weight blobs sit in `referenced_data` entries at the end (text sample l.20721-end), keyed by string; `Const` nodes point to them by `ref`.

38-byte sample map (E4, spans tile the file): 0-1 `version`=1; 2-3 `descriptor_core_version`=1; 4-29 `descriptors` (len 0x18=24: `id`="tensorflow_extension", `version`=1); 30-37 `graphs` (len 6: `id`="main", no nodes). Everything accounted for.

## Structures
All from `uff-proto.js` (unconfirmed beyond the two samples; field numbers per decode switch):
- `MetaGraph`: 1 `version` int64, 2 `descriptor_core_version` int64, 3 `descriptors` repeated `Descriptor`, 4 `graphs` repeated `Graph`, 5 `referenced_data` repeated map entry {1 `key` string, 2 `value` `Data`}, 100 `extra_fields` repeated map entry {1 key, 2 `Data`} (l.19-36, 81-100, 127-146).
- `Descriptor`: 1 `id` string, 2 `version` int64, 3 `optional` bool (l.181-188).
- `Graph`: 1 `id` string, 2 `nodes` repeated `Node`, 100 `extra_fields` map (l.239-247).
- `Node`: 1 `id` string, 2 `inputs` repeated string, 3 `operation` string, 4 `fields` repeated map entry {1 `key`, 2 `Data`}, 100 `extra_fields` map (l.342-355, 406-410).
- `Data` (oneof-like): 1 `s` string, 2 `s_list`, 3 `d` double, 4 `d_list`, 5 `b` bool, 6 `b_list`, 7 `i` int64, 8 `i_list`, 9 `blob` bytes, 100 `ref` string, 101 `dtype` enum(int32), 102 `dtype_list`, 103 `dim_orders`, 104 `dim_orders_list` (l.503-545). List wrappers each carry a repeated `val` at field 1 (ListInt64 l.849-851; ListString/ListDouble/ListBool/ListDataType by the same pattern, not each checked). `DimensionOrders`: 1 repeated {1 int32 key, 2 `ListInt64`} (l.639-680).
- Unknown fields are skipped by Netron (`skipType`), so extensions are tolerated.

## Tensors
- Metadata and data both live in the same file. Weights are `Const` nodes: fields `dtype` (Data.dtype), `shape` (Data.i_list.val), `values` (Data.ref or inline Data.blob); `ref` resolves to a `referenced_data` entry whose `value.blob` is the raw bytes (uff.js l.67-76, 104-114, 218-225). Graph inputs are `Input` nodes with `dtype` and `shape` fields (l.115-120); `MarkOutput` nodes with one input name the outputs (l.129-132). In the text sample `Const` -> `values { ref: "weights_Const" }` (l.189-194) and the `referenced_data` key `weights_<node id>` holds the blob (E1).
- Blob = raw little-endian element bytes presumably; byte length should equal prod(shape) x elem size: unconfirmed, no real binary sample checked.
- Elided data: text dumps replace blobs with `"(...N bytes skipped...)"` (sample l.20721+ and Netron uff.js l.221-224); such tensors have no data.
- dtype enum (uff-proto.js l.610-618): DT_INVALID=0, DT_INT8=65544 (0x10008), DT_INT16=65552 (0x10010), DT_INT32=65568 (0x10020), DT_INT64=65600 (0x10040), DT_FLOAT16=131088 (0x20010), DT_FLOAT32=131104 (0x20020). The numbers look like (class<<16)|bit-width; that is an observation, not a source claim. Netron also special-cases value 7 as `?` (uff.js l.238). No uint, bool, bf16, float64 or quantized types in the enum. Registry mapping: I8, I16, I32, I64, F16, F32.
- Dimension orders (`dim_orders`, `referenced_data` keys like `orders_N+C_+CK`, sample l.20722): layout permutations as `map<int32, ListInt64>`; meaning unconfirmed.

## Graph
- Single or multiple `graphs` per MetaGraph (Netron builds one module per graph, uff.js l.77); the samples have one, `main`.
- Node: `id` (also its output value name), `operation` string, ordered `inputs` (names of other nodes), `fields` key/`Data` attributes. Edges are by node id; each node has exactly one output value (uff.js l.66). Constants and inputs are nodes, not initializers.
- Op names seen in the 536 KB sample (counts): Const 457, Binary 406, Conv 76, Unary 64, Activation 47, Stack 12, Reshape 12, StridedSlice 6, Shape 6, `_FlattenConcat_TRT` 2, `_NMS_TRT` 1, `_GridAnchor_TRT` 1, Squeeze 1, Concat 1, Input 1, MarkOutput 1. `uff-metadata.json` lists 54 names including BatchNorm, FullyConnected, GatherV2, Pool, Softmax. `_TRT`-suffixed ops are TensorRT plugins; attribute keys carry type-suffix hints in the sample (`_u_int`, `_u_float`, `_u_ilist`, `_u_flist`, E1). Op semantics are TensorRT-defined, not specified publicly in anything read.
- No subgraphs or control-flow nodes seen; the format is a flat DAG per graph (not verified against a TF model with `while`/`cond`).
- `Descriptor` entries list required op sets (`tensorflow_extension`, `custom`) and `optional`: a bill of required extensions rather than operator definitions.

## Provenance metadata
`MetaGraph.version`, `descriptor_core_version`, `descriptors[].id/version`, and the free-form `extra_fields` maps at MetaGraph, Graph and Node level (field 100). No producer string or timestamp was seen in the samples (both have `extra_fields` absent; text sample has none).

## Companion files and dependencies
Weights are inline (`referenced_data`). The `lazy/protobuf_text` and `lazy/protobuf` parsers cover the text and binary containers. Distribution archives may use ZIP or tar.

## Schemas
None shipped yet. Plan (Phase D): write `data/proto/uff.proto` from the field numbers above, compile to `data/proto/uff.pb` (as for `onnx.pb`, `ge_ir.pb`); note `DataType` is an enum with non-contiguous values.

## Inferences
| Claim | Evidence | Counter-evidence checked |
| --- | --- | --- |
| UFF is a protobuf `uff.MetaGraph`, not a custom container | E5 on the 38-byte `.uff`: the Netron-derived layout parses all 38 bytes with consistent lengths (field 3 length 0x18 = 2+20+2, field 4 length 6 = 2+4); fields decode as version=1, core version=1, descriptor `tensorflow_extension` v1, graph `main` (hex `080110011a180a1474656e736f72666c6f775f657874656e73696f6e100122060a046d61696e`) | sample is a stub with no nodes, so node/Data layout is not exercised on binary bytes |
| Text variant (`.pbtxt`) is the same message in protobuf text format | E5 (text sample parses with keys `version`, `descriptor_core_version`, `descriptors`, `graphs`, `referenced_data`; field names match uff-proto.js l.51-67) | no binary<->text pair for the same model |
| Binary field numbers for `Node`/`Data` | E1 only (Netron decoder; names match text sample) | not confirmed on real binary bytes |
| Netron's `resnet50_tensorflow_1.6.uff` attachment is not a real ResNet-50 | E5 (inner file is 38 bytes) | upstream may have swapped the attachment since; Netron's models.json still lists it |

## Open questions / next session
- Obtain a real binary `.uff` with weights (e.g. fetch `sample_unpruned_mobilenet_v2.tar.gz`, size unknown, or build with the NVIDIA `uff` package + TF 1.x) to confirm `Node`/`Data` binary layout and blob dtype/byte-length rules; check whether an official `.proto` or the UFF converter's generated `uff_pb2` module can be read legally (licence unknown).
- Official format description: NVIDIA's UFF docs (archived TensorRT 5-8 "UFF Converter" and "UFF Operators" pages) were not fetchable; read them via archived URLs for the op list and attribute semantics.
- Confirm when the UFF parser was removed from TensorRT (web search says 9.0/10.0; not verified).
- Do `.trt`/`.engine` ever hold UFF? No source says so; they are TensorRT engines (FORMAT-tensorrt.md). Suggest dropping them from `ident/extensions.py` `uff` entry.
- Value 7 in `DataType` handled as `?` by Netron: what is it?
- Do real files use `extra_fields` (field 100), `dim_orders` and `optional` descriptors, and `Data` kinds `s_list`/`b_list`/`d_list`/`dtype_list`?
- Sibling formats without tasks: none.

## Test vectors
- `resnet50_tensorflow_1.6.uff` (38 B): version=1, core version=1, 1 descriptor, 1 graph with 0 nodes, 0 tensors; expected coverage 100% (all bytes inside decoded fields).
- `tmp_v2_coco.pbtxt`: 2 descriptors, 1 graph `main`, 1,094 nodes (sum of op counts above; counted by `operation:` lines), 458 `referenced_data` entries, 1 `Input` (dtype F32, shape starting `1,3,...`), 1 `MarkOutput` (`MarkOutput_0` <- `NMS`). Text only; blobs elided.

## Implementation (2026-12-22)

Code: `lazy/uff/`, `view/uff.py`, `data/proto/uff.proto` + `.pb`; CLI `pparse uff view`.

- Binary layout now confirmed on a real 21 MB `.uff` with weights (`sample_unpruned_mobilenet_v2`, Netron issue
  #511): 574 nodes, 347 constants, every blob length equals shape x dtype, no unresolved inputs.
- Text form (`.pbtxt`): 1,094 nodes; elided blobs are reported per tensor, small inline ones are read.
- `UFF_SAMPLE_DIR` (not committed). Fixtures are `protoc`-encoded from `tests/labs/uff/tiny.txtpb`.
- Not mapped: `dim_orders` values (shown as a placeholder attribute), `extra_fields`.
- Not changed: the `uff` entry of `ident/extensions.py` still lists `.trt`/`.engine` (TensorRT, see above).
