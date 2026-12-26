# FORMAT: transformers

Status: tensors   Updated: 2026-12-22
(identified = identification of the JSON artifacts and of the shard index confirmed on public samples' first/last 4 KiB plus two local `config.json` files; everything else from sources only)
Blocked: none for the JSON artifacts; weights live in companion files owned by other tasks (safetensors TASK-79, pytorch TASK-80); `tokenizer.model` is sentencepiece (TASK-60). `tf_model.h5` needs pparse-cont: HDF5 (TASK-18.1); `flax_model.msgpack` needs pparse-cont: msgpack (TASK-18.4, see FORMAT-flax.md)
Producer(s): Hugging Face `transformers` (`PreTrainedModel.save_pretrained`, `PretrainedConfig.save_pretrained`, tokenizer/processor `save_pretrained`; v4.18 to v4.57 read, v5 `main` = `5.27.0.dev0` checked), `huggingface_hub` (`split_torch_state_dict_into_shards`), `tokenizers` (writes `tokenizer.json`)        Extensions: `.json` (only; ident registers nothing else)        Backlog: TASK-66

Resolution: "Transformers (Hugging Face)" is a Python library, not a file format.
**There is no `.transformers` file and no single container.** The artifacts are a
convention of file names in a directory (a "model repo" on the Hub or a
`save_pretrained` output directory), tied together by name and by one JSON index:

1. **Plain JSON files** that describe the model and its preprocessing, the only
   part that is "transformers-specific" and the only reason `.json` is registered:
   `config.json` (architecture hyper-parameters), `generation_config.json`,
   `tokenizer_config.json`, `tokenizer.json` (HF `tokenizers` serialization),
   `special_tokens_map.json`, `added_tokens.json`, `vocab.json`,
   `preprocessor_config.json`, `processor_config.json`, `chat_template.jinja` (text).
2. **Weight shard index JSON** (`model.safetensors.index.json`,
   `pytorch_model.bin.index.json`, legacy `tf_model.h5.index.json`,
   `flax_model.msgpack.index.json`): `{"metadata": {...}, "weight_map": {tensor name: shard file}}`.
   This is the file by which weight artifacts "find each other".
3. **Weight files** in other formats, each with its own task/doc:
   `model.safetensors` and `model-NNNNN-of-NNNNN.safetensors` (TASK-79),
   `pytorch_model.bin` and shards (zip of pickles, TASK-80), `tf_model.h5`
   (HDF5, TASK-18.1), `flax_model.msgpack` ([FORMAT-flax.md](FORMAT-flax.md)).
4. Other resources named in the repo, owned elsewhere: `tokenizer.model` and
   other `*.model` (sentencepiece, TASK-60), `merges.txt` (plain text BPE merges,
   one pair per line, not read here), ONNX/TFLite/GGUF exports placed in the same repo.

`ident/extensions.py:805-816` says "Serialization format: PyTorch (.bin),
TensorFlow (.ckpt), or SafeTensors (.safetensors)" and lists `exts: ['.json']`.
Both halves are partly off: the `.json` is right for what Netron's `transformers`
reader opens, but the weight formats listed are not "transformers" formats, and the
TensorFlow weights are `tf_model.h5` (HDF5, `TF2_WEIGHTS_NAME`) or `model.ckpt*`
(TF1 checkpoint), not a `.ckpt` single file (`utils/__init__.py:290-292`). `.msgpack`
(Flax) is missing from the note. Also, the weight shard index JSON is claimed by
`.json` in two places: Netron registers `.safetensors.index.json` under the
safetensors reader (`view.js:7292`) while `transformers` registers every `.json`
(`view.js:7347`).

What this task should therefore deliver (suggestion, to be decided in Phase D): a
**scanner `Claim` for a model directory** plus a small family of JSON "kind"
recognisers (config / generation_config / tokenizer / preprocessor), not a binary parser.
The JSON parser (`lazy/json`) already parses them; the missing piece is identification and
the cross-file linking.

## Sources
| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| Netron `source/transformers.js` (190 lines, local checkout dd82f5d, 2026-12-04) | RE-with-evidence (third-party reader) | JSON-kind detection l.12-43; sibling files fetched by fixed name l.63-68 (`config.json`, `tokenizer.json`, `tokenizer_config.json`, `vocab.json`, `generation_config.json`, `preprocessor_config.json`); detection priority l.73-83; format name `Transformers` l.96. It does not open any weight file | MIT. Registered for `.json` at `source/view.js:7347` |
| Netron `source/safetensors.js` l.12-39 | RE | `weight_map` index: every value must be a string ending `.safetensors` (l.14-17); shards fetched by name from the index's directory, only tensors listed in `weight_map` kept (l.30-45); registered for `.safetensors`, `.safetensors.index.json`, `safetensors-index.json` at `view.js:7292` | MIT |
| https://raw.githubusercontent.com/huggingface/transformers/v4.57.0/src/transformers/utils/__init__.py:288-303 (accessed 2026-12-04) | official | file-name constants: `pytorch_model.bin`, `pytorch_model.bin.index.json`, `tf_model.h5`, `tf_model.h5.index.json`, `model.ckpt`, `flax_model.msgpack`, `flax_model.msgpack.index.json`, `model.safetensors`, `model.safetensors.index.json`, `config.json`, `preprocessor_config.json`, `processor_config.json`, `generation_config.json`, `modelcard.json` | license unconfirmed for `transformers` (GitHub API returned no SPDX id; LICENSE not fetched; the `huggingface_hub` file header read in this pass says Apache-2.0). Facts only recorded here. Other `transformers` rows marked Apache-2.0 below are the same unconfirmed assumption |
| https://raw.githubusercontent.com/huggingface/transformers/main/src/transformers/utils/__init__.py:290-300 (2026-12-04, `main` = `__version__ = "5.27.0.dev0"`, `__init__.py:21`) | official | v5 keeps only `pytorch_model.bin`(+index), `model.safetensors`(+index), `config.json`, `generation_config.json`: the TF (`tf_model.h5`, `model.ckpt`) and Flax constants are gone | transformers dropped TF/Flax in v5 (reason not checked) |
| https://raw.githubusercontent.com/huggingface/transformers/v4.57.0/src/transformers/modeling_utils.py (2026-12-04) | official | `save_pretrained`: file names `_add_variant` l.886-890, shard filename pattern l.4101-4102 (`weights_name.replace(".bin", "{suffix}.bin").replace(".safetensors", "{suffix}.safetensors")`), index dict `{"metadata": {"total_parameters", **split.metadata}, "weight_map"}` l.4107-4112, index written with `json.dumps(index, indent=2, sort_keys=True) + "\n"` l.4187-4193, default `max_shard_size="5GB"` l.3782; `load_sharded_checkpoint` l.376-419 (index names, `weight_map` values read as the shard list, prefers safetensors index when both present); `_get_resolved_checkpoint_files` l.893-1100 (resolution order: explicit file, TF/Flax only if `from_tf`/`from_flax`, then `model.safetensors`, then `model.safetensors.index.json`, then `pytorch_model.bin`, then its index) | Apache-2.0 |
| https://raw.githubusercontent.com/huggingface/transformers/main/src/transformers/modeling_utils.py (2026-12-04) | official | v5: `max_shard_size` default `"50GB"` (l.3327); index still `{"metadata": {"total_parameters", **split.metadata}, "weight_map": weight_map}` (l.3635-3636); `weight_map` may differ from the raw split because of "revert weight conversions" (l.3577-3583) | Apache-2.0 |
| https://raw.githubusercontent.com/huggingface/huggingface_hub/main/src/huggingface_hub/serialization/_base.py:27,154-176 (2026-12-04) | official | `MAX_SHARD_SIZE = "5GB"`; unsharded filename = `filename_pattern.format(suffix="")`; shards `suffix=f"-{idx + 1:05d}-of-{nb_shards:05d}"`; `metadata={"total_size": total_size}` | Apache-2.0 |
| https://raw.githubusercontent.com/huggingface/transformers/v4.57.0/src/transformers/utils/hub.py:1032-1099 | official | `get_checkpoint_shard_files`: `shard_filenames = sorted(set(index["weight_map"].values()))` (l.1072), `sharded_metadata = index["metadata"]` (l.1073); shards are joined to the index's folder (l.1079) | Apache-2.0 |
| https://raw.githubusercontent.com/huggingface/transformers/v4.57.0/src/transformers/configuration_utils.py (accessed 2026-12-04) | official | config serialization: `to_dict` adds `model_type` and `transformers_version` l.938-970; `to_diff_dict` l.878-936 (only non-default values, `transformers_version` always kept l.912, `_name_or_path` removed in diff l.922); `json.dumps(..., indent=2, sort_keys=True) + "\n"` l.988; `dtype` stored as bare string such as `float32` (`dict_dtype_to_str` l.1052-1067); `torch_dtype` is the deprecated alias of `dtype` (l.264-268, 429-436) | Apache-2.0 |
| https://raw.githubusercontent.com/huggingface/transformers/v4.57.0/src/transformers/tokenization_utils_base.py:152-157 and `utils/hub.py:74-76` | official | tokenizer file names: `special_tokens_map.json`, `added_tokens.json`, `tokenizer_config.json`, `tokenizer.json`; chat template `chat_template.jinja`, dir `additional_chat_templates`, legacy `chat_template.json` | Apache-2.0 |
| https://huggingface.co/docs/transformers/main/en/big_models (fetch summary, 2026-12-04) | official docs | sharded layout: `model.safetensors.index.json` with keys `metadata` and `weight_map`; shards `model-NNNNN-of-NNNNN.safetensors`; says `save_pretrained` auto-shards from v4.18.0; page does not say where shards are located (inferred: same directory) | summary only |
| Local samples (see Samples) | primary evidence | actual files: two `config.json`, naming of a whisper-large-v3 variant set in `collector.sh` | - |

Netron limits: `transformers.js` detects JSON *kinds* only, by key presence. It never reads `model.safetensors*` or `.bin`; those are separate Netron readers. `safetensors.js:14-17` only accepts a `weight_map` whose values all end in `.safetensors`, so `pytorch_model.bin.index.json` is not opened by Netron at all.

## Versions
No file-format version exists; the only version signals are inside the JSON.

| Signal | Where | Meaning | Source |
| --- | --- | --- | --- |
| `transformers_version` | `config.json`, `generation_config.json` | version of the library that wrote the file (string); absent from the local gpt2 `config.json` (older/hand-copied) | `configuration_utils.py:331,962`; local samples |
| `torch_dtype` (older) vs `dtype` (v4.57+) | `config.json` | same field, renamed; v5 reads both | `configuration_utils.py:264-268`; whisper `config.json` has `torch_dtype: "float16"` |
| `metadata.total_size` (bytes of tensors) | weight index | sum of tensor bytes (assumed, not checked) | `huggingface_hub .../_base.py:93,122,136,160,176` |
| `metadata.total_parameters` | weight index | parameter count, added by transformers (`save_pretrained`); not present in the public sample's old index | `modeling_utils.py:4110` (v4.57), `main:3635` |
| `max_shard_size` default | `save_pretrained` | v4.57 `"5GB"` (l.3782), v5 `main` `"50GB"` (l.3327): shard counts differ between producer versions | see Sources |
| TF / Flax weights | repo layout | present in v4.x constants, removed in v5 `main` constants | `utils/__init__.py` at both refs |
| auto-sharding since v4.18.0 | `save_pretrained` | older repos have a single `pytorch_model.bin` regardless of size | Hub docs (big_models) |
| `weights_name` variant | file names | `model.<variant>.safetensors`, `model.safetensors.index.<variant>.json`, shards `model.<variant>-00001-of-00002.safetensors` (variant inserted before the last extension) | `modeling_utils.py:886-890,4101`; local `whisper/collector.sh` lists `model.safetensors.index.fp32.json` and `model.fp32-00001-of-00002.safetensors` |

## Samples
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| `tests/data/models/gpt2/config.json` (local) | not computed | 665 B | no `transformers_version` | https://huggingface.co/openai-community/gpt2 (per `collector.sh`) | not checked this pass | downloaded with `wget` by `tests/data/models/gpt2/collector.sh` |
| `tests/data/models/whisper/config.json` (local) | not computed | 1272 B | `transformers_version` `4.36.0.dev0`, `torch_dtype` `float16` | https://huggingface.co/openai/whisper-large-v3 | not checked this pass | `wget` by `tests/data/models/whisper/collector.sh` (which also lists variant-suffixed index and shard names and msgpack, none downloaded locally) |
| `config.json` of `hf-internal-testing/tiny-random-bert-sharded` | `9bfdd152bffb698d691353a2c3b8cebb47c335ad7a09c166833aa03634653bc6` | 677 B | `transformers_version` `4.18.0.dev0` | https://huggingface.co/hf-internal-testing/tiny-random-bert-sharded/resolve/main/config.json (repo sha `04a52fc6ff50bf21639d65be441bd2bd8410ef5d`, lastModified 2024-03-04) | repo has no license metadata in the HF API (`cardData` null); treat as unknown | `transformers` v4.18-era `save_pretrained(max_shard_size=...)` (inferred from `transformers_version`) |
| `model.safetensors.index.json` of the same repo | `a8ad86e22014da74a5cf3c950f0ffa04b2d3d73711ea3b39e2b71fa2d023f279` | 7828 B | n/a | `.../resolve/main/model.safetensors.index.json` | unknown | as above |
| `model-00001-of-00005.safetensors` of the same repo | `955d2a392ca4d82b34a68894a7ee812a0f2db9d144b3ec5d8b91310c40ace3e6` | 4224 B | n/a | `.../resolve/main/model-00001-of-00005.safetensors` | unknown | as above |

The same repo has four other safetensors shards (4.2 to 144 KB), a legacy `pytorch_model.bin.index.json` (7463 B) plus five `pytorch_model-0000N-of-00005.bin` shards (4.8 to 117 KB), i.e. a complete small model both as sharded safetensors and as sharded pickles, about 1 MB in total. It is the best public fixture found for the multi-file layout (files not downloaded beyond the three above, all <8 KB). A second small repo, `hf-internal-testing/tiny-random-gpt2` (file listing only): `config.json` 807 B, `merges.txt` 4.9 KB, `model.safetensors` 454 KB, `pytorch_model.bin` 3.6 MB, `special_tokens_map.json` 90 B, `tokenizer.json` 17 KB, `tokenizer_config.json` 236 B, `vocab.json` 10 KB, `tf_model.h5` 8.5 MB (over cap, not fetched). Good for the single-file + tokenizer set. The `openai/whisper-large-v3` files named in `collector.sh` are multi-GB; not fetched.

A small fixture can also be made with `transformers` (CPU only, out of tree): `BertModel(BertConfig(...tiny...)).save_pretrained(dir, max_shard_size="100KB")`.

## Schema and family
- Schema: none official. `config.json` fields are the Python attributes of a `PretrainedConfig` subclass, open-ended per `model_type` (hundreds of architectures). Nothing to ship in `data/`; there is no JSON schema in the sources read. Tokenizer JSON is defined by the `tokenizers` crate (Apache-2.0, not read in this pass).
- Netron reader: yes (`source/transformers.js` for the JSON kinds, `source/safetensors.js` for the index). No schema file.
- Family (SKILL §4 catalog): "Companion-file sets (`.xml`+`.bin`, `.json`+`.safetensors`)". Existing parser to copy: `lazy/safetensors/index` (probe `Rank.STRUCTURE` on `weight_map`, scanner `claim()` over the index's shards, `src/thirdparty/pparse/lazy/safetensors/index/__init__.py:52-92`) plus `lazy/json` for the JSON content.
- What an existing parser already covers: a safetensors index parser exists (`lazy/safetensors/index`, view `SafeTensorsIndex` in `view/safetensors.py:230-260`, marked `# ! UNTESTED`); shards are located relative to the index file or via scan-group members keyed by the `weight_map` value (`state.py:53-70`). This doc adds: the other index flavours, variants, the config/tokenizer JSON kinds, the directory-level resolution rules, and the pitfalls below. Not found in the package: any use of `config.json`, `generation_config`, `tokenizer.json`, `.bin.index.json` (grep for `config.json`, `weight_map`, `transformers` outside `ident/extensions.py` and `external/fickling`).

## Identification
- Magic / signature: none. All JSON kinds are UTF-8 JSON objects (E1: local `config.json` begin `{\n  "`). The *kind* is decided by key presence, as Netron does (`transformers.js:12-43`), checked on the three local/public configs (below).
- Cheap structural checks (<=4 KiB head, optional tail):
  - `config.json`: object with `architectures` (array of class names) and `model_type` or `transformers_version` (`transformers.js:12`). Keys come sorted (`sort_keys=True`, `configuration_utils.py:988`): checked E3-ish on gpt2, whisper and the tiny bert sample (`list(obj) == sorted(obj)` is true for all three, re-run after the table was written). Files are 2-space indented with a trailing newline.
  - `generation_config.json`: `transformers_version` plus `do_sample`/`temperature` or `_from_model_config` (`transformers.js:24-28`).
  - `tokenizer.json`: `version`, `added_tokens`, `model` (`transformers.js:15`); `tokenizer_config.json`: `tokenizer_class`, or `bos_token`+`eos_token`+`unk_token`, etc. (`transformers.js:18-22`); `preprocessor_config.json`: `crop_size`, `do_center_crop`, `image_mean`, `image_std`, `do_resize` (`transformers.js:30`, image processors only; audio feature extractors have other keys, unconfirmed).
  - weight index: first non-space byte `{`, key `"weight_map"` as an object of `tensor name -> shard file name`; optional `"metadata"`. Cheap cross-checks (checked on the public sample, E3): every shard named exists beside the index; a tensor listed in `weight_map` under shard S appears in S's safetensors header (checked for `embeddings.position_ids` in shard 1: header `{"__metadata__":{"format":"pt"},"embeddings.position_ids":{"dtype":"I64","shape":[1,512],"data_offsets":[0,4096]}}`, u64 header length 120, 8+120+4096 = 4224 = file size). `.bin` shards: tensor names would be found only after parsing the pickle (not checked).
  - Index file name: `<stem>.index.json` or `<stem>.index.<variant>.json`; the existing parser's name test is `endswith(".safetensors.index.json")` (`lazy/safetensors/index/__init__.py:58`) and would miss `model.safetensors.index.fp32.json`; only the STRUCTURE test (`"weight_map"` within the head) catches it.
- Tail check: the index ends `}\n` (`json.dumps(...)+"\n"`, `modeling_utils.py:4191`); sample tail: `... "pooler.dense.weight": "model-00005-of-00005.safetensors"\n    }\n}` (the public sample is indented with 4 spaces, not 2, so it was not written by the v4.57 code path; producer version differs, see Inferences).
- Distinguish from: other JSON-based artifacts that share `.json` (the extension is shared with `tvm`, and Netron's JSON detection list at `view.js:~7500` lists many look-alikes, e.g. Sentence Transformers `modules.json`, `config_sentence_transformers.json`), Keras `weights.json` indexes (see FORMAT-keras.md), OCI image manifests, GGUF/ONNX files in the same folder. `pytorch_model.bin.index.json` has the same shape as the safetensors index: discriminate by the shard names' extension, not by the first bytes.
- Probe design: JSON kind = `Rank.STRUCTURE` (key presence, weak: needs `architectures` + `model_type`); weight index = `Rank.STRUCTURE` (`weight_map` object) with `Rank.EXTENSION` from `*.index.json`, `*.index.<variant>.json`; no `Rank.MAGIC` is possible. A directory-level scanner claim is the only strong signal: a directory containing `config.json` that passes the check above and any of `model.safetensors`, `*.safetensors.index*.json`, `pytorch_model.bin`, `*.bin.index*.json`.

## File map
not covered in breadth pass (only whole JSON files and an index; a file-map per artifact would be a copy of its key list). Resolution of the multi-file layout:

| Artifact | Found by | Refers to | Evidence |
| --- | --- | --- | --- |
| `model.safetensors.index[.<variant>].json` | name, then `weight_map` | each shard by bare file name, same directory | `utils/hub.py:1072,1079`; sample: five names `model-0000N-of-00005.safetensors`; Netron `safetensors.js:30-45` |
| `pytorch_model.bin.index[.<variant>].json` | name | `.bin` shards `pytorch_model-0000N-of-0000M.bin` (zip of pickles) | `modeling_utils.py:4101-4102`; public repo lists five `.bin` shards (names only, content not read) |
| `model.safetensors` | name (unsharded) | whole model in one file | `modeling_utils.py:893-1100` (`_get_resolved_checkpoint_files`), loader order l.938-980 |
| `config.json` | name, beside the weights | architecture (`architectures`, `model_type`); `torch_dtype`/`dtype` is a hint, tensor dtypes are in the weight files | `configuration_utils.py:488`; whisper sample |
| `tokenizer.json`, `tokenizer_config.json`, `special_tokens_map.json`, `added_tokens.json`, `vocab.json`, `merges.txt` | fixed names | tokenizer definition | `tokenization_utils_base.py:152-157`; Netron fetches the first set by fixed name (`transformers.js:63-68`) |

Loader precedence (v4.57, `modeling_utils.py`): TF/Flax only if requested; else `model.safetensors`; else `model.safetensors.index.json` (sharded); else `pytorch_model.bin`; else `pytorch_model.bin.index.json`. When both a single file and an index are present, the single file wins; `load_sharded_checkpoint` prefers the safetensors index (`prefer_safe=True`, l.376-411). Unconfirmed: that a directory holding both `model.safetensors` and a stale index (after `save_pretrained` over an old directory the code deletes stale shards, starting l.4115) behaves the same on the Hub.

## Structures
not covered in breadth pass. Facts only: the index is `{"metadata": {"total_size": int, "total_parameters": int (v4.57+)}, "weight_map": {name: file}}` (sources above); `weight_map` values are bare file names (no sub-directories seen); a name appears once in `weight_map` and a shard file appears many times. Observed anomaly in the public sample: an extra top-level key `"dtype": "int64"` before `"metadata"` (E1; the code in `modeling_utils.py:4109-4112` writes no such key, so it came from another writer or an old or hand-built version). Whether `total_size` equals the sum of tensor byte lengths is unchecked.

## Tensors
- Metadata/data live in the weight files, not here. `weight_map` is a name -> shard index only; shapes/dtypes come from the shard's own header (safetensors JSON header, pickle in `.bin`).
- Config-level dtype hint: `dtype`/`torch_dtype` string (`float32`, `float16`, `bfloat16`, ...; `configuration_utils.py:1052-1067`). It is not authoritative per tensor. Netron additionally accepts a `{name: "BF16"|"FP4"|"UE8"}` JSON as a `dtypes` kind (`transformers.js:40-42`), the producing file name is not stated there (unconfirmed).
- Quantization (GPTQ/AWQ/bitsandbytes...) appears as a `quantization_config` object in `config.json` (written by `to_dict`, `configuration_utils.py:962-964` as an opaque dict) and in extra tensors in the shards; details not covered.
- Tied weights: `save_pretrained` has logic for shared tensors (`modeling_utils.py` near l.4085-4095 raises on mismatches); a name absent from `weight_map` can be a tied alias (unconfirmed which names).

## Graph
No graph exists in these artifacts: `config.json` names an architecture class (`architectures`, `model_type`) and its hyper-parameters; the module structure is implied by tensor names and the Python class, not stored. Netron shows a `transformers` model as a metadata list plus one `Tokenizer` node (`transformers.js:88-146`). A "graph view" for pparse would be, at best, the dotted-name tree of the tensors (`model.layers.0.self_attn.q_proj.weight`), the same grouping the safetensors view already needs.

## Provenance metadata
`config.json`/`generation_config.json`: `transformers_version`, `_name_or_path` (training-time path or repo id, dropped in diff mode `configuration_utils.py:922`), `architectures`, `torch_dtype`/`dtype`. Weight shards: `__metadata__.format` (`"pt"` in the sample shard header; the Flax doc records `"flax"` for the Flax exporter, `FORMAT-flax.md`). Index: none beyond `metadata`.

## Companion files and dependencies
- Containers without a pparse parser: none for the index and JSON files. `tf_model.h5` needs HDF5 (TASK-18.1, exists); `flax_model.msgpack` needs msgpack (TASK-18.4, exists); `model.ckpt*` (TF1 checkpoint) is a different task family. No new `pparse-cont:` task is needed from this format.
- Companion discovery: by directory (siblings by fixed name), index to shards by bare file name in the same folder. Hub repos may also use `subfolder` (`_get_resolved_checkpoint_files` takes a `subfolder` argument, `modeling_utils.py:895`, and joins it in every path, l.924-960), so shards can sit in a nested folder together with their index.
- Pitfalls for the scanner (sources, not run): (a) `pytorch_model.bin.index.json` matches the existing safetensors-index probe (`"weight_map"` in head, `lazy/safetensors/index/__init__.py:56`) and its `claim()` would collect `.bin` shards and hand them to the safetensors parser; the claim should reject indexes whose shard names do not end `.safetensors`, as Netron does (`safetensors.js:16`), and a separate `.bin` index claim is needed once TASK-80 can parse the shards. (b) Variant indexes (`...index.fp32.json`) fail the name test but pass the STRUCTURE test. (c) Two indexes in one directory (`model.safetensors.index.json` and `pytorch_model.bin.index.json`, or variants) describe the same tensors twice; the scanner must not count both. (d) The index lists every tensor, so shard parsing must be deduplicated (already done in `state.py:67-70`).

## Schemas
none shipped.

## Inferences
| Claim | Evidence | Counter-evidence checked |
| --- | --- | --- |
| Local `tests/data/models/gpt2/config.json` and `whisper/config.json` and the public `config.json` are `transformers` configs: object with `architectures` and `model_type`, keys sorted | E3 (Python `list(obj) == sorted(obj)` true for all three; `architectures` and `model_type` present in all three; `transformers_version` present in two) | gpt2 file lacks `transformers_version`; Netron's rule needs `model_type` or `transformers_version`, satisfied by `model_type` |
| Public sample index `model.safetensors.index.json` is a shard index for five shards, `weight_map` first entries agree with shard 1's header | E3 for shard 1 (tensor `embeddings.position_ids`, shard-1 header says it is I64 [1,512], data_offsets [0,4096], file size 8+120+4096 = 4224) | other four shards and the rest of `weight_map` not read. Top-level key `"dtype": "int64"` and 4-space indent are unexplained (not produced by v4.57 code), so the producer is not the current `save_pretrained` |
| `metadata.total_size` = bytes of tensors | source-stated (`huggingface_hub .../_base.py`), unconfirmed on bytes | sample says 355812; shard sizes sum to 364940 including headers, not decomposed |

Status identified because of the E3 line for the config files and the index/shard cross-check, with the limits above.

## Open questions / next session
- Decided 2026-12-23 (see Directory claim); the original question: should `transformers` be a **directory-level claim** only (my suggestion), with the JSON kinds as sub-recognisers, and whether a "model repo" is a pparse container/view (names for its members: config, generation_config, tokenizer, weights).
- Read the other four shards of `hf-internal-testing/tiny-random-bert-sharded` and check that `weight_map` is exactly the union of shard headers (minus `__metadata__`), and that `total_size` equals the data bytes.
- Done 2026-12-23: the `.bin` index and all five shards of `tiny-random-bert-sharded` were read; its 88 tensors have the same dtypes, shapes and bytes as in the safetensors shards.
- `tokenizer.json` format (HF `tokenizers` crate, Apache-2.0): fields `version`, `truncation`, `padding`, `added_tokens`, `normalizer`, `pre_tokenizer`, `model` (`type` BPE/WordPiece/Unigram...), `post_processor`, `decoder` appear in Netron (`transformers.js:15,134-146`); a real sample should be read. Per the SKILL's rule about vocabularies, only field names, no interpretation.
- Is there a stable key set for `generation_config.json` and `preprocessor_config.json` for non-image models (audio feature extractors, processors)? Only the image rule is in Netron.
- What produced the `"dtype": "int64"` top-level key in the index (hf-internal-testing repo maintainers' script?). Not found.
- Index siblings with no task (do not create): Keras `*.weights.json` shard index (FORMAT-keras.md), sentence-transformers `modules.json`, `adapter_config.json`/`adapter_model.safetensors` (PEFT; constants `ADAPTER_*` in `utils/__init__.py:280-282`, values not read), diffusers `model_index.json`.
- Shared dtype registry (decision-2): config `dtype` names (`float32`, `float16`, `bfloat16`) are PyTorch names, not safetensors names (`F32`, `F16`, `BF16`); a mapping table belongs to the registry, not here.

## Test vectors
Sample 1 (public `tiny-random-bert-sharded`): `config.json` 677 B: 22 keys (counted with `len(json.load(...))`), `model_type: "bert"`, `architectures: ["BertModel"]`. Index 7828 B: top-level keys `dtype`, `metadata`, `weight_map`; `metadata.total_size = 355812`; shard 1 `model-00001-of-00005.safetensors` 4224 B, header length 120, one tensor. Coverage figures not computed (breadth pass).

Priority note: Phase A: status=identified schema=none netron=yes samples=public blockers=none family=Companion-file sets (`.xml`+`.bin`, `.json`+`.safetensors`) effort=S. Not a distinct file format: a directory convention plus JSON config/tokenizer files and a shard-index JSON. Phase B should first decide the scanner-claim scope and fix the `.bin` index misclaim, then check the sample's other shards.

## Implementation (2026-12-22)

Code: `lazy/transformers` (JSON delegation), `view/transformers.py`; CLI `pparse transformers view <model-dir>`.

- Kinds by keys: config, generation_config, tokenizer, tokenizer_config, `.bin` / `tf_model` shard index.
  Safetensors indexes stay with `safetensors.index`, msgpack indexes with `flax`.
- Model directory: config and tokenizer metadata (including `auto_map` custom code references, never executed);
  weights follow the `from_pretrained` order; tensors come from the safetensors, PyTorch and Flax views.
- `validate()` reports shard/index disagreements and `metadata.total_size` mismatches.
- Public `hf-internal-testing/tiny-random-bert-sharded` (local only): 88/88 safetensors tensors resolve.
- The `safetensors.index` misclaim of `pytorch_model.bin.index.json` noted on the ticket does not reproduce
  (shard names must end `.safetensors`); a regression test covers it.

The same repo's `.bin` shards are read too (2026-12-23). Open: `tf_model.h5` shards are routed but not read. See below for the directory claim.

### Directory claim (user decision, 2026-12-23)

The scanner claims a model directory as one group:

- **Anchor:** a `config.json` with Transformers keys.
- **Condition:** at least one complete set of weights beside it, under the names `from_pretrained` looks for. With a
  shard index, every shard must be present and recognised by its format's parser. Otherwise nothing is claimed and
  each file is handled on its own.
- **Members:** all complete weight sets, their indexes, and the known description files. Anything else in the
  directory (README, Python code, other JSON) stays outside the group.
- **Parsing:** each member is parsed by its own format's parser; the root's `files` maps file name to that parse.
  A Safetensors or Flax shard index first forms its own group with its shards, and that group joins this one.
- Checked on the public `tiny-random-bert-sharded` (Safetensors and `.bin` shards together, and `.bin` alone).

Not claimed: variant names (`model.fp16.safetensors`), weights in a subfolder, PEFT adapters, diffusers pipelines.
