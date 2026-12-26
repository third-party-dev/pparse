# FORMAT: sentencepiece

Status: complete   Updated: 2026-12-23
(Phase B on 8 real `.model` files: the whole file tiles with the published schema; no tensors or graph exist for this format. `.spm.fb` (SentencePiece Lite) is parsed since 2026-12-23 (yannt-ql8) but checked only on synthetic samples, see SentencePiece Lite. `.vocab` is out of scope, see Open questions)
Blocked: none (protobuf wire parser exists in `lazy/protobuf`; the `ModelProto` schema is small, official and Apache-2.0)
Producer(s): SentencePiece (Google, `google/sentencepiece`): `spm_train` / `SentencePieceTrainer.train()` (writes `.model` + `.vocab`), `spm_export_vocab` (re-creates `.vocab` / `.syms` from a `.model`), `spm_to_fb` (`.model` -> `.spm.fb`); third-party converters also write `.model` (see Open questions)        Extensions: .model (protobuf), .vocab (text), .spm.fb (FlatBuffers, "Lite")        Backlog: TASK-60   Beads: yannt-wzq

Resolution: the task text ("SentencePiece files (.model)") and `ident/extensions.py:697-709`
(`exts: ['.model']`, note "Serialization format: .model / .vocab binary files.") are
partly wrong. From sources:

| Artifact | What it is | Distinct format? |
| --- | --- | --- |
| `<prefix>.model` | The serialized protobuf message `sentencepiece.ModelProto` (whole file = one message, nothing else): `pieces` (the vocabulary, id = position), `trainer_spec`, `normalizer_spec`, optional `denormalizer_spec`. Written by `output->Write(model_proto.SerializeAsString())` (`trainer_interface.cc:765`), read by `ParseFromArray` of the whole file (`sentencepiece_processor.cc:1505-1523`). | Yes (protobuf, proto2, no magic) |
| `<prefix>.vocab` | **Not binary and not read back by the library for tokenizing.** A UTF-8 text companion, one line per piece in id order: `piece<TAB>score` (default) or just `piece` when `vocabulary_output_piece_score=false` (`trainer_interface.cc:784-792`). It is a lossy export of `ModelProto.pieces` (no piece type, no specs). `spm_export_vocab` can regenerate it, or the `syms` form `piece<TAB>index` (`spm_export_vocab_main.cc:42-53`). The extension note in `ident/extensions.py` ("binary files") is wrong for `.vocab`. | Text; derived, no information beyond `.model` |
| `<name>.spm.fb` | A FlatBuffers re-encoding of the same model for the "SentencePiece Lite" runtime (`lite/`), made by `spm_to_fb` / `sentencepiece.convert_to_flatbuffer`; endian-dependent (`lite/README.md:165`). In `ident/extensions.py` since yannt-ql8. | Yes, distinct (FlatBuffers), new in recent upstream (pip 0.2.3 era); schema `lite/sentencepiece_lite.fbs` read raw on 2026-12-23 (see SentencePiece Lite) |

The `.model` extension is shared with many unrelated formats in `ident/extensions.py`
(lines 54, 134, 163, 353, 379, 392, 550, 590, 631, 643: bigdl, cntk, darknet, keras,
sklearn-like pickles, megengine, onnx, ...), so extension alone is a very weak signal.
Relation to Hugging Face `tokenizer.json` is out of scope.

## Sources
| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| https://raw.githubusercontent.com/google/sentencepiece/master/src/sentencepiece_model.proto (accessed 2026-12-04) | official | the whole `.model` schema: `TrainerSpec` (l.24-231), `NormalizerSpec` (l.234-263), `ModelProto` (l.269-307) with nested `SentencePiece` (l.270-288) and `Type` enum (l.271-280) | proto2, `package sentencepiece`, `optimize_for = LITE_RUNTIME` (l.15-20); Apache-2.0 header (l.1-13), repo LICENSE Apache-2.0. Line numbers from local copy |
| https://raw.githubusercontent.com/google/sentencepiece/master/src/trainer_interface.cc (accessed 2026-12-04) | official | how files are written: `SaveModel` (l.757-766: `SerializeAsString`), `SaveVocab` (l.768-796), `Save` writes `<model_prefix>.model` and `.vocab` (l.798-806); piece order in `Serialize`: meta pieces (unk/bos/eos/pad/control/user-defined/bytes) placed at their reserved ids with score 0.0, then trained pieces (l.712-731), then `trainer_spec`, `normalizer_spec`, `denormalizer_spec` only if it has a TSV rule (l.733-738) | Apache-2.0 |
| https://raw.githubusercontent.com/google/sentencepiece/master/src/sentencepiece_processor.cc (accessed 2026-12-04) | official | loader: `Load(filename)` -> `io::LoadModelProto` (l.90-94, 1505-1523: read all, `ParseFromArray`), `LoadFromSerializedProto` (l.106-111) | no header, magic, version or checksum is read or checked |
| https://raw.githubusercontent.com/google/sentencepiece/master/src/model_interface.cc (accessed 2026-12-04) | official | validation of pieces: piece size < 8000 bytes (l.98-99), non-empty (l.119), no embedded NUL except an UNUSED `\0` piece (l.121-128 and following), byte pieces named `<0x%02X>` (`ByteToPiece`, l.272-281), whitespace meta symbol U+2581 (UTF-8 `E2 96 81`, l.89) | Apache-2.0 |
| https://raw.githubusercontent.com/google/sentencepiece/master/src/model_factory.cc (accessed 2026-12-04) | official | `trainer_spec.model_type` selects the algorithm: UNIGRAM, BPE, WORD, CHAR (l.33-40) | |
| https://raw.githubusercontent.com/google/sentencepiece/master/src/normalizer.cc (accessed 2026-12-04) | official | `NormalizerSpec.precompiled_charsmap` blob layout: `u32` trie size (native-endian, byte-swapped on big-endian hosts, l.294-304), trie size must be >= 1024 and a multiple of 1024 (l.311-313) and < blob size minus 4 (l.306), then the trie bytes, then the normalized-string pool which must end in `\0` (l.326-334) | double-array trie (Darts) per `Darts::DoubleArray` use (l.66-84); internal layout beyond that unread |
| https://raw.githubusercontent.com/google/sentencepiece/master/src/spm_export_vocab_main.cc (accessed 2026-12-04) | official | `.vocab` / `.syms` export | |
| https://raw.githubusercontent.com/google/sentencepiece/master/README.md and `lite/README.md` (accessed 2026-12-04) | official | `.model` is "self-contained" (normalization rules, vocabulary, segmentation model; README l.99); Lite runtime executes on `.spm.fb` (lite/README l.5), `spm_to_fb` / `convert_to_flatbuffer` (l.167-188) | `.spm.fb` is a newer artifact; fbs file `lite/sentencepiece_lite.fbs` listed in the repo tree but not read |
| https://raw.githubusercontent.com/google/sentencepiece/master/lite/sentencepiece_lite.fbs (accessed 2026-12-23, raw) | official | the whole `.spm.fb` schema: enums `ModelType` (l.33-39) and `PieceType` (l.43-51), tables `NormalizerSpec` (l.55-62) and `ModelProto` (l.64-144), `root_type ModelProto` (l.146) | Apache-2.0 header (l.1-13); **no `file_identifier` line**. Shipped as `data/fbs/sentencepiece_lite/schema.fbs` |
| https://raw.githubusercontent.com/google/sentencepiece/master/lite/sentencepiece_model_converters.cc (accessed 2026-12-23) | official | `ToFlatbuffer` (l.302-583): vocabulary bounds [1, 16,000,000] (l.303-307), model types accepted (l.318-330), ids start at -1 and are set from the pieces (l.356-421), `int_scores` for BPE only (l.363-365, 424-431), tries (l.466-511), BPE second pass for direct mappings (l.516-576), `builder.Finish(offset)` (l.521, 580); `HasPlausibleFlatBufferHeader` (l.215-261) | no identifier is ever written; `ForceDefaults` is never called, so fields equal to their default are absent |
| https://raw.githubusercontent.com/google/sentencepiece/master/lite/sentencepiece_lite.cc (accessed 2026-12-23) | official | the runtime's load check: `flatbuffers::Verifier` + `VerifyModelProtoBuffer`, then a non-null `pieces` (l.964-973) | |
| https://github.com/google/sentencepiece/blob/master/doc/normalization.md (accessed 2026-12-04) | official | built-in rule names `nmt_nfkc` (default), `nfkc`, `nmt_nfkc_cf`, `nfkc_cf`, `identity`; custom TSV rules get compiled into the `.model` | default name constant `kDefaultNormalizerName = "nmt_nfkc"`, `sentencepiece_trainer.cc:40` |
| https://pypi.org/pypi/sentencepiece/json (accessed 2026-12-04) | official | PyPI `sentencepiece` 0.2.3, license_expression `Apache-2.0` | |
| Netron `source/sentencepiece.js`, `source/sentencepiece-proto.js`, `source/view.js:7335,7587` (local checkout dd82f5d, accessed 2026-12-04) | RE (third-party reader) | see below | Netron MIT (Lutz Roeder) |

Netron reader: **yes** (`source/sentencepiece.js`, bundled generated decoder `source/sentencepiece-proto.js`, 572 lines). `match` (`sentencepiece.js:6-19`) accepts a file whose top-level protobuf tags are 3 to 5 distinct field numbers all <= 5 and all wire type 2 (length-delimited), with fields 1, 2, 3 present as wire type 2, and in the merged nested view: `pieces[1]` has fields 1 = bytes, 2 = fixed32, 3 = varint; `trainer_spec[2]` has field 4 (`vocab_size`) as varint. A second, looser registry entry for the same message is in `view.js:7587` (field numbers/wire types of `TrainerSpec` fields 1,2,3,4,5,6,7,10,16,40-43 and top-level 3,4,5). `open` decodes `ModelProto` (`sentencepiece.js:21-33`) and shows every top-level field as a "node" (`sentencepiece.js:44-86`); there are no tensors and no real graph. The generated decoder covers all `TrainerSpec` fields (l.4-368), `NormalizerSpec` (l.375-447), `ModelProto` fields 1,2,3,5 (l.449-471) and `SentencePiece` fields 1-3 (l.512-535).

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| No version field anywhere: no header, magic or version in the file (`sentencepiece_processor.cc:1505-1523`) | PyPI `sentencepiece` 0.2.3 is current (2026-12-04). Writer changes can only be inferred from fields present | proto2 field set only grows; `TrainerSpec` has deprecated fields 5, 6, 12, 13, 49-52 (`sentencepiece_model.proto:215-226`), `ModelProto` field 4 reserved (old `self_test_data`, l.302), `pretokenization_delimiter=53`, `seed_sentencepieces_file=54`, `auto_character_coverage=55` are the newest (l.140, 207, 210; "Next id: 55" l.23). The unknown-field range `200 to max` is reserved for extensions in all four messages | `kyoto_ja_unigram_8000.model` (older writer, see Inferences) |

## Samples
None are committed (250-800 KB each; one is not redistributable). Unit tests generate tiny models (`tests/unit/fixtures_sentencepiece.py`); the real-sample test reads `PPARSE_SENTENCEPIECE_SAMPLES` (os.pathsep-separated paths) and skips when unset. Files were copied to a scratch directory and read with `python -I`.

| File (local origin) | sha256 | Size | Pieces / vocab_size | Source | License | Produced by |
| --- | --- | --- | --- | --- | --- | --- |
| `transformers/tests/fixtures/test_sentencepiece.model` | 8dfd1eae4522281b1b839eab877a791befec7a1663a41c814c77d9c89c748f2d | 253154 | 1000 / 1000 | Hugging Face transformers fixtures | Apache-2.0 | spm_train on botchan.txt (input path in trainer_spec), unigram default; trainer_spec holds only 3 fields |
| `.../test_sentencepiece_bpe.model` | c4de78f5d11ee09141165d31da7dad97e809dd6ee7b52a0cbc6d76a973028286 | 251527 | 1000 / 1000 | same | Apache-2.0 | BPE (model_type 2), full trainer_spec |
| `.../test_sentencepiece_bpe_char.model` | 7fcc48f3e225f627b1641db410ceb0c8649bd2b0c982e150b03f8be3728ab560 | 238473 | 79 / 79 | same | Apache-2.0 | CHAR (4); unk_id=3, bos_id=0, eos_id=2, pad_id=1 |
| `.../test_sentencepiece_no_bos.model` | 6f3af97c2e7bc51d781e7440aa33deee7f482eac819d23fd24af80e7b4ce2646 | 253134 | 1000 / 1000 | same | Apache-2.0 | bos_id = -1 (10-byte varint), unk_id=2 |
| `.../test_sentencepiece_with_bytefallback.model` | c61ecce43369fc3bab9566464f0e71f3ad75dc2319a5aadc2a561e3e312502e3 | 270096 | 2000 / 2000 | same | Apache-2.0 | byte_fallback=1: 256 BYTE pieces `<0x00>`..`<0xFF>` |
| `.../spiece.model` | fefb02b667a6c5c2fe27602d28e5fb3428f66ab89c7d6f388e7c8d44a02d0336 | 760289 | 30000 / 30000 | same | Apache-2.0 | 30k unigram, 8 USER_DEFINED pieces, repeated `control_symbols`/`user_defined_symbols` (trainer_spec fields 30, 31) |
| `tflite-support/.../sentencepiece/testdata/sentencepiece.model` | dce5725cd8169b197519d6b183be38e899f0197fd25a3c72e12a3cb16b349bc3 | 330106 | 4000 / 4000 | AOSP external/tflite-support | Apache-2.0 | older writer: control pieces have no `score`; has `self_test_data` (field 4) |
| Chrome optimization-guide `sentencepiece.model` (local browser profile) | 839ffa4b9afae8d77834a88b87781849aa021975d6063dec6085633fcaf7171c | 794346 | 32100 / 32000 | Chrome component | not redistributable; do not copy into the repo | Google internal build (trainer_spec `input` paths and `model_prefix` are internal paths); 100 USER_DEFINED pieces beyond vocab_size |
| `kyoto_ja_unigram_8000.model` (Phase A, upstream `python/test/`) | e39551e7ab937745b25edf55a7399d3c78948fda1dabca6b1781df2fcec67f65 | 352301 | not walked in Phase B | google/sentencepiece | Apache-2.0 | older writer; not re-read in Phase B |
| any small model | | | | | | `spm.SentencePieceTrainer.train(input='x.txt', model_prefix='m', vocab_size=...)`; not run (no `sentencepiece` package installed) |

## Schema and family
- Schema: **official**, `.proto` (proto2), Apache-2.0, **shippable** as package data (`src/thirdparty/pparse/data/`) or hand-coded: only about 60 numbered fields in total; `pieces` alone covers the vocabulary.
- Netron reader: yes (`source/sentencepiece.js`, `source/sentencepiece-proto.js`).
- Family (§4 catalog): "Protobuf graph (+ weights inside or beside)" fits only partially: it is a **protobuf non-model artifact** (SKILL §4 "Non-model artifacts": "protobuf (sentencepiece `.model`)"): there is no tensor and no graph tier. Closest parser to copy: `lazy/protobuf` (ONNX). Phase A line uses `none(protobuf tokenizer artifact, no tensors/graph)`.
- `.spm.fb`: FlatBuffers family (`lazy/flatbuffers`, schema shipped as `data/fbs/sentencepiece_lite/`); see SentencePiece Lite below.

## Identification
- Magic / signature: **none** for `.model`. First byte is almost always `0x0A` (field 1 `pieces`, wire type 2): confirmed on the sample, whose first 12 bytes are `0a 09 0a 05 3c 75 6e 6b 3e 18 02 ...` = `pieces[0] = {piece="<unk>", type=UNKNOWN(2)}` (E5 on the sample, head 4 KiB).
- Cheap structural checks (<=4 KiB head): top-level stream is a sequence of `0x0A <varint len> <SentencePiece>` records (all of the first 320 pieces parse in the head with tags 1 (bytes), 2 (fixed32 float), 3 (varint), and the walk ends cleanly at a record boundary after 4093 bytes); first pieces are normally `<unk>`(2), `<s>`(3), `</s>`(3) (the `trainer_spec` defaults `unk_id=0,bos_id=1,eos_id=2`, `sentencepiece_model.proto:191-193`; unk may be absent when `unk_id=-1` with byte fallback, l.188-190). Netron's weaker test is in the Netron paragraph above.
- Tail check: the sample ends with `... 00 18 01 20 01`: the end of a NUL-terminated normalized string pool (`normalizer.cc:332`) followed by `NormalizerSpec` fields 3 (`add_dummy_prefix=1`) and 4 (`remove_extra_whitespaces=1`) (`sentencepiece_model.proto:245,248`); `normalizer_spec` is therefore the last top-level field of this file, as the writer order implies (`trainer_interface.cc:733-738`). Field 5 (`escape_whitespaces`, default true) is absent in this older sample: a writer difference, not an error.
- Distinguish from: other protobufs with no magic (ONNX `ModelProto` starts `08 <ir_version>`, so field 1 varint, not 0x0A length-delimited; TF/Caffe/other protobufs: need field-number sets), and everything else sharing `.model`. Discriminating test: top-level field 1 is length-delimited and each record is a sub-message whose first field is a UTF-8 string, followed by a float; field 2 `trainer_spec` with `vocab_size` (field 4) varint.
- Implemented probe (`lazy/protobuf/__init__.py::_sentencepiece_pieces`, **E5 on 8 samples**, no hit among 1850 other files swept under tests/data, transformers/tests and tflite-support): the head must start `0a`; each leading record is `0a <len>` around `piece` (field 1, non-empty valid UTF-8), optional `score` (`15` + 4 bytes), optional `type` (`18`, 1..6), ending exactly at the record end; the walk stops at a `12` tag (trainer_spec) or at the end of the head (a cut record is not counted). Match = STRUCTURE when >= 3 records (or >= 1 and the whole file is in the head); anything else is `None` (never EXTENSION: `.model` is shared). The file name is ignored (works for `spiece`, `tokenizer.model`, ...). Options: `SENTENCEPIECE_OPTIONS` (schema `proto/sentencepiece_model.pb`).
- Probe design (Phase A): Rank.STRUCTURE (not MAGIC). Weak signals: ext `.model`; first byte 0x0A; the tag set above; piece strings valid UTF-8; `len(pieces) == trainer_spec.vocab_size` when `hard_vocab_limit` (`trainer_interface.cc:742-751`, source-stated, unconfirmed on bytes). `.vocab`: no magic, text lines with a TAB and a float; claim only alongside a `.model` of the same stem. `.spm.fb`: see the next item.
- `.spm.fb` probe (implemented, `lazy/flatbuffers/__init__.py::sentencepiece_lite_shape`): there is no magic, so the name must end in `.spm.fb`. STRUCTURE when `pieces`, `types` and `scores` or `int_scores` (ModelProto slots 0-3) are vectors of one non-zero length (the converter always writes them, l.363-433); MAGIC when the root table frames but those vectors lie past the head and `read_at` is not available; otherwise `None`. A file renamed away from `.spm.fb` is not identified (the Python API takes any `output_file`).

## File map
Observed on all 8 samples (E4: the top-level fields tile the file exactly, no gap, no trailing byte; walked with a generic wire decoder and `assert pos == end`). Top-level order is `pieces*`, `trainer_spec`, `normalizer_spec` (all 8), plus `self_test_data` (field 4) after `normalizer_spec` in the old tflite-support sample. No `denormalizer_spec` was seen.

| Offset | Length | Name | Type/Encoding | Evidence | Parsed? |
| --- | --- | --- | --- | --- | --- |
| 0 | to `trainer_spec` start | `pieces` x N | repeated `0a <len> SentencePiece`; id = position | E4/E5 | yes |
| after pieces | 2-4 + 24..789 | `trainer_spec` | `12 <len> TrainerSpec` | E4/E5 | yes |
| next | 2-4 | `normalizer_spec` header and `name` | `1a <len>`, `0a 08 "nmt_nfkc"` | E5 | yes |
| | 4 | charsmap `trie_size` | u32 LE, 177152 in all 8 | E3 | yes (view) |
| | 177152 | charsmap `trie` | double-array trie units; multiple of 1024 | E3 (size), E0 (content) | **opaque** |
| | 60382..60405 | charsmap string pool | NUL-terminated strings, last byte `00` | E3 (arithmetic), E0 (content) | **opaque** |
| | 4-8 | `add_dummy_prefix`, `remove_extra_whitespaces`, `escape_whitespaces`, `normalization_rule_tsv` | `18 01 20 01` ... | E5 | yes |
| after | 31 KB (1 sample) | `self_test_data` | `22 <len> SelfTestData` | E5 | yes (local schema patch) |

Charsmap arithmetic (E3): `blob_len = 4 + trie_size + pool_len`, `trie_size % 1024 == 0`, and the last byte is `00`. Held on 8/8 samples; blob lengths 237538, 237539 (x6), 237561. The 177152-byte trie is identical in size in all samples, and the pool is 60382-60405 bytes (the `byte_fallback` sample is 22 bytes longer). Coverage is therefore dominated by the opaque charsmap: see Test vectors.

## Structures
Field tables from `sentencepiece_model.proto`; every field below was seen with the stated type on the 8 samples (E5):

| Message / field | Number | Type | Notes |
| --- | --- | --- | --- |
| `ModelProto.pieces` | 1 | repeated `SentencePiece` | id = index in the list; confirmed (E5 on 320 pieces in the head) |
| `ModelProto.trainer_spec` | 2 | `TrainerSpec` | the training options, incl. `model_type`=3 (enum UNIGRAM=1, BPE=2, WORD=3, CHAR=4, l.48-54), `vocab_size`=4, `unk_id`=40, `bos_id`=41, `eos_id`=42, `pad_id`=43, `byte_fallback`=35 |
| `ModelProto.normalizer_spec` | 3 | `NormalizerSpec` | `name`=1, `precompiled_charsmap`=2 (bytes), `add_dummy_prefix`=3, `remove_extra_whitespaces`=4, `escape_whitespaces`=5, `normalization_rule_tsv`=6 |
| `ModelProto.denormalizer_spec` | 5 | `NormalizerSpec` | only if a denormalization TSV was given |
| `ModelProto.self_test_data` (local) | 4 | `SelfTestData{samples{input=1, expected=2}}` | reserved upstream, but present in `tflite-support` sample (E5: 31831 bytes of `0a <len> {0a input, 12 expected}` records). Added by `self_test_data.patch` |
| `SentencePiece.piece` | 1 | string | non-empty, < 8000 bytes |
| `SentencePiece.score` | 2 | float (fixed32, little-endian per protobuf) | unigram log-prob, BPE merge priority-like; meta pieces are 0.0 |
| `SentencePiece.type` | 3 | enum, default NORMAL | NORMAL=1, UNKNOWN=2, CONTROL=3, USER_DEFINED=4, UNUSED=5, BYTE=6 (l.271-280; numeric order is not alphabetical: BYTE=6, UNUSED=5) |

`precompiled_charsmap` inner layout (source-stated `normalizer.cc:294-334`): `u32 trie_size` (native/little-endian), `trie_size` bytes of double-array trie (units of 4 bytes, size multiple of 1024), then a NUL-terminated string pool; trie values are offsets into the pool. Opaque for a first parser (named region).

## Tensors
None (confirmed). There are no tensors: the model has no weights beyond per-piece scores (floats) and the charsmap blob; Phase B should expose these as metadata/an opaque region rather than as tensors (decision-2 note below).

## Graph
None (confirmed). No graph: the segmentation algorithm is chosen by `trainer_spec.model_type` (`model_factory.cc:33-40`).

## Provenance metadata
Exposed by `view.sentencepiece.SentencePiece.metadata()` (trainer_spec scalars, `model_type_name`, special ids with proto2 defaults applied and int32 negatives decoded, `input`, normalizer name/flags, piece type counts). `trainer_spec` records the training parameters (input paths in `input`=1, `model_prefix`=2, `vocab_size`, coverage etc.): this is the only provenance (no producer/version string, no timestamp in the proto). `input` may leak local file paths (privacy note: `doc/options.md#4-tokenization--vocabulary-constraints` is linked by the README for publishing considerations; unread).

## Companion files and dependencies
- `<prefix>.vocab` (text, derived; same stem as the `.model`; found by name only; never required). Scanner `Claim` candidate: `.model` + `.vocab` pair, or a lone `.vocab` (weak).
- `.spm.fb` is a separate artifact produced from a `.model`.
- No container without a pparse parser is needed (plain protobuf binary; `lazy/protobuf` exists). No `pparse-cont:` task created.

## Schemas
Shippable: `sentencepiece_model.proto` (Apache-2.0), upstream master as of 2026-12-04. Shipped as `data/proto/sentencepiece/sentencepiece_model.proto` (byte-identical to upstream) + `self_test_data.patch` (local: field 4) -> `data/proto/sentencepiece_model.pb` via `data/proto/sentencepiece/build-sentencepiece.sh` (needs protoc + patch, dev only). Listed in `pyproject.toml` package-data. Selected with `configure_pparser(init_msgtype=".sentencepiece.ModelProto", pkg_namespace="thirdparty.pparse.data", relative_path="proto/sentencepiece_model.pb")` = `SENTENCEPIECE_OPTIONS`.

## Inferences
| Claim | Evidence | Counter-evidence checked |
| --- | --- | --- |
| Every `.model` is one `sentencepiece.ModelProto` and nothing else | E4/E5: 8/8 samples tile with no gap or tail; generic wire walk and the schema-driven parse agree | all 8 come from Google tooling or its fixtures; third-party writers not seen |
| Top-level order `pieces`, `trainer_spec`, `normalizer_spec`, [`self_test_data`] | E4 on 8/8 | order is not enforced by protobuf; the parser does not rely on it |
| `precompiled_charsmap` = u32 `trie_size`, trie, NUL-terminated pool | E3 (8/8: `trie_size % 1024 == 0`, `4 + trie + pool == len`, last byte 0) | content of trie and pool not decoded |
| `len(pieces) == trainer_spec.vocab_size` | holds 7/8 | **does not hold** for the Chrome model (32100 pieces, vocab_size 32000, 100 extra USER_DEFINED): do not use it as a probe signal or an error |
| Piece id = position in `pieces`; special pieces sit at their `*_id` positions | E3 on 8/8 (e.g. `unk_id=3` in bpe_char has `<unk>` 4th; no_bos has `<unk>` at 2) | |
| Older writers omit `score` of control/unknown pieces, `escape_whitespaces`, and write `self_test_data` | E2 across `tflite-support` (old) vs the others (new) | |
| `bos_id = -1` is stored as a 10-byte varint (u64 2^64-1) | E5 on `no_bos` / `byte_fallback` samples | the view decodes it as -1 |
| An absent `model_type` / id means the proto2 default (UNIGRAM, unk 0, bos 1, eos 2, pad -1) | E5 from the schema; `test_sentencepiece.model` has none of them yet is unigram | |

## SentencePiece Lite (`.spm.fb`)
Evidence: E2 (schema and converter source read raw, 2026-12-23) plus E4 on two **synthetic** samples (`tests/labs/sentencepiece_lite/`, made with flatc 23.5.26 from JSON: the same C++ `FlatBufferBuilder` the converter uses, but not `spm_to_fb` output; the trie and charsmap bytes are placeholders). No producer-made file was found: upstream ships none, and running the pip wheel was not done (a downloaded native binary).

- Layout: a plain FlatBuffer, root offset at 0 and **no file identifier** (`builder.Finish(offset)`, converters.cc l.521, 580). On the samples bytes 4-7 are zero alignment, and the root table sits right after its vtable at 8.
- `ModelProto` is columnar: `pieces:[string]`, then `scores:[float]` (unigram and MAXMATCH) **or** `int_scores:[int]` (BPE merge ranks), `types:[PieceType]`, all of vocabulary length (fbs l.67-80). The special ids live on the model (`unk_id` default 0, `bos_id`/`eos_id`/`pad_id` default -1, fbs l.83, 135-143), not in a trainer spec; the converter starts all four at -1 and sets them from the piece types and names (l.356-421). `NormalizerSpec` keeps `name`, `precompiled_charsmap` (the same blob as in `.model`) and four flags. There is no `TrainerSpec`: training provenance (input paths, vocab size, model prefix) is dropped by the conversion.
- Defaults: the converter does not force defaults, so a field equal to its default is absent (on the unigram sample: `unk_id` 0 and `model_type` UNIGRAM). The view supplies the schema defaults (E4).
- Byte blobs, each `force_align: 8`: `pieces_trie_blob` (always), `prefix_matcher_trie_blob` (USER_DEFINED pieces), `char_bigram_trie_blob` (BPE always; others unless `skip_char_bigrams`), `is_direct_mapping` (BPE with inconsistent merges only). They are prebuilt double-array tries (fbs l.98-111, converters.cc l.466-511), reported as `data`, not decoded.
- The view (`view/sentencepiece_lite.py`, `pparse sentencepiece lite`): `pieces()`, `type_counts()`, `metadata()` (ids, model type, normalizer flags, blob sizes read without loading deferred blobs), `problems()` (what the runtime or `ToFlatbuffer` would refuse: unequal parallel vectors, ids outside the vocabulary, an unknown model type, a vocabulary outside [1, 16,000,000]), and `file_map()` from `view/fbs.extents`: root offset, merged FlatBuffers objects, blob bytes as `data`, zero alignment as `padding`. On both samples nothing is opaque.
- Endianness: the files are endian-dependent (`lite/README.md:165`); only little-endian is handled.

## Open questions / next session
- The charsmap trie and pool stay opaque (~237 KB, 70-99% of small models). Decoding the Darts double-array and the pool strings is optional future work (E0 content); it would raise coverage.
- `.spm.fb`: confirm on a producer-made file (`spm_to_fb` or `sentencepiece>=0.2.3` `convert_to_flatbuffer` on one of the 8 `.model` samples, run in a sandbox the user approves). Check field order, padding, and that a BPE file's `int_scores` equal the `.model` scores truncated to int. The tries are not decoded.
- `.vocab` is a derived text companion; not parsed. A scanner `Claim` pairing `.model` + `.vocab` is not needed (the `.vocab` carries no information beyond the `.model`).
- Third-party writers (converters that patch `ModelProto` in Python, e.g. HF slow-to-fast) not sampled; `UNUSED` pieces and an embedded-NUL piece are untested on bytes. Unknown fields (extension range 200+) are reported as opaque regions (tested with a synthetic field 77).
- The Chrome model's `trainer_spec.input` / `model_prefix` are internal build paths: a privacy note for anyone publishing `.model` files.
- Decision notes. decision-1 (opaque regions/coverage): interim region shape (`kind/name/offset/length/evidence`), only opaque ranges listed; known = size - opaque. decision-2 (dtype registry): no tensors; scores are f32 metadata. decision-3 (Graph view): none.

Priority note: Phase A: status=identified schema=official netron=yes samples=public blockers=none family=none(protobuf tokenizer artifact, no tensors/graph) effort=S

## Test vectors
`known` = size - opaque (charsmap trie + pool); head probe = STRUCTURE on all.

| Sample | Size | Pieces | trainer_spec at | normalizer_spec at | charsmap opaque | Coverage known |
| --- | --- | --- | --- | --- | --- | --- |
| test_sentencepiece.model | 253154 | 1000 | 15571 (24 B) | 15597 | 237535 | 6.2% |
| test_sentencepiece_bpe.model | 251527 | 1000 | 13808 (153 B) | 13964 | 237535 | 5.6% |
| test_sentencepiece_bpe_char.model | 238473 | 79 | 820 (94 B) | 916 | 237535 | 0.4% |
| test_sentencepiece_no_bos.model | 253134 | 1000 | 15514 (61 B) | 15577 | 237535 | 6.2% |
| test_sentencepiece_with_bytefallback.model | 270096 | 2000 (256 BYTE) | 32453 (62 B) | 32517 | 237557 | 12.0% |
| spiece.model | 760289 | 30000 | 522444 (279 B) | 522726 | 237535 | 68.8% |
| testdata_sentencepiece.model | 330106 | 4000 | 60560 (148 B) | 60711 | 237534 | 28.0% (self_test_data at 298271, 31831 B, parsed) |
| Chrome sentencepiece.model | 794346 | 32100 | 555991 (789 B) | 556783 | 237535 | 70.1% |

The unit tests assert the same relations on generated models (`tests/unit/test_sentencepiece_parser.py`). Full parse of the 32100-piece model takes about 1.2 s.
