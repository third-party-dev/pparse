# FORMAT: Mach-O

Status: metadata · Updated: 2026-12-18 · Beads: yannt-5bv.17

Mach-O stores macOS objects, executables and dynamic libraries. This
reader maps the byte ranges needed to locate data symbols in TVM runtime
libraries. The TVM blob and device-module records belong to yannt-41y.

## Sources and schema

| Source (accessed 2026-12-18) | Kind | Evidence and terms |
| --- | --- | --- |
| [Apple loader.h](https://github.com/apple-oss-distributions/xnu/blob/main/EXTERNAL_HEADERS/mach-o/loader.h), [nlist.h](https://github.com/apple-oss-distributions/xnu/blob/main/EXTERNAL_HEADERS/mach-o/nlist.h), [fat.h](https://github.com/apple-oss-distributions/xnu/blob/main/EXTERNAL_HEADERS/mach-o/fat.h) | Published layout | Thin/fat headers, load commands, sections and symbol tables. Apple Public Source License |
| [Apple dyld ExportsTrie.cpp](https://github.com/apple-oss-distributions/dyld/blob/main/mach_o/ExportsTrie.cpp) | Official implementation | Export trie, image-relative payloads and symbol flags. Apple Public Source License |
| [LLVM Binary Utilities](https://llvm.org/docs/CommandGuide/llvm-objdump.html) | Independent reader | Section and export comparison with llvm-objdump, llvm-nm, llvm-lipo. Apache-2.0 with LLVM exceptions |
| [Netron](https://github.com/lutzroeder/netron) | Format catalog | No native Mach-O reader identified. MIT |

The format is a binary container with published C records. The closest
existing parser is ELF, which also maps named native symbols to file spans.

## Identification and versions

| Family | First four on-disk bytes | Order |
| --- | --- | --- |
| Mach-O 32-bit | `ce fa ed fe` / `fe ed fa ce` | little / big |
| Mach-O 64-bit | `cf fa ed fe` / `fe ed fa cf` | little / big |
| Universal fat32 / fat64 | `ca fe ba be` / `ca fe ba bf` | big |

The thin header gives instruction architecture, file type, load command
count and command byte size. The command count must fit the declared
command bytes at a minimum of eight bytes each. A universal image begins
with its architecture count and uses fixed-width records with CPU type,
subtype, slice offset, length and alignment exponent. A fat64 record has
64-bit offset and length fields and a trailing reserved word. Validate
plausible architecture, aligned member ranges and table extent before
identifying fat32, which shares its magic with a Java class file. (E5)

## File map and structures

| Region | Extent and interpretation |
| --- | --- |
| Thin header | 28 or 32 bytes. Six words follow magic (CPU type/subtype, file type, ncmds, sizeofcmds, flags). The 64-bit form adds a reserved word |
| Load commands | Contiguous after the header. Each has u32 command and length, with sizes aligned to four or eight bytes according to width |
| Segment and section records | LC_SEGMENT (56-byte command plus 68-byte sections) or LC_SEGMENT_64 (72-byte command plus 80-byte sections) |
| Section bytes | A file offset plus size in the section record. Zero-fill section kinds are memory-only |
| Symbols | LC_SYMTAB locates 12-byte or 16-byte nlist records and a bounded NUL-terminated string table |
| Export trie | LC_DYLD_INFO[_ONLY] export offset and size or LC_DYLD_EXPORTS_TRIE data offset and size |
| Undecoded regions | Opaque load command bodies, sections, string tables, relocations, signing data and gaps |
| Universal container | 8-byte header, 20- or 32-byte architecture entries, aligned thin member ranges, gaps |

Segment fields are tag, VM address/size, file offset/size, protections,
section count and flags. A section holds section and segment names,
VM address/size, file offset, alignment, relocation offset/count, flags
and two or three reserved words. Section ordinals are 1-based in load
command order across segments. A normal nlist record describes its name
offset, type flags, section ordinal, description and value/address.
Debug/STAB entries, undefined and indirect entries, and zero-fill
definitions cannot establish a file slice. (E5)

A defined section symbol maps to `section.offset + value - section.addr`.
Check that the address is inside the named section and that the section
is contained by the enclosing segment's file and VM spans. Mach-O nlist
and export records supply no object byte length. The maximum readable
length is the remaining initialized section bytes. (E5, E4 checked with
linked samples)

An export trie node starts with a ULEB128 terminal length, followed by
the terminal bytes, a one-byte child count and pairs of NUL-terminated
edge label and ULEB128 child offset. A basic terminal encodes flags and
an image-relative address. Dyld also encodes re-exports, absolute values,
thread-local values and stub/resolver pairs. Only ordinary image-relative
exports map through a unique file-backed section. Edge and symbol names
are bounded to 4 KiB. Some older linkers emit a zero-length child edge to
finish a shared-prefix name (E3, verified against the JDK sample and
LLVM). Out-of-bounds or repeated node offsets and overlapping parsed trie
records invalidate the trie. (E5 framing)

## Samples and vectors

Locally generated via Clang 14.0.6 and ld64.lld 22.1.2, with the universal
wrapper produced by llvm-lipo. The samples contain only a 12-byte
TVM-style constant and a zero-fill symbol. They stay in scratch storage.

| Sample | Size | SHA-256 | Key evidence |
| --- | ---: | --- | --- |
| x86_64.dylib | 4216 | `b42e80136261cbdc28aaf5cc73781e55aaec754e81c94f18c618b3cba4ef72dc` | `___tvm_dev_mblob` address and offset 0x310 |
| arm64.dylib | 16800 | `6e50f10f3653e996497fb2d6415146dbfb8a83d94859705edaf156611d70ba87` | `___tvm_dev_mblob` address and offset 0x320 |
| universal.dylib | 33184 | `f4dc419124ac83695e095bf760ce00f08762a63b8cc3e4a56da0f7a15f1c618a` | both thin slices |
| modern.dylib | 16848 | `7e1d4034ed36f5e625312b21bd8d45b5db82414267f4a116916f9bb520cba2a1` | arm64 with dedicated LC_DYLD_EXPORTS_TRIE |
| i386.o | 476 | `4a534702fcc1904d88a33d036220c88f6da670d3dd29da49e1e4a5399fd16b8a` | 32-bit relocatable object |

Both linked slices expose the constant via LC_SYMTAB and the dyld trie.
llvm-nm and llvm-objdump agree on the symbol addresses. The initial
underscore in the Mach-O linker name precedes TVM's C symbol spelling.
The [lab recipe](../../tests/labs/macho/README.md) reproduces the samples.
The dedicated export command produced by `-fixup_chains` was checked
against llvm-nm. LLVM 14's export-trie dump was used for the legacy
command.

The parser accounts for the entire sample in its region map. The x86-64
dylib has 709 known bytes (16.8%), the arm64 dylib has 718 (4.3%), the
modern arm64 dylib has 694 (4.1%), and the i386 object has 352 (73.9%).
The universal wrapper has 48 known header/table bytes and 21,016 embedded
bytes, accounting for 63.5% before parsing its children.

Additional comparisons checked a JDK x86-64 `libzip.dylib` with 40
exports, both architectures of debugpy's `attach.dylib` with 24 exports
per architecture, and two object/executable fixtures from the Go
`debug/macho` test corpus. LLVM section names, addresses and sizes
matched. Legacy trie names and addresses matched where present.
The big-endian and fat64 variants were exercised with generated
binary layout fixtures.

## Open questions / next session

Imports, relocations, signing records and other load command payloads
remain opaque. Use a TVM-produced macOS library in yannt-41y to validate
the blob envelope. The generic parser only resolves its containing span.
