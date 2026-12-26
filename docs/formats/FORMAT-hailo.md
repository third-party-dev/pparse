# FORMAT: hailo

Status: metadata   Updated: 2026-12-17
Blocked: none for the verified HEF/HN and quantized plain-tar HAR; other HAR states need samples
Producer(s): Hailo Dataflow Compiler (DFC, `hailo` CLI / `ClientRunner`), Hailo Model Zoo (`hailomz`)
Extensions: `.hef`, `.har`, `.hn`, `.metadata.json` (HAR member), `.npz` / `.q.npz` / `.fpo.npz` (HAR members)
Backlog: TASK-38

**Identity resolution.** "hailo" is a family of three distinct artifacts, not one format:

1. **HEF** (Hailo Executable Format, `.hef`): compiled, device-loadable binary. Big-endian fixed header
   with magic `01 48 45 46` ("\x01HEF"), then a protobuf message (`ProtoHEFHef`, schema public in HailoRT),
   then an opaque CCWS blob (compiled firmware/config words), in v3 also padding and "additional info"
   (external resources). Read by HailoRT (open source, MIT).
2. **HAR** (Hailo Archive, `.har`): DFC working archive. A tar (community-stated, unconfirmed whether
   gzip-compressed) holding `<name>.metadata.json`, the `.hn` graph, `.npz` weights per model state and,
   once compiled, the HEF.
3. **HN** (`.hn`, also `<name>.native.hn` / `<name>.fp.hn`): JSON graph description (`name`, `net_params`,
   `layers`), the network IR inside a HAR.

Correction to `ident/extensions.py` (entry `'hailo'`, lines 302-314): it lists `.hn`, `.har`, `.metadata.json`
(the set Netron registers) but not `.hef`, while its note talks about HEF. Netron has **no HEF reader**; the
`.hef` extension and magic should be added to ident. `.metadata.json` is normally a HAR member, not a
standalone deliverable.

## Sources

All accessed 2026-12-04.

| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| HailoRT `hailort/libhailort/src/hef/hef_internal.hpp` (raw.githubusercontent.com/hailo-ai/hailort/master/...) | official (vendor code) | HEF header structs v0-v3 (lines 117-153), `HEADER_MAGIC 0x01484546` and versions 0-3 (lines 181-185), external-resource chunk info (lines 193-201) | MIT (hailort/LICENSE, "Copyright (c) 2019-2026 Hailo Technologies Ltd.") |
| HailoRT `hailort/libhailort/src/hef/hef.cpp` | official | header validation per version (lines 386-445), big-endian conversion of header fields (lines 486-524), offset of CCWS section per version (lines 553, 570, 581, 593), protobuf parse bounded by `hef_proto_size` (line 618) | MIT |
| HailoRT `hailort/libhailort/hef.proto` (1088 lines) | official schema | `ProtoHEFHef` root (lines 5-13), `ProtoHEFExternalResource` (15-20), `ProtoHEFHeader` (96-112), `ProtoHEFHwArch` enum (115-133), `ProtoHEFDataType`/`ProtoHEFFormatType` (403-413), network groups, contexts, actions, NMS ops | proto3, `LITE_RUNTIME`; MIT; shippable |
| Netron `source/hailo.js` (local checkout dd82f5d), marked "Experimental" (line 1) | RE with evidence (third-party reader) | `.hn` detection: JSON with `name`, `net_params`, `layers` (lines 258-265); `.metadata.json` detection: JSON with `state`, `hn` (lines 266-271); HAR member resolution `<basename>.metadata.json` -> `metadata.hn` -> `<basename>{.npz,.fpo.npz,.q.npz}` by `state` (lines 296-337); npz key pattern `<scope>/<layer>/<param>:<n>` with params `kernel`, `bias`, `input_activation_bits`, `output_activation_bits`, `weight_bits`, `bias_decomposition` (lines 317-335) | MIT |
| Netron `source/view.js:7336` | RE | registers `./hailo` for `.hn`, `.har`, `.metadata.json`; `.har` itself is opened via Netron's generic gzip/zip/tar archive sniffing (view.js:6968-7012), the reader then sees members | MIT |
| Netron `source/hailo-metadata.json` | RE | 177 layer-type entries (op names, attribute visibility) for HN | MIT; usable as an op-name list |
| community.hailo.ai/t/i-d-like-to-extract-hn-and-npz-from-har/17255 (user Klaus_Koschinsky, 2025-08-19) | folklore (forum) | "HAR (Hailo Archive Files) are just tar files" | not staff-confirmed |
| community.hailo.ai/t/har-infer-on-raspberry-pi/4875 (same user, 2024-10-11) | folklore | rename HAR to `.tar.gz` to extract; states Hailo Model / Quantized / Compiled; `hailo har info`, `hailo har extract --hef-path` | contradicts plain tar re: gzip (renaming proves little) |
| developer.ridgerun.com wiki "Hailo Dataflow Compiler" | secondary | HAR "compressed file" containing HN (JSON) and NPZ weights; HEF = compiled binary | describes DFC docs |
| github.com/hailo-ai/hailo_model_zoo `docs/public_models/HAILO8/HAILO8_classification.rst` | official | public HEF download URLs (S3) | MIT repo; model weights per-model licenses |

Not used: Hailo Developer Zone DFC user guide (login-gated; not read).

## Versions

| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| HEF header v0 | old HailoRT/DFC | header 32 B: magic, version, proto_size, reserved u32, MD5[16] over proto (hef_internal.hpp:121-124, hef.cpp:386-400) | none |
| HEF header v1 | | 28 B: crc32 u32, ccws_size u64, reserved u32; file = header + proto + ccws (hef.cpp:402-417) | none |
| HEF header v2 | DFC 3.34.0 (sample) | 44 B: xxh3_64 u64, ccws_size u64, 2x reserved u64 (hef.cpp:419-441) | hardnet39ds.hef (E5, see Inferences) |
| HEF header v3 | newer DFC (unconfirmed which) | 56 B: xxh3_64, ccws_size_with_padding, hef_padding_size u32, additional_info_size u64, proto_xxh3_64, reserved; CCWS 4 KiB-aligned; external resources (hef_internal.hpp:136-144, hef.cpp:593) | none checked |
| `ProtoHEFHeader.version` (proto field 4) | | protobuf-level "format version of the hef file" (hef.proto:107-108); value 5 in sample | |
| HAR / HN | DFC versions; `metadata.sdk_version` (Netron hailo.js:39) | model `state`: (default) / `fp_optimized_model` / `quantized_model` / `compiled_model` (hailo.js:309-314) | none |

## Samples

| File | sha256 | Size | Version | Source | License | Produced by |
| --- | --- | --- | --- | --- | --- | --- |
| hardnet39ds.hef (hailo8) | not computed (only 4 KiB head+tail read) | 4,276,016 B | HEF v2, SDK 3.34.0 | https://hailo-model-zoo.s3.eu-west-2.amazonaws.com/ModelZoo/Compiled/v2.20.0/hailo8/hardnet39ds.hef | Model Zoo (MIT repo; model weights per upstream) | Hailo Model Zoo v2.20.0 |
| Many other `.hef` | | 1-100+ MB | | same S3 bucket, listed in `docs/public_models/HAILO*/*.rst` | | |
| `.har` / `.hn` | | | | public SDK 5.3.0 quantized HAR with HN members (see below) | | DFC `hailo parser onnx ...` (registration-gated toolchain) |

## Schema and family

- Schema: **official** for HEF (`hef.proto`, proto3, MIT, shippable under `data/proto/`). HN: no published
  schema; Netron's `hailo-metadata.json` gives op names/attribute hints (MIT). HAR: none (tar layout).
- Netron reader: yes for `.hn` / `.har` / `.metadata.json` (`source/hailo.js`, experimental); **no** for `.hef`.
- Family (§4): none fits cleanly.
  - HEF: fixed BE header + protobuf + opaque blob; copy `lazy/om` style (header + regions) and reuse
    `lazy/protobuf` with the shipped `hef.proto` for the proto region.
  - HAR: "Compressed/archived wrapper" (`lazy/tar`, maybe `lazy/gzip`) with members handled by `lazy/json`
    (`.hn`, `.metadata.json`), `lazy/zip` (`.npz`; NPY members need TASK-54 numpy) and the HEF parser.

## Identification

- HEF magic: `01 48 45 46` at offset 0 (u32 BE `0x01484546`) (hef_internal.hpp:181; observed on sample, E5).
- HEF cheap checks (head only): u32 BE version at 4 in {0,1,2,3}; u32 BE `hef_proto_size` at 8;
  header size by version 32/28/44/56; `header_size + proto_size + ccws_size (+ additional_info_size for v3) == file size`
  (hef.cpp:394, 411, 437); first proto byte at header end is `0x0a` (field 1 `header`, LEN) followed by
  `08 <hw_arch>`, `10 <timestamp>`, `1a <len> <sdk_version_str>` (observed).
- HAR: tar (`ustar` at 257) or gzip (`1f 8b` at 0) - unresolved; then member names ending
  `.metadata.json` / `.hn` / `.npz`. Rank: STRUCTURE on members, EXTENSION on `.har`.
- HN: JSON object with keys `name`, `net_params`, `layers` (hailo.js:263). `.metadata.json`: JSON with `state`
  and `hn` (hailo.js:269).
- Distinguish from: HTTP Archive `.har` (JSON, starts `{"log"`), Hadoop Archive `.har` (directory);
  generic `.npz` (Netron filters npz/onnx/json matches when hailo matched, hailo.js:15-23).
- Probe: HEF Rank.MAGIC; HN/metadata Rank.STRUCTURE (JSON keys); HAR Rank.EXTENSION + member structure.

## File map

HEF, from sources (v2 confirmed on sample sizes, E4):

| Offset | Length | Name | Type/Encoding | Evidence | Parsed? |
| --- | --- | --- | --- | --- | --- |
| 0 | 12 | common header: magic, version, hef_proto_size | 3x u32 BE | hef_internal.hpp:147-152, hef.cpp:486-488; E5 | - |
| 12 | 20/16/32/44 (v0/v1/v2/v3) | version-specific header | BE ints | hef_internal.hpp:120-145, hef.cpp:498-524 | - |
| hdr_size | hef_proto_size | `ProtoHEFHef` | protobuf | hef.cpp:618; E5 (header msg decoded) | - |
| v3 only | hef_padding_size | padding to 4 KiB | | hef_internal.hpp:138; unconfirmed | - |
| after proto(+pad) | ccws_size | CCWS | opaque (compiled config words, loaded to device) | hef.cpp:570/581/593 | opaque |
| v3 only | additional_info_size | external resources (`ProtoHEFExternalResource` offset/size/name/xxhash) | opaque / named chunks | hef.proto:15-20, hef_internal.hpp:193-201; unconfirmed | - |

HAR: not covered in breadth pass (member list from Netron only, see Companion files).

## Structures

HEF header: see File map; field widths from `#pragma pack(1)` structs (hef_internal.hpp:117-153), all
big-endian (hef.cpp:486-524). Integrity: v0 MD5, v1 CRC32, v2/v3 XXH3-64 over the residue after the
header; v3 optionally `proto_xxh3_64bits` over the proto only (hef.cpp:594-597).
XXH3 is not stdlib: checksum verification is optional (codec-layer rule §1.5). Further structures: not covered in breadth pass.

## Tensors

- HEF: weights are compiled into CCWS (opaque); proto carries I/O stream/layer metadata, shapes
  (`ProtoHEFTensorShape`, hef.proto:415), formats `UINT8`/`UINT16` (hef.proto:403-413), quantization info and NMS op
  params - details not covered in breadth pass.
- HAR: weights in `.npz` (numpy, zip of `.npy`) keyed `<scope>/<layer>/<param>:<n>.npy`; quantized states add
  `weight_bits`, `input_activation_bits`, `output_activation_bits`, `bias_decomposition` (hailo.js:317-335).
  dtype from NPY headers. HN layers carry `input_shapes`/`output_shapes` (hailo.js:76, 142, 166).

## Graph

- HN: `layers` is a dict keyed by layer name; each has `type` (`input_layer`, `output_layer`, op types from
  hailo-metadata.json), `input`/`output` name lists, `input_shapes`/`output_shapes`, `params` (incl. fused
  `activation`), `original_names` (hailo.js:67-190). Edges by name; flat graph.
- HEF: network groups -> contexts -> operations/actions/triggers (hef.proto:478-700): a device execution plan,
  not an op graph; post-processing ops (NMS, argmax, softmax) explicit. Not covered further.

## Provenance metadata

- HEF `ProtoHEFHeader`: `hw_arch` (enum), `timestamp`, `sdk_version_str`, `sdk_version`, `version`,
  `strict_runtime_min_version` (hef.proto:96-112).
- HAR `.metadata.json`: `state`, `hn`, `sdk_version` (hailo.js:39-43, 269). HN `original_names` link layers to source framework.

## Companion files and dependencies

- HAR members (Netron hailo.js:296-337): `<base>.metadata.json` -> `metadata.hn` names the `.hn` member;
  weights `<base>.npz` / `<base>.fpo.npz` / `<base>.q.npz` by state; compiled HAR also contains the HEF
  (forum: `hailo har extract --hef-path`). Other members unknown.
- Containers: tar, gzip, zip, json, protobuf all have pparse parsers; NPY members depend on TASK-54 (numpy,
  a format task, not a container). **No `pparse-cont:` task needed.**

## Schemas

Candidate: ship `hef.proto` (HailoRT, MIT) under `data/proto/` with a generated descriptor. Not done in this pass.

## Inferences

- HEF header v2 layout and BE byte order: sample head = `01 48 45 46 | 00 00 00 02 | 00 12 dd 64 | xxh3 64-bit |
  00..00 2e 61 a0 (ccws_size 3,039,648) | 2x reserved 0`. 44 + 1,236,324 + 3,039,648 = 4,276,016 = HTTP
  Content-Length. **E4** (sizes tile the file).
- Proto region starts at offset 44 and its first field decodes with hef.proto as `ProtoHEFHeader` (19 bytes):
  `hw_arch=1` (`PROTO__HW_ARCH__HAILO8P`, although the file sits under `hailo8/`), `timestamp=1779775937956`
  (plausible as Unix ms = 2026-05-26, unconfirmed unit), `sdk_version_str="3.34.0"`, `version=5`; next field
  is 2 (`network_groups`, LEN). **E5** for the header message.
- Tail 4 KiB: binary CCWS data, no trailer structure seen (E1 negative: nothing recognisable).

## Open questions / next session

- Check additional HAR states and whether any producers write gzip-compressed archives.
- Obtain v0/v1 producer samples and v3 samples with named resource entries.
- Check the unit of the protobuf timestamp and the meaning of the Hailo8P architecture selector in the Hailo8 zoo sample.
- Investigate CCWS structure and validate stored integrity hashes where supported.

## Test vectors

hardnet39ds.hef (v2.20.0/hailo8): header v2, proto_size 1,236,324 @44, CCWS 3,039,648 @1,236,368, size 4,276,016.
Coverage and stream details are recorded below.

Priority note: Phase A: status=identified schema=official netron=yes samples=public blockers=toolchain:hailo-dfc(HAR samples) family=none(HEF hdr+protobuf+blob; HAR tar of JSON+npz) effort=M

## Full-sample verification (2026-12-17)

- `hardnet39ds.hef` SHA-256
  `ffcd6f66f7d97830263d3a81c60377b98600c5f9dff69724dea70b6e22b31d93`.
  Protoc consumed exactly the declared 1,236,324-byte protobuf, with one
  header and one network group (E5). Header plus protobuf covers 28.91%
  of the file. HailoRT's packed v3 header size is **56**, including the
  common 12 bytes. Its CCWS stored size includes the pre-CCWS alignment bytes.
- [Public quantized HAR](https://huggingface.co/chibifire/hailo-ugen300-artifacts/blob/main/mezo/m.har),
  repository marked Apache-2.0, 2,119,680 bytes, SHA-256
  `ebead06b0a2e0359909f3a321730585e34467339b68d9b755410999bb883a6fa`.
  Plain tar with eleven entries (E4), manifest `tiny.metadata.json`, SDK
  5.3.0, target `hailo10h`. Manifest fields explicitly name `tiny.hn`
  and `tiny.q.npz` (`params_translated`), plus native and optimized
  variants, statistics, a model script and original-model metadata.
  The primary HN version is 1.0 and includes four layers. Other HAR
  states and compressed variants remain to be verified.

## Implemented support

`data/proto/hef.proto` comes from MIT-licensed libhailort; the local
`hailort` package declaration namespaces the descriptor without changing
the wire encoding. Regenerate it with
`protoc -I src/thirdparty/pparse/data/proto --descriptor_set_out=src/thirdparty/pparse/data/proto/hef.pb hef.proto`.
The [HailoRT README](https://github.com/hailo-ai/hailort#licenses) documents
the libhailort license.

A second [public HEF](https://huggingface.co/chibifire/hailo-ugen300-artifacts/blob/main/mezo/lad_base.hef)
from SDK 5.3.0 is v3, 114688 bytes, SHA-256
`0eb665aeeac4259b6cea9e52a11c2b13479a2854b9da1f6a4cdacece39705029`.
A 56-byte header and 3471-byte protobuf end at 3527. The 569 zero bytes take
CCWS to offset 4096. CCWS covers 107088 bytes, then a 3504-byte resource
section ends at EOF (E4). The protobuf has no named resource descriptors
in this sample. Header, protobuf and alignment cover 3.57% of the file.
The view reads both samples' legacy context stream shapes, and resolves
pad edges when newer protobufs supply explicit operations. The v0 and v1
headers are covered by schema-backed synthetic vectors.

For the measured HAR, the scanner and view use the existing tar parser.
The manifest names the HN and the selected NPZ. The view resolves all
three HN layer edges and independently verified all 73 NPZ array payloads.
The HEF view reports stored checksums and keeps CCWS and additional resources
as bounded ranges. HEF checksum verification remains open.

Follow-up `yannt-o3b` tracks further version samples, named resources, integrity
checks and additional HAR states.
