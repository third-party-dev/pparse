# FORMAT: litertlm

Status: graph   Updated: 2026-12-16
Blocked: none
Producer(s): `litert-lm-builder`, `litert-lm pack` (Google AI Edge LiteRT-LM); `litert-lm-peek` inspects and unpacks        Extensions: `.litertlm`        Backlog: TASK-94

Resolution: LiteRT-LM is Google's **on-device LLM bundle**: a fixed 32-byte prefix, a FlatBuffers header
(`LiteRTLMMetaData`) that lists typed sections by byte range, and the sections themselves (TFLite models,
tokenizers, protobuf metadata, external TFLite weights, ...). It is a container whose children are other
formats pparse already tracks (TFLite TASK-77, SentencePiece TASK-60) plus protobuf. Named only as a sibling in
FORMAT-mediapipe.md and FORMAT-tflite.md before. Found missing by the Netron gap list (TASK-81).

Priority note: Phase A: status=researched schema=official netron=yes samples=none blockers=none family=partitioned container (+FlatBuffers header) effort=S

## Sources
| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| https://raw.githubusercontent.com/google-ai-edge/LiteRT-LM/main/schema/core/litertlm_header_schema.fbs (accessed 2026-12-09; 3895 bytes, sha256 365dc2116134...) | official | the whole header schema: primitive wrapper tables, `union VData`, `KeyValuePair`, `SystemMetadata`, `enum AnySectionDataType:ubyte`, `SectionObject`, `SectionMetadata`, `LiteRTLMMetaData` (`root_type`, l.172); section alignment rule in the comment above `SectionObject` | Apache-2.0 (Google AI Edge Authors, 2025). No `file_identifier` |
| https://raw.githubusercontent.com/google-ai-edge/LiteRT-LM/main/schema/core/litertlm_header.h (accessed 2026-12-09) | official | the **fixed prefix layout** (l.41-54), version constants `LITERTLM_MAJOR/MINOR/PATCH_VERSION = 1.9.0` (l.37-39), `kSectionSha256Key = "sha256"` (l.61), `CreateKeyValuePair` helpers | same repo, Apache-2.0 (GitHub API: Apache-2.0, last push 2026-12-09) |
| https://raw.githubusercontent.com/google-ai-edge/LiteRT-LM/main/docs/litert_lm_builder.md (accessed 2026-12-09) | official | builder/peek CLIs, default of moving TFLite weights into `TFLiteWeights` sections at the end of the file, `--weights-in-model-graph`, `uuid`/`creation_timestamp` system metadata, `SOURCE_DATE_EPOCH` | the tools double as an **oracle** (`litert-lm-peek --dump_files_dir`) |
| other files in the same repo `schema/core/`: `litertlm_read.cc`, `litertlm_print.cc`, `litertlm_section.h`, `litertlm_section_info.cc`, `litertlm_utils.cc` | official | reader and writer logic | listed from the repo tree, **not read** |
| Netron `source/litertlm.js` (143 lines), `source/litertlm-schema.js` (206), `source/litertlm-proto.js` (1131) (local checkout 280e6cc7, accessed 2026-12-09) | RE (third-party reader) | detection `LITERTLM` at 0 and length >= 32 (`litertlm.js:9-19`), version u32 x3 at 8/12/16, FlatBuffers read at offset 32, section dispatch (l.40-87: TFLiteModel -> tflite reader, SP_Tokenizer -> sentencepiece reader, LlmMetadataProto -> `LlmMetadata` protobuf) | MIT. Registered `['.litertlm']`, signature `/^LITERTLM/` at `view.js:7282`. Netron ignores the header end offset, the other section types and the section hashes |

Netron reader: yes.

Layout pinned to upstream commit e03e442471f13e8f2ccedd0e170bc7eb92ac5576, accessed 2026-12-16.
The [C++ reader](https://github.com/google-ai-edge/LiteRT-LM/blob/e03e442471f13e8f2ccedd0e170bc7eb92ac5576/schema/core/litertlm_read.cc)
caps the metadata end offset at 16 KiB and validates section ranges after
sorting by offset, rejecting overlaps. The [writer](https://github.com/google-ai-edge/LiteRT-LM/blob/e03e442471f13e8f2ccedd0e170bc7eb92ac5576/schema/core/litertlm_writer.cc)
and [externalizer](https://github.com/google-ai-edge/LiteRT-LM/blob/e03e442471f13e8f2ccedd0e170bc7eb92ac5576/python/litert_lm_builder/externalize_tflite_flatbuffer.py)
provide evidence for padding and weight references. Apache-2.0.

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| SemVer in the prefix; current 1.9.0 | LiteRT-LM main (2026-12-09) | the schema comment: "pure section additions constitute a minor version bump", sections "cannot be re-ordered and or removed unless the major version is bumped" | 1.2, 1.5, 1.9 public samples |

Section types known now (`AnySectionDataType`): 0 NONE, 1 GenericBinaryData, 2 Deprecated, 3 TFLiteModel, 4 SP_Tokenizer, 5 LlmMetadataProto, 6 HF_Tokenizer_Zlib, 7 TFLiteWeights, 8 EmbeddingMetadataProto, 9 ExecutorMetadataProto, 10 Text2SpeechMetadataProto, 11 Speech2TextMetadataProto, 12 Text2ImageMetadataProto, 13 Any2AnyMetadataProto. Which minor version added which is not mapped (the git history was not read).

## Samples
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| test_hf_tokenizer.litertlm | f1688bb2bdf7d9e8c40efd49a068f0ec3b9b3b0736ff7e71f9b959922c97ba5a | 32768 | 1.2.0 | upstream schema/testdata | Apache-2.0 | upstream fixture |
| dummy_audio_no_mask.litertlm | fdcfb591212a553d3a10b9e2bd86869e3f4d3e0591f4a1f50d1da817545ada53 | 18424 | 1.5.0 | upstream runtime/testdata | Apache-2.0 | upstream fixture |
| test_lm_tflite_weights.litertlm | 7d531e3b27ee02391aced3f2fc94d47e73a677f9b00bfd4135bc2f4cd2f365a4 | 966144 | 1.9.0 | upstream runtime/testdata | Apache-2.0 | upstream fixture, offline lab only |

All samples were obtained at the pinned revision. Splitting at byte 32 and
the prefix's end offset gives an identifier-less buffer that decodes with
`flatc --strict-json --raw-binary -t litertlm_header_schema.fbs -- metadata.bin` (E5).

## Schema and family
- Schema: official `.fbs`, Apache-2.0, shippable under `data/fbs/litertlm/` (3895 bytes). Protobuf metadata messages (`LlmMetadata` etc.): Netron carries `litertlm-proto.js`; the upstream `.proto` path was not located in this pass.
- Netron reader: yes.
- Family (§4): partitioned proprietary container with a FlatBuffers header; closest parser to copy for the section table is `lazy/om` (partition table to unloaded children); the header itself is a `lazy/flatbuffers` schema-as-data parse.

## Identification
- Magic / signature (from source, E5-from-source): ASCII `LITERTLM` at offset 0.
- Cheap structural checks (<=4 KiB head): size >= 32; u32 major/minor/patch at 8/12/16 (major 1 so far); u64 `header_end` at 24 with 32 < header_end <= file size; the FlatBuffers root offset u32 at 32 lands inside [32, header_end).
- Distinguish from: nothing with the same magic; its child sections are TFLite (`TFL3` at 4 inside the section), SentencePiece (protobuf, no magic), zlib stream.
- Probe design: Rank.STRUCTURE (magic plus header_end check); version into `Match.reason` ("LiteRT-LM v1.9.0").

## File map
| Offset | Length | Name | Encoding | Evidence |
| --- | --- | --- | --- | --- |
| 0 | 8 | magic | ASCII LITERTLM | E5 |
| 8 | 12 | version | u32 major, minor, patch | E5 |
| 20 | 4 | reserved/padding | all zero in three samples | E5 prefix, E3 fill |
| 24 | 8 | header_end | u64, absolute within bundle | E5 |
| 32 | header_end - 32 | metadata | LiteRTLMMetaData | E5 |
| section begin | end - begin | typed section | per section type | E4 |
| between sections | variable | alignment gap | all zero in three samples | E3 |
| after final section | optional | trailer | tokenizer sample pads to 32768 | E3 |

All integer fields are little-endian. Nonempty sections start at 16 KiB
boundaries on the public samples. The reader validates sorted range
overlap independently of the metadata's order. Gaps with unverified
alignment or nonzero bytes are opaque. Zero-length sections have no payload.

## Structures
`LiteRTLMMetaData` (root): 0 system_metadata:SystemMetadata, 1 section_metadata:SectionMetadata.
`SystemMetadata`: entries:[KeyValuePair] (required). `KeyValuePair`: key:string, value:VData (union; tables wrapping UInt8 1, Int8 2, UInt16 3, Int16 4, UInt32 5, Int32 6, Float32 7, Bool 8, StringValue 9, UInt64 10, Int64 11, Double 12).
`SectionMetadata`: objects:[SectionObject] (required). `SectionObject`: 0 items:[KeyValuePair] (optional; holds `sha256` as a 64-char lowercase hex StringValue over exactly [begin_offset, end_offset), all zeros = no hash recorded), 1 begin_offset:u64, 2 end_offset:u64, 3 data_type:AnySectionDataType (ubyte). Extent: `end_offset - begin_offset` (a range, so it must be checked against `header_end`, file size and the alignment rule).

The `HF_Tokenizer_Zlib` payload begins with an LE u64 decoded length,
followed by a zlib stream. The 1.2 fixture declares and decodes to 273
bytes (E5, upstream reader and zlib validation). The upstream reader caps
the decoded length at 1 GiB.

## Tensors
The TFLite child provides tensor metadata and inline bytes. In the 1.9.0
bundle, `Tensor.external_buffer` resolves by `ExternalBuffer.id` (e.g.
2147483648), and `ExternalBuffer.group` indexes the group-name vector.
`tflite_weights` selects the weights section with the TFLite model's
`model_type`. `tflite_weights:<model_type>` selects the named owner
section, including shared weights across models. Add `ExternalBuffer.offset`
to that section's beginning and bound `length` by its end (E5 schema and
E4 consistent ranges). Offsets of zero are omitted by FlatBuffers.

## Graph
Not in this container; each `TFLiteModel` child has its own graph (TASK-77).

## Provenance metadata
`system_metadata` key/value pairs (builder: `Authors`, `uuid`, `creation_timestamp`, user `--str` entries), the version triple, the `LlmMetadataProto` section (model/LLM parameters, tokenizer settings; Netron prints its non-default fields), per-section `items` (sha256 and others).

## Companion files and dependencies
- None as separate files. Child formats: TFLite (`lazy/flatbuffers` + `data/fbs/tflite`), SentencePiece `.model` (protobuf, TASK-60), `HF_Tokenizer_Zlib` (zlib-compressed Hugging Face tokenizer JSON: zlib codec exists; JSON parser exists), typed protobuf metadata (upstream `runtime/proto`, packaged as descriptors), `TFLiteWeights` (raw weight bytes).
- Sections are **child extractions** over (begin_offset, end_offset) and go through the scanner, like archive members.
- No new `pparse-cont:` task needed.

## Schemas
Pinned FlatBuffers schema and reflection JSON under `data/fbs/litertlm/`. The metadata protobuf sources and regeneration script are packaged under `data/proto/litertlm/`.

## Inferences
| Claim | Evidence | Counter-evidence checked |
| --- | --- | --- |
| The header is a 32-byte prefix followed by FlatBuffers, with `header_end` at byte 24. | E5-from-source: C++ constants in the official header; Netron opens the FlatBuffer at 32 (`litertlm.js:31`) and reads the version at 8/12/16 (l.27-29), which agrees. | Netron never reads `header_end` |
| Section data starts are 16 KiB aligned. | E5 schema and E4 sample range maps. | The final section may end at EOF without trailing alignment. |

## Open questions / next session

- Map each minor version to its section additions.
- Collect more public bundles to measure variants of section alignment and
  unknown section types. Keep gaps opaque unless fill and extents agree.

## Test vectors

| Bundle | header_end | Section offsets and lengths | Coverage by wrapper, sections and validated gaps |
| --- | --- | --- | --- |
| tokenizer | 240 | 16384 + 163 | 32768/32768 |
| dummy audio | 416 | 16384 + 2040 | 18424/18424 |
| external weights | 1976 | 16384 + 40; 32768 + 51080; 98304 + 374328; 475136 + 50720; 540672 + 330106; 884736 + 32000; 917504 + 768; 933888 + 32256 | 966144/966144 |

Coverage here is container-level. The TFLite, tokenizer and protobuf parsers
describe structure and coverage within their respective children.
