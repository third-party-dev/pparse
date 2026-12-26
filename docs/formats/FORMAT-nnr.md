# FORMAT: nnr (MPEG neural network coding, ISO/IEC 15938-17)

Status: tensors (metadata and values, profiles 0 and 1)   Updated: 2026-12-17
(Headers: `lazy/nnr`. Values: codec `nnr-deepcabac`, through `view/nnr.py`.)
Blocked: none
Producer(s): Fraunhofer NNCodec; ISO test model NCTM (6.21 for edition 1, INCTM 2.0 for edition 2)
Extensions: `.nnc` (NNCodec), `.nctm` (ISO conformance streams)        Beads: yannt-9kz.1 (units, tensors), yannt-9kz.2 (values), yannt-eo3 (profile 1, partial data units), yannt-eh6 (incremental updates)

Samsung "NN Container" files also end in `.nnc` and are unrelated: see `FORMAT-nnc.md`.
MPEG calls the standard both NNR (during development) and NNC (published).

## Sources

All accessed 2026-12-17.

| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| https://github.com/fraunhoferhhi/nncodec commit `0e3dcd2961701572d253f175754c09952a4b44c7` | official (HHI, edition 1) | `nnc_core/hls` syntax, `nnc_core/coder`, `extensions/deepCABAC` | Clear BSD; grants no patent rights. Port code from here, keeping the notice |
| https://standards.iso.org/iso-iec/15938/-18/ed-1/en/ `NCTM-6.21.zip` (sha256 `7fa6f252...4c15c0`) | official (ISO test model, edition 1) | Same, as the conformance reference | BSD text; no patent rights; some file headers limit use to testing. Read, do not port |
| https://standards.iso.org/iso-iec/15938/-18/ed-2/en/ `NCTM-2.0.zip` (sha256 `edfe8383...d034d8`) | official (ISO test model, edition 2) | Edition 2 syntax and DeepCABAC | BSD; no patent rights |
| Same folders, `reference_models_bitstreams*.zip` | official | Conformance streams | ISO Customer Licence; do not commit |
| https://www.vde-verlag.de/iec-normen/preview-pdf/info_isoiec15938-17%7Bed2.0%7Den.pdf | official preview | Table of contents: syntax in clause 6, DeepCABAC in clause 10, containers in Annex E | Body is paywalled and was not read |
| https://www.iso.org/standard/85545.html | official | ISO/IEC 15938-17:2024, replaces :2022 | Catalogue entry |
| https://arxiv.org/abs/1907.11900 | paper | DeepCABAC idea | Search result only, not read. Predates the standard |
| https://ieeexplore.ieee.org/document/9478787/ | paper | Overview of the standard | Not read |
| https://github.com/d-becking/nncodec2 commit `6274109aa84b283c0ed0bec055516234d2fe3c49` | official (HHI, edition 2) | Edition 2 implementation | Clear BSD. Its decoder files equal NCTM-2.0's apart from the license header. Profile 1 rules are ported from it |
| Netron, commit `6fb3caaf` | - | No reader | Searched for `nnr`, `15938`, `nncodec`, `deepcabac` |

## Versions

| Edition | `general_profile_idc` | Producers | Differences |
| --- | --- | --- | --- |
| 1 (ISO/IEC 15938-17:2022) | 0 | NNCodec, NCTM 6.21 | Base syntax |
| 2 (:2024) | 1 for the new tools; 0 also occurs in the edition 2 set | NCTM 2.0, NNCodec 2 | Incremental updates. Extra fields in MPS and NDU headers, extra data types, changed context modelling and scan |

The profile byte is the only version signal in a stream. Nothing names the producer.

## Samples

| File | sha256 | Size | Source | License |
| --- | --- | --- | --- | --- |
| `tests/data/nnr/edition2/*.nnc` (8, profile 1) | in `*.oracle.json` (tensor values) | 113 to 3494 | `tests/labs/nnc/mpeg/gen_edition2.py`, nncodec2 commit above | own work |
| `tests/data/nnr/updates/*.nnc` (9, three chains of three, profile 1) | in `*.oracle.json` (tensor values) | 298 to 415 | `tests/labs/nnc/mpeg/gen_updates.py`, nncodec2 commit above | own work |
| `tests/labs/nnc/mpeg/*.nnc` (7, plus 2 large not stored) | in `*.oracle.json` (tensor values) | 109 to 3495 | `gen.py` there, NNCodec commit above | own work |
| ed1 `bitstreams/tpl_reflist_DCase.nctm` | `d44002ad...2d5ad` | 697 | ISO | ISO, not committed |
| ed1 `limited_precision/deepCABAC_4bit_DCase_15_qp0_qp_density4.nctm` | `3db5370b...9108da` | 41078 | ISO | ISO, not committed |
| ed1 `bitstreams/local_scaling_DCase_8_qp-38_qp_density2.nctm` | `7e634672...2b85f1` | 109507 | ISO | ISO, not committed |
| ed1 `bitstreams/partial_data_counter_DCase_ndu_size_2048.nctm` | `c9cdc1f9...50b7b5` | 126015 | ISO | ISO, not committed |
| ed2 `bitstreams_ed2/UC10_resnet18_..._classifier_only_epoch_2.nctm` | `39951315...d7a060` | 561 | ISO | ISO, not committed |
| ed2 `bitstreams_ed2/UC10_mobilenet_v2_..._BNF_epoch_0.nctm` | `08b21ddb...a1486` | 35827 | ISO | ISO, not committed |

147 conformance streams of 18 to about 1 200 000 bytes were read on 2026-12-17. 17 edition 2 streams of about 2 to
47 MB were not fetched. The archives are 0.8 to 0.9 GB; the server
accepts HTTP range requests, so single members can be fetched by reading the zip central directory.

## Schema and family

- Schema: none. The syntax is bit-level and specified as pseudocode tables.
- Netron reader: no.
- Family: stream of size-prefixed units. No catalog row or existing parser is close.

## Identification

No magic. A stream starts with a 4-byte start unit, `00 04 02 gg`, where `gg` is `general_profile_idc` (0 or 1),
followed by a parameter set unit.

Probe by walking units (E4):

- first unit: size 4, type 0 (STR)
- second unit: type 1 (MPS)
- every type at most 6
- long size form only when the size is at least 32768
- sizes tile to the end of the file, or to the end of the probe head
- require at least three units

Holds on 147 conformance and 8 generated streams. Rank: STRUCTURE with `.nnc` or `.nctm`, MAGIC without.
Put the profile in `Match.reason`. Distinguish from Samsung `.nnc`: `NNC3` at 0 or `ENNC` at 4.

## File map

Units back to back, no padding, trailer or checksum. Order: STR, MPS, [LPS], [TPL], [QNT], then NDU units.
Conformance streams and samples use only types 0, 1, 3 and 5.

## Structures

Bits are read MSB first. `u(n)` unsigned, `i(n)` two's complement, `st` NUL-terminated UTF-8,
`flt` 32-bit float. `ue(k)`: exp-Golomb of order k (while the next bit is 0, add `1<<k` and increment k;
after the 1 bit, add k more bits). `ie(k)`: `ue(k)` = x mapped to `(x+1)>>1` if x is odd, else `-(x>>1)`.

### Unit

| Field | Bits | Notes |
| --- | --- | --- |
| `nnr_unit_size_flag` | u1 | |
| `nnr_unit_size` | u15 or u31 | whole unit, including this field |
| `nnr_unit_type` | u6 | 0 STR, 1 MPS, 2 LPS, 3 TPL, 4 QNT, 5 NDU, 6 AGG |
| `independently_decodable_flag` | u1 | |
| `partial_data_counter_present_flag` | u1 | |
| `partial_data_counter` | u8 | when the flag is set |
| type header | | below |
| payload | | to `nnr_unit_size` |

### STR, MPS, TPL, QNT, LPS (edition 1)

- STR: `general_profile_idc` u8.
- MPS: `topology_carriage`, `sparsification`, `pruning`, `unification`, `decomposition_performance_map` flags, u1
  each; `quantization_method_flags` u3 (1 QSU, 2 QCB); `topology_indexed_reference_flag` u1; reserved u7; when a
  method is set, `qp_density` u3 and `quantization_parameter` i13; performance maps (E1); byte alignment.
- TPL: `storage_format` u8 (0 unrecognised, 1 NNEF, 2 ONNX, 3 PyTorch, 4 TensorFlow, 5 pruning, 6 reference list),
  `compression_format` u8, data.
- QNT: `storage_format` u8, `compression_format` u8, `st` (E1).
- LPS: `self_contained` u1, reserved u7; payload: reserved u1, three tool flags, method flags u3, reserved u1,
  qp fields, performance maps (E1). NNCodec never writes it.
- AGG: not implemented in NNCodec or NCTM.

Byte alignment is one 1 bit, then zeros to the byte boundary.

### NDU header (edition 1)

1. `payload_type` u5 (0 INT, 1 FLOAT, 2 RAW_FLOAT, 3 BLOCK), `multiple_topology_elements_present`,
   `decompressed_data_format_present`, `input_parameters_present` (u1 each).
2. Names. One: `st` (or `ue(7)` index with indexed references). Several: count-2 as `ue(7)`, byte alignment,
   `st` each. In a BLOCK unit the main tensor is named first, then `weight_scaling`, the four batch norm tensors
   and the bias, as present: the count equals `1 + LS + BI + 4 * BN` in all 60 parsed conformance data units (E3).
3. FLOAT, BLOCK: `codebook_present` u1, then codebook: `egk` u4, size `ue(2)`, centre offset `ie(2)`
   (zero offset = size>>1 plus this), zero value `ie(7)`, then `ue(egk)` deltas going left and going right.
4. INT, FLOAT, BLOCK: `dq_flag` u1.
5. If flagged: `decompressed_data_format` u7 (0 int32, 1 float32; edition 2 adds 2 to 9) (E1).
6. If input parameters: `tensor_dimensions_flag` u1, `cabac_unary_length_flag` u1, `compressed_parameter_types` u4
   (1 DC, 2 LS, 4 BN, 8 BI); with DC, `decomposition_rank` and `g_number_of_rows` `ue(3)` (E1); dimension count
   `ue(1)`, dimensions `ue(7)`; `cabac_unary_length_minus1` u8 when flagged.
7. More than one dimension: `scan_order` u4; if non-zero, one entry point per block row except the first: value u8,
   dq state u3 (when `dq_flag`), then the bit length of the block row before it, `ue(11)` for the first and `ie(7)`
   difference after. Block side
   `4 << scan_order`; block rows `(dim0 + side - 1) >> (2 + scan_order)`.
8. Byte alignment. The payload fills the rest of the unit.

### Edition 2 additions (profile 1)

MPS. After `topology_indexed_reference_flag`, instead of the 7 reserved bits: `base_model_id_present`,
`validation_set_performance_present`, `metric_type_performance_map_valid`, `parent_signalling_enabled` (u1 each),
`nnr_pre_flag` or a reserved bit, reserved u2. Then `base_model_id` `st` if present, `performance_metric_type` `st`
if either performance flag, the qp fields, the performance maps, `validation_set_performance` `flt` if present, and
byte alignment.

NDU, between the names and the codebook:

1. `node_id_present` u1; if set `device_id` `ue(1)`, `parameter_id` `ue(5)`, `put_node_depth` `ue(4)`.
2. If the MPS enables parent signalling: `parent_node_id_present` u1; if set, type u2 and
   `temporal_context_modeling` u1, then for type 0 `parent_device_id` `ue(1)` (and `parameter_id`, `put_node_depth`
   if step 1 did not give them), for type 1 a 256-bit and for type 2 a 512-bit hash of the parent payload.

Multi-dimensional tensors have `first_tensor_dimension_shift` `ue(1)` before `scan_order` (always 0 in the
reference software, which does not use it). TPL can also carry a pruning container (not parsed).

Evidence: E4 for the MPS fields, node ids, parent type 0 and the scan fields (nncodec2 streams decode to its values,
and the ISO streams below end correctly). Parent types 1 and 2 are source only (E1).

### Partial data units

A data unit's payload can be split over consecutive NDU units with `independently_decodable_flag` 0 and
`partial_data_counter` N, N-1, ..., 1. Every chunk repeats the whole NDU header; the payload is the chunks' bytes
after their headers, concatenated (NCTM-2.0 `__ndu_rec_partial_data_payload`; E4: the 61 chunks of the ISO
edition 1 streams join into units that end correctly). N is not stored anywhere else, so a lost *first* chunk is
found only when decoding fails. NNCodec refuses partial data units.

### Incremental updates: what the stream leaves out

Edition 2 updates usually have `tensor_dimensions_flag` 0: the shape is the model's. pparse takes it from the
caller (`NNR.use_shapes`). Temporal and history contexts need the earlier updates (`NNR.use_earlier`).

The node identifiers do not pick the chain reliably: in the ISO UC14A runs the server and one client both write
`device_id` 2, and every parent names device 0 although clients are coded against their own previous update. So
pparse follows the streams the caller gives, matches `parameter_id` and depth, and uses `device_id` only when two
given streams both have the tensor. History needs every depth below the unit's.

## Tensors

- One NDU holds one tensor, or several for BLOCK. Name, shape and type class are in the header.
- INT decodes to int32, FLOAT to float32, RAW_FLOAT is plain little-endian float32 after the header (E1, no sample).
- BLOCK covers derived tensors and names all of them, but stores only the main shape; LS, BN and BI tensors are
  vectors of `dim0`. Names are stored as weight, LS, BN (`beta`, `gamma`, `mean`, `var`; PyTorch's `bias`, `weight`,
  `running_mean`, `running_var`), BI. The CABAC stream holds LS, BI, BN, then weight (or DC parts G, H). E4 for all of
  these: `block.nnc`, and `block_bn.nnc` with four distinct batch norm vectors, match NNCodec. NNCodec keeps batch
  norm in the block with `bnf=False`; with `bnf=True` it folds it away first.
- Profile 1 units with a parent node code a change to the parent's values. pparse returns the values as coded and
  marks the tensor `update`.
- NNCodec multiplies `weight_scaling` into the weight when it rebuilds a model. pparse returns both as stored.

## DeepCABAC (tensor values)

Both profiles. Profile 0 is ported from NNCodec `0e3dcd2` to `codecs/deepcabac` (the Clear BSD notice is kept there). E4: every
tensor of the six generated streams equals NNCodec's decode, and streams of one model written under three coding
rules decode to identical tensors.

### Payload order

One arithmetic-coded stream per NDU. For each tensor in the unit, in order:

1. FLOAT and BLOCK: quantization parameter offset as `6 + qp_density` bypass bits, two's complement, added to the
   MPS (or LPS) `quantization_parameter`.
2. Re-initialise all context models.
3. Shift parameters for the context models (below).
4. The levels.

After the last tensor: a terminating bin, then a 1 bit and zeros. The bytes consumed must equal the unit size.

### Arithmetic decoder

- Start: range 510, value = first two bytes (`DecLib/BinDecoder.cpp`).
- Three bin types: context coded (`decodeBin`), bypass (`decodeBinEP`, `decodeBinsEP`), terminating (`decodeBinTrm`).
- Context model: two adaptive states with per-model adaptation shifts (`CommonLib/ContextModel.cpp`). It needs
  three constant tables: the LPS range table `rps_table` (indexed by `|P >> 7| + (range & 0xe0)`), the 32-entry
  update curve `curveTabArrayS4` and the 9-entry parameter sets `idxToEcoSet`.

### Context models

With N = number of greater-than flags, there are `8*3 + 3 + 2N + 32 + 4` models:

| Index | Use | Selection |
| --- | --- | --- |
| 0..23 | significance | `3 * state + {previous level 0: 0, negative: 1, positive: 2}` |
| 24..26 | sign | by previous level, same order |
| 27..27+2N-1 | greater-than flag j | `27 + 2j` if the value is positive, `28 + 2j` if negative |
| 27+2N.. | exp-Golomb prefix of the remainder | by prefix bit position |
| second from last (index count-2) | shift parameter flag | |

Shift parameters: for the significance, sign, greater-than and prefix models in index order (without dependent
quantization, not 3..23), one context-coded flag; if set, `1 + 3 bypass bits` picks the parameter set, else set 0.
The number of prefix models that take part is 32, or 31 in INCTM 2.0.

### One level

1. Significance flag. If 0 the level is 0.
2. Sign flag.
3. Greater-than flags while set, at most N; each set flag adds 1 to the magnitude (which starts at 1).
4. If the last flag was set: add 1, then an exp-Golomb remainder with context-coded prefix (k ones, adding
   `2^k - 1`) and k bypass suffix bits.

### Three coding rules (profile 0)

The stream does not say which software wrote it, and two things differ:

| Rule | N | Prefix shift parameters | Seen in |
| --- | --- | --- | --- |
| NNCodec | stored value | 32 | generated streams; ISO edition 1 `limited_precision/*` |
| NCTM 6.21 | stored + 1 | 32 | ISO edition 1 `deepCABAC_*`, `local_scaling_*` |
| INCTM 2.0, profile 0 | stored + 1 | 31 | ISO edition 2 set, profile 0 |

Each of the 64 parsed profile 0 conformance data units ends correctly (terminating bin, stop bit, last byte) under exactly one
rule (E4). The view tries the rules in this order and keeps the first that ends correctly.

### Dependent quantization

With `dq_flag`, an 8-state trellis selects contexts and reconstruction. Transition by level parity `k & 1`:
`{0,2} {7,5} {1,3} {6,4} {2,0} {5,7} {3,1} {4,6}` (rows are states 0 to 7). The decoded level k becomes
`2k - sign(k) * (state & 1)`, using the state before the transition; 0 stays 0. Start state 0, carried across block
rows.

### Scan order and entry points

The tensor is treated as `dim0` rows by `product(other dims)` columns. Scan order is forced to 0 for one dimension or
when either side is 1. Order 0 is raster order. Orders 1 to 4 visit blocks of side 8, 16, 32, 64 left to right within
a block row, raster inside each block.

With a non-zero order, at the start of every block row the range is reset to 256, context models return to their
initial (shifted) state and the previous level to 0. When the tensor has only one block row, the edition 2 writers
(INCTM 2.0, nncodec2) do not reset the range; NNCodec does. Entry points allow block rows to be decoded independently; the
reference decoder uses them last row first. A decoder can ignore them and read sequentially if it applies the resets.

### Reconstruction

```
k    = 1 << qp_density
step = (k + (qp & (k - 1))) * 2 ** ((qp >> qp_density) - qp_density)
value = level * step                               # uniform
value = codebook[level + zero_offset] * step       # codebook
```

INT payloads are the levels themselves. The quantization parameter offset precedes each float tensor, and a
codebook applies to the last tensor of the unit (the weight).

### Profile 1 differences

One coding rule (N = stored value + 1, 31 prefix shift parameters). Models: `8*6 + 5 + 4N + 32 + 5`.

| Index | Use |
| --- | --- |
| 0..23 | significance, `3 * state + previous` |
| 24..39, 40..47 | significance with a level in the previous update, with history |
| 48..52 | sign: by previous level; 51, 52 with a base model |
| 53..53+4N-1 | greater-than flags, the second half with a base model |
| 53+4N.. | remainder prefix |
| 53+4N+34, 53+4N+36 | shift parameter flag, row skip flag |

Per tensor, before the shift parameters, when it has more than one column and more than one row and its codebook
has not exactly one entry:

1. If the unit names a parent node: a bypass bit, history dependent contexts.
2. A bypass bit, row skipping; if set, one context coded flag per row. A skipped row is all zeros and is left out;
   with dependent quantization the state advances by `columns` zeros for each block that the row crosses.

With a codebook (size `s`, zero offset `z`): a one-entry codebook codes no levels. At `z = 0` or `s - 1` the sign
is not coded. Magnitudes are cut at what the codebook holds (`z` below, `s - z - 1` above), which shortens the
greater-than and remainder codes, and shift parameters of unreachable contexts are not coded.

E4: the 36 tensors of the eight `edition2` streams equal nncodec2's decode (codebooks of 1 to 593 entries, row
skipping, scan order 1, a batch norm block, parent signalling), and all 26 ISO profile 1 data units that give
dimensions end correctly.

Two tools take their contexts from earlier updates of the same tensor (same `parameter_id`):

- **Temporal context modelling** (`temporal_context_modeling`): the levels one `put_node_depth` down. A non-zero
  level `b` there selects significance models `24 + 2 * state + (|b| > 1)` and sign model 3 (`b < 0`) or 4; a
  greater-than flag `j` uses model `53 + 2N + 2j`, plus one once `j > |b|`. The significance, sign and these
  greater-than models get shift parameters too.
- **History dependent contexts** (the bypass bit above): an element that any lower depth left non-zero uses
  significance model `40 + state`, which takes precedence.

E4: the 27 tensors of the `updates` chains (temporal, history, both) equal nncodec2's decode.

### Cost and limits

Pure Python, about 200 000 elements per second (a 100 672-element unit took 0.5 s), so a 100-million-parameter
model takes about 8 minutes. Values are decoded on demand, one data unit at a time, at most 2^26 elements per unit.
A unit that fails one rule is decoded again under the next.

## Graph

None. A TPL unit can carry a foreign model file (NNEF, ONNX, PyTorch, TensorFlow) or a list of element names.
NNCodec's numpy path writes format 0 and one NUL.

## Provenance metadata

`general_profile_idc`. Edition 2 can add base model id, performance metric names and values, device and node ids.

## Companion files and dependencies

Edition 2 incremental streams refer to an earlier stream by node id or payload hash. pparse does not look for that stream or for the model: the caller passes
earlier streams and shapes (see Incremental updates). Out-of-band signalling
streams come with a `.json` holding parameters left out of the stream (not analysed).

## Schemas

None.

## Inferences

| Claim | Evidence | Level | Counter-check |
| --- | --- | --- | --- |
| Unit framing and walk rules | 147 conformance and 8 generated streams tile exactly | E4 | 164 long-form units |
| Start unit is `00 04 02 gg` | gg 0 in 8 generated, 16 ed1 and 3 ed2-set streams; 1 in 85 ed2-set streams | E4 | Corrects the earlier `00 04 02 00` |
| Edition 1 NDU header layout | `tests/labs/nnc/mpeg/read_units.py` reaches alignment in every unit; names and shapes equal NNCodec's decode | E4 | Generated streams only |
| Profile 1 headers and DeepCABAC | 36 tensors equal nncodec2's decode; 2454 ISO units end correctly | E4 | ISO values not compared with a reference decode |
| Temporal and history contexts | 27 tensors of update chains equal nncodec2's decode | E4 | Chains from one encoder |
| Single block row keeps the range (edition 2) | nncodec2 and INCTM encoders; two ISO `[3, 14, 3, 3]` units end correctly only so | E4 | NNCodec streams still need the reset |
| Partial data units concatenate | 61 ISO chunks | E4 | The edition 2 set's partial streams hold no data units |
| Profile 0 headers hold on ISO streams | 60 data units reach alignment with printable names; name count matches the BLOCK bits; 2 reference lists fill their unit; row lengths fit the payload | E4 | No ISO decode compared |

## Open questions / next session

- ISO UC14A `PRE` runs (prediction residual encoding) decode, but whether the decoded numbers are residuals that
  still need a prediction step was not studied. PRE is not signalled to pparse.
- 17 edition 2 conformance streams (about 2 to 47 MB, among them the large ResNet50 and VGG16 ones) were never
  fetched or parsed.
- `pparse nnr` has no option for shapes or earlier streams; only the Python view takes them.
- Performance maps in MPS are not parsed (8 units); 17 edition 1 data units give no dimensions; `use_shapes` applies to them too, untested on real files.
- Conformance values were checked against each other, not against ISO reference output.
- Decomposed tensors, indexed names, pruning containers, LPS, QNT, AGG, RAW_FLOAT: no sample. Codebooks only from
  NNCodec and nncodec2.
- The patent status of DeepCABAC was not researched. The software licences grant no patent rights.

## Test vectors

Generated streams (details and NDU header lengths):

| Stream | Size | Unit types | NDU header bytes |
| --- | --- | --- | --- |
| small | 110 | 0 1 3 5 5 | 19, 15 |
| small_nodq | 109 | 0 1 3 5 5 | 19, 15 |
| mixed | 2735 | 0 1 3 5 5 5 5 | 24, 18, 20, 14 |
| mixed_codebook | 3495 | 0 1 3 5 5 5 5 | 99, 38, 128, 14 |
| mixed_scan1 | 2772 | 0 1 3 5 5 5 5 | 24, 18, 30, 14 |
| block | 1278 | 0 1 3 5 | 47 |
| block_bn | 1515 | 0 1 3 5 | 79 |

Conformance (unit framing): `tpl_reflist_DCase` types 0 1 3; ed2 `resnet18 ... epoch_2` 0 1 3 5 5;
ed2 `mobilenet_v2 ... BNF_epoch_0` 56 units.

Parser results on 2026-12-17: every byte of every stream is in a unit header or a named opaque payload, with no
errors or problems. Generated streams: names, shapes and header lengths match the oracles. Conformance, 147 streams:

| Set | Data units (chunks joined) | Left opaque |
| --- | --- | --- |
| edition 1 (16 files) | 47 | 17 without dimensions |
| edition 2 set, profile 0 (3 files) | 17 | - |
| edition 2 set, profile 1 (128 files) | 26 | 2428 without dimensions |

With torchvision shapes and the earlier updates (`tests/labs/nnc/mpeg/check_updates.py`), all 2428 of those units
decode and end correctly; 13 profile 1 streams hold no data unit. Payloads are opaque to the region map, so coverage by named regions is 100%.

Values on 2026-12-17: every tensor of the streams in `tests/data/nnr` and `tests/data/nnr/edition2` matches the
oracle's sha256. All 90 parsed conformance data units decode and end correctly (64 profile 0 with 1 041 131
elements, 26 profile 1 with 223 344); `tests/labs/nnc/mpeg/check_conformance.py` repeats this.
