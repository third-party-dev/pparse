# FORMAT: axml and arsc (Android's binary XML and tables of resources)

Status: complete   Updated: 2026-12-29
(complete = every value of Android's own table, about 200,000, and its manifest are as aapt2 prints them, but for those that aapt2 prints wrongly)
Blocked: none
Producer(s): aapt, aapt2        Extensions: `.xml` in a package, `.arsc`        Issue: yannt-lfp3.34

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| `ResourceTypes.h` of Android (frameworks/base, androidfw), Apache 2.0 | official | all structures | facts only |
| Output of aapt2 2.19 for `framework-res.apk` (Debian's android-framework-res 1:14~beta1-5) | seen | values, qualifiers, names of attributes | `python/tests/test_android.py` |

The names in `rust/pparse-android/src/attributes.txt` are from that package: `tools/android_names.py` writes them. The license is in `tools/licenses`.

## Samples
`fixtures/android/manifest.axml` and `resources.arsc`, made by `fixtures/generators/android.py`. This aapt2 doesn't know the forms `short` and compact, so only our own files show these.

## Structures
All numbers are little-endian. Everything is a chunk: `uint16 type, uint16 size of the header, uint32 size`, where the size counts all.

| Type | What |
| --- | --- |
| `0001` | pool of texts: `count, styles, flags, start of the texts, start of the styles`, then a place for each text. Flag `100`: UTF-8, otherwise UTF-16 |
| `0003` | XML: a pool, `0180` (numbers of the resources that the first texts name), then the tree |
| `0100`, `0101` | a namespace begins, ends |
| `0102`, `0103`, `0104` | an element begins, ends; text |
| `0002` | table: a pool, then packages |
| `0200` | package: number, name in 128 units of UTF-16, pools of the names of types and entries |
| `0201`, `0202` | the entries of a type for one configuration; flags for each entry of a type |
| `0203` | shared libraries |

A text has its length in front: in UTF-16 one or two units, in UTF-8 first the characters and then the bytes, one or two bytes each. **A character above U+FFFF is in UTF-8 as two halves of three bytes.**

A value is `uint16 8, 0, uint8 type, uint32 data`. An entry is `uint16 size, uint16 flags, uint32 name` and a value; or, with flag 1, a parent, a count, and that many numbers with values. With flag 8 (compact) it is
`uint16 name, uint16 flags` with the type in the upper byte, and `uint32 data`. The index of `0201` has 32 bits for each entry; `sparse` (flag 1) has pairs of number and place / 4, and `short` (flag 2) has 16 bits, place / 4.

The number of a resource is `PPTTEEEE`: package, type, entry.

## What files do to mislead
- The names of attributes are empty or wrong. Android goes by the numbers in `0180`, and so does the parser.
- The type of the first chunk isn't 3. Android doesn't look. The parser `axml` doesn't take such a file for one, but `apk` reads its manifest all the same.
- Unknown chunks, counts that are too high, attributes that are longer than 20 bytes. All are bounded by the chunk.
- Many entries that lead to one long text. What a file can show has a limit: 64 MiB and 8 times its length.

## Not done
The styles of a text (bold and so on) are left out, and so are lines and comments of the XML, overlays (`0204`, `0205`) and staged numbers (`0206`). `@null` and `@empty` are both null.
