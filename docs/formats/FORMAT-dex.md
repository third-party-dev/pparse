# FORMAT: dex (Android bytecode)

Status: complete for versions 035 to 040   Updated: 2026-12-29
(complete = classes, fields, methods and strings are as dexdump and baksmali print them; instructions are not shown)
Blocked: none
Producer(s): d8, r8, dx, smali        Extensions: `.dex`        Issue: yannt-lfp3.35

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| source.android.com, "Dalvik executable format" and "Dalvik bytecode format" | official | all structures, lengths of instructions | facts only |
| `art/libdexfile/dex/dex_file.h` and `dex_file_structs.h` of Android, Apache 2.0 | official | the header, tables | facts only |
| Output of dexdump and baksmali 2.5.2 | seen | everything that the parser shows | `python/tests/test_dex.py` |

By hand, 12 files of a source tree of Android, tests of its tools and its core classes, were compared as well: 13,212 classes, without a difference. They are not in the repository.

## Samples
`fixtures/dex/tiny.dex.98031097.xor`, made by `fixtures/generators/dex.py` with `smali`.

## Structures
All numbers are little-endian. The header has 112 bytes: `dex\n035\0`, Adler-32 of what follows it, SHA-1 of what follows that, `uint32` size of the file, 112, `78 56 34 12`, link section, place of the map,
and then count and place of each table:

| Table | A row |
| --- | --- |
| strings | the place of a text: its length in units of UTF-16 (LEB128), then UTF-8 with a zero at the end |
| types | the number of a string, such as `Lorg/example/Model;` |
| prototypes | a short form, the type that comes back, the place of a list of types |
| fields | class, type (`uint16`), name (`uint32`) |
| methods | class, prototype (`uint16`), name (`uint32`) |
| classes | class, access, superclass, interfaces, name of the source, annotations, members, values of static fields |

In a text, a zero is `c0 80`, and a character above U+FFFF is two halves of three bytes each.
The members of a class are LEB128 numbers: four counts, then for each member the difference to the number of the one before, its access, and for a method the place of its code.
Code has registers, ins, outs, tries (`uint16`), a place for debugging, and the length in units of 16 bits (`uint32`). The data of an array begins with the unit `0300`, then `uint16` width and `uint32` count.

## Not done
- Version 041, where several files are one and share their strings, is an error (`unsupported`): yannt-lfp3.42.
- VDEX, ODEX, compact DEX and OAT files, which a device makes, are only named by the catalog of the hunt: yannt-lfp3.43.
- Instructions, annotations, handlers of exceptions, debugging. The tables of types, prototypes, fields and methods are only counted: their names are among the strings.
