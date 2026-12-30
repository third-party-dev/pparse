# FORMAT: Android sparse image

Status: complete for reading   Updated: 2026-12-30
(complete = the bytes are those that `simg2img` writes, whole and split, with every kind of chunk)
Blocked: none
Producer(s): `img2simg`, the build of Android, `fastboot` when it splits; firmware of vendors        Extensions: none of its own (`.img`), `.simg`        Issue: yannt-lfp3.32

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| Android, `system/core/libsparse/sparse_format.h` | source | the header and the chunks | facts only |
| `img2simg` and `simg2img` of Debian | seen | everything but checksums and splitting, which `img2simg` doesn't do | `python/tests/test_android_sparse.py` |

## Samples
`fixtures/disks/tiny.simg`, and `split.0.simg` with `split.1.simg`, by `fixtures/generators/android_sparse.py`. No firmware of a vendor was looked at.

## Identification
`3a ff 26 ed`, then the version 1.0 in 4 bytes. A hunt also asks for the usual lengths of the header (28) and of a chunk (12). The end is that of the last chunk: the judge follows about 6 of them that lie far apart, and the parser the rest.

## Structures
All little-endian. **Header** (28): mark (0, 4), version (4, 2 and 6, 2), its own length (8, 2), that of the head of a chunk (10, 2), size of a block (12, 4), number of blocks (16, 4), of chunks (20, 4), CRC-32 of the unpacked data, or 0 (24, 4).

**Chunk** (12, then its data): kind (0, 2), blocks (4, 4), bytes with the head (8, 4).

- `cac1`: the blocks as they are.
- `cac2`: 4 bytes that repeat.
- `cac3`: nothing is said. There is no data.
- `cac4`: a CRC-32 of all that comes before. It has no blocks.

A part of a split image is a whole one, with the size of the whole partition. It has `cac3` for what is in the others.

## Bounds
At most 131,072 runs of one file are read, then the error is `limit`. The chunks are followed once, and what was read is let go.

## Not done
The checksums aren't compared, since that would read all of the partition.
