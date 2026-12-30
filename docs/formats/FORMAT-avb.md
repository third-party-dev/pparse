# FORMAT: Android's verified boot

Status: complete, without verifying anything   Updated: 2026-12-30
(complete = all that `avbtool info_image` prints)
Blocked: none
Producer(s): `avbtool`; every device since Android 8        Extensions: `.img`        Issue: yannt-lfp3.39

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| AOSP, `external/avb` (`libavb/avb_*.h`, `avbtool.py` 1.2.0) | source, MIT | all structures | facts only |
| `avbtool.py` 1.2.0 | program | partitions with a tree of hashes and with one hash, and a `vbmeta.img` with all kinds of descriptors | compared once, on 2026-12-30: the same values as in `info_image` |

No image of a real device was looked at.

## Samples
`fixtures/boot/vbmeta.img` and `recovery.img`, made by `fixtures/generators/android_boot.py`, with a key and a signature that are made up. `avbtool info_image` reads both.

## Identification
`AVB0` and version 1 at 0, `STRUCTURE`: sizes that are multiples of 64, places inside of them, and 80 zeros at the end of the header. The end is exact. A partition has `AVBf` 64 bytes before its end, but is identified by what is at its start. A hunt finds the description and the footer as two things: the footer says where the description is, but not where the partition begins.

## Structures
Numbers are big-endian.

**Header**, 256 bytes: `AVB0` (0), version (4, 4 and 4), size of the block with hash and signature (12, 8) and of the one behind it (20, 8), algorithm (28, 4: 0 none, 1 to 3 SHA-256 with RSA of 2048, 4096 and 8192 bits, 4 to 6 the same with SHA-512). Then place and size (8 each) of the hash (32) and of the signature (48) in the first block, and of the key (64), its metadata (80) and the descriptors (96) in the second one. Rollback index (112, 8), flags (120, 4: 1 no trees of hashes, 2 no verification), place of the rollback index (124, 4), a text (128, 48).

**Descriptors:** kind (0, 8), length of what follows (8, 8; a multiple of 8). Lengths of texts come first, and the texts are at the end, one behind the other.

| Kind | What | Fields |
| --- | --- | --- |
| 0 | a property | lengths of key (16, 8) and value (24, 8); both have a zero behind them (32) |
| 1 | a tree of hashes for dm-verity | version (16, 4), size of the image (20, 8), tree (28 and 36, 8 each), blocks of data and of hashes (44, 48), roots of the error correction (52), its place and size (56 and 64, 8 each), algorithm (72, 32), lengths of name, salt and digest (104, 108, 112), flags (116), texts (180) |
| 2 | the hash of a whole image | size (16, 8), algorithm (24, 32), lengths (56, 60, 64), flags (68), texts (132) |
| 3 | arguments of the kernel | flags (16, 4), length (20, 4), text (24) |
| 4 | another partition with a description of its own | place of its rollback index (16, 4), lengths of name (20, 4) and key (24, 4), texts (92) |

**Footer**, 64 bytes: `AVBf` (0), version (4, 4 and 4), size of the image (12, 8), place (20, 8) and size (28, 8) of the description, 28 zeros. In a partition, the image comes first, then its tree of hashes and the error correction, then the description, each at a multiple of 4096.

**Key:** bits (0, 4), a number for Montgomery's method (4, 4), the modulus, and R squared. Its SHA-1 over all of that is what `avbtool` prints: with it one sees whether an image has the public test key.

## Not done
Hashes and signatures aren't compared. A newer kind of descriptor has its number as `type`, and its bytes.
