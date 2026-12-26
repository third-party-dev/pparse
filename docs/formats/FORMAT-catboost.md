# FORMAT: catboost

Resolution: "catboost" = the CatBoost native model file `.cbm` (magic `CBM1`,
FlatBuffers core + optional trailing model parts), plus the pickled
`catboost.core.*` objects Netron also accepts. Exported forms (ONNX-ML,
CoreML, JSON, PMML, C++/Python source) are other formats, covered only under
"Companion files and dependencies".

Status: graph   Updated: 2026-12-22
Blocked: none (needs only the existing `lazy/flatbuffers` machinery; no pparse-cont task needed)
Producer(s): CatBoost (`catboost` Python package / CLI / C++ lib), `save_model(..., format="cbm")`   Extensions: .cbm   Backlog: TASK-26

Priority note: Phase A: status=identified schema=official netron=yes samples=public blockers=none family=FlatBuffers effort=S

## Sources
| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| Netron `source/catboost.js` (local checkout, commit dd82f5d, accessed 2026-12-04), lines 7-13 (match), 15-21 (open), whole file (graph view) | RE-with-evidence (Netron tests against real files, `test/models.json:851-878`) | `CBM1` signature, flatbuffers decode of the core, graph presentation | MIT (Lutz Roeder). |
| Netron `source/catboost-schema.js` (266 lines) | RE-with-evidence, transcription of the upstream fbs | NCatBoostFbs tables as decoded fields with vtable slots (e.g. `TModelTrees` lines 225-250, `TModelCore` 252-264) | Generated-looking JS reader of the upstream schema; MIT. |
| Netron `source/python.js:2497-2615` | RE | skips an 8-byte prefix (`byteOffset + 8`) before decoding the flatbuffer core (line 2499-2500); `_get_format_version`, `InfoMap` handling | Same file registers `catboost.core.CatBoost*` types for the pickle path. |
| Netron `source/view.js:7340` | RE | registers `.cbm`, `.pkl`, signature regex `/^CBM1/`; line 7493 JSON tag set `features_info`, `model_info` ("CatBoost model") | |
| Netron `source/onnx.js:54-58` | RE | ONNX files exported by CatBoost carry `producer_name` of the form `CatBoost (Git\|Arc) info: ... Branch: tags/vX ... Commit: ...` | Useful for provenance of exported ONNX. |
| https://raw.githubusercontent.com/catboost/catboost/master/catboost/libs/model/flatbuffers/model.fbs (accessed 2026-12-04) | official | `root_type TModelCore`, `namespace NCatBoostFbs`; `TModelCore{FormatVersion, ModelTrees, InfoMap, ModelPartIds}`; `TModelTrees` field list; no `file_identifier` | Apache-2.0 (https://github.com/catboost/catboost, LICENSE: YANDEX LLC). Read via web fetch summary; re-read the raw file in Phase B. |
| https://raw.githubusercontent.com/catboost/catboost/master/catboost/libs/model/flatbuffers/ctr_data.fbs (accessed 2026-12-04) | official | `TModelCtrBase`, `TModelCtr`, `TCtrFeature`, `TCtrValueTable{ModelCtrBase, IndexHashRaw, CTRBlob, CounterDenominator, TargetClassesCount}`, `ECtrType` (Borders, Buckets, BinarizedTargetMeanValue, FloatTargetMeanValue, Counter, FeatureFreq) | root_type `TCtrValueTable`, no file_identifier. |
| https://raw.githubusercontent.com/catboost/catboost/master/catboost/libs/model/model.cpp (accessed 2026-12-04) | official | `TFullModel::Save/Load/InitNonOwning`: descriptor `{'C','B','M','1'}`, `SaveSize` of core, core flatbuffer, then parts `CtrProvider`, `TextProcessingCollection`, `EmbeddingProcessingCollection` in that order; core format string `"FlabuffersModel_v1"` (sic) is the only version constant; Verifier max depth 64 | Alignment inside parts not visible here. Read via fetch summary (unconfirmed wording; line numbers not available). |
| https://raw.githubusercontent.com/catboost/catboost/master/util/ysaveload.h (accessed 2026-12-04) | official | `SaveSize`: u32 if `len < 0xffffffff`, else u32 `0xffffffff` followed by u64; endianness = host (not byte-swapped) | Via fetch summary. |
| https://raw.githubusercontent.com/catboost/catboost/master/catboost/libs/model/static_ctr_provider.h and ctr_data.cpp (accessed 2026-12-04) | official | CTR part id `"static_provider_v1"`; `TCtrData::Save` writes entry count then one table per CTR base (sorted); load reads count via `LoadSize`, then `table.Load` / `LoadThin` | Per-table byte layout is in `TCtrValueTable` save/load: not read yet. |
| https://catboost.ai/docs/en/concepts/python-reference_catboost_save_model (accessed 2026-12-04) | official | `save_model` formats: cbm (default), coreml, json, python, cpp, onnx, pmml; `export_parameters`; limits (ONNX/CoreML numeric-only, no multiclass export, JSON "for review only" without pool) | |
| https://catboost.ai/docs/en/concepts/apply-onnx-ml (accessed 2026-12-04) | official | ONNX-ML export, metadata in `metadata_props`; exported ONNX cannot be re-loaded by CatBoost | |
| https://github.com/lutzroeder/netron/issues/1263 | folklore (issue with samples) | Origin of the Netron samples | |

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| core format string `FlabuffersModel_v1` (upstream's only version constant, model.cpp) | all CatBoost versions that write `CBM1` (not enumerated) | none stated; evolution is by adding optional flatbuffers fields (`TextFeatures`, `EstimatedFeatures`, `EmbeddingFeatures`, `MultiBias`, ... appear last in slot order, `catboost-schema.js:231-247`, consistent with append-only growth; unconfirmed) | all three local fingerprints below carry the string at offset 72 or 52 |

CatBoost release-to-field history not collected: open question.

## Samples
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| numeric_only_model.cbm | 15275159de205457540cbd6a486cfecae08e2279552522589c161ce8bb650d58 | 2716 | FlabuffersModel_v1 | https://github.com/lutzroeder/netron/files/15046509/numeric_only_model.cbm.zip (Netron issue 1263; `test/models.json:872-878`) | unknown (attachment to a public issue) | unknown CatBoost version |
| model.cbm | 9b07d25cf49f0e30ebcc05b7545af5fe029fb3f432a4f101949e4e48a357e164 | 3776 | FlabuffersModel_v1 | https://github.com/lutzroeder/netron/files/15046506/model.cbm.zip | unknown | unknown (has CTR part, so categorical features) |
| iris_model.cbm | 410608f8d1b5bc5bef34b6500e2f53419d49d8aee8c9a12fe39ae27acd670cd8 | 2081368 | FlabuffersModel_v1 | https://github.com/lutzroeder/netron/files/15046507/iris_model.cbm.zip | unknown | unknown |
| model.pkl | not fetched | ? | pickle of a CatBoost object | https://github.com/lutzroeder/netron/files/15046504/model.pkl.zip | unknown | unknown |

The three `.cbm` samples were downloaded (<2.1 MB each) into a scratchpad
directory and only fingerprinted; none is in PKG/tests (no `.cbm` anywhere
in PKG). Tiny samples can be produced locally with
`catboost.CatBoostClassifier(iterations=5).fit(X, y).save_model("m.cbm")` (oracle
use only, SKILL §5); not run.

## Schema and family
- Schema: official, FlatBuffers `.fbs` (`model.fbs`, `ctr_data.fbs`, plus text/embedding collection schemas not located), Apache-2.0, shippable (keep the `.fbs` under `data/fbs/` per SKILL §2 item 4).
- Netron reader: yes (`source/catboost.js`, `source/catboost-schema.js`).
- Family (§4 catalog): "FlatBuffers" with a non-standard prefix; parser to copy: `lazy/flatbuffers` (TFLite/MNN/RKNN schemas), with the `CBM1` + size prefix handled by a small outer state and the trailing parts as extra regions. The file is not itself a flatbuffer: the buffer starts at offset 8, so flatbuffers offsets are relative to byte 8 (Netron slices at +8, `python.js:2499`; fingerprint below).

## Identification
- Magic / signature: `43 42 4D 31` ("CBM1") at offset 0 (E3: Netron `catboost.js:11` + upstream `MODEL_FILE_DESCRIPTOR_CHARS` + 3/3 samples).
- Cheap structural checks (<=4 KiB head): u32 LE at 4 = size of the flatbuffer core; `8 + size <= file_length`; u32 LE at 8 = flatbuffers root offset (value 16 in all 3 samples, so root table at file offset 24); the ASCII string `FlabuffersModel_v1` appears within the first ~100 bytes (offset 72 in two samples, 52 in the third). If `8 + size == file_length` there are no model parts; otherwise the rest are parts (see File map). Large sizes use the `0xffffffff` + u64 escape (not seen).
- Distinguish from: other flatbuffers files (no magic at 0; they have root offset at 0 and often an identifier at 4); pickled CatBoost objects (`0x80 0x04`/`0x80 0x05` pickle header, class path `catboost.core.CatBoostClassifier`, Netron `catboost.js:23-30`); ONNX/CoreML exports (protobuf, no `CBM1`); JSON model dumps (`{`, keys `features_info`, `model_info`, view.js:7493).
- Probe design: Rank.MAGIC on `CBM1` plus the size sanity check; weak signals: `.cbm` extension, `FlabuffersModel_v1` string near the head.

## File map
Observed on the three samples (E3: size arithmetic, see Inferences). Offsets are absolute.
| Offset | Length | Name | Type/Encoding | Evidence | Parsed? |
| --- | --- | --- | --- | --- | --- |
| 0 | 4 | magic `CBM1` | ASCII | E3 | no (breadth pass) |
| 4 | 4 | core_size | u32 LE (u32 `0xffffffff` + u64 escape per upstream `SaveSize`) | E3 | no |
| 8 | core_size | TModelCore | FlatBuffers, `root_type TModelCore`, root offset at 8 | E3 | no |
| 8+core_size | rest | model parts, in order CtrProvider, TextProcessingCollection, EmbeddingProcessingCollection if present; named by `ModelPartIds` in the core | see below | E3 for CTR | no |

CTR part in `model.cbm` (offset 3540, length 236, only part in that sample): u32 count (=1), u32 length (=228 = 236 - 8, so the part ends exactly at EOF), then a flatbuffer (root offset 0x14) which is presumably a `TCtrValueTable` (unconfirmed). `ModelPartIds` in the core includes `static_provider_v1` (string at offset 96). Layout for count > 1, padding or alignment inside parts: not covered in breadth pass.

## Structures
Stated by the schema (unconfirmed beyond the top level; field order is flatbuffers slot order, so wire offsets come from vtables, not from this list):
- `TModelCore`: FormatVersion (string), ModelTrees, InfoMap ([TKeyValue], key/value strings; carries training params and metadata JSON strings, such as `params`, `class_params`, `model_guid`, `loss_function`, upstream model.cpp), ModelPartIds ([string]).
- `TModelTrees`: ApproxDimension, TreeSplits, TreeSizes, TreeStartOffsets, CatFeatures, FloatFeatures, OneHotFeatures, CtrFeatures, LeafValues ([double]), LeafWeights ([double]), NonSymmetricStepNodes (structs), NonSymmetricNodeIdToLeafId, TextFeatures, EstimatedFeatures, Scale (default 1), Bias (default 0), MultiBias, RepackedBins (structs), EmbeddingFeatures (model.fbs; Netron `catboost-schema.js:225-250` gives the same list with slot numbers 4..40).
- `TFloatFeature`: HasNans, Index, FlatIndex, Borders ([float]), FeatureId, NanValueTreatment (`catboost-schema.js:22-34`).
- Split structs `TFloatSplit{Index:i32, Border:f32}`, `TOneHotSplit{Index:i32, Value:i32}` (`catboost-schema.js:100-117`).

## Tensors
Not tensors in the dense-array sense: a gradient-boosted tree ensemble. The bulk numeric data is flatbuffers vectors inside the core: `LeafValues` and `LeafWeights` f64, `TreeSplits`/`TreeSizes`/`TreeStartOffsets` i32, per-feature `Borders` f32, `MultiBias` f64 (Netron `catboost-schema.js:231-247`, readers use Float64Array/Int32Array/Float32Array). CTR tables carry raw byte blobs (`IndexHashRaw`, `CTRBlob`, ctr_data.fbs). Netron reports feature dtypes as float32 / int32 (cat) / string (text) / float32[] (embedding) (`catboost.js:61-90`).
Friction (decision-2): needs only plain F32/F64/I32/U32 plus byte blobs; no quantized tensor types. Offset+length per vector are available from the flatbuffers vtable. Layout of `CTRBlob` is not covered in breadth pass.

## Graph
Netron presents the whole model as a single node `CatBoost` with attributes `tree_count`, `tree_sizes`, `tree_splits`, `leaf_values`, `leaf_weights`, `borders`, `scale`, `bias` and inputs = all features (`catboost.js:115-154`). There is no operator graph in the file: symmetric (oblivious) trees are encoded as flat split lists with per-tree sizes, non-symmetric trees via `NonSymmetricStepNodes`. Friction (decision-3): not graph-shaped; a Graph view would be one pseudo-node (or none), no subgraphs or control flow.

## Provenance metadata
`TModelCore.InfoMap` key/value strings (params JSON, model GUID, etc.) and `FormatVersion` (model.cpp literals; exact key set to be enumerated from a sample in Phase B). For ONNX exports, `producer_name` embeds branch/commit (Netron `onnx.js:54-58`).

## Companion files and dependencies
- Containers: none needed. Embedded: FlatBuffers (parser exists, `lazy/flatbuffers`). No pparse-cont task needed.
- Pickle path (`.pkl`): objects of class `catboost.core.CatBoost*` hold the same model as a serialized string in `__model` (`python.js:2605`); handled by the existing pickle parser if desired.
- Related export formats written by `save_model`: `onnx` (ONNX-ML, existing pparse ONNX parser), `coreml` (protobuf), `json`, `pmml`, `cpp`, `python` source. Exports are lossy (ONNX/CoreML numeric features only; docs link above). No companion files for `.cbm`.

## Schemas
None shipped yet. Candidates: `model.fbs`, `ctr_data.fbs` (and the text/embedding collection formats) from upstream, Apache-2.0.

## Inferences
- Fingerprint check, 2026-12-04, three samples (head and tail only, paths in scratchpad `dl-catboost/`): all begin `CBM1`; u32 LE at 4 equals `file_length - 8` for `numeric_only_model.cbm` (2708 + 8 = 2716) and `iris_model.cbm` (2081360 + 8 = 2081368); for `model.cbm` it is 3532, leaving 236 trailing bytes that form the CTR part (count=1, length=228 ending at EOF). u32 at 8 is 16 in all three. `FlabuffersModel_v1` found at offset 72 / 72 / 52. `static_provider_v1` found only in `model.cbm`. Evidence E3 (size/offset arithmetic tiles the file; value present in two places). Counter-evidence: none. Not yet verified: that the flatbuffer decodes cleanly (E5) and the root offset is relative to byte 8 (inferred from Netron slicing and root offset 16 pointing to a plausible table; `FormatVersion` string positions are consistent).

## Open questions / next session
- Download and read the raw `.fbs` files (model, ctr_data, text/embedding collection) and the CTR part save code (`TCtrValueTable::Save`, `TCtrDataStreamWriter`) to document the part layout, padding and alignment (fetch summaries did not show them).
- Part ids for text and embedding collections (not found); samples with text/embedding features.
- Decode the flatbuffer core for all samples with the schema (E5) and enumerate `InfoMap` keys.
- Endianness note: upstream writes host-endian (ysaveload.h summary); all samples are little-endian, big-endian files are not expected but unverified.
- CatBoost release history of fields (versions).
- Whether to ship the pickle form and JSON dump as separate probes.

## Test vectors
Not covered in breadth pass beyond the fingerprints above: `numeric_only_model.cbm` size 2716, core_size 2708, no parts (coverage target 100%: 8-byte prefix + core); `model.cbm` size 3776, core_size 3532, CTR part 236 bytes at 3540; `iris_model.cbm` size 2081368, core_size 2081360, no parts.

## Implementation (2026-12-22)

Code: `lazy/catboost`, `view/catboost.py`, schemas in `data/fbs/catboost/` (upstream `.fbs`, include paths shortened;
regenerate with `build.sh`); CLI `pparse catboost view`. Oracle: catboost 1.2.10
(`tests/labs/catboost/make_samples.py` -> `tests/data/catboost/`: regression, multiclass, categorical+CTR, Lossguide).

- E5: the core decodes with the upstream schema; `LeafValues`, split ids, borders, scale and bias equal the JSON export.
- `TreeSplits` indexes bin features in the order float borders, estimated borders, one-hot values, CTR borders
  (`model.cpp` `CalcBinFeatures`). Symmetric trees: bit d of the leaf number is split d (test `>`).
- Non-symmetric trees: node i moves ahead by `RightSubtreeDiff` when its test holds, else `LeftSubtreeDiff`; a zero diff
  ends at `LeafValues[NonSymmetricNodeIdToLeafId[i]]`. Paths and leaf values equal the JSON export.
- CTR part (`static_provider_v1`): `u32 count`, then `count` x (`SaveSize` length + `TCtrValueTable` flatbuffer)
  (`ctr_value_table.cpp` `Save`; confirmed on a sample with one table).
- Text/embedding collections: left as one opaque region (no sample, layout not read).

Shared change: `lazy/flatbuffers` now reads vectors of structs (`FlatbuffersParsingVectorOfStructs`); before, they were
misread as vectors of tables.

Not done: the pickled `catboost.core.*` variant; decoding the CTR hash/blob contents; more than one CTR table unsampled.
