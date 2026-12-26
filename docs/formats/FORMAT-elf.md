# FORMAT: elf (container)

Status: metadata   Updated: 2026-12-13
Blocked: none
Producer(s): compilers and linkers (GNU ld, lld, gold, mold), `strip`/`objcopy`        Extensions: `.so`, `.so.N`, `.o`, `.ko`, `.elf`, `.axf`, none        Beads: yannt-5bv.8 (formerly TASK-18.8)

ELF is a container, not a model format. TVM compiled runtime modules (TASK-67, [FORMAT-tvm.md](FORMAT-tvm.md)) are
the first user: the TVM payload is the data of the dynamic symbol `__tvm_dev_mblob` in a shared object. Other
likely users: QNN model libraries ([FORMAT-qnn.md](FORMAT-qnn.md)), ELF or CUBIN blobs inside TensorRT plans
([FORMAT-tensorrt.md](FORMAT-tensorrt.md)). Mach-O and PE (the same TVM payload on macOS and Windows) are other
containers and are not covered here.

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| `/usr/include/elf.h` (glibc, as installed here; read 2026-12-08) | official (header) | every structure and constant below; line numbers are cited as `elf.h:N` | LGPL; facts only |
| System V gABI [ELF header](https://gabi.xinuos.com/elf/02-eheader.html), [sections](https://gabi.xinuos.com/elf/03-sheader.html), [program loading](https://gabi.xinuos.com/elf/07-pheader.html), [dynamic linking](https://gabi.xinuos.com/elf/08-dynamic.html) | official (spec) | version fields, extended numbering, compression headers, program headers, SysV hash | accessed 2026-12-13, layout facts |
| [Fuchsia ELF GNU hash reader](https://fuchsia.googlesource.com/fuchsia/+/refs/heads/compat/33/src/lib/elfldltl/include/lib/elfldltl/gnu-hash.h) | implementation | GNU hash bucket order and symbol count | accessed 2026-12-13, BSD-style license, layout facts |
| `readelf` 2.46 (binutils) on the samples below | tool output | oracle for headers, sections, segments, symbols | run locally |
| TVM v0.18.0 `src/runtime/library_module.cc`, `include/tvm/runtime/module.h` (see FORMAT-tvm.md) | official source | the symbol name and the blob layout (u64le `nbytes`, then a dmlc stream) | blob decoding is TASK-67 |

Netron has no ELF reader (it does not open `.so`).

## Versions
`EI_VERSION` and `e_version` are 1 in every verified sample and in the current gABI (E5).
For other values the parser reports the version problem and retains the common header fields. Its coverage
only treats the identification bytes as understood. What varies in version 1:
class (32 or 64 bit: field widths and field order), byte order, `e_type` (REL `.o`, DYN `.so`/PIE, EXEC, CORE),
machine and OS ABI (only constants and section-type names differ).

## Samples
The first six samples were built in the scratchpad on 2026-12-08 (GCC 15.2.0, binutils 2.46, x86-64 Linux) from a C file holding
`const unsigned char __tvm_dev_mblob[13]` (a stand-in: u64le 5, then `hello`), one `.bss` int and one function.
`tests/labs/elf/build.sh` rebuilds the samples and writes the readelf oracle under `tests/labs/elf/out/`.
Sizes below are from the local lab outputs generated on 2026-12-12.

| File | Size | Class / order / type | Command |
| --- | --- | --- | --- |
| m64.so | 15240 | 64 / LE / DYN | `gcc -shared -fPIC -O1 -o m64.so m.c` |
| m64s.so | 14080 | 64 / LE / DYN, no `.symtab` | `strip -o m64s.so m64.so` |
| m64.o | 1464 | 64 / LE / REL | `gcc -c -O1 -o m64.o m.c` |
| m32.so | 13472 | 32 / LE / DYN | `gcc -m32 -shared -fPIC -nostdlib -O1 -o m32.so m.c` |
| m32.o | 1200 | 32 / LE / REL | `gcc -m32 -c -O1 -o m32.o m.c` |
| m64z.so | 16560 | 64 / LE / DYN, one `SHF_COMPRESSED` section | `gcc -shared -fPIC -O1 -g -Wl,--compress-debug-sections=zlib -o m64z.so m.c` |
| m64-gnu-nosh.so | 12296 | 64 / LE / DYN, GNU hash, no section headers | `build.sh`, link with `--hash-style=gnu`, then `objcopy --strip-section-headers` |
| m64-sysv-nosh.so | 12296 | 64 / LE / DYN, SysV hash, no section headers | `build.sh`, link with `--hash-style=sysv`, then `objcopy --strip-section-headers` |

No big-endian sample and no real TVM `.so` have been read. No cross compiler is installed; big-endian files come
from the test encoder.

The lab also builds two ELF64 shared objects with GNU and SysV hash tables and removes their section headers
with `objcopy --strip-section-headers`. The parser and `readelf -D -sW` agree on their dynamic symbols.

## Schema and family
- Schema: none needed; fixed C structures (elf.h). Hand-written layout tables in `meta.py`.
- Netron reader: no.
- Family: "Partitioned proprietary container" in shape (header, then tables of offset + size, then regions).
  Closest parsers: `lazy/om` (partition table to unloaded partitions) and `lazy/hdf5` (offset-linked, regions and
  coverage in the view).

## Identification
- Magic: `7F 45 4C 46` at offset 0 (E5, elf.h:104-114).
- Structural checks in the first 64 bytes: `EI_CLASS` (byte 4) is 1 or 2; `EI_DATA` (byte 5) is 1 or 2;
  `EI_VERSION` (byte 6) is 1; `e_version` is 1; `e_ehsize` is 52 (class 1) or 64 (class 2); `e_phentsize` is 0, or
  at least 32 / 56; `e_shentsize` is 0, or at least 40 / 64.
- Distinguish from: nothing else starts with this magic. Mach-O (`FE ED FA CE/CF`, `CF FA ED FE`, `CA FE BA BE`),
  PE (`MZ`), ar archives (`!<arch>\n`) and tar are different containers that may carry the same names (`.so`, `.o`).
- Probe: `Rank.STRUCTURE` when magic and all checks pass, with class, byte order, type and machine in the
  reason (`"ELF64 LE DYN x86-64 v1"`). `Rank.MAGIC` when only the magic is there (damaged or unusual header).
  The fallback reason includes the identification version when readable, and the object version when it differs.
  No match without the magic, whatever the name: `.so` and `.o` are also used
  for Mach-O and COFF files, and the magic is mandatory.

## File map
m64.so file map. The header, tables and file-backed sections locate the ranges below. Opaque gaps complete the map.

| Offset | Length | Name | Type | Evidence | Handling |
| --- | --- | --- | --- | --- | --- |
| 0 | 64 | ELF header | `Elf64_Ehdr` | E5 | decoded |
| 64 | 11 x 56 | program header table | `Elf64_Phdr[]` | E4 (`e_phoff`, `e_phnum`, `e_phentsize`) | decoded |
| 0x02a8 .. 0x3507 (exclusive) | per section | 24 sections with file bytes (`.bss` is `SHT_NOBITS`: no file bytes) | see "Section contents" | E4 (`sh_offset`, `sh_size`) | by type |
| 0x02cc, 0x0434, 0x04f8, 0x101b, 0x1109, 0x1119, 0x200d, 0x2034, 0x20c8, 0x302e, 0x3507 | 4, 4, 2824, 5, 3, 3815, 3, 4, 3480, 2, 1 | 11 gaps | no declared structure | E4 (complement of declared ranges). Zero fill was observed in these samples (E1) | opaque |
| 13576 | 26 x 64 | section header table | `Elf64_Shdr[]` | E4 (`e_shoff`, `e_shnum`, `e_shentsize`) | decoded |

Located coverage counts the union of the ranges with known boundaries. The decoded byte map also marks
uninterpreted sections and segments as named opaque regions, with evidence for their bounds. It counts the
compression header and leaves the compressed payload opaque. Fixed layouts can count without loading
contents. Dynamic records and note records count as they are decoded. Bytes between structures and slack in
oversized entries stay opaque. The map never reads gap bytes to classify them. If section headers are
unavailable, the program headers supply the file-backed ranges.

The section header table is optional (a stripped-down or damaged file may have none; `e_shoff` = 0). The program
header table is absent in `.o` files. Either table can come anywhere after the header.

## Structures
All fields use the byte order of `EI_DATA` (1 = little, 2 = big). Widths: `Half` 2, `Word`/`Sword` 4,
`Xword`/`Sxword` 8, `Addr`/`Off` 4 in class 1 and 8 in class 2. Evidence E5 (elf.h) for all; sizes confirmed on
the samples with readelf.

`e_ident` (16 bytes): magic 0-3, `EI_CLASS` 4, `EI_DATA` 5, `EI_VERSION` 6, `EI_OSABI` 7, `EI_ABIVERSION` 8,
bytes 9-15 not assigned (keep as read).

| Structure | Size 32 / 64 | Fields in file order (32) | Fields in file order (64) | elf.h |
| --- | --- | --- | --- | --- |
| `Ehdr` | 52 / 64 | ident[16], type H, machine H, version W, entry A, phoff O, shoff O, flags W, ehsize H, phentsize H, phnum H, shentsize H, shnum H, shstrndx H | same order | 63-97 |
| `Phdr` | 32 / 56 | type W, offset O, vaddr A, paddr A, filesz W, memsz W, flags W, align W | type W, **flags W**, offset O, vaddr A, paddr A, filesz X, memsz X, align X | 685-707 |
| `Shdr` | 40 / 64 | name W, type W, flags W, addr A, offset O, size W, link W, info W, addralign W, entsize W | same order; flags, size, addralign, entsize are X | 383-409 |
| `Sym` | 16 / 24 | name W, value A, size W, info B, other B, shndx H | name W, **info B, other B, shndx H**, value A, size X | 520-538 |
| `Dyn` | 8 / 16 | tag Sword, val-or-ptr W | tag Sxword, val-or-ptr X | 868-886 |
| `Rel` | 8 / 16 | offset A, info W | offset A, info X | 635-650 |
| `Rela` | 12 / 24 | offset A, info W, addend Sword | offset A, info X, addend Sxword | 654-666 |
| `Chdr` | 12 / 24 | type W, size W, addralign W | type W, **reserved W**, size X, addralign X | 492-505 |
| `Nhdr` | 12 / 12 | namesz W, descsz W, type W; then name and desc, with the descriptor and the next note aligned to 4 bytes (8 when the section or segment alignment is 8) | same | 1281-1293 |

Rules that are not visible in the structures:
- **Extended numbering.** `e_shnum` = 0 with `e_shoff` != 0: the count is `sh_size` of section header 0.
  `e_shstrndx` = `SHN_XINDEX` (0xffff, elf.h:425): the index is `sh_link` of section header 0. `e_phnum` =
  `PN_XNUM` (0xffff, elf.h:713): the count is `sh_info` of section header 0.
- **Entry sizes.** `e_phentsize` / `e_shentsize` may be larger than the structure; the extra bytes of each entry
  are not described (opaque). Smaller than the structure is invalid.
- **Section names** are offsets into the string table section `e_shstrndx` (NUL-terminated).
- **`SHT_NOBITS`** (8) sections have `sh_size` in memory but no bytes in the file; `sh_offset` is only a position.
- **Symbol names** are offsets into the string table section given by the symbol table's `sh_link`. Symbol 0 is
  all zero. Count = `sh_size / sh_entsize`. `st_info`: bind = high 4 bits, type = low 4 bits. `st_shndx` values
  from 0xff00 are reserved (`SHN_ABS` 0xfff1, `SHN_COMMON` 0xfff2, `SHN_XINDEX`: the real index is in the
  `SHT_SYMTAB_SHNDX` section, one Word per symbol).
- **Where a symbol's bytes are.** In a `.o` (`ET_REL`): `st_value` is an offset inside section `st_shndx`, so the
  file offset is `sh_offset + st_value`. Otherwise `st_value` is a virtual address: file offset =
  `st_value - sh_addr + sh_offset` of section `st_shndx`, or, without section headers, `st_value - p_vaddr +
  p_offset` of the `PT_LOAD` segment that contains it (only if it lies inside `p_filesz`). The length is `st_size`.
  Linked TLS symbols use an offset into the file-backed `PT_TLS` initialization template.
  Confirmed on m64.so: `__tvm_dev_mblob` has value 0x2000, size 13, section 11 (`.rodata`, addr 0x2000, offset
  0x2000), and the 13 bytes at file offset 0x2000 are the blob (E3: two routes, section and segment, agree).
- **Dynamic table** (`SHT_DYNAMIC` section or `PT_DYNAMIC` segment): entries until `DT_NULL` (0). `DT_NEEDED`,
  `DT_SONAME`, `DT_RPATH`, `DT_RUNPATH` values are offsets into the dynamic string table (`DT_STRTAB` address,
  `DT_STRSZ` size; the `.dynamic` section's `sh_link`).
- **Compressed sections** (`SHF_COMPRESSED`, 1 << 11): the section's bytes are a `Chdr` then the compressed data;
  type 1 = zlib, 2 = zstd; `ch_size` is the unpacked size.
- **Without section headers** the dynamic symbol table has no stored count: it is derived from `DT_HASH`
  (`nchain`) or from `DT_GNU_HASH`. The latter uses the largest nonzero bucket index and reads its chain through
  the first word with bit 0 set. If all buckets are empty, the count is `symoffset`. The file-backed `PT_LOAD`
  ranges and the next located dynamic table bound these reads. Evidence: E5 for SysV hash (gABI), E3 for
  GNU hash (count and symbol extents agree with the section table of the unstripped input and the local
  `readelf -D -sW` oracle).

### Section contents
Section contents and parser behavior:

| `sh_type` | Content | Handling |
| --- | --- | --- |
| `SHT_STRTAB` 3 | NUL-terminated strings | bytes, left unloaded; names are read from it by offset |
| `SHT_SYMTAB` 2, `SHT_DYNSYM` 11 | `Sym[]` | parsed on demand |
| `SHT_DYNAMIC` 6 | `Dyn[]` | parsed on demand |
| `SHT_NOTE` 7 | `Nhdr` records (build id, ABI tag, property) | parsed on demand for provenance |
| `SHT_PROGBITS` 1 named `.comment` | NUL-separated producer strings | parsed on demand for provenance |
| `SHT_REL` 9, `SHT_RELA` 4, `SHT_HASH` 5, `SHT_GNU_HASH`, version sections, `SHT_GROUP`, `SHT_SYMTAB_SHNDX`, init/fini arrays | fixed-size records | located, typed by name, bytes unloaded; not decoded |
| other `SHT_PROGBITS` (code, read-only data, data, GOT, PLT, unwind and debug info) | machine code and data | located, bytes unloaded; never decoded or executed |
| `SHT_NOBITS` 8 | nothing in the file | recorded, no byte range |

## Tensors / Graph
None. ELF is a container.

## Provenance metadata
`e_machine`, `e_type`, `EI_OSABI`, `e_flags`; `DT_SONAME`, `DT_NEEDED` list, `DT_RPATH`/`DT_RUNPATH`; GNU build id
(`NT_GNU_BUILD_ID` note, type 3, elf.h:1340); `.comment` strings (compiler and linker versions, e.g.
`GCC: (Ubuntu 15.2.0-16ubuntu1) 15.2.0`); `PT_INTERP` path.

## Companion files and dependencies
None needed to parse. Embedded data that other parsers read: a symbol's bytes (TVM `__tvm_dev_mblob`) or a whole
section, reached through the view as an offset and length or as a `Range`. `.tar` of `.o` files (TVM
`export_library`) is covered by `lazy/tar` plus this parser. `ar` archives (`.a`) have no parser and are not
needed yet.

## Inferences
- Header, tables and sections tile the file; what is left are gaps (E4, six samples, tiling script).
- Gap bytes are zero in the six samples (E1; a fact about these files, not a rule of the format).
- A symbol's file range by the section route and by the segment route agree (E3, m64.so).

## View and partial reads

Use `pparse elf view PATH --print` to print the ELF tree. The scanner and `Elf` view load the required header
tables and leave section contents unloaded by default. `sections()` and `segments()` list decoded headers.
`symbols()` loads dynamic symbols, while `symbols(dynamic=False)` loads static symbols. `symbol(name)` and
`section(name)` report file offsets and lengths. `symbol_reader(name)` and `section_reader(name)` return a
bounded `Range` for the caller to use. Offsets count from the extraction start, including when it is a slice
of a larger file. `metadata` loads the dynamic, note and comment sections as needed. `problems()` reports
diagnostics discovered so far. `regions()` and `coverage()` give the located byte map.
`regions(decoded=True)` and `decoded_coverage()` restrict known coverage to understood structures.
Both forms include evidence on regions and work without loading section contents.

The parser checks table and content ranges against the extraction before using them. An out-of-range record
is reported and independent structures can still be read. For a local file that ends before a declared range,
the parser reports a partial result and retries the map if the extraction grows through XML resume with
`allow_append=True`. Embedded ranges that end before the enclosing file have a hard boundary.

## Test vectors

Generated tests cover both classes and byte orders, extended indices and counts, oversized entries, malformed
ranges and tables, and XML resume at each byte of a small ELF32 big-endian file. An ELF64 fixture with 200,000
symbols and a shared name took 0.23 seconds to load and enumerate with Python 3.14. Peak process RSS was
169 MiB, including the interpreter, imports and fixture.

Measured on local lab outputs. Decoded coverage is measured after asking the view for provenance.

| Lab sample | Blob offset | Located bytes | Decoded bytes | Opaque bytes in decoded map | Decoded coverage |
| --- | ---: | ---: | ---: | ---: | ---: |
| m32.o | 84 | 1195 | 1045 | 155 | 87.08% |
| m32.so | 8192 | 1966 | 1726 | 11746 | 12.81% |
| m64.o | 80 | 1449 | 1327 | 137 | 90.64% |
| m64.so | 8192 | 5095 | 4269 | 10971 | 28.01% |
| m64s.so | 8192 | 3934 | 3108 | 10972 | 22.07% |
| m64z.so | 8192 | 6400 | 4861 | 11699 | 29.35% |
| m64-gnu-nosh.so | 8192 | 2225 | 1373 | 10923 | 11.17% |
| m64-sysv-nosh.so | 8192 | 2233 | 1373 | 10923 | 11.17% |

The stand-in `__tvm_dev_mblob` is 13 bytes in all lab inputs.

## Open questions / next session

- A real big-endian object and a TVM-built shared library would extend the evidence beyond the generated
  big-endian fixtures and the compiler-built stand-in. Compare section ranges and symbol extents with
  `readelf` on those artifacts when available.
- Relocations, version tables, unwind information, debug data and machine code remain opaque section bytes.
  Compressed bytes are available through the section range.
