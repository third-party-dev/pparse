# FORMAT: Android updates (payload.bin)

Status: complete for full updates; incremental ones are listed   Updated: 2026-12-30
(complete = each partition has the bytes that it was made of, for every kind of operation that needs nothing but the package)
Blocked: applying an incremental update needs the partitions of the version before
Producer(s): `delta_generator` and `ota_from_target_files` of Android, since Android 7        Name: `payload.bin`, stored without compression in a ZIP        Issue: yannt-lfp3.40

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| AOSP, `system/update_engine/update_metadata.proto` | schema, Apache 2.0 | header, manifest, kinds of operations up to 13 | facts only; nothing of it is copied |
| AOSP, `scripts/update_metadata_pb2.py` of the branch `android17-release` | generated from the schema | kind 14, `REPLACE_ZSTD` | a number and a name, from a search on the web |
| AOSP, `scripts/update_payload` | program | the manifest of our fixture | compared once, on 2026-12-30: the same partitions, operations and places |

No package of a real device was looked at.

## Samples
`fixtures/boot/payload.bin`, made by `fixtures/generators/android_ota.py`. The tests make others.

## Identification
`CrAU` at 0, `STRUCTURE`, with a version from 1 to 16 and a manifest of at most 32 MiB. Version 2 is read. In a hunt, the manifest has to be readable to its end. The end of the payload is that of its last data or signature, and exact.

## Structures
Header, big-endian: `CrAU` (0), version (4, 8), length of the manifest (12, 8), length of the signature of both (20, 4). Then the manifest, that signature, and the data of all operations. Places of data count from there. The signature of all is behind the data.

The manifest is a message of Protocol Buffers. The parser reads these fields itself, so that it needs no schema:

| Message | Fields |
| --- | --- |
| manifest | 3 size of a block, 4 and 5 place and length of the last signature, 12 minor version, 13 partitions, 14 the newest version that may be replaced (time), 15 groups, 16 partial |
| partition | 1 name, 6 and 7 what it was and will be (1 size, 2 SHA-256), 8 operations, 17 version |
| operation | 1 kind, 2 and 3 place and length of its data, 6 blocks that it writes (1 first, 2 number), 8 SHA-256 of its data |
| groups | 1 a group (1 name, 2 size, 3 partitions) |

| Kind | Name | Needs the version before |
| --- | --- | --- |
| 0, 1, 8, 14 | `REPLACE`, with bzip2, xz, zstd | no |
| 6, 7 | `ZERO`, `DISCARD` | no |
| 2, 3 | `MOVE`, `BSDIFF`, no longer used | yes |
| 4, 5, 10 | `SOURCE_COPY`, `SOURCE_BSDIFF`, `BROTLI_BSDIFF` | yes |
| 9, 11, 12, 13 | `PUFFDIFF`, `ZUCCHINI`, `LZ4DIFF_BSDIFF`, `LZ4DIFF_PUFFDIFF` | yes |

One operation can write to several places, one after the other. What its data doesn't fill is zeros, if it isn't packed.

## Limits
- An operation that unpacks to more than 16 MiB isn't read beyond that. Android makes 2 MiB of each.
- 131,072 pieces for all partitions together.

## Not done
- Incremental updates aren't applied, and neither is what they have in them of a partition shown. Kinds that aren't known count as such.
- Hashes and signatures aren't compared.
- Packages from before Android 7, with `system.new.dat.br` and `system.transfer.list`, need Brotli. They are ordinary files in the ZIP.
