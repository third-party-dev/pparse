# FORMAT: keras

Resolution: "keras" = files written by Keras `model.save()` / `model.save_weights()` (Keras 1/2/tf.keras,
Keras 3). Three on-disk artifacts, all built on two carriers (HDF5 and zip) plus JSON:
1. **Legacy HDF5 model/weights** `.h5` / `.hdf5` (JSON `model_config` stored as an HDF5 *attribute*, weights as datasets).
2. **Native `.keras`**: a zip with `config.json` + `metadata.json` + `model.weights.h5` (+ optional `assets/`).
3. **Weights-only `.weights.h5`** (same HDF5 layout as the member inside `.keras`); plus the sharded variant
   `<name>.weights.json` index + `<name>_NNNNN.weights.h5` shards (newer Keras 3).
TF SavedModel (`saved_model.pb`, `keras_metadata.pb`) belongs to the separate `tf` task TASK-63, not here.
Correction to the task text / `ident/extensions.py` (line 353): the extension list
`.h5 .hd5 .hdf5 .keras .json .cfg .model .pb .pth .weights .pkl .lite .tflite .ckpt .pb model.weights.npz` is copied
verbatim from Netron's registry line for its whole `keras.js` reader (`netron/source/view.js:7291`), which also probes
tfjs, Keras pickles and `keras_metadata.pb`. Only `.h5`, `.hdf5`, `.keras`, `.weights.h5` (and `.weights.json` shards)
are written by Keras itself (`saving_api.py:61,84,252,300`, `saving_lib.py:111,569,578`); `.hd5` and `model.weights.npz`
are not found in the Keras source read (Netron-only, see Open questions). The list also repeats `.pb`.
The comment on `extensions.py:354` is Netron's register tuple (extra: `.zip`, magic regex `^\x89HDF\r\n\x1A\n`).

Status: complete for the scope below   Updated: 2026-12-15
(complete = identification, tensors, graph (`config.json` / `model_config`), provenance and coverage are implemented and tested on generated Keras 3.16.0 files and on one real Keras 2.5.0 file; not covered: see Open questions)
Blocked: none (HDF5 container done: yannt-5bv.1; zip and JSON parsers exist)
Producer(s): Keras 1.x/2.x/tf.keras (legacy h5; sample says keras_version 2.5.0), Keras >= 2.12-era `saving_lib` (zip), Keras 3.x (master is 3.17.0.dev0, PyPI latest 3.16.0)        Extensions: .h5 .hdf5 .keras .weights.h5 (.weights.json)        Backlog: TASK-41   Beads: yannt-nzi

Priority note: Phase A: status=identified schema=none netron=yes samples=public blockers=container:HDF5 family=none(HDF5 hierarchical container; .keras = zip of JSON + HDF5 member) effort=M

## Sources
Access date for all web sources: 2026-12-04.

| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| Netron `source/keras.js` (local checkout, commit dd82f5d) | RE, validated against real files (reader) | Detection (`keras.js:10-61`), `.keras` members, legacy h5 attrs/groups (`:286-400`), weights-only h5 (`:141-170`), `model.weights.npz` (`:45-49`, `:171-195`), pickles (`:455-488`), `keras_metadata.pb` (`:489-508`), graph build (`:522-880`) | MIT. Netron has a reader: yes. |
| Netron `source/hdf5.js` | RE ("Experimental HDF5 reader", header cites the HDF5 format spec) | Signature (`:13`), superblock v0-3 (`:31-72`), only one filter (deflate, id 1; others throw `Unsupported filter`, `:1457-1459`); base address must be 0 (`:54-56`) | MIT. Shows what a minimal HDF5 reader needs for Keras files. |
| Netron `source/keras-metadata.json`, `keras-proto.js` | RE | Layer type metadata; `SavedMetadata` proto for `keras_metadata.pb` (SavedModel side, TASK-63) | MIT. |
| keras-team/keras `keras/src/saving/saving_lib.py` (https://raw.githubusercontent.com/keras-team/keras/master/keras/src/saving/saving_lib.py) | Official (reference writer/reader) | `.keras` layout: `config.json` / `metadata.json` / `model.weights.h5` / `assets` (`:44-48`), `metadata.json` keys (`:146-150`), zip write (`:187-241`), `vars` groups (`:1373-1411`), bfloat16 attr (`:1429,1444-1446`), shard JSON (`:1516-1519`, `:1622`), zip-bomb checks (`:412-465`) | Apache-2.0. Read via raw curl, line numbers valid for master of 2026-12-04. |
| keras-team/keras `keras/src/legacy/saving/legacy_h5_format.py` | Official | Legacy h5 layout: root attrs from `model_metadata`, group `model_weights`, `optimizer_weights`, `layer_names`/`weight_names`/`backend`/`keras_version`, 64512-byte attr limit with chunked attr names `name0,name1..` (`:26,47-71,214-249,258-332,348-359`) | Apache-2.0. |
| keras-team/keras `keras/src/saving/saving_api.py` | Official | Extension dispatch (`:61,84,170-232`), `.weights.h5`/`.weights.json` rules (`:252-258`), directory form (`config.json` in dir, `:173-175`), Orbax checkpoint loader (`:377`), "Keras 3 only supports V3 `.keras`" message (`:231`) | Apache-2.0. |
| keras-team/tf-keras `tf_keras/saving/saving_lib.py` | Official (Keras 2 line) | Same member names `config.json`, `metadata.json`, `model.weights` (`:48-51`), zip write (`:162`) | Apache-2.0. |
| https://keras.io/guides/serialization_and_saving/ | Official docs | `.keras` = zip of `config.json`, `model.weights.h5`, `metadata.json`; `.weights.h5` naming | Docs; no byte-level details. |
| HDF5 File Format Specification v3.0 https://support.hdfgroup.org/documentation/hdf5/latest/_f_m_t3.html | Official | 8-byte signature `\x89HDF\r\n\x1A\n`; superblock searched at 0, 512, 1024, 2048...; superblock versions 0-3; EOF address (versions 0+) | Page only partly read (first 100k chars). HDF Group BSD-style license for spec text; facts only. |
| https://huggingface.co/osanseviero/keras-conv-mnist (file `tf_model.h5`) | Sample | Legacy h5 fingerprint | apache-2.0 per model card. |

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| Legacy HDF5 (`.h5`/`.hdf5`) | Keras 1/2, tf.keras; sample: keras_version "2.5.0", backend "tensorflow" | Root attrs `model_config`, `training_config`, `keras_version`, `backend`; groups `model_weights`, `optimizer_weights` (`legacy_h5_format.py:47-71`). Missing `keras_version` is treated as "1" (`:353`) | HF `tf_model.h5` |
| Weights-only legacy h5 (`save_weights` to `.h5`) | Keras 1/2 | No `model_weights` wrapper: `layer_names` attr and layer groups sit at the root (Netron handles both, `keras.js:326-380`); handled by the view, no real file seen (Keras 3 `save_weights("x.h5")` writes the Keras 3 store instead) | none |
| Native `.keras` zip | Keras 3.x (`saving_lib.py`; sample: 3.16.0), and a same-named layout in tf-keras (`tf_keras/saving/saving_lib.py:48-51`); the Keras 2.x release that introduced it is not confirmed | `metadata.json` holds `keras_version`, `date_saved` (`saving_lib.py:146-150`) | `seq.keras`, `func.keras`, `bf16.keras`, `int8.keras` |
| Keras 3 variable store naming | Older Keras 3 used top-level `_layer_checkpoint_dependencies` instead of `layers` (reader maps it, `saving_lib.py:1384-1385`; Netron `keras.js:147`) | rename only | none |
| Sharded weights `.weights.json` + `*_NNNNN.weights.h5` | Keras 3.16.0 writes it (earlier version not determined) | JSON `{"metadata": {"total_size": N}, "weight_map": {path: shard file(s)}}` (`saving_lib.py:1516-1519,1567-1573`) | `shard.weights.json` + shard |
| Keras directory (`zipped=False`) / Orbax checkpoint | Keras 3 | Not a single file; same members unzipped (`saving_lib.py:111-119`, `saving_api.py:173-175,377`) | none |

## Samples
Generated with `tests/labs/keras/gen.py` (Keras 3.16.0, jax CPU backend in a scratch venv; no GPU wheels; public-domain content, random-seeded 2-layer models). Committed in `tests/data/keras/` with `oracle.json` (what h5py 3.16.0 reads: path, dtype, shape, sha256 per dataset). sha256 prefix, size:

| File | sha256 | Size | What it covers |
| --- | --- | --- | --- |
| `seq.keras` | 5e7c0fa6ff15 | 21,524 | Sequential (InputLayer, Dense, Dense), Adam optimizer vars; zip members all Stored (method 0) |
| `func.keras` | 67207dba90bb | 36,466 | Functional: two inputs, Conv2D, BatchNormalization, Flatten, nested Sequential, Concatenate, Dense |
| `bf16.keras` | bf6dcdb4e4f0 | 11,520 | `dtype="bfloat16"` Dense: datasets are HDF5 opaque size 2 with attribute `dtype="bfloat16"` |
| `int8.keras` | 3fc3caf16188 | 12,152 | `quantize("int8")` Dense: int8 kernel + two F32 scale/bias-like variables |
| `seq-legacy.h5`, `func-legacy.h5` | 8eeaa2566e84, 06979f70c311 | 23,216 / 30,208 | `model.save("x.h5")` from Keras 3: root attrs `model_config`, `training_config`, `keras_version`, `backend`; groups `model_weights`, `optimizer_weights` |
| `seq.weights.h5`, `func.weights.h5` | a1e42f2e31b6, 65b517acb32b | 19,896 / 30,752 | `save_weights`: Keras 3 store (`layers/<snake_case_class>[_n]/vars/<i>`, `optimizer/vars`, `vars`) |
| `shard.weights.json` + `shard_00000.weights.h5` | a65239316eaf, 03112963b766 | 243 / 14,512 | `save_weights(..., max_shard_size=3e-7)` (GB) |
| `tests/labs/keras/samples/keras25-conv-mnist.h5` (not in git) | 331f95518683 | 454,472 | Real Keras 2.5.0 / tensorflow `tf_model.h5` from huggingface.co/osanseviero/keras-conv-mnist (apache-2.0). Full sha256 `331f95518683132a476d6f75d245b7d61a31de50d3654b1b21fa8b75f105c4be` equals the HF LFS oid |

All HDF5 files written by h5py defaults: superblock v0, v1 object headers, symbol-table groups, contiguous uncompressed datasets (E4, bytes). No sample has chunked or filtered datasets: `saving_lib.py` and `legacy_h5_format.py` pass no `compression`/`chunks`.

## Schema and family
- Schema: none for the container fields; HDF5 is covered by the official HDF Group format spec (prose, not machine schema). `config.json` / `model_config` is a recursive `{class_name, config, [name], [inbound_nodes]}` JSON convention with no JSON Schema; Netron's `keras-metadata.json` (MIT) lists layer types/attributes and could seed a layer table (shippable as facts, not copied). No shippable `.proto`/`.fbs`.
- Netron reader: yes (`source/keras.js`, `source/hdf5.js`).
- Family (§4 catalog): no row fits fully, so `none(HDF5 hierarchical container; .keras = zip of JSON + HDF5 member)`. Nearest templates: `lazy/zip` + `lazy/json` for `.keras` (children: `config.json`, `metadata.json`, `model.weights.h5`, `assets/*`), and `lazy/gguf` only as a "tensor table + data" analogy for the HDF5 side. A new `lazy/hdf5` is needed (TASK-18.1); Keras then adds a view/claim on top (names, shapes, dtypes from HDF5 datasets; graph from JSON).

## Identification
- Magic / signature: HDF5 `89 48 44 46 0D 0A 1A 0A` at offset 0 (`hdf5.js:13`; spec: may also appear at 512, 1024, 2048... after a user block). Checked on the sample (E4, see Inferences). `.keras`: zip magic `PK\x03\x04`, then members named exactly `metadata.json`, `config.json`, `model.weights.h5` (`saving_lib.py:188-203`); Keras itself decides by `.keras` extension + `zipfile.is_zipfile` (`saving_api.py:170`).
- Cheap structural checks (<=4 KiB head, optional tail), HDF5 superblock v0 as seen on the sample: byte 8 = superblock version, size-of-offsets/lengths at 0x0D/0x0E (both 8), group leaf K at 0x10 (4), internal K at 0x12 (16), base address at 0x18 (0), EOF address at 0x28 must equal the file size (sample: 0x6EF48 = 454472 = Content-Length). Keras discriminators inside the first 4 KiB of a legacy file: attribute names `model_weights`, `optimizer_weights`, `keras_version`, `backend`, `model_config`, `training_config` and a JSON string starting `{"class_name":` (found at offsets 720-2136 of the sample). For `.weights.h5` / the zip member: groups `layers`/`_layer_checkpoint_dependencies`/`optimizer`/`vars` rather than attributes; `.keras` zip needs the central directory in the last 64 KiB (zip parser exists).
- Distinguish from: other HDF5 users (pparse must not claim all HDF5 as Keras). Netron's own rule: HDF5 file whose root `CLASS` attribute is not `hickle` (`keras.js:13-14`), name `parameter.h5` goes to a different reader, `*.weights.h5` goes to the weights reader (`:15-21`). Other HDF5 model files: Caffe snapshots (TASK-18.1 note), MATLAB v7.3 `.mat`, NetCDF4, Hickle. Other zips: PyTorch zip (`data.pkl`), `.nemo`, `.npz`. `.json` configs: tfjs `model.json`, MXNet symbol JSON (`keras.js:25-27` excludes MXNet-like JSON).
- Probe design (implemented, `lazy/keras/__init__.py`, `supersedes` zip, hdf5, json): all `Rank.STRUCTURE`.
  - zip: member names (central directory, else local headers) include `config.json`, `metadata.json` and `model.weights.h5` (E4). A zip too short to name its members and suffix `.keras`: `MAGIC`.
  - HDF5 legacy: signature at 0 and, in the first 64 KiB, `keras_version` together with `model_weights` or `layer_names` (E3: 5 of 5 legacy files; found at offsets 720-1880).
  - HDF5 Keras 3 weights: signature at 0 and both `vars\0` and `layers\0` (root group names in the local heap, offsets 720-736 in every weights file) (E2).
  - Shard index: name ends `.weights.json` and the head holds `"weight_map"` and `"metadata"` (E3).
  - Known false-positive surface: any HDF5 file with root names `vars` and `layers`, or `keras_version` plus `layer_names` (the hdf5 fixtures `earliest*.h5`, `latest.h5`, `v110.h5` copy a Keras weights file on purpose and are claimed). The extension is not used for HDF5.

## File map
`.keras` (`seq.keras`, 21,524 bytes; E4: the zip parser tiles it; member data starts after each 30-byte local header + name):

| Offset | Length | Name | Type | Evidence | Parsed? |
| --- | --- | --- | --- | --- | --- |
| 0 | 43 | local header `metadata.json` | zip | E4 | yes |
| 43 | 64 | `metadata.json` | JSON, stored | E4 | view |
| 107 | 41 | local header `config.json` | zip | E4 | yes |
| 148 | 2722 | `config.json` | JSON, stored | E4 | view |
| 2870 | 46 | local header `model.weights.h5` | zip | E4 | yes |
| 2916 | 18408 | `model.weights.h5` | HDF5 (child extraction, superblock v0) | E4 | hdf5 parser: 18,320 located + 88 unknown |
| 21324 | 200 | central directory + end record | zip | E4 | yes |

Offsets inside the HDF5 member are absolute in the zip data (the child extraction shares its parent's `Data`). Gaps inside any HDF5 file are reported as `opaque` regions named `unknown` (free space; zero filled in the samples); coverage per sample is in Test vectors. `assets/` members, when present, are `opaque` (not read). Legacy `.h5` and `.weights.h5` are plain HDF5 files; their map is the HDF5 one (FORMAT-hdf5.md).

## Structures
Facts stated by sources, unconfirmed unless noted.
- `.keras` zip (writer `saving_lib.py:187-241`): members `metadata.json` (JSON, keys `keras_version`, `date_saved` formatted `%Y-%m-%d@%H:%M:%S`), `config.json` (serialized model dict), `model.weights.h5`, optional `assets/...`. Members are written with `ZipFile(fileobj, "w")` with no compression argument (so presumably stored, i.e. the HDF5 bytes are contiguous in the zip: unconfirmed); the reader guards against bombs, implying deflated members are possible (`saving_lib.py:412-465`). Zip64 may apply to large weights (zip64 already supported by pparse).
- `model.weights.h5` / `.weights.h5` (Keras 3): HDF5 file; for each saveable a group `<path>/vars` whose datasets are the variables (`saving_lib.py:1408-1411`); nested paths mirror the object tree (e.g. `layers/<snake_case_class_name[_n]>/vars`, `layers/.../layers/...` for nested models; Netron `keras.js:141-169`). Dataset names under `vars` are the variable keys (index-like; unconfirmed). bfloat16 variables are datasets with attribute `dtype="bfloat16"` (`saving_lib.py:1429,1444-1446`); the raw HDF5 datatype used for them is not stated (open question). Layers correspond to `config.json` layers by order and snake_case class name (`keras.js:121-138`), not by an explicit name field.
- Legacy `.h5` (`legacy_h5_format.py`): root attrs from `saving_utils.model_metadata` (`model_config`, `training_config`, `keras_version`, `backend` as JSON/UTF-8 bytes); group `model_weights` with attrs `layer_names`, `backend`, `keras_version`; per layer group attr `weight_names` and datasets at those names (a name may contain `/` and create subgroups); optional group `optimizer_weights` with `weight_names`. An attribute larger than 64512 bytes is split into `name0, name1, ...` chunks (`:26,295-332`; Netron `keras.js:305-320` joins them). Some Keras forks nest everything under `model/kerasmodel` (`keras.js:288-294`).
- Sharded: `<name>.weights.json` = JSON with `metadata.total_size` and `weight_map` (variable path -> shard filename or list), shards `<base>_NNNNN.weights.h5` in the same directory (`saving_lib.py:1516-1519,1567-1573,1622`).
- `model.weights.npz` (Netron only): zip of `.npy` entries named `__root__`, `layers/...`, `_layer_checkpoint_dependencies/...` (`keras.js:46-49`); origin in Keras source not found in this pass.

## Tensors
- Metadata (name, shape, dtype) lives in HDF5 object headers (dataspace + datatype messages), names in group/attribute strings (`weight_names`) or group paths. Data lives in the same HDF5 file: contiguous (`hdf5.js:220`) or chunked layout (v1 B-tree "Raw data chunk nodes", `hdf5.js:1681-1694`), optionally filtered; Keras's `saving_lib.py` has no `compression`/`chunks` arguments (grep, no hits), so Keras-written files are expected to be uncompressed contiguous datasets (unconfirmed; legacy h5 files saved by h5py defaults likewise). Netron supports only deflate (`hdf5.js:1457`).
- Offsets are absolute HDF5 addresses (base address 0 in practice; Netron rejects non-zero, `hdf5.js:54-56`). For `.keras`, they are relative to the start of the zip member's data (a stored member is a clean child window).
- dtype mapping (decision-2): HDF5 datatype classes -> F32/F16/F64/I8/I16/I32/I64/U8/BOOL come from the HDF5 datatype message (Netron `hdf5.js:~1000-1230` maps float/int classes); BF16 = dataset with attr `dtype=="bfloat16"`; string/variable-length data (vocabularies in assets or `object` arrays) exist (global heap use, `hdf5.js:23`). Quantized (int8/int4/float8) Keras 3 variables: not covered in this pass.
- Layer weights are not self-describing as "kernel"/"bias" in Keras 3; legacy names come from `weight_names`.
- Measured (E3, h5py oracle sha256 on 9 generated files + the real 2.5.0 file, every tensor):
  - Keras 3 store: every group named `vars` holds datasets `0`, `1`, ... (the variable order of the layer); the group's attribute `name` is the layer name (10 of 10 groups in `func.weights.h5`, 4 of 4 in `seq.weights.h5`). The path of the group is `layers/<snake_case_class_name>[_n]/vars`, nested models add `layers/<model>/layers/...`; `optimizer/vars` has the optimizer variables (`name` = `adam`) and the root `vars` the model's own. pparse names a tensor `<layer name>/<index>`.
  - Legacy: `layer_names` (root of `model_weights`) lists layers in order; each layer group has `weight_names`, a path relative to the layer group (`seq/d1/kernel`; Keras 2 adds `:0`) to a dataset. `optimizer_weights/weight_names` likewise. Values are fixed-length string arrays. Keras 3 writes an extra empty group `top_level_model_weights`.
  - dtypes: HDF5 float/fixed classes map to the registry names (`F32`, `I32`, `I64`, `I8`); bfloat16 = opaque size 2 plus attribute `dtype="bfloat16"` (E3, `bf16.keras`: 2 of 2 datasets) -> `BF16`; the view converts it to float32 by a 16-bit shift. int8 quantization stores the kernel as `I8` and adds F32 variables (`q/1`, `q/2`) whose roles are not named by the file.
  - Data are contiguous; a tensor's bytes are `[offset, offset+nbytes)` of the HDF5 data (inside the zip for `.keras`); `nbytes == elements x dtype size` in every tensor of the test files.
  - Roles: `optimizer` for `optimizer/vars` and `optimizer_weights`, `metric` for a root `metrics` group (not seen), else `weight`.

## Graph
- Graph lives in JSON: `config.json` (zip) or the `model_config` attribute (legacy h5). Shape: `{class_name: "Sequential"|"Functional"|"Model"|<subclass>, config: {name, layers: [...], input_layers, output_layers}}`; each layer `{class_name, config, name, inbound_nodes}`. Netron reads edges via `inbound_nodes` and Keras 3 `__keras_tensor__`/`keras_history` entries (`keras.js:726-729`) and builds a nested sub-graph for any layer that itself has `config.layers` (`keras.js:933`).
- Subgraphs: nested models/Sequential-in-Functional are layers with their own layer list (so graph nesting by recursion). Control flow: none at graph level (RNN/loops are layer internals); subclassed models give an empty/opaque config (`class_name` only, weights still present).
- Op type: layer `class_name` string (Netron `keras-metadata.json` for attributes); no numeric op ids.
- Weights attach to graph nodes by layer name: the legacy `layer_names` entry, or the `name` attribute of the `vars` group (Keras 3). Measured: this joins every weight of the 5 generated models and the real 2.5.0 file without using the snake_case path or order. Friction for the Graph view: nodes and weights are joined by names, not references.
- Measured config layouts (E3, 4 generated + 1 real):
  - Keras 3 (`config.json`, and `model_config` of a Keras 3 `.h5`): top `{module, class_name, config, registered_name, build_config, compile_config}`; `config` = `{name, trainable, [dtype], layers, [input_layers, output_layers]}`. Each Functional layer has `inbound_nodes`: a list of calls `{"args": [...], "kwargs": {...}}`, tensors are `{"class_name": "__keras_tensor__", "config": {"shape", "dtype", "keras_history": [layer name, call index, output index]}}`; an `Add`/`Concatenate` argument is a nested list of them. `input_layers` / `output_layers` are lists of `[name, 0, 0]` (a single output is one bare triple).
  - Keras 2.5.0 Sequential: no `inbound_nodes`, layers in order, first layer `InputLayer`: a chain. Keras 2 Functional `inbound_nodes` = list of calls, each a list of `[name, call, output, kwargs]`: this is read from the Keras source and a synthetic test only (no real Keras 2 functional file was available).
  - Sequential without `inbound_nodes` (Keras 3 too) is a chain over the layer list; a layer that carries its own `config.layers` is a subgraph (`inner` in `func.keras`).
  - Interim graph shape (`pparse-graph` is a proposal): `view.keras.Keras.graph()` -> `{name, nodes[{index, op, name, inputs, attributes, tensors, subgraph}], edges[{source, target, position, output, call, source_call}], inputs, outputs}`; an edge whose producer is not a layer has `source = -1`. `check_graph()` verifies every endpoint (5 of 5 models clean).

## Provenance metadata
Implemented as `Keras.metadata()`: `layout`, `keras_version`, `backend` (legacy), `date_saved` (`.keras`), `training_config` (parsed JSON), model `class_name` and `name`, `compile_config`. Measured: `metadata.json` of `seq.keras` = `{"keras_version": "3.16.0", "date_saved": "2026-12-15@22:17:59"}`; the Keras 3 `.weights.h5` root has no attributes, so its provenance is empty.
`keras_version`, `backend` (e.g. `tensorflow`; sample: "2.5.0", "tensorflow") as root attrs (legacy, sample offsets 840-2104) or in `metadata.json` (`keras_version`, `date_saved`) for `.keras`; `training_config` (optimizer/loss JSON). Layer config names and dtype policy strings in the JSON.

## Companion files and dependencies
- Container dependency: HDF5 parser (`lazy/hdf5`, yannt-5bv.1, done). Zip: `lazy/zip`. JSON: `lazy/json`. `lazy/keras` composes them (no new container task needed).
- Companions: `.weights.json` references shard `.weights.h5` files in the same directory; `.keras` has everything inside one zip (plus `assets/` members); weights-only `.h5` may be paired with a separate JSON architecture file (Keras `to_json`; Netron `keras.config.json`, `keras.js:28-30`); `config.json`+`model.weights.h5` directory form.
- Neighbours handled elsewhere: SavedModel (`saved_model.pb`, `keras_metadata.pb`, `variables/`) = TASK-63; TF.js layers model (`model.json` + `group1-shard1of1.bin`, Netron `tfjs.Container`, `keras.js:1339+`) and Keras pickle (`keras.js:455`) are not Keras-written files of today; not planned here.

## Schemas
none shipped. (Candidate: derive a layer-name table from Netron `keras-metadata.json` facts.)

## Inferences
- I1. The sample `tf_model.h5` is an HDF5 file with superblock version 0 and 8-byte offsets/lengths; evidence E3: signature at 0; bytes 0x08-0x0F `00 00 00 00 00 08 08 00`; EOF address field at 0x28 = 0x6EF48 = 454472 equals the file size from the server's `content-length` (redundancy, not a spec read); `TREE` signature at the address 0x88 and `HEAP` at 0x2A8 given by the root symbol-table entry (0x38 onward). Counter-evidence: none seen.
- I2. It is a legacy Keras (tf.keras 2.5.0) model file; evidence E1-E3: attribute names `model_weights`, `optimizer_weights`, `keras_version`, `backend`, `model_config`, `training_config` in the head (offsets 720-1072), value strings "2.5.0", "tensorflow" (offsets 2080, 2104) and a JSON `{"class_name": "Sequential", ...}` at 2136 (E1: plausible text; the attribute-to-value binding is not parsed). Matches `legacy_h5_format.py:47-71`.
- I3. Tail 4 KiB of the sample is raw little-endian float data with no footer (E1: no ASCII strings, float-like byte pattern); consistent with weights stored at the end and no HDF5 trailer (HDF5 has none).
- I4. Sample `tf_model.h5` is byte-identical to the HF object (full sha256 = LFS oid, E3) and parses completely: 19 datasets, shapes and sha256 equal h5py's (E3), `model_config` is a Keras 2 Sequential chain of 8 layers, coverage 99.4% (451,872 of 454,472; the rest is 2,600 bytes of HDF5 free space).
- I5. `.keras` members are ZIP_STORED in Keras 3.16.0 (E3: 4 of 4 files, `compress_type == 0`), so the HDF5 member is a contiguous slice of the zip; the parser also handles a deflated member through the zip child extraction (tested with a re-zipped copy, tensors identical).
- I6. `vars` group `name` attribute = layer name (E3, 14 of 14 groups with weights). Counter-evidence: none; an `InputLayer` group exists (`input_layer/vars`) and holds no datasets.
- I7. Sharding: `save_weights("x.weights.json", max_shard_size=...)` writes `x.weights.json` (`{"metadata": {"total_size": 184.0}, "weight_map": {"/layers/dense/vars": ["shard_00000.weights.h5"], ...}}`) and `x_00000.weights.h5`... here named `shard_00000.weights.h5` after the stem (E3). The map keys are `vars` group paths with a leading slash, values are lists; every key resolves in the shard (2 of 2). `max_shard_size` is in GB and must exceed the largest single variable group (first try: error "exceeds the maximum shard size").
- I8. The first `.keras` / HDF5 bytes identify Keras only through names (E2-E3, see Identification); there is no Keras magic or version field in an HDF5 weights file.

## Open questions / next session
Done in this session (2026-12-15): items 1 (samples generated, `.keras` members Stored, datasets contiguous/uncompressed), 3 (ext list trimmed in `ident/extensions.py`: `.h5 .hdf5 .keras .weights.h5 .weights.json`; `.hd5` and `model.weights.npz` not found in the Keras source, dropped), 4 (HDF5 pieces needed: superblock v0, v1 headers, symbol tables, contiguous data, string-array attributes, opaque types; all exist), 5 (claim by member names; weights joined by layer name), 6 (HDF5 gaps are `opaque`; they are 0-13% of a file).
Still open:
1. Keras 2 Functional / shared-layer `inbound_nodes` (list form) is only tested with a synthetic config; get a real Keras 2.x functional `.h5` (nothing generated: TensorFlow not installed).
2. Which release first wrote `.keras` and sharding is still not determined; the zip layout of Keras 2.12-2.15 (`tf_keras`) was not generated.
3. Not generated or tested: chunked/compressed datasets written by non-Keras tools into Keras-looking files (the HDF5 parser handles deflate/shuffle/fletcher32; Keras's own writers do not use them), Keras 3 float8/int4 variables (`dtype` attribute values other than `bfloat16` are returned as an `OPAQUEn` type), `assets/` members, Orbax checkpoints, the `model.weights.npz` and tfjs/pickle forms Netron reads.
4. Roles of the extra int8 variables (`q/1`, `q/2`) are not named by the file; the layer's class (`config.json`) would say (not used).
5. `Layer name == vars name` can collide for a layer reused under a name that two groups share; paths are always kept as `KerasTensor.path`.
6. SavedModel (`saved_model.pb`, `keras_metadata.pb`) remains TASK-63.

## Test vectors
Tensors counts / graph nodes / coverage (parsed incl. zip structure; unknown = HDF5 bytes no structure covers):

| File | Tensors (weight + optimizer) | Graph nodes | Coverage |
| --- | --- | --- | --- |
| `seq.keras` | 4 + 10 | 3 (chain) | 99.6% (88 unknown of 21,524) |
| `func.keras` | 10 + 0 | 8 (+1 subgraph of 2) | 100.0% (8 unknown of 36,466) |
| `bf16.keras` | 2 (BF16) | 2 | 100% |
| `int8.keras` | 3 (I8, F32, F32) | 2 | 100% |
| `seq-legacy.h5` | 4 + 10 | 3 | 92.5% (1,752 unknown of 23,216) |
| `func-legacy.h5` | 10 | 8 | 94.4% |
| `seq.weights.h5` / `func.weights.h5` | 14 / 10 | none (weights only) | 92.1% / 94.8% |
| `shard.weights.json` + shard | 4 | none | index 100%, shard 87.2% |
| `keras25-conv-mnist.h5` (real) | 6 + 13 | 8 (chain) | 99.4% (2,600 unknown of 454,472) |

Tests: `tests/unit/test_keras_parser.py` (64 tests: probe, oracle hashes, dtypes, graph, shards, truncation, hostile input, audit, XML round trip at 3 fidelities, CLI), plus Keras cases in `test_load_order.py`, `test_xml_parsers.py`, `test_registry_options.py`, `test_consistency.py`. The full suite was not run.
