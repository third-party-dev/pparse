"""Where a format without a parser ends (spec/hunting.md, "Frames"): the shared cases, a sample of each recipe that comes with pparse, and hunts with both hosts."""

import dataclasses
import hashlib
import json
import os
import random
import struct
import subprocess
import sys
import unittest
import zlib

from tests.test_hunt_buried import BURY, MISSING
from tests.test_hunt_catalog import NOTHING, PNG, SPEC, Both, row, tag
from tests.test_hunt_inside import zipped
from thirdparty.pparse import frames, msg
from thirdparty.pparse.catalog import FORMATS

#: What damaged frames say about their bytes, and frames about damaged ones. rust/pparse-host/src/hunt/frames.rs has the same numbers.
DAMAGED = "378ce86263530e00c46897d9528bf0cb556692d0871ab1524433dfe08590e7dc"
DAMAGED_DATA = "624f446d7cb7b792f571b1e51096751e0c8007296991c610d3a154de0ffc118d"


def says(frame, data):
    f = frames.look(frame, lambda at, n: data[at : at + n], len(data), frames.Budget())
    return None if f is None else {"length": f.length, "end": f.end, "confidence": f.confidence, "evidence": f.evidence}


def line(said):
    return "none\n" if said is None else "%s %s %s %s\n" % (said["length"], said["end"], said["confidence"], ",".join(said["evidence"]))


def changed(data):
    for n in range(len(data)):
        yield data[:n]
        for change in (1, 0x20, 0xFF):
            yield data[:n] + bytes([data[n] ^ change]) + data[n + 1 :]


class Cases(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        with open(os.path.join(SPEC, "vectors", "frames.json")) as f:
            cls.all = [(v["name"], bytes.fromhex(v["frame"]), bytes.fromhex(v["data"]), v["says"]) for v in json.load(f)["cases"]]

    def test_they_are_as_generated(self):
        r = subprocess.run([sys.executable, os.path.join(SPEC, "vectors", "generate_frames.py"), "--check"], capture_output=True, text=True)
        self.assertEqual((r.returncode, r.stderr), (0, ""))

    def test_each(self):
        for name, frame, data, want in self.all:
            with self.subTest(name):
                self.assertEqual(says(msg.decode_frame(frame), data), want)

    def test_damaged(self):
        """Of each frame and of all bytes, one is changed or the rest is missing."""
        out, data_out = hashlib.sha256(), hashlib.sha256()
        for _, frame, data, _ in self.all:
            for bad in changed(frame):
                try:
                    out.update(line(says(msg.decode_frame(bad), data)).encode())
                except msg.CborError:
                    out.update(b"bad\n")
            good = msg.decode_frame(frame)
            for bad in changed(data):
                data_out.update(line(says(good, bad)).encode())
        self.assertEqual((out.hexdigest(), data_out.hexdigest()), (DAMAGED, DAMAGED_DATA))

    def test_the_limits(self):
        def chunks(**more):
            return frames.read({"size": ["chunks", {"at": 0, "add": 1, "align": 1, "length": [0, "u8"], **more}]})

        # All frames of a file have them together.
        budget, data = frames.Budget(), bytes(600_000)
        get = lambda at, n: data[at : at + n]  # noqa: E731
        self.assertEqual(frames.look(chunks(), get, len(data), budget).length, len(data))
        self.assertIsNone(frames.look(chunks(), get, len(data), budget))
        budget.bytes = 10
        whole = {"kind": "crc32", "from": 4, "length": 7, "at": [0, "u32le"]}
        f = frames.look(frames.read({"size": ["number", 11], "sums": [whole, whole]}), get, 11, budget)
        self.assertEqual((f.confidence, f.evidence), ("weak", ["size", "sum-wrong"]))
        budget.bytes = 6
        f = frames.look(frames.read({"size": ["number", 11], "sums": [whole]}), get, 11, budget)
        self.assertEqual((f.confidence, f.evidence), ("likely", ["size", "sum-not-tested"]))
        last = frames.read({"size": ["mark", b"%%", 0, "last"]})
        self.assertIsNone(frames.look(last, get, (64 << 20) + 1, frames.Budget()))


def chunk(kind, data=b""):
    return struct.pack(">I", len(data)) + kind + data


def le(n, width=4):
    return n.to_bytes(width, "little")


def at(size, *parts):
    out = bytearray(size)
    for where, data in parts:
        out[where : where + len(data)] = data
    return bytes(out)


def riff(kind):
    return b"RIFF" + le(24) + kind + b"abcd" + le(12) + b"0123456789ab"


def box(kind, data=b""):
    return struct.pack(">I", 8 + len(data)) + kind + data


def summed(kind, data=b""):
    return chunk(kind, data) + zlib.crc32(kind + data).to_bytes(4, "big")


def with_sum(data, where, start, stop, order, kind=zlib.crc32):
    return data[:where] + kind(data[start:stop]).to_bytes(4, order) + data[where + 4 :]


def gpt():
    d = at(40 * 512, (512, b"EFI PART\0\0\1\0" + le(92)), (512 + 24, le(1, 8) + le(39, 8)), (512 + 72, le(2, 8) + le(8) + le(128)), (1024, b"a partition"))
    d = with_sum(d, 512 + 88, 1024, 2048, "little")
    return with_sum(d, 512 + 16, 512, 512 + 92, "little")


def uimage():
    d = at(64 + 40, (0, b"\x27\5\x19\x56"), (12, struct.pack(">I", 40)), (28, bytes([5, 2, 2, 1])), (64, b"a kernel"))
    return with_sum(with_sum(d, 24, 64, 104, "big"), 4, 0, 64, "big")


def sparse():
    return struct.pack("<IHHHHIIII", 0xED26FF3A, 1, 0, 28, 12, 4096, 3, 2, 0) + struct.pack("<HHII", 0xCAC1, 0, 1, 12 + 20) + b"a" * 20 + struct.pack("<HHII", 0xCAC3, 0, 2, 12)


def table():
    return b"\0\1\0\0\0\2\0\0\0\0\0\0" + b"cmap" + struct.pack(">III", 0, 44, 8) + b"head" + struct.pack(">III", 0, 52, 6) + b"abcdefghijklmn"


#: A small one of each, that is only as good as a frame can see.
SAMPLES = {
    "png": PNG,
    "jpeg": b"\xff\xd8\xff\xe0\0\x10JFIF\0" + bytes(9) + b"\xff\xe1\0\x08\xff\xd8\xff\xd9ab" + b"\xff\xda\0\x04ab" + b"scan\xff\0scan\xff\xd9",
    "wav": riff(b"WAVE"),
    "webp": riff(b"WEBP"),
    "avi": riff(b"AVI "),
    "iso-media": box(b"ftyp", b"isom\0\0\2\0") + box(b"free") + struct.pack(">I4sQ", 1, b"mdat", 30) + bytes(14) + box(b"moov", b"abc"),
    "quicktime": box(b"wide") + box(b"mdat", b"abc") + box(b"moov", b"abc"),
    "ogg": b"OggS\0\2" + bytes(20) + b"\2\3\4" + b"abcdefg" + b"OggS\0\4" + bytes(20) + b"\1\5" + b"abcde",
    "midi": b"MThd" + struct.pack(">IHHH", 6, 0, 1, 96) + b"MTrk" + struct.pack(">I", 4) + b"\0\xff\x2f\0",
    "pdf": b"%PDF-1.4\n1 0 obj\nendobj\n%%EOF\n2 0 obj\nendobj\n%%EOF",
    "sqlite3": at(2048, (0, b"SQLite format 3\0\2\0\1\1\0\x40\x20\x20"), (28, b"\0\0\0\4")),
    "sfnt": table(),
    "woff": at(60, (0, b"wOFF\0\1\0\0"), (8, struct.pack(">I", 60))),
    "woff2": at(60, (0, b"wOF2\0\1\0\0"), (8, struct.pack(">I", 60))),
    "icc": at(140, (0, struct.pack(">I", 140)), (36, b"acsp")),
    "bmp": at(70, (0, b"BM" + le(70)), (10, le(54) + le(40))),
    "cab": at(80, (0, b"MSCF"), (8, le(80)), (24, b"\3\1")),
    "dex": with_sum(at(120, (0, b"dex\n035\0"), (32, le(120) + le(112))), 8, 12, 120, "little", zlib.adler32),
    "squashfs": at(200, (0, b"hsqs"), (20, b"\1\0"), (28, b"\4\0\0\0"), (40, le(200, 8))),
    "cramfs": with_sum(at(100, (0, le(0x28CD3D45) + le(100) + le(3)), (16, b"Compressed ROMFS")), 32, 0, 100, "little"),
    "logfs": at(4096, (6, b"\1"), (24, bytes.fromhex("7a3a8e5cb9d5bf67")), (36, b"\1\3\1\x11\x0c\0"), (48, struct.pack(">Q", 4096))),
    "romfs": at(80, (0, b"-rom1fs-" + struct.pack(">I", 80))),
    "ext": at(4096, (1024 + 4, le(4)), (1024 + 56, b"\x53\xef\1\0\1\0"), (1024 + 76, le(1))),
    "erofs": at(8192, (1024, b"\xe2\xe1\xf5\xe0"), (1024 + 12, b"\x0c"), (1024 + 36, le(2))),
    "f2fs": at(8192, (1024, b"\x10\x20\xf5\xf2\1\0"), (1024 + 8, le(9) + le(3) + le(12)), (1024 + 36, le(2, 8))),
    "xfs": at(2048, (0, b"XFSB\0\0\2\0" + struct.pack(">Q", 4))),
    "ntfs": at(5 * 512, (0, b"\xeb\x52\x90NTFS    \0\2\x08"), (40, le(4, 8)), (510, b"\x55\xaa")),
    "iso9660": at(20 * 2048, (32768, b"\1CD001\1\0"), (32768 + 80, le(20)), (32768 + 128, le(2048, 2))),
    "gpt": gpt(),
    "android_sparse": sparse(),
    "uimage": uimage(),
    "fdt": at(60, (0, struct.pack(">IIIIIII", 0xD00DFEED, 60, 56, 56, 40, 17, 16))),
    "exfat": at(4096, (0, b"\xeb\x76\x90EXFAT   "), (72, le(8, 8)), (108, b"\x09")),
    "fat": at(4096, (0, b"\xeb\x3c\x90mkfs.fat"), (11, le(512, 2)), (19, le(8, 2)), (54, b"FAT12   ")),
    "jpeg-2000": box(b"jP  ", b"\r\n\x87\n") + box(b"ftyp", b"jp2 \0\0\0\0jp2 ") + struct.pack(">I4sQ", 1, b"jp2c", 30) + bytes(14),
    "sony-wave64-riff-data": at(80, (0, b"riff\x2e\x91\xcf\x11\xa5\xd6\x28\xdb\x04\xc1\0\0" + le(80, 8))),
    "fontconfig-cache-file": at(80, (0, b"\x04\xfc\x02\xfc" + le(9) + le(80, 8))),
    "g-ir-binary-database": at(80, (0, b"GOBJ\nMETADATA\r\n\x1a\4"), (40, le(80))),
    "mng": b"\x8aMNG\r\n\x1a\n" + summed(b"MHDR", bytes(28)) + summed(b"MEND"),
    "jng": b"\x8bJNG\r\n\x1a\n" + summed(b"JHDR", bytes(16)) + summed(b"JDAT", b"abc") + summed(b"IEND"),
    "icns": b"icns" + struct.pack(">I", 20) + b"ic07" + struct.pack(">I", 12) + b"abcd",
    "iff-data": b"FORM" + struct.pack(">I", 16) + b"AIFF" + chunk(b"COMM", b"abcd"),
    "linux-swap-file": at(3 * 4096, (1024, le(1) + le(2)), (4086, b"SWAPSPACE2")),
    "coreaudio-format-audio-file": b"caff\0\1\0\0" + b"desc" + struct.pack(">Q", 32) + bytes(32) + b"data" + struct.pack(">Q", 5) + b"abcde",
    "sun-next-audio-data": b".snd" + struct.pack(">IIIII", 24, 7, 1, 8000, 1) + b"abcdefg",
    "wavpack-lossless-audio": b"".join(b"wvpk" + le(29) + le(0x410) + le(20) + le(10 * n) + le(10) + bytes(8) + b"abcde" for n in range(2)),
    "ivf": at(32, (0, b"DKIF\0\0\x20\0VP80"), (24, le(2))) + (le(3) + bytes(8) + b"abc") * 2,
    "gimp-gbr": struct.pack(">5I4sI", 33, 2, 4, 3, 1, b"GIMP", 10) + b"brush" + bytes(12),
    "gimp-pat": struct.pack(">5I4s", 30, 1, 4, 3, 3, b"GPAT") + b"patt\0\0" + bytes(36),
    "farbfeld-image-data": b"farbfeld" + struct.pack(">II", 3, 2) + bytes(48),
    "sun-raster-image-data": struct.pack(">8I", 0x59A66A95, 4, 3, 8, 12, 1, 1, 6) + bytes(18),
    "svg-xml": b'<svg xmlns="http://www.w3.org/2000/svg"><svg></svg></svg>',
    "apple-file-system": at(3 * 4096, (24, le(0x80000001)), (32, b"NXSB" + le(4096) + le(3, 8))),
    "apple-hfs-plus": at(2048, (1024, b"H+\0\4"), (1064, struct.pack(">II", 512, 4)), (1088, b"\0\0\0\x10")),
    "btrfs-stream-file": b"btrfs-stream\0" + le(1) + le(3) + b"\1\0" + bytes(4) + b"abc" + le(0) + b"\x15\0" + bytes(4),
    "ms-evtx": with_sum(at(4096 + 65536, (0, b"ElfFile\0"), (32, le(128) + le(1, 2) + le(3, 2) + le(4096, 2) + le(1, 2))), 124, 0, 120, "little"),
    "ms-windows-registry-file": at(8192, (0, b"regf"), (20, le(1) + le(5) + le(0) + le(1) + le(32) + le(4096)), (4096, b"hbin")),
    "ms-htmlhelp": at(200, (0, b"ITSF" + le(3) + le(96)), (56, le(96, 8) + le(24, 8)), (96, le(0x1FE) + le(0) + le(200, 8))),
    "windows-enhanced-metafile": at(120, (0, le(1) + le(100)), (40, b" EMF\0\0\1\0" + le(120))),
    "linux-kernel": at(3 * 512 + 16 * 5, (497, b"\2"), (500, le(5)), (510, b"\x55\xaa\xeb\x66HdrS\x0f\2")),
    "arsc": b"\2\0\x0c\0" + le(40) + le(1) + b"\1\0\x1c\0" + le(28) + bytes(20),
    "hermes-javascript-bytecode": at(160, (0, b"\xc6\x1f\xbc\x03\xc1\x03\x19\x1f" + le(76)), (32, le(160))),
    "allwinner-egon-bt0-boot": at(512, (4, b"eGON.BT0"), (16, le(512))),
    "intel-aml": at(50, (0, b"DSDT" + le(50) + b"\2"), (10, b"PPARSETEST    \1\0\0\0INTL")),
    "uf2": b"".join(at(512, (0, b"UF2\n\x57\x51\x5d\x9e" + le(0) + le(256 * n) + le(256) + le(n) + le(2)), (508, b"\x30\x6f\xb1\x0a")) for n in range(2)),
    "dfu": b"DfuSe\1" + le(11 + 274 + 4 + 16) + b"\1Target" + at(268, (260, le(4) + le(1))) + b"abcd" + bytes(6) + b"\x1a\1UFD\x10crc.",
    "dsf": at(100, (0, b"DSD " + le(28, 8) + le(100, 8)), (28, b"fmt ")),
    "dff": b"FRM8" + struct.pack(">Q", 28) + b"DSD " + b"FVER" + struct.pack(">Q", 4) + b"\1\5\0\0" + bytes(8),
    "fli": at(140, (0, le(140) + b"\x11\xaf\1\0\x40\1\xc8\0\x08\0")),
    "flc": at(140, (0, le(140) + b"\x12\xaf\1\0\x40\1\xc8\0\x08\0")),
    "vgm": at(100, (0, b"Vgm " + le(96) + le(0x171))),
    "djvu": b"AT&TFORM" + struct.pack(">I", 16) + b"DJVU" + b"INFO" + struct.pack(">I", 4) + b"abcd",
    "ktx2": at(200, (0, b"\xabKTX 20\xbb\r\n\x1a\n"), (40, le(2)), (80, le(180, 8) + le(20, 8) + le(20, 8) + le(130, 8) + le(50, 8) + le(50, 8))),
    "aseprite": at(150, (0, le(150) + b"\xe0\xa5"), (12, b"\x20"), (132, b"\xfa\xf1")),
    "gltf-binary": b"glTF" + le(2) + le(28) + le(8) + b"JSON{}      ",
    "e57": at(1024, (0, b"ASTM-E57" + le(1) + le(0) + le(1024, 8))),
    "zim": at(120, (0, b"ZIM\x04\6\0\3\0"), (56, le(80, 8)), (72, le(104, 8))),
    "esri-shapefile": at(128, (0, b"\0\0\x27\x0a"), (24, struct.pack(">I", 64) + le(1000))),
    "grb2": (b"GRIB\xff\xff\0\2" + struct.pack(">Q", 40) + bytes(20) + b"7777") * 2,
    "tcpdump-pcap": b"\xd4\xc3\xb2\xa1\2\0\4\0" + bytes(8) + le(65535) + le(1) + (bytes(8) + le(5) + le(9) + b"abcde") * 2,
    "pcapng": b"\n\r\r\n" + struct.pack(">III", 28, 0x1A2B3C4D, 0x10000) + b"\xff" * 8 + struct.pack(">I", 28) + struct.pack(">IIIII", 1, 20, 0x10000, 0, 20),
    "flv": b"FLV\1\1" + struct.pack(">II", 9, 0) + (b"\x09\0\0\5" + bytes(7) + b"abcde" + struct.pack(">I", 16)) * 2,
    "dpx": at(3000, (0, b"XPDS" + le(2048) + b"V1.0\0\0\0\0" + le(3000))),
    "gettext-translation": struct.pack("<7I", 0x950412DE, 0, 1, 28, 36, 0, 0) + struct.pack("<4I", 3, 44, 5, 48) + b"cat\0Katze\0",
    "bufr": (b"BUFR\0\0\x28\4" + bytes(28) + b"7777") * 2,
    "grb": b"GRIB\0\0\x30\1" + bytes(36) + b"7777",
    "mopaq": at(80, (0, b"MPQ\x1a" + le(32) + le(80))),
    "doom-main-iwad-data": b"IWAD" + le(1) + le(17) + b"abcde" + le(12) + le(5) + b"LUMP\0\0\0\0",
    "doom-patch-pwad-data": b"PWAD" + le(1) + le(12) + le(28) + le(5) + b"LUMP\0\0\0\0" + b"abcde",
}
#: Those whose sums cover all of it.
SURE = {"png", "dex", "cramfs", "uimage", "mng", "jng"}
#: Those with a last chunk, or a number of them.
EXACT = {"png", "jpeg", "android_sparse", "mng", "jng", "ivf", "btrfs-stream-file"}
#: Those whose end is only a mark.
WEAK = {"pdf", "svg-xml", "dfu"}
#: Those that end where the next one does not begin: a cut one can look whole.
OPEN = {"iso-media", "quicktime", "ogg", "midi", "pdf", "jpeg-2000", "coreaudio-format-audio-file", "wavpack-lossless-audio", "uf2", "grb2", "svg-xml", "tcpdump-pcap", "pcapng", "flv", "bufr", "grb"}
#: Those with a mark that is long enough to be found everywhere, or with checks beside it.
MARKED = {
    "exfat", "fat", "jpeg-2000", "sony-wave64-riff-data", "fontconfig-cache-file", "g-ir-binary-database", "mng", "jng", "icns", "iff-data", "linux-swap-file", "coreaudio-format-audio-file",
    "sun-next-audio-data", "wavpack-lossless-audio", "ivf", "gimp-gbr", "gimp-pat", "farbfeld-image-data", "sun-raster-image-data", "apple-file-system", "apple-hfs-plus", "btrfs-stream-file", "ms-evtx",
    "ms-windows-registry-file", "ms-htmlhelp", "windows-enhanced-metafile", "linux-kernel", "arsc", "hermes-javascript-bytecode", "allwinner-egon-bt0-boot", "intel-aml", "uf2", "dfu", "dsf", "dff", "vgm",
    "djvu", "ktx2", "gltf-binary", "e57", "zim", "esri-shapefile", "mopaq", "doom-main-iwad-data", "doom-patch-pwad-data",
    "tcpdump-pcap", "pcapng", "flv", "dpx", "gettext-translation",
}


#: The catalog says nothing where a plugin knows the format, and these samples have a frame but no contents.
PARSED = {"android_sparse", "arsc", "dex", "erofs", "exfat", "ext", "f2fs", "fdt", "gpt", "iso9660", "logfs", "squashfs", "uimage"}


class Recipes(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.frames = {}
        for r in msg.decode_catalog(FORMATS.read_bytes()).rows:
            if r.frame is not None:
                cls.frames.setdefault(r.name, frames.read(r.frame))

    def test_there_is_a_sample_of_each(self):
        self.assertEqual(set(SAMPLES), set(self.frames))

    def test_between_other_bytes(self):
        for name, data in SAMPLES.items():
            for behind in (b"", NOTHING[:300]):
                with self.subTest(name, behind=len(behind)):
                    got = says(self.frames[name], data + behind)
                    self.assertEqual((got["length"], got["end"]), (len(data), "exact" if name in EXACT else "claimed"))
                    self.assertEqual(got["confidence"], "sure" if name in SURE else "weak" if name in WEAK else "likely")

    def test_cut(self):
        for name, data in SAMPLES.items():
            for n in sorted({*range(0, len(data), max(1, len(data) // 97)), len(data) - 1}):
                got = says(self.frames[name], data[:n])
                if got is not None:
                    self.assertNotEqual(got["confidence"], "sure", (name, n))
                    self.assertNotEqual(got["end"], "exact", (name, n))
                    self.assertTrue(got["length"] is None or name in OPEN and got["length"] <= n, (name, n, got))

    def test_other_layouts_have_no_end(self):
        """What a recipe isn't for: no end is better than a wrong one."""
        kernel = SAMPLES["linux-kernel"]
        for name, data in (
            ("linux-swap-file", at(3 * 131072, (1028, le(2)), (131062, b"SWAPSPACE2"))),  # pages of 128 KiB
            ("bufr", b"BUFR\0\0\x18\1" + bytes(80)),  # edition 1: the length of its first section
            ("grb", b"GRIB\x80\0\x18\1" + bytes(80)),  # more than 8 MiB
            ("mopaq", SAMPLES["mopaq"][:12] + b"\1" + SAMPLES["mopaq"][13:]),  # version 2
            ("linux-kernel", kernel[:518] + b"\3" + kernel[519:]),  # an old protocol, whose length has two bytes
            ("linux-kernel", at(4096, (0, b"MZ\0\0zimg"), (500, le(1)))),
            ("ms-htmlhelp", at(200, (0, b"ITSF" + le(3) + le(96)), (56, le(120, 8)), (104, le(150, 8)))),
            ("sun-raster-image-data", struct.pack(">8I", 0x59A66A95, 4, 3, 8, 0, 0, 0, 0) + bytes(12)),
            ("sun-next-audio-data", b".snd" + struct.pack(">IIIII", 24, 0xFFFFFFFF, 1, 8000, 1) + b"abcdefg"),
            ("coreaudio-format-audio-file", b"caff\0\1\0\0" + b"data" + b"\xff" * 8 + b"abcde"),
            ("jpeg-2000", box(b"jP  ", b"\r\n\x87\n") + b"\0\0\0\0jp2cabcd"),
            ("fontconfig-cache-file", b"\x04\xfc\x02\xfc" + le(9) + le(40) + le(32) + bytes(24)),  # 32 bits
        ):
            with self.subTest(name):
                got = says(self.frames[name], data)
                self.assertIsNone((got or {}).get("length"))

    def test_damaged(self):
        for name in SURE:
            data = SAMPLES[name]
            for n in range(8 if name in ("png", "dex", "mng", "jng") else 0, len(data)):
                got = says(self.frames[name], data[:n] + bytes([data[n] ^ 0x10]) + data[n + 1 :])
                self.assertNotEqual((got or {}).get("confidence"), "sure", (name, n))

    def test_random_bytes_behind_a_mark(self):
        r = random.Random(3)
        for name, frame in self.frames.items():
            for _ in range(200):
                got = says(frame, SAMPLES[name][:8] + r.getrandbits(8 * 3000).to_bytes(3000, "little"))
                self.assertNotEqual((got or {}).get("confidence"), "sure", name)


@unittest.skipUnless(os.path.exists(BURY.PPARSE), MISSING)
class Framed(Both):
    def framed(self, *path):
        return [r for r in self.records(*path) if r["record"] == "named"]

    def test_where_they_are(self):
        buried = ("png", "jpeg", "webp", "iso-media", "ogg", "midi", "pdf", "sqlite3", "woff", "cab", "dex", "squashfs", "cramfs", "logfs", "romfs", "ext", "erofs", "xfs", "ntfs", "iso9660", "gpt", "android_sparse", "uimage", "fdt", *sorted(MARKED))
        data, want = bytearray(NOTHING[:700]), []
        for name in (n for n in buried if n not in PARSED):
            if name != "pdf":  # the last mark is all that it has
                want.append((len(data), len(SAMPLES[name]), name))
            data += SAMPLES[name] + NOTHING[:300]
        got = self.framed(self.file("f", bytes(data)))
        self.assertEqual([(r["offset"], r["length"], r["format"]) for r in got if r["format"] != "pdf"], want)
        self.assertTrue(all("confidence" in r for r in got))

    def test_what_is_inside(self):
        """Nobody has opened it, so the hunt goes on in there."""
        z = zipped([("x.txt", b"hello")])
        disk = at(5000, (0, SAMPLES["romfs"][:8] + struct.pack(">I", 5000)), (1000, z))
        path = self.file("f", NOTHING[:300] + disk + NOTHING[:200] + z)
        got = self.framed(path)
        self.assertEqual([(r["offset"], r["length"], r["format"]) for r in got], [(300, 5000, "romfs")])
        inside = [r for r in self.records(path) if r["record"] == "finding" and r["offset"] == 1300]
        self.assertEqual(got[0]["holds"], [inside[0]["id"]])
        self.assertRegex(self.hunt(path), r"(?m)^ *@300 +romfs, framed, likely, 5000 bytes \([^)]+\); holds 1 finding$")

    def test_a_file_that_is_longer_cut_or_damaged(self):
        self.file("a.png", PNG + b"more")
        self.file("b.png", PNG[:-14])
        self.file("c.png", PNG[:30] + b"!" + PNG[31:])
        out = self.hunt(self.top)
        for name, words in (("a", "sure, %d bytes" % len(PNG)), ("b", "likely, cut"), ("c", "weak, a sum is wrong")):
            self.assertRegex(out, r"(?m)^  %s\.png +png, framed, %s \(PNG image data\)$" % (name, words))

    def test_two_over_each_other(self):
        """A frame of an own catalog, and a thing in a thing."""
        size = {"size": ["number", ["field", 4, "u32le"]]}
        own = self.catalog(dataclasses.replace(row("sized", tag(b"SIZE"), sweep=True), frame=size))
        data = NOTHING[:100] + b"SIZE" + le(50) + b"...." + b"SIZE" + le(60) + bytes(200)
        got = self.framed(self.file("f", data), *own)
        self.assertEqual([(r["offset"], r["length"], r["confidence"], r["end"], r["evidence"]) for r in got], [(100, 50, "likely", "claimed", ["bytes", "size"]), (112, 60, "likely", "claimed", ["bytes", "size"])])


if __name__ == "__main__":
    unittest.main()
