# FORMAT: FLAC

Status: complete for finding its end; no sound is unpacked   Updated: 2026-12-30
Blocked: none
Producer(s): `flac`, ffmpeg        Extensions: `.flac`        Issue: yannt-cimj.103

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| RFC 9639, "Free Lossless Audio Codec (FLAC)" (2024) | specification, from memory | all of it | confirmed by the files below |
| ietf-wg-cellar/flac-test-files, aa7b0c6cf329 | samples, not in the repository | 62 files: all kinds of subframes and block sizes, 8 to 32 bits, 1 to 8 channels, and faulty ones | all that aren't faulty end where the file does, with the right checksum for each frame |
| ffmpeg | program | our fixture, and files that it writes | |

## Layout
`fLaC`, then blocks of metadata: a byte (`80` for the last one, and the type), the length (3, big endian), the data. The first is STREAMINFO: block sizes (2, 2), frame sizes (3, 3), then rate (20 bits), channels - 1 (3), bits - 1 (5) and all samples (36; 0 if unknown), and an MD5.
Then frames. A frame begins with 14 bits `11111111111110`, says its block size, rate, channels, bits and number, and has a CRC-8 behind that. For each channel there is a subframe (constant, as it is, a fixed predictor, a linear one), whose rest is written in Rice codes, and at the end a CRC-16.

**A frame doesn't say how long it is.** The bytes `ff f8` are also in the data, so that looking for the next one isn't enough for the last frame. pparse passes all codes bit by bit, without making samples of them, and so knows the length of each frame exactly.

## What pparse says
- The frames end when there are as many samples as STREAMINFO says. If another good frame follows there, it belongs to the file, and that is an error. If the number is unknown, they go on for as long as good ones follow.
- A frame with a wrong CRC-16 is counted, and one error is said for all of them.
- Not read: files that begin with a frame, or whose first block isn't STREAMINFO. FLAC in Ogg or MP4 is another format. With an ID3 tag in front, `parse` doesn't know the file, but a hunt finds the FLAC behind it.
