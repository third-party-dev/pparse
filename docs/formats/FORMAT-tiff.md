# FORMAT: TIFF

Status: complete for finding its end; no picture is unpacked   Updated: 2026-12-30
Blocked: none
Producer(s): scanners, cameras, maps, microscopes        Extensions: `.tif`, `.tiff`        Issue: yannt-cimj.103

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| Adobe, "TIFF Revision 6.0"; libtiff's "BigTIFF Design" | specification, from memory | header, directories, types | confirmed by the files below |
| libtiff's test images (12, vadz/libtiff cda4b0691404) and those of Pillow (107, b84e834402f6) | samples, not in the repository | strips, tiles, several pages, JPEG in TIFF, damaged ones | the end is that of the file, but for up to 11 bytes that nothing points at in 8 files, and for the damaged ones |
| ImageMagick, Pillow | programs | our fixtures, and files that ImageMagick writes, among them BigTIFF and big endian | |

## Layout
`II` (little endian) or `MM` (big endian), 42 (2), and the place of the first directory (4). A BigTIFF has 43, 8 (2), 0 (2), and a place of 8 bytes.
A directory has the number of its entries (2; 8 in a BigTIFF), the entries, and the place of the next one, or 0. An entry has a tag (2), a type (2), a number of values and the place of the values (4 each; 8 each in a BigTIFF). Values that fit in the place are there themselves.

The picture is in strips (places in tag 273, lengths in 279), tiles (324, 325), or an old JPEG file (513, 514). More directories are below the tags 330 (smaller pictures), 34665, 34853 and 40965 (what cameras say).

**Everything can be anywhere,** so the end is that of what lies last among the directories, the values and the pieces of the pictures. Bytes that nothing points at aren't seen, such as the one that fills a strip up to an even length.

## What pparse says
- A directory that was read already isn't read again. At most 65,536 directories, and 131,072 pieces for each picture.
- The values of a directory's node are the first ones of their tags: for a picture with three times 8 bits, `bits` is 8.
- **A hunt only takes it for a TIFF if the first directory has a picture.** Each JPEG file of a camera has a small TIFF without one in front, for the data of the camera.
- Raw pictures of cameras (`.dng`, `.nef`, `.cr2` and others) are TIFF files, too. None was looked at.
