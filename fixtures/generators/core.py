"""Generate self-contained, small archive and safetensors fixtures."""
import gzip
import io
import json
import struct
import tarfile
import zipfile
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def safetensors(entries):
    header = {}
    data = bytearray()
    for name, dtype, shape, payload in entries:
        start = len(data)
        data.extend(payload)
        header[name] = {"dtype": dtype, "shape": shape, "data_offsets": [start, len(data)]}
    raw = json.dumps(header, separators=(",", ":")).encode()
    raw += b" " * (-len(raw) % 8)
    return struct.pack("<Q", len(raw)) + raw + data


model = safetensors([("a", "F32", [2], struct.pack("<ff", 1, 2)),
                     ("b", "I8", [2], b"\x01\xff")])
(ROOT / "model.safetensors").write_bytes(model)
(ROOT / "duplicates.json").write_bytes(b'{"x":1,"x":2}')
(ROOT / "nested.json").write_text("[" * 100 + "0" + "]" * 100)
for index, name in enumerate(("a", "b"), 1):
    (ROOT / f"model-0000{index}-of-00002.safetensors").write_bytes(
        safetensors([(name, "I8", [1], bytes([index]))]))
(ROOT / "model.safetensors.index.json").write_text(json.dumps({
    "metadata": {"total_size": 2},
    "weight_map": {"a": "model-00001-of-00002.safetensors", "b": "model-00002-of-00002.safetensors"},
}, sort_keys=True))
(ROOT / "single.gz").write_bytes(gzip.compress(b"first", mtime=0))
(ROOT / "multi.gz").write_bytes(gzip.compress(b"first", mtime=0) + gzip.compress(b"second", mtime=0))
for name, fmt in (("ustar.tar", tarfile.USTAR_FORMAT), ("gnu.tar", tarfile.GNU_FORMAT),
                  ("pax.tar", tarfile.PAX_FORMAT)):
    with tarfile.open(ROOT / name, "w", format=fmt) as archive:
        for member, payload in (("data", b"old"), ("data", b"new"),
                                ("x" * 150 if fmt != tarfile.USTAR_FORMAT else "short", b"long")):
            entry = tarfile.TarInfo(member)
            entry.size = len(payload)
            archive.addfile(entry, io.BytesIO(payload))
with tarfile.open(ROOT / "weights.tar", "w", format=tarfile.USTAR_FORMAT) as archive:
    entry = tarfile.TarInfo("model.safetensors")
    entry.size = len(model)
    archive.addfile(entry, io.BytesIO(model))
(ROOT / "weights.tar.gz").write_bytes(gzip.compress((ROOT / "weights.tar").read_bytes(), mtime=0))
# Every ZIP entry uses a fixed timestamp so the fixtures are reproducible.
EPOCH = (1980, 1, 1, 0, 0, 0)


def entry(name, compression):
    info = zipfile.ZipInfo(name, date_time=EPOCH)
    info.compress_type = compression
    info.external_attr = 0o644 << 16
    return info


for name, compression in (("stored.zip", zipfile.ZIP_STORED), ("deflated.zip", zipfile.ZIP_DEFLATED)):
    with zipfile.ZipFile(ROOT / name, "w") as archive:
        archive.writestr(entry("data", compression), b"archive fixture")
with zipfile.ZipFile(ROOT / "sample.npz", "w") as archive:
    header = b"{'descr': '<i4', 'fortran_order': False, 'shape': (2,), }"
    header += b" " * (-(10 + len(header) + 1) % 64) + b"\n"
    archive.writestr(entry("a.npy", zipfile.ZIP_DEFLATED), b"\x93NUMPY\x01\x00" +
                     struct.pack("<H", len(header)) + header + struct.pack("<ii", 1, 2))


class Unseekable(io.BytesIO):
    """A stream zipfile cannot seek back in, so it writes data descriptors."""

    def seekable(self):
        return False

    def seek(self, *args):
        raise io.UnsupportedOperation


stream = Unseekable()
with zipfile.ZipFile(stream, "w") as archive:
    with archive.open(entry("data", zipfile.ZIP_DEFLATED), "w") as member:
        member.write(b"descriptor fixture")
(ROOT / "descriptor.zip").write_bytes(stream.getvalue())


def zip64(name, payload):
    """A stored member written entirely in ZIP64 form (APPNOTE 4.3.14, 4.3.15, 4.5.3):
    sizes and offset in ZIP64 extra fields of both the local and the central header,
    a ZIP64 end of central directory record and locator, and 0xFFFF/0xFFFFFFFF
    placeholders in the classic end record."""
    crc, raw = zlib.crc32(payload), name.encode()
    dos_time, dos_date = 0, (0 << 9) | (1 << 5) | 1  # 1980-01-01 00:00
    local_extra = struct.pack("<HHQQ", 1, 16, len(payload), len(payload))
    local = struct.pack("<IHHHHHIIIHH", 0x04034B50, 45, 0, 0, dos_time, dos_date, crc,
                        0xFFFFFFFF, 0xFFFFFFFF, len(raw), len(local_extra)) + raw + local_extra
    central_extra = struct.pack("<HHQQQ", 1, 24, len(payload), len(payload), 0)
    central = struct.pack("<IHHHHHHIIIHHHHHII", 0x02014B50, 45, 45, 0, 0, dos_time, dos_date, crc,
                          0xFFFFFFFF, 0xFFFFFFFF, len(raw), len(central_extra), 0, 0, 0,
                          0o644 << 16, 0xFFFFFFFF) + raw + central_extra
    central_offset = len(local) + len(payload)
    zip64_end_offset = central_offset + len(central)
    zip64_end = struct.pack("<IQHHIIQQQQ", 0x06064B50, 44, 45, 45, 0, 0, 1, 1,
                            len(central), central_offset)
    locator = struct.pack("<IIQI", 0x07064B50, 0, zip64_end_offset, 1)
    end = struct.pack("<IHHHHIIH", 0x06054B50, 0xFFFF, 0xFFFF, 0xFFFF, 0xFFFF,
                      0xFFFFFFFF, 0xFFFFFFFF, 0)
    return local + payload + central + zip64_end + locator + end


(ROOT / "zip64.zip").write_bytes(zip64("data", b"zip64 fixture"))
