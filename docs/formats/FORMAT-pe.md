# FORMAT: Portable Executable (PE)

Status: metadata · Updated: 2026-12-18 · Beads: yannt-5bv.18

This container reader targets file-backed PE32 and PE32+ Windows images,
including TVM runtime DLLs. It maps sections and exports for static byte
inspection. TVM-specific module decoding is tracked in yannt-41y.

## Sources and schema

| Source (accessed 2026-12-18) | Evidence | Terms |
| --- | --- | --- |
| [Microsoft PE/COFF format](https://learn.microsoft.com/en-us/windows/win32/debug/pe-format) | Official image headers, sections, data directories, and export records | Microsoft documentation |
| [GNU Binutils](https://sourceware.org/binutils/docs/binutils/objdump.html) | Independent on-disk section and export comparison via `objdump -h -p` | GNU GPL for the tool |
| [Netron supported formats](https://github.com/lutzroeder/netron) | No general PE reader identified | MIT |

PE is a little-endian, offset-table container with a published byte layout.
The parser uses fixed records, as in the ELF reader. It requires no runtime
dependency or generated schema.

## Identification and versions

A PE image starts with `MZ`. The LE u32 at 0x3c points to `PE\0\0`
followed by the 20-byte COFF header. Check that the target and header fit
and read the optional-header magic when available. `0x10b` identifies PE32
and `0x20b` identifies PE32+. A DOS executable can share `MZ` and a
COFF object can share the COFF record layout. The complete PE signature
at the referenced location distinguishes an image. (E5)

## File map and structures

| Offset | Width | Structure |
| --- | --- | --- |
| 0 | 2 | DOS signature |
| 0x3c | 4 | DOS header pointer to the PE signature |
| PE offset | 4 | PE signature |
| PE offset + 4 | 20 | COFF header with machine, section count, timestamp, symbol table fields, optional-header size and flags |
| PE offset + 24 | 96 (PE32) or 112 (PE32+) | Fixed optional header including image base, file/section alignment, image/header sizes, subsystem and data directory count |
| After optional fixed fields | 8 × directory count | Directory address and size pairs. The certificate address is a file offset. Other directory addresses are RVAs |
| PE offset + 24 + COFF optional-header size | 40 × section count | Section table |
| Section raw offsets | Section raw sizes | File-backed sections containing the export directory or opaque payload |
| Remaining offsets | To file end | DOS stub, header gaps, certificate bytes when its range is valid, and remaining opaque bytes |

A section record has the eight-byte name at +0, virtual size at +8,
RVA at +12, raw size at +16, raw data offset at +20, relocation and line
number file offsets at +24/+28, counts at +32/+34, and flags at +36.
File-backed RVA mapping uses the initialized intersection of the virtual
and raw extents. A zero virtual size uses the raw size. Header RVAs use a
direct file offset below SizeOfHeaders. Disjoint section spans and checks
against the extraction keep mappings single-valued. (E5 layout, E4 mapping
checked against linked images)

The export directory is 40 bytes. Its name RVA is at +12, ordinal base
at +16, address and name counts at +20/+24, and the address, name-pointer
and name-ordinal table RVAs at +28/+32/+36. Address and name pointers
are LE u32 and the name-ordinal slots are LE u16. A slot may be reachable
by several names. An address RVA of zero is a hole. An address within the
export directory range is a forwarder string bounded by that range. Local
addresses map to file-backed ranges or are recorded as unmapped. The
export table supplies addresses without symbol sizes. Export strings use a
4 KiB read limit in addition to their mapped bounds. For local exports,
the range is an upper bound to the end of the mapped bytes. (E5)

## Samples and test vectors

| File | SHA-256 | Bytes | Producer |
| --- | --- | --- | --- |
| fixture-32.dll | `4d1524d4c6f19f914b7688de00411d42bbd8e27c2a2de95f74cd12f06b0bbfbf` | 5,514 | GNU Binutils 2.46 i386pe |
| fixture-64.dll | `38d176e3acd7b25d060f8f1562d21f92e395200e6e225bdb4874369287ec834d` | 5,449 | GNU Binutils 2.46 i386pep |

Both locally generated DLLs have PE offset 128, five sections, export
directory RVA 0x4000 at file offset 0xa00, and export ordinal base 3.
Objdump reports equal data RVAs (0x2000, file offset 0x600) for
`__tvm_dev_mblob` and `alias`, a `KERNEL32.Sleep` forwarder at ordinal
5, a hole at 6, and an ordinal-only export at 7. The data export has
12 file-backed bytes before section alignment. No sample is executed.
The files are locally generated fixtures and stay in scratch storage.
The [lab recipe](../../tests/labs/pe/README.md) reproduces the comparisons.
The parser identifies 591 of 5,514 bytes (10.7%) on PE32 and 607 of
5,449 bytes (11.1%) on PE32+. Opaque regions account for the remainder.

Additional comparisons covered three setuptools launchers
(x86, x86-64 and ARM64) and two x86-64 pthreads-win32 DLLs
with 120 named exports each. The PE section offsets and RVAs matched
objdump on the x86 and x86-64 files. The ARM64 architecture and section
count matched `file`. The GNU pthreads DLL contains `/decimal` section
names that objdump resolves through its COFF string table. pparse
preserves their stored name bytes and maps their ranges directly.

## Open questions / next session

The container reader leaves imports, resources, relocation records, COFF
symbol contents and certificate payloads opaque. Compare a TVM-produced
Windows DLL when adding Windows module integration in yannt-41y. The
current test uses known module-like bytes to validate the export range.
