# FORMAT: CUDA fatbinary

Status: metadata · Updated: 2026-12-18 · Beads: yannt-5bv.19

CUDA fatbinaries bundle GPU code images. They can be standalone `.fatbin`
files, contents of ELF `.nv_fatbin` sections, or embedded in TensorRT
[`NGNE` and `NAEL`](FORMAT-tensorrt.md#cuda-fatbinaries-inferred-e4).
The format has no tensor table or model graph.

## Sources and schema

| Source (accessed 2026-12-18) | Evidence | License or terms |
| --- | --- | --- |
| [NVIDIA nvFatbin](https://docs.nvidia.com/cuda/nvfatbin/) and [CUDA Binary Utilities](https://docs.nvidia.com/cuda/cuda-binary-utilities/) | Official image types and listing/extraction oracle | NVIDIA documentation |
| [LLVM DeviceOffload.cpp](https://clang.llvm.org/doxygen/DeviceOffload_8cpp_source.html) | Working uncompressed PTX producer and framing field offsets | Apache-2.0 with LLVM exceptions |
| [CUDA fatbin decompression](https://github.com/n-eiling/cuda-fatbin-decompression/blob/master/fatbin-decompress.c) | Independent evidence for legacy compression flag | Repository source, consulted for layout facts |
| [cuobjdump layout analysis](https://github.com/aresbit/re-gpu-skill/blob/main/fatbin/FORMAT_SPECIFICATION.md) | Independent report on extended headers and newer compression flag | Repository source, consulted for layout facts |
| [Netron](https://github.com/lutzroeder/netron) | TensorRT envelope context. No standalone CUDA fatbin reader identified | MIT |

The public API describes image types. The byte layout uses hand-written
little-endian framing with bounded payloads, with no shipped schema.

## Identification and versions

The observed bundle signature is LE `0xba55ed50` at offset 0. The observed
outer version is 1 and the first entry begins at byte 16 (E4). Match
structurally when the total fits the extraction and the first record fits
the declared body. Verify entry tiling when the whole bundle is in the probe
window. The observed entry version is `0x0101`. CUDA wrapper and alternate
magics need separate samples and layout evidence.

## File map and structures

| Offset | Width | Field | Evidence |
| --- | --- | --- | --- |
| 0 | 4 | Magic | E4 |
| 4 | 2 | Version | E4 |
| 6 | 2 | Bundle header length | E4 |
| 8 | 8 | Size of all entries after the bundle header | E4 |
| 16 | variable | Stream of interleaved entry headers and payloads ending at the bundle boundary | E4 |

Entry offsets below are relative to the start of that entry.

| Offset | Width | Field | Evidence |
| --- | --- | --- | --- |
| 0 | 2 | Kind (`1` PTX, `2` CUBIN) | E4, producer and oracle |
| 2 | 2 | Entry version | E4 |
| 4 | 4 | Header length | E4 |
| 8 | 8 | Padded payload length | E4 |
| 16 | 4 | Encoded byte count for observed compressed entries | E3, fits padded length and zero fill |
| 28 | 4 | Architecture number | E3, cuobjdump names and the sm_75 build |
| 40 | 8 | Flags, with observed `0x2000` compression bit | E3 for legacy bit, repeated on every compressed sample |
| 56 | 8 | Decoded length in observed compressed entries | E3, corroborated on the PCB oracle |

The common framing prefix is 16 bytes. Inspected headers with metadata
range from 64 to 96 bytes. Unresolved base fields and extensions stay
bounded. Each record ends at entry start + header length + padded payload
length. Preserve unknown kinds and compressed payloads in place. A CUDA
ELF header and in-bounds ELF table extents corroborate the CUBIN carve.
Bounded PTX directives and terminal NUL bytes corroborate the PTX carve.
The extracted PTX ends before its terminator and any NUL padding.
In CUDA 12.4 an original `.version` line can be represented by entry
metadata and absent from the stored text.

CUDA fatbins in NGNE have an independent big-endian length prefix. In the
observed NAEL PE images the bundle stream starts at section `.nv_fatb`
(raw offset 26,103,808, virtual size 17,870,528), distinct from the
`.nvFatBi` wrapper section. The cached first 4 KiB has the signature and
declares a first bundle of 18,016 bytes. Host section discovery walks
adjacent bundles from the beginning of the section and bounds each bundle
to the section span.

## Samples and test vectors

Public model sources, revisions and hashes are in the
[TensorRT lab vectors](../../tests/labs/tensorrt/payload-vectors.json).
Across 56 NGNE bundles (6,423,896 bytes), all 263 entries use the legacy
compression flag. Three PCB sm_75 CUBINs were extracted with CUDA 12.4 cuobjdump. Their
decoded lengths of 20,512, 25,248 and 26,144 bytes match the entry fields.
The PE material currently cached is a section prefix. A generated PE
fixture verifies that a bundle in raw alignment bytes remains outside the
virtual section's bounds.

The Linux CUDA 12.4.5.8 `libcublas` and `libcublasLt` ELF
`.nv_fatbin` sections tiled exactly with 200 and 581 bundles, respectively.
The first bundle in each lists eight CUBINs and one PTX image in cuobjdump,
with the same architecture sequence as the parser.

A local CUDA 12.4 build of an empty sm_75 kernel produced one 2,720-byte
bundle with SHA-256
`0439f12e6ac521ff7e5f8c528f59cf33cbc0500fbd74520677362bc5e0734137`.
Its file map is header [0,16), CUBIN header [16,88), CUBIN [88,2560),
PTX header [2560,2648), PTX [2648,2713), and seven NUL bytes [2713,2720).
The producer CUBIN and cuobjdump CUBIN extraction agree byte-for-byte.
The PTX extraction also matched cuobjdump byte-for-byte. The parser
reports 96 known header bytes, 80 opaque header bytes, 2,537 embedded bytes
and seven terminal NUL bytes. The header and image coverage is 96.8% of the
bundle, or 97.1% including the terminal NUL bytes.

To reproduce the uncompressed comparison with CUDA 12.4:

```sh
cat > empty.ptx <<'PTX'
.version 7.0
.target sm_75
.address_size 64
.visible .entry empty() { ret; }
PTX
ptxas -arch=sm_75 empty.ptx -o empty.cubin
fatbinary --create=empty.fatbin -64 --compress=false \
    --image3=kind=elf,sm=75,file=empty.cubin \
    --image3=kind=ptx,sm=75,file=empty.ptx
cuobjdump --extract-elf all --extract-ptx all empty.fatbin
pparse cuda-fatbin view --print empty.fatbin
```

Adding the fatbin to a host object with
`objcopy --add-section .nv_fatbin=empty.fatbin host.o host-with-fatbin.o`
reproduces the ELF path. Only byte readers and listing/extraction tools
were used on samples.

## Parser and view

`CudaFatbin.entries()` lists the records, `regions()` maps every stored
range and `coverage()` totals the region kinds. `region_reader(region)`
opens the exact recorded span. Compressed images and unresolved bytes are
available through these readers. Raw images have their own extractions.
The existing general ELF reader can identify CUBINs with CUDA-specific ELF
header revisions and records a version diagnostic for those revisions.

## Open questions / next session

Compare the complete public NAEL section against cuobjdump to determine
whether bundles have intervening alignment or other records. Gather
standalone CUDA 13 and LTO fixtures to verify newer compression flags,
kinds and alternate signatures. Compressed entries remain available as
bounded stored bytes for that work.
