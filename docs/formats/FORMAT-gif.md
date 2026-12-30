# FORMAT: GIF

Status: complete for finding its end; no picture is unpacked   Updated: 2026-12-30
Blocked: none
Producer(s): everything that draws        Extensions: `.gif`        Issue: yannt-cimj.103

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| CompuServe, "Graphics Interchange Format", versions 87a and 89a | specification, from memory | all blocks | confirmed by the files below |
| Pillow 12.1, ImageMagick, ffmpeg | programs | our fixture, and files that they write | they read the one, and pparse the others |
| 651 files on one computer (AOSP, Python, documentation) and 38 of Pillow's tests | samples, not in the repository | the end is that of the file | but for those that are damaged, and a few with more bytes behind the last block |

## Layout
Little endian. `GIF87a` or `GIF89a`, width and height (2 each), flags, background, aspect (1 each). If the highest bit of the flags is set, a table of 2 << (flags & 7) colors follows, 3 bytes each. Then blocks, each with a byte that says what it is:

| Byte | Block |
| --- | --- |
| `21` | an extension: a label (`fe` a comment, `ff` an application, `01` text, `f9` how the next picture is shown), then pieces |
| `2c` | a picture: left, top, width, height (2 each), flags (`80` its own colors, `40` interlaced), its colors, the size of a code (1), then pieces |
| `3b` | the end |

Pieces have their length in front, 1 to 255; a 0 is behind the last. So nothing says how long the file is, and only a walk over all pieces finds its end.

## What pparse says
- A zero between two blocks is passed: some programs write one too many.
- A size of a code that isn't from 1 to 11 is an error. Most of the damaged files that were seen fail there, since the bytes before it don't have to be right.
- Some of Google's documentation has GIF files that a tool for text has changed (`ef bf bd` for each byte that isn't text). They begin like one, and are `weak` in a hunt.
