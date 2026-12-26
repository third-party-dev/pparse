# FORMAT: bare compression streams (zlib, lzma-alone, lz4 frame)

Status: complete (contained data only)   Updated: 2026-12-10
Backlog: TASK-18.13 (zlib), TASK-18.14 (lzma-alone), TASK-18.15 (lz4)   Codecs: `zlib`, `lzma-alone`, `lz4` (TASK-102)

These containers hold one payload and nothing else of interest: pparse opens the payload as
a child `Derived` extraction (`lib/derive.derive_payload`) and parses no compression framing
(user decision 2026-12-09: only the contained data matters). Checkpoints and the ratio limit
come from the codec layer (`lib/data.DerivedData`, `lib/checkpoints.DEFAULT_MAX_RATIO`).
Typical source: joblib `compress=` files (FORMAT-joblib.md).

## zlib (RFC 1950) - `lazy/zlib`
- Header: CMF (`CM=8`, `CINFO<=7`) and FLG with `(CMF*256+FLG) % 31 == 0`; FDICT (0x20) means
  a preset dictionary. About 1 in 31 byte pairs after an `x` passes the check bits, so the
  header alone proves nothing.
- Probe: STRUCTURE only when a trial decode of the head (stdlib `zlib`) ends the stream with a
  valid Adler-32, or decodes 1 MiB, or decodes all of a head of >= 4096 bytes cut from a larger
  file (`meta.head_decodes`). A header plus `.z`/`.zz`/`.zlib` is MAGIC (also when the data is
  corrupt or needs a dictionary); no suffix and no proof: not claimed.
- False positives (seeded test, 20,000 random buffers of 64/512/4096 bytes behind a valid
  0x78 header): the earlier rule "1024 bytes decode" (used by `sniff_codec` for field probing)
  matched 1; the probe rule matched 0.
- Root value: `window_bits`, `payload_name`, and `stream_end` (loaded on demand): stream and
  payload lengths, `trailing_bytes`, `trailing_kind` (`zero` / `garbage` / None).
- Refused: FDICT streams (dictionary not available). Corrupt data or Adler-32:
  UnsupportedFormatException; truncation: EndOfDataException.

## lzma-alone (`.lzma`) - `lazy/xz`
- 13-byte header: properties byte (`lc+lp*9+pb*45`, < 225, lc+lp <= 4), u32 dictionary size,
  u64 uncompressed size (all ones = unknown, end marker required). No magic.
- Probe (TASK-18.14): STRUCTURE when the header is plausible and a trial decode of the head
  ends the stream, reaches 1 MiB, or decodes all of a >= 4096-byte cut head
  (`meta.alone_head_decodes`); header plus `.lzma`/`.tlz`: MAGIC; otherwise not claimed.
  Before TASK-18.14 only the suffix identified it.
- False positives (seeded test, 20,000 random buffers behind a plausible header): 0.
- Root value adds `stream_end` (loaded on demand), as for zlib.

## lz4 frame - `lazy/lz4`
- Magic `04 22 4D 18`, FLG (version 01, reserved bit 0), BD (reserved bits 0, block max 4-7),
  optional content size and dictionary id, xxh32 header checksum. Skippable frames
  `0x184D2A50-5F` before the frame are followed (up to 16, inside the head).
- Probe: STRUCTURE on a valid descriptor and header checksum (a 1-byte checksum over a checked
  descriptor); legacy magic `02 21 4C 18`: MAGIC, reason "unsupported", refused by the parser.
- Concatenated frames and skippable frames are decoded by the codec; trailing data, truncation,
  bad checksums and a dictionary id surface when the payload is read.
