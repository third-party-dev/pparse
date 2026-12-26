# FORMAT: lightgbm

Resolution: "lightgbm" = the LightGBM **text model file** (`Booster.save_model()` /
`model_to_string()` / CLI `output_model`, default name `LightGBM_model.txt`, first line
`tree`), plus pickles of `lightgbm.basic.Booster` / `lightgbm.sklearn.LGBM*` objects that
embed the same text as a string. There is **no binary model file**: the
`ident/extensions.py` note "Text/JSON model dump or binary model files" is partly wrong
(upstream writes text; the JSON dump is a Python/C-API return value, not a model file; the
only binary file is the *training-Dataset* cache `.bin`, which holds no model, see
"Companion files"). Not a duplicate of another task (CatBoost, XGBoost are separate).

Status: graph   Updated: 2026-12-22
Blocked: none (text parse needs no container; pickle path needs only existing `lazy/pickle`)
Producer(s): LightGBM C++ core (`GBDT::SaveModelToString`), Python package `lightgbm`, CLI `lightgbm`, R package (same C API; unconfirmed)   Extensions: `.txt` (default `LightGBM_model.txt`), `.model` (conventional), `.pkl` (pickle of Booster/sklearn wrapper)   Backlog: TASK-43

Priority note: Phase A: status=identified schema=none netron=yes samples=public blockers=none family=none(plain-text key=value tree ensemble) effort=S

## Sources
| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| https://raw.githubusercontent.com/microsoft/LightGBM/master/src/boosting/gbdt_model_text.cpp (accessed 2026-12-04, master, `VERSION.txt` = 4.7.0.99; line numbers below refer to this fetch) | official (the writer and reader) | `kModelVersion = "v4"` (line 23); `SaveModelToString` 315-412 (header keys, `tree_sizes`, trees, `end of trees`, `feature_importances:`, `parameters:`, `parser:`); `LoadModelFromString` 425-641 (key=value header until first `Tree=`; tree boundaries from `tree_sizes`; `parameters:` / `parser:` blocks) | MIT (Copyright Microsoft Corporation, The LightGBM developers; https://github.com/microsoft/LightGBM/blob/master/LICENSE). Facts only used. |
| https://raw.githubusercontent.com/microsoft/LightGBM/master/src/io/tree.cpp (same access) | official | `Tree::ToString` 346-428 (per-tree keys and order), `Tree::Tree(const char*, size_t*)` 692- (reader: reads at most 22 `key=value` lines until a blank line; `num_leaves`, `num_cat`, `leaf_value` required; `shrinkage`, `is_linear`, `leaf_count` optional; early return when `num_leaves<=1` and not linear) | MIT |
| https://raw.githubusercontent.com/microsoft/LightGBM/master/include/LightGBM/tree.h (same access) | official | `kCategoricalMask = 1`, `kDefaultLeftMask = 2` (lines 22-23); missing type = `(decision_type >> 2) & 3` (`GetMissingType`, line 276-278); `ToJSON` exists | MIT |
| https://raw.githubusercontent.com/microsoft/LightGBM/master/include/LightGBM/bin.h (same access) | official | `enum MissingType { None, Zero, NaN }` (line 28-31) | MIT |
| https://raw.githubusercontent.com/microsoft/LightGBM/master/python-package/lightgbm/basic.py (same access) | official | `_dump_pandas_categorical` 847-856 (appends `\npandas_categorical:<json>\n` after the C++ text, in `save_model` line 4676 and `model_to_string` line 4806); `Booster.__getstate__` 3915-3921 (pickle stores `_handle` = `model_to_string(num_iteration=-1)`, i.e. the text, dropping train/valid sets); `__setstate__` 3924- ; `dump_model` 4809 (JSON dict) | MIT |
| https://raw.githubusercontent.com/microsoft/LightGBM/master/include/LightGBM/c_api.h (same access) | official | `LGBM_BoosterSaveModel` (1544), `LGBM_BoosterSaveModelToString` (1561), `LGBM_BoosterDumpModel` (1580, JSON), `LGBM_BoosterCreateFromModelfile` (708), `LGBM_BoosterLoadModelFromString` (719), `LGBM_DatasetSaveBinary` (540), `LGBM_DatasetSerializeReferenceToBinary` (550) | MIT |
| https://raw.githubusercontent.com/microsoft/LightGBM/master/docs/Parameters.rst (same access) | official | `output_model` default `LightGBM_model.txt` (line 710); tasks `convert_model` (if-else C++ codegen, `convert_model` default `gbdt_prediction.cpp`, lines 111, 1096-1108), `save_binary` (115, 978); `snapshot_freq` (724) | MIT |
| https://raw.githubusercontent.com/microsoft/LightGBM/master/src/io/dataset.cpp and src/io/dataset_loader.cpp (same access) | official | Dataset binary: `binary_file_token = "______LightGBM_Binary_File_Token______\n"` (dataset.cpp:32), `SaveBinaryFile` 1074-1131, `SerializeHeader` 1190-; loader token check dataset_loader.cpp 440-447, 1484-1504; serialized-reference token `______LightGBM_Binary_Serialized_Token______\n` + `"v1"` (dataset.cpp 30-33) | MIT. Dataset files are out of scope for model parsing (see Companion files). |
| Netron `source/lightgbm.js` (local checkout, commit dd82f5d, accessed 2026-12-04) | RE-with-evidence (test models, `test/models.json:3119-3141`) | `match`: first 5 bytes `74 72 65 65 0A` ("tree\n") -> `lightgbm.text` (lines 8-13), else a pickle whose class module starts with `lightgbm.` -> `lightgbm.pickle` (14-17); graph view = one node `lightgbm.basic.Booster` with feature names as inputs and per-tree dicts as `object[]` attributes (lines 52-140) | MIT (Lutz Roeder). |
| Netron `source/python.js:2982-3126` | RE | JS port of `GBDT::LoadModelFromString`: signature check `tree` (3001), key/val header (3005-3024; `feature_names` and `monotone_constraints` may contain `=` and are taken whole), required keys, `Tree=<n>` blocks until `end of trees` (3061-3082, tree props kept as raw strings), `parameters:` ... `end of parameters` (3083-3096); `__setstate__` reads `_handle`/`handle` string (2988-2992) | Ignores `tree_sizes`, `feature_importances:`, `parser:` and the `pandas_categorical:` line. |
| Netron `source/view.js:7295`, `source/sklearn.js:20`, `source/sklearn-metadata.json:3,36,115` | RE | extension registration `['.txt', '.pkl', '.model']`; sklearn reader also claims `lightgbm.sklearn.` pickles; attribute metadata for `Booster`, `LGBMClassifier`, `LGBMRegressor` | `.txt` and `.model` are very generic: the signature, not the extension, must decide. |
| https://github.com/lutzroeder/netron/issues/669 | folklore (issue with samples) | origin of the three Netron test models | not read beyond the link in `models.json`. |
| https://lightgbm.readthedocs.io/ | official docs | user docs | not read in this pass (source files used instead). |

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| text header `version=v4` | current master writes `v4` (gbdt_model_text.cpp:23, 321) | not enumerated from history (no git history read) | none local |
| `version=v3` | older LightGBM (producer version unknown) | the v3 sample's header has no `is_linear` in its first tree; the reader treats `is_linear` as optional (tree.cpp:736-741), so v3 files still load | `simple_example.txt` (fingerprinted) and `rf_classifier.model` per Netron `models.json:3120-3125` |
| `version=v2` | older | only seen as the label "LightGBM Pickle v2" (Netron `models.json:3131`) | `simple_example.pkl` (not fetched) |

The reader does not check `version` at all (Netron reads it only as an informational key, `python.js:3044`), so the version string is provenance, not a gate. Release-to-version history: open question.

## Samples
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| simple_example.txt | dae97171b409741f07c1d00b312e9b708347d0f4463927eebe5c61ce67f3c1b8 | 60392 | v3, regression, 28 features, 20 trees | https://github.com/lutzroeder/netron/files/5832361/simple_example.txt.zip (Netron issue 669; `test/models.json:3136-3141`) | unknown (attachment to a public issue); presumably LightGBM's own `examples/regression` data | LightGBM CLI/Python (likely the `simple_example` of the python examples), producer version unknown. Kept in the scratchpad only, not in PKG/tests. |
| rf_classifier.model | not fetched | ? | v3 | https://github.com/lutzroeder/netron/files/6329766/rf_classifier.model.zip | unknown | unknown (Netron tags it "quantization") |
| simple_example.pkl | not fetched | ? | pickle ("LightGBM Pickle v2") | https://github.com/lutzroeder/netron/files/5978325/simple_example.pkl.zip | unknown | unknown |

No LightGBM file exists in PKG/tests (searched `*.model`, `*lgb*`, `*lightgbm*` by name). Tiny samples can be produced with
`lightgbm.train({...}, lightgbm.Dataset(X, y), num_boost_round=3)` then `.save_model("m.txt")` (oracle use only, SKILL §5; not run). Variants worth generating: multiclass (`num_class>1`), categorical features (`num_cat>0`, `cat_boundaries`, `cat_threshold`), `linear_tree=true`, `boosting=rf` (`average_output`), `monotone_constraints`, pandas categorical (trailing `pandas_categorical:`), `dart`.

## Schema and family
- Schema: none (the format is defined by the C++ writer/reader in `gbdt_model_text.cpp` / `tree.cpp`; there is no `.proto`/`.fbs`). A key table in the FORMAT doc is the "schema".
- Netron reader: yes (`source/lightgbm.js`, `source/python.js:2982-3126`); no bundled schema.
- Family (§4 catalog): no row fits (plain text `key=value` lines with space-separated number arrays; closest in spirit to a KV-metadata container with per-tree "tensors" as text arrays). Parser to copy: none for text; `lazy/json`/`lazy/xml` show how a text-grammar state machine plugs into the scanner; the pickle variant is handled by `lazy/pickle` (same `__setstate__` route as sklearn pickles). Text arrays are not binary tensors: any "tensor" view would have to decode ASCII decimal numbers (a new view concept, see friction notes).

## Identification
- Magic / signature: ASCII `tree\n` at offset 0 (E1 so far: Netron `lightgbm.js:10-12`, upstream writer `SubModelName()` = `"tree"` for GBDT, gbdt.h:469, `ss << SubModelName() << '\n'` gbdt_model_text.cpp:320; confirmed on 1/1 fetched sample, see Inferences). The reader itself does not demand the signature (Netron's JS port does, `python.js:3001`), so DART/GOSS/RF files also start with `tree` (their `SubModelName` was not found in dart/goss/rf headers: only gbdt.h defines it; E3 negative result).
- Cheap structural checks (<=4 KiB head): line 2 is `version=v<N>`; header lines are `key=value` in the order `version`, `num_class`, `num_tree_per_iteration`, `label_index`, `max_feature_idx`, optional `objective`, optional bare `average_output`, `feature_names`, optional `monotone_constraints`, `feature_infos`, `tree_sizes`, blank line, then `Tree=0` (gbdt_model_text.cpp:320-369; matches the sample header, first `Tree=0` at file offset 1264). `feature_names` and `feature_infos` have `max_feature_idx + 1` space-separated tokens (reader 483-531, Netron `python.js:3052-3053`). `tree_sizes` lists the byte length of each `Tree=<i>\n...` block, so block i starts at `first_tree_offset + sum(sizes[:i])` and the blocks tile the region up to `end of trees` (writer 359-376, reader 533-576; the tiling is stated by source; **unconfirmed on the sample**, since only head/tail were read).
- Tail check (<=4 KiB): last lines are `end of trees`, optional `feature_importances:` block, `parameters:` ... `end of parameters`, optional `parser:` ... `end of parser`, and for Python-written files a final `pandas_categorical:<json>` line (writer 384-411, basic.py:847-856). On the sample the tail ends `end of parameters`, blank line, `pandas_categorical:[]` (E1, 1/1).
- Distinguish from: other `.txt`/`.model` files (the five-byte signature is the discriminator; Netron registers `.txt`/`.model` for many readers); XGBoost text dumps (`booster[0]:` lines) and CatBoost JSON; Netron/`caffe` `.txt`; pickles of LightGBM objects (`0x80 0x04`/`0x80 0x05` header, class module `lightgbm.basic`/`lightgbm.sklearn`, `lightgbm.js:14-17`); the Dataset binary `.bin` (starts `______LightGBM_Binary_File_Token______\n`); JSON from `dump_model` (`{"name":"tree","version":"v4",...`, gbdt_model_text.cpp:30-31).
- Probe design: Rank.MAGIC when bytes 0..4 are `tree\n` AND the next line starts `version=`; Rank.STRUCTURE for a pickle whose class path begins `lightgbm.` (reuse pickle state, SKILL §8.1); weak signals: extensions `.txt`/`.model`/`.pkl`, a `Tree=0` line within the first few KiB, `feature_names=` line.

## File map
Text model file, in file order (all from source, unconfirmed except where marked on the sample; offsets are per-file, not fixed).
| Offset | Length | Name | Type/Encoding | Evidence | Parsed? |
| --- | --- | --- | --- | --- | --- |
| 0 | 5 | signature `tree\n` | ASCII | E1 (1 sample) | no (breadth pass) |
| 5 | variable | header `key=value` lines (`version` ... `feature_infos`, `tree_sizes`) | ASCII, `\n` terminated | E1 (sample head, offsets up to 1264) | no |
| after header | 1 | blank line separating header from trees | `\n` | E1 | no |
| first `Tree=0` | sum(tree_sizes) | N tree blocks `Tree=<i>\n` + per-tree keys + blank line | ASCII | source-stated; sample: 20 sizes listed, tiling unconfirmed | no |
| after trees | 12 | `end of trees\n` | ASCII | source | no |
| next | variable | `feature_importances:` block, `name=count` lines (features with count>0, sorted desc) | ASCII | source | no |
| next | variable | `parameters:` ... `end of parameters` (config `[key: value]` lines) | ASCII | E1 (sample tail) | no |
| optional | variable | `parser:` ... `end of parser` | ASCII | source only | no |
| optional | variable | `pandas_categorical:<json>` (Python package only) | ASCII JSON | E1 (sample tail) | no |

## Structures
All from source, unconfirmed on bytes unless stated.
- Header keys (writer gbdt_model_text.cpp:320-369): `version`, `num_class`, `num_tree_per_iteration` (defaults to `num_class` when absent, reader 468-472), `label_index`, `max_feature_idx` (required), `objective` (optional string such as `regression`, `binary sigmoid:1`), `average_output` (bare flag, no `=`), `feature_names` (space-separated; names have spaces replaced upstream by the Python layer, not checked), `monotone_constraints` (optional, int8 list), `feature_infos` (per feature `[min:max]` for numerical features or `v1:v2:...` category values, `none` for unused; sample shows `[min:max]` form), `tree_sizes`.
- Tree keys, in writer order (tree.cpp:346-420): `num_leaves`, `num_cat`, `split_feature`, `split_gain`, `threshold`, `decision_type`, `left_child`, `right_child`, `leaf_value`, `leaf_weight`, `leaf_count`, `internal_value`, `internal_weight`, `internal_count`, then if `num_cat > 0`: `cat_boundaries` (num_cat+1 values), `cat_threshold`; then `is_linear`; if linear: `leaf_const`, `num_features`, `leaf_features`, `leaf_coeff`; finally `shrinkage` and a blank line. Internal-node arrays have `num_leaves-1` entries, leaf arrays `num_leaves`; the sample's first tree head shows the first 16 of these keys minus `is_linear`/cat/linear (v3).
- `decision_type` (int8 per internal node): bit0 = categorical split (mask 1), bit1 = default-left (mask 2), bits 2-3 = missing type (0 None, 1 Zero, 2 NaN) (tree.h:22-23, 276-278; bin.h:28-31).
- Child encoding: non-negative = internal node index, negative = leaf `~index` (standard LightGBM convention; **not in the files read this pass**: confirm in tree.h `Predict`/`GetLeaf` before coding).
- Numbers are decimal ASCII; doubles printed with high precision (sample: `0.27500000000000002`), arrays space-separated (`ArrayToString`, tree.cpp:346-428). Line endings: `\n` in the sample (0 CR in head); reader tolerates `\r\n` (tree.cpp:692-710 skips `\r` and `\n`; `SkipNewLine`).

## Tensors
Not a tensor format: all numeric content is ASCII decimal arrays per tree (thresholds, leaf values, indices). Candidate "tensors" for a pparse view: per tree `threshold`, `leaf_value`, `split_feature`, etc., with dtype F64 for values/thresholds/weights, I32 for indices/counts, I8 for `decision_type` (writer prints `int8_t` as int; reader parses `StringToArray<double>` / `StringToArrayFast<int>`, tree.cpp:777 `threshold_` read as double, `cat_threshold` as `uint32_t` at 867). The data is text, so there is no offset+length of binary data; offsets would point at ASCII spans. Decision-2 impact below.

## Graph
Not a dataflow graph: a forest of N binary decision trees (`num_tree_per_iteration` trees per boosting round; round r, class k is tree `r*num_tree_per_iteration + k`, per `num_iteration_for_pred_ = models_.size()/num_tree_per_iteration_`, reader line 577). Netron renders one `Booster` node whose attributes hold per-tree dicts (`lightgbm.js:94-139`). A pparse Graph view would be a tree-per-subgraph or a single node per tree with attributes; edges are `left_child`/`right_child` indices, inputs are the features (`feature_names`). Leaf output is summed over trees per class (then objective transform; `average_output` divides, per generated C++ in gbdt_model_text.cpp:221-241).

## Provenance metadata
`version=` (format version), `objective=`, `feature_names`/`feature_infos`, the `parameters:` block (full training config as `[key: value]` lines including `boosting`, `num_leaves`, `learning_rate`, `linear_tree`, ... see sample tail), `pandas_categorical:` (Python only), `parser:` block (parser config for text datasets). No timestamp, no producer string, no LightGBM release number is embedded (E1: none in the sample); only the `version=vN` format tag.

## Companion files and dependencies
- No companion files for the model.
- Pickle variant: `lazy/pickle` already exists; a LightGBM pickle's `_handle` entry is the same text (basic.py:3915-3921), so after pickle parsing the child text can be handed to the scanner as `embedded:lightgbm-text`. sklearn wrappers (`LGBMClassifier`) additionally carry hyper-parameters and `_Booster` in the pickle state (Netron `sklearn-metadata.json:36,115`).
- Dataset binary (`<data>.bin` from `save_binary` / `LGBM_DatasetSaveBinary`): training-data cache, token `______LightGBM_Binary_File_Token______\n` then `size_t` header size and a header of native-endian ints (`num_data`, `num_features`, `num_total_features`, `label_idx`, `max_bin`, ... , feature names), metadata, per-feature-group bins, optional raw float data (dataset.cpp:1074-1131, 1190-1235). Host-endian `size_t`, alignment helper `AlignedWrite` not read (unconfirmed). It is not a model; propose a separate low-priority FORMAT `lightgbm-dataset` if wanted. Not parsed here.
- Other outputs, not model files: JSON from `dump_model`/`LGBM_BoosterDumpModel` (could use `lazy/json`), C++ if-else code from `convert_model`, `snapshot_freq` snapshots (same text format, named `<output_model>.snapshot_iter_<n>` per upstream docs; naming unconfirmed).
- No container without a pparse parser is needed: no `pparse-cont` task created.

## Schemas
None to ship. Upstream has no machine-readable schema; a small keyed-grammar description (header keys, per-tree keys with types) can live in the parser as data if wanted (MIT upstream, facts only).

## Inferences
| Claim | Evidence | Counter-evidence checked |
| --- | --- | --- |
| Fingerprint of `simple_example.txt` (60392 bytes; first and last 4 KiB only): starts `tree\nversion=v3\nnum_class=1\nnum_tree_per_iteration=1\nlabel_index=0\nmax_feature_idx=27\nobjective=regression\nfeature_names=1 2 ... 28\nfeature_infos=[min:max] ...\ntree_sizes=<20 values, first 2704>\n\nTree=0\nnum_leaves=31\nnum_cat=0\nsplit_feature=...`; `Tree=0` line at file offset 1264; tail is `end of parameters\n\npandas_categorical:[]\n` | E1 for the signature and header order (matches writer lines 320-369 exactly); E3 for `max_feature_idx=27` vs 28 `feature_names` tokens seen in the head (count equals max_feature_idx+1, as the reader requires) and for 20 `tree_sizes` entries; no CR bytes in the head | `tree_sizes` tiling and the `end of trees` position not checked (would need reading the middle of the file, outside the 4 KiB rule). v3 tree keys in head lack `is_linear` (consistent with optional reader). |
| `.pkl` LightGBM objects carry the model as text in `_handle` | source (basic.py:3915-3921; Netron `python.js:2988-2992`), E4-equivalent as written by upstream; not checked on a pickle sample | none |

Evidence level of structural claims above: sources only (E1 on one sample); coding as fact needs E3 per SKILL §1.4.

## Open questions / next session
- Full-file check on `simple_example.txt` (and a v4 file from a current `lightgbm`): do the `tree_sizes` blocks tile exactly from `Tree=0` to `end of trees`? Does `Tree=<i>` count equal `len(tree_sizes)`?
- Confirm child encoding (negative = `~leaf`) and the `threshold` / categorical (`cat_boundaries`/`cat_threshold` bitset words, parsed as `uint32_t` per tree.cpp:867) semantics in `tree.h` (`Decision`, `CategoricalDecision`); deliberately not stated above because not read.
- Version history `v2` -> `v3` -> `v4` (what changed: tree_sizes, is_linear, `parser:`).
- DART/GOSS/RF: confirm they write the same `tree` signature and what differs (`average_output` for RF). Only gbdt.h defines `SubModelName`.
- Pickle samples: confirm class module names and `_handle` form (e.g. `joblib` files and `LGBMModel` state with `_Booster`).
- `feature_names` containing `=` (reader special-cases it, reader lines 443-447): confirm behaviour with spaces/`=` in names.
- Feature-importance block ordering/format details; `parser:` block content.
- Dataset `.bin` layout (AlignedWrite padding, metadata and feature-group serialisation): defer to a possible separate task.
- Release number to `version=` mapping and whether the R package writes the identical text (assumed, via shared C API; not read).

## Test vectors
Not covered in breadth pass. Fingerprint facts for `simple_example.txt`: size 60392, sha256 as above, `max_feature_idx=27`, 20 trees listed in `tree_sizes`, `Tree=0` at offset 1264, `num_leaves=31` for tree 0.

## Implementation (2026-12-22)

Code: `lazy/lightgbm`, `view/lightgbm.py`, `view/forest.py`; CLI `pparse lightgbm view`. Oracle: lightgbm 4.7.0
(`tests/labs/lightgbm/make_samples.py` -> `tests/data/lightgbm/`: regression, multiclass, categorical, linear).

Confirmed on those four samples (E3 unless noted):
- `tree_sizes` blocks tile exactly from `Tree=0`; `end of trees` follows the last block. Each block ends in two blank lines.
- Child encoding: negative = leaf `~child`; root is split 0; children have larger indices than their parent.
- Categorical split: `decision_type & 1`, `threshold` indexes `cat_boundaries` into 32-bit `cat_threshold` bitset words
  (categories equal the framework's `dump_model`). Default-left and missing type also match the framework.
- Linear trees add `is_linear=1`, `leaf_const`, `num_features`, `leaf_features`, `leaf_coeff` (kept as arrays; not evaluated).

Coverage 100 % (every byte is a parsed line). Tensor records are the per-tree arrays; the file holds text, so `nbytes` is
unknown. Graph view: one `DecisionTree` node per tree with a split/leaf `subgraph`.

Not done: the pickled `Booster` / sklearn-wrapper variant (text inside a pickle string); Dataset `.bin` (not a model).
The format has no end marker: a file cut after `end of parameters` reads as complete.
