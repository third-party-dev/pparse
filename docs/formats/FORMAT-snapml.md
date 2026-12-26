# FORMAT: snapml

Status: complete   Updated: 2026-12-23
(identify, tensors, graph, provenance and file map on the three public samples; meaning of some layer fields unknown)
Blocked: none. No vendor schema; Lens Studio not available here (no producer-side variation).
Producer(s): Snap Lens Studio (SnapML), 2020 builds (sample dates)        Extensions: `.dnn`        Beads: yannt-ib5

"SnapML" is the on-device ML runtime in Snap's Lens Studio. A `.dnn` file is one protobuf message, `dnn.Model`.
There is no published schema: pparse ships a hand-written `data/proto/snapml/dnn.proto` built from the field
numbers and wire types found on three public files, named after Netron's reverse-engineered reader where it has
a name. The `.dnn` extension is shared with CNTK, TensorRT and IMGDNN: identification is by content.

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| Netron `source/dnn.js` (247 lines), `source/dnn-proto.js` (353), local copy of commit 280e6cc7 (accessed 2026-12-09 and 2026-12-23) | RE (third-party reader) | detection (`dnn.js:8-14`: field 4 varint + field 10 length-delimited), messages and field numbers (`dnn-proto.js`), graph building (`dnn.js:41-96`) | MIT. Field names `a007`, `a008`, ... mark unknown fields. Netron assumes float32 for tensors; the bytes say FP16 (below) |
| Netron test list `test/models.json`: `brows_model.dnn` (github.com/lutzroeder/netron/files/5118426), `add_beard_model.dnn` and `remove_beard_model.dnn` (github.com/user-attachments/files/22800584, 22800588) | samples | three real Lens Studio models | licence unknown; not committed |
| developers.snap.com Lens Studio docs (search summaries, not fetched) | official | `.dnn` is a proprietary model file made when ONNX/TFLite is imported | no layout |

## Versions
| Format version | Producer versions | Differences | Samples |
| --- | --- | --- | --- |
| `Model.version` = 1 | Lens Studio 2020 | - | all three |

Legacy inputs: `input_name` + `input_shape` (field 4, four ints per name) appear in all three files next to the
`input`/`output` `Parameter` lists. 

## Samples
| File | sha256 | Size | Version | Layers | Tensors |
| --- | --- | --- | --- | --- | --- |
| brows_model.dnn | 3fd4d133ca98... | 820,878 | 1 | 115 (conv 55, relu 33, eltwise 15, depthdeconv 6, concat 5, resize 1) | 116 |
| add_beard_model.dnn | 67636d8a8629... | 1,550,290 | 1 | 108 | 114 |
| remove_beard_model.dnn | e660c6cf2831... | 998,702 | 1 | 94 | 99 |

`SNAPML_SAMPLE_DIR=DIR` runs `test_public_samples` over them.

## Schema and family
- Schema: unofficial, written for pparse (`data/proto/snapml/dnn.proto`, `build-snapml.sh` -> `snapml.pb`). Fields of
  unknown meaning are `field_<number>`.
- Netron reader: yes (`dnn.js`).
- Family: protobuf with a shipped descriptor; read by the generic `lazy/protobuf` parser (`SNAPML_OPTIONS`); view
  `view/snapml.py` (`SnapML`), CLI `pparse snapml view`.

## Identification
- No magic. Probe (`lazy/protobuf._snapml_start`, Rank.STRUCTURE, label "SnapML model"): within the first 4 KiB
  every top-level tag is one of the `dnn.Model` (field, wire type) pairs `(1,len) (2,varint) (4,varint|len)
  (7,len) (10,len) (12,len) (13,len) (14,fixed64)`, lengths fit the file, and the first field 10 (`Node`) opens
  with `0a <len> 0a` (`Node.layer` -> `Layer.name`). All three samples start `10 01` (version 1) then field 4
  varints. E3 on 3 files; no false positive on the load-order fixtures, RIFF or IMGDNN heads.
- Distinguish from: CNTK `.dnn` (a `CNTK.proto.Dictionary`, other first fields), IMGDNN (ASCII `IMGDNN` at 0), TensorRT.

## File map
One protobuf message over the whole file (E4: the walk with the nesting below ends exactly at EOF on all three files).
`SnapML.regions()`: `Tensor.data` payloads are `data`, everything between them `structure`. Coverage 100% on all
three (brows: 6,650 structure + 814,228 data bytes).

## Structures
Field number, name, wire type. E4 for presence and nesting (the files tile); names from Netron (E1 for meaning).

| Message | Fields seen on bytes (count over the 3 files) | Netron-only fields (not seen) |
| --- | --- | --- |
| `Model` | 2 version varint (3), 4 input_shape varint (16), 7 input_name len (4), 10 node len (317), 12 input len (4), 13 output len (4), 14 fixed64 (2) | 1 name |
| `Parameter` | 1 name, 2 shape (`Shape`) | |
| `Shape` | 1-4 dim0..dim3 varint | |
| `Node` | 1 layer (`Layer`), 2 input len (365), 3 output len (317) | |
| `Layer` | 1 name, 2 type, 3 filters (173), 7 (17), 8 (17), 9 groups (156), 10 (173), 50 weight (329), 65 axis (5), 72 operation (43), 77 (173), 79 scale fixed32 (1), 85 (1), 109/110 stride_w/h, 111/112 kernel_w/h (156 each), 115 (156) | 11, 14 slope, 15 intercept, 80-84 pad_1..5, 90, 101 is_quantized, 104 quantization (`Buffer`), 116 |
| `Tensor` | 1-4 dim0..dim3 varint, 5 data len | 6 quantized_data |
| `Buffer` | - | 5 data |

`Model.field_14` is 8 bytes; read as a double (Netron) it gives values like -1.4e27 and 1.1e-127, so pparse keeps
it as `fixed64` (raw bits; meaning unknown, E1). `Model.name` is absent in all samples.

## Tensors
- One record per `Layer.weight[i]`, named `<layer name>.weight<i>`, shape `[dim0, dim1, dim2, dim3]`.
- dtype **F16** (IEEE half, little-endian), not float32: `len(data) = 2 x elements` for 278 + 17 tensors and
  `2 x elements + 2` for the rest, all of which have an odd element count; the 2 extra bytes are zero. So the
  payload is FP16 padded with zeros to a multiple of 4 bytes (E3 on all 329 tensors; values are finite, |x| max
  129-157, median 0-0.06). The view checks that length and reports a mismatch as a problem.
- `is_quantized`/`quantization`/`quantized_data` (Netron's lookup-table quantization) do not occur: no layout.

## Graph
`Model.node` in order; edges by tensor name (`Node.input`/`output`). Inputs/outputs from `Model.input`/`output`
(`Parameter` with a 4-dim `Shape`), else from `input_name`/`input_shape`. `SnapML.graph()` lists nodes (name,
op type, inputs, outputs, attributes = the named and `field_N` ints of `Layer`), edges with all producers and
consumers, inputs, outputs, initializers (the weight records), unresolved names and outputs with no producer.
All three samples: 0 unresolved, 0 missing outputs. Netron renames repeated output names; pparse lists every
producer instead.

## Provenance metadata
`version`, `field_14`; `name` when present. Nothing on the producer.

## Companion files and dependencies
None. The `.lens` bundle that may carry `.dnn` files was not researched.

## Schemas
`data/proto/snapml/dnn.proto` (written for pparse, see its header), `data/proto/snapml.pb` from
`data/proto/build-snapml.sh` (protoc).

## Inferences
| Claim | Evidence | Counter-evidence checked |
| --- | --- | --- |
| The file is one protobuf `dnn.Model` with Netron's nesting | E4: the walk tiles all 3 files exactly | no unknown wire type, no overrun |
| Tensor data is FP16 padded to 4 bytes | E3: 329/329 lengths; pad bytes zero; values finite and plausible | float32 would need 4 x elements (holds for none) |
| Field 14 is not a double | E1: implausible magnitudes | only 2 values |

## Open questions / next session
- Meaning of `Layer` fields 7, 8, 10, 77, 85, 115 and of `operation`/`axis` values per op type (needs Lens Studio exports).
- Quantized models (`is_quantized`, `quantization`, `quantized_data`): no sample.
- Order of `input_shape` relative to NCHW (Netron reorders `[1],[3],[2],[0]`); the `Parameter` shapes read `[C, W, H, N]`-like in the samples (`data` 3 x 384 x 192 x 1). Stored order is reported unchanged.
- Newer Lens Studio versions (`version` > 1) and encrypted `.lens` payloads.

## Test vectors
`tests/unit/test_snapml_parser.py` builds a 3-layer model in the test (conv with a 2x3x1x1 and a 1x2x1x1 FP16
weight, relu, eltwise with an odd 1-element weight); coverage 100%; edges `c1 -> r1, e1`. Public samples: see Samples.
