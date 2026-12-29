#!/usr/bin/env python3
"""Android packages, their binary XML and their table of resources (standard library only, deterministic).

    python3 fixtures/generators/android.py [DIR]

The structures are those of Android's ResourceTypes.h and of the documents about APK signatures. The certificate and the signatures are made up: they have the right form, and no
key belongs to them, so nothing accepts them. python/tests/test_apk.py and test_android_xml.py compare the parsers with aapt2 and apksigner on packages that these tools make.
"""

import os
import struct
import sys
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
NONE = 0xFFFFFFFF
ANDROID = "http://schemas.android.com/apk/res/android"
#: Numbers of attributes in Android's own resources.
IDS = {"versionCode": 0x0101021B, "versionName": 0x0101021C, "minSdkVersion": 0x0101020C, "targetSdkVersion": 0x01010270, "name": 0x01010003, "label": 0x01010001, "required": 0x0101028E, "hasCode": 0x0101000C}
#: Types of values.
REFERENCE, STRING, FLOAT, DIMENSION, DECIMAL, HEX, BOOLEAN, COLOR = 1, 3, 4, 5, 0x10, 0x11, 0x12, 0x1C


def chunk(kind, head, body=b""):
    return struct.pack("<HHI", kind, 8 + len(head), 8 + len(head) + len(body)) + head + body


def fill(b, n=4):
    return b + bytes(-len(b) % n)


def pool(strings, utf8=False):
    out, at = b"", []
    for s in strings:
        at.append(len(out))
        if utf8:
            raw, units = s.encode(), len(s.encode("utf-16-le")) // 2
            length = lambda n: bytes([n]) if n < 128 else bytes([0x80 | n >> 8, n & 255])
            out += length(units) + length(len(raw)) + raw + b"\0"
        else:
            raw = s.encode("utf-16-le")
            out += struct.pack("<H", len(raw) // 2) + raw + b"\0\0"
    out = fill(out)
    return chunk(1, struct.pack("<IIIII", len(strings), 0, 0x100 if utf8 else 0, 28 + 4 * len(strings), 0), b"".join(struct.pack("<I", n) for n in at) + out)


def value(kind, data):
    return struct.pack("<HBBI", 8, 0, kind, data & 0xFFFFFFFF)


def axml(root, utf8=False):
    """``root``: (name, {attribute: value}, [children]). An attribute of Android is ``android:NAME``. A value is a text, a bool, a number, or (type, number); a child can be a text."""
    names = []  # those with a number come first

    def collect(e):
        if isinstance(e, tuple):
            names.extend(k.split(":")[1] for k in e[1] if k.startswith("android:"))
            for c in e[2]:
                collect(c)

    collect(root)
    strings = list(dict.fromkeys(names))
    mapped = len(strings)

    def s(text, own=False):
        if text not in strings[mapped:]:
            strings.append(text)
        return strings.index(text, mapped)

    def element(e, line):
        if isinstance(e, str):
            i = s(e)
            return chunk(0x104, struct.pack("<II", line, NONE), struct.pack("<I", i) + value(0, 0))
        name, attributes, children = e
        body = b""
        for k, v in sorted(attributes.items(), key=lambda kv: IDS.get(kv[0].split(":")[-1], NONE)):
            space, key = (s(ANDROID), names_at[k.split(":")[1]]) if k.startswith("android:") else (NONE, s(k))
            raw = NONE
            if isinstance(v, str):
                raw = s(v)
                v = (STRING, raw)
            elif isinstance(v, bool):
                v = (BOOLEAN, NONE if v else 0)
            elif isinstance(v, int):
                v = (DECIMAL, v)
            body += struct.pack("<III", space, key, raw) + value(*v)
        i = s(name)
        head = struct.pack("<IIHHHHHH", NONE, i, 20, 20, len(attributes), 0, 0, 0)
        inner = b"".join(element(c, line + n + 1) for n, c in enumerate(children))
        return chunk(0x102, struct.pack("<II", line, NONE), head + body) + inner + chunk(0x103, struct.pack("<II", line, NONE), struct.pack("<II", NONE, i))

    names_at = {n: i for i, n in enumerate(strings)}
    prefix, uri = s("android"), s(ANDROID)
    tree = chunk(0x100, struct.pack("<II", 1, NONE), struct.pack("<II", prefix, uri)) + element(root, 2) + chunk(0x101, struct.pack("<II", 1, NONE), struct.pack("<II", prefix, uri))
    return chunk(3, b"", pool(strings, utf8) + chunk(0x180, b"", b"".join(struct.pack("<I", IDS[n]) for n in strings[:mapped])) + tree)


def config(language="", density=0):
    b = bytearray(64)
    b[0:4] = struct.pack("<I", 64)
    b[8 : 8 + len(language)] = language.encode()
    b[14:16] = struct.pack("<H", density)
    return bytes(b)


def arsc(package, types, utf8=True):
    """``types``: [(type, [(name of the entry)], [(config, {entry: value}, form)])]; a value is a text, (type, number), or a list of (number of a key, (type, number)) with a parent in front.
    ``form``: "", "sparse", "short" (offsets of 16 bits) or "compact"."""
    texts, keys = [], []

    def one(v):
        if isinstance(v, str):
            if v not in texts:
                texts.append(v)
            return STRING, texts.index(v)
        return v

    body = b""
    for number, (_, names, configs) in enumerate(types, 1):
        for n in names:
            if n not in keys:
                keys.append(n)
        body += chunk(0x202, struct.pack("<BBHI", number, 0, len(configs), len(names)), struct.pack("<%dI" % len(names), *[0x40000000] * len(names)))
        for conf, values, form in configs:
            entries, at = b"", {}
            for i, n in enumerate(names):
                if n not in values:
                    continue
                at[i], v, key = len(entries), values[n], keys.index(n)
                if isinstance(v, list):
                    entries += struct.pack("<HHIII", 16, 1, key, v[0], len(v) - 1) + b"".join(struct.pack("<I", k) + value(*one(x)) for k, x in v[1:])
                elif form == "compact":
                    kind, data = one(v)
                    entries += struct.pack("<HHI", key, 8 | kind << 8, data)
                else:
                    entries += struct.pack("<HHI", 8, 0, key) + value(*one(v))
            if form == "sparse":
                index, count, flags = b"".join(struct.pack("<HH", i, o // 4) for i, o in at.items()), len(at), 1
            elif form == "short":
                index, count, flags = fill(b"".join(struct.pack("<H", at[i] // 4 if i in at else 0xFFFF) for i in range(len(names)))), len(names), 2
            else:
                index, count, flags = b"".join(struct.pack("<I", at.get(i, NONE)) for i in range(len(names))), len(names), 0
            head = struct.pack("<BBHII", number, flags, 0, count, 20 + len(conf) + len(index)) + conf
            body += chunk(0x201, head, index + entries)
    type_names, key_names = pool([t[0] for t in types]), pool(keys, utf8=True)
    head = struct.pack("<I", 0x7F) + package.encode("utf-16-le").ljust(256, b"\0") + struct.pack("<IIIII", 288, 0, 288 + len(type_names), 0, 0)
    inner = chunk(0x200, head, type_names + key_names + body)
    return chunk(2, struct.pack("<I", 1), pool(texts, utf8) + inner)


def der(tag, *parts):
    b = b"".join(parts)
    n = len(b)
    return bytes([tag]) + (bytes([n]) if n < 128 else bytes([0x82, n >> 8, n & 255])) + b


def oid(text):
    first, second, *rest = map(int, text.split("."))
    out = bytes([first * 40 + second])
    for n in rest:
        digits = [n & 127]
        while n > 127:
            n >>= 7
            digits.append(n & 127 | 128)
        out += bytes(reversed(digits))
    return der(6, out)


def certificate():
    """Of somebody who isn't there, with a key of 2048 bits that is no key."""
    name = der(0x30, *(der(0x31, der(0x30, oid(k), der(t, v.encode()))) for k, t, v in (("2.5.4.6", 0x13, "DE"), ("2.5.4.10", 0x0C, "Beispiel"), ("2.5.4.3", 0x0C, "Nobody"))))
    algorithm = der(0x30, oid("1.2.840.113549.1.1.11"), der(5))
    key = der(0x30, der(2, b"\0" + b"\xa5" * 256), der(2, b"\1\0\1"))
    inner = der(
        0x30, der(0xA0, der(2, b"\2")), der(2, b"\x12\x34"), algorithm, name, der(0x30, der(0x17, b"240501120000Z"), der(0x18, b"20510501120000Z")), name,
        der(0x30, der(0x30, oid("1.2.840.113549.1.1.1"), der(5)), der(3, b"\0" + key)),
    )
    return der(0x30, inner, algorithm, der(3, b"\0" + b"\x5a" * 256))


def pkcs7(cert):
    data = der(0x30, der(2, b"\1"), der(0x31), der(0x30, oid("1.2.840.113549.1.7.1")), der(0xA0, cert), der(0x31))
    return der(0x30, oid("1.2.840.113549.1.7.2"), der(0xA0, data))


def part(*parts):
    b = b"".join(parts)
    return struct.pack("<I", len(b)) + b


def signing_block(cert):
    digests, signatures = part(part(struct.pack("<I", 0x0103), part(bytes(32)))), part(part(struct.pack("<I", 0x0103), part(b"\x5a" * 256)))
    v2 = part(part(part(digests, part(part(cert)), part()), signatures, part(b"key")))
    sdk = struct.pack("<II", 28, 0x7FFFFFFF)
    v3 = part(part(part(digests, part(part(cert)), sdk, part()), sdk, signatures, part(b"key")))
    pairs = b"".join(struct.pack("<QI", 4 + len(v), i) + v for i, v in ((0x7109871A, v2), (0xF05368C0, v3), (0x12345678, b"nobody knows"), (0x42726577, bytes(100))))
    size = struct.pack("<Q", len(pairs) + 24)
    return size + pairs + size + b"APK Sig Block 42"


def package(entries, block=b""):
    """``entries``: (name, data, deflated, how): what the directory says instead of the truth (``method``, ``flags``), and ``align``."""
    out, directory = b"", b""
    for name, data, deflated, how in entries:
        raw = name.encode()
        c = zlib.compressobj(9, zlib.DEFLATED, -15)
        packed = c.compress(data) + c.flush() if deflated else data
        method, flags = how.get("method", 8 if deflated else 0), how.get("flags", 0)
        here = len(out)
        extra = bytes(-(here + 30 + len(raw)) % how.get("align", 1))
        common = struct.pack("<HHHHIII", flags, method, 0, 0x58A1, zlib.crc32(data), len(packed), len(data))
        out += b"PK\3\4" + struct.pack("<H", 20) + common + struct.pack("<HH", len(raw), len(extra)) + raw + extra + packed
        directory += b"PK\1\2" + struct.pack("<HH", 20, 20) + common + struct.pack("<HHHHHII", len(raw), 0, 0, 0, 0, 0, here) + raw
    out += block
    return out + directory + b"PK\5\6" + struct.pack("<HHHHIIH", 0, 0, len(entries), len(entries), len(directory), len(out), 0)


MANIFEST = ("manifest", {"android:versionCode": 7, "android:versionName": "1.2", "package": "org.example.tiny"}, [
    ("uses-sdk", {"android:minSdkVersion": 26, "android:targetSdkVersion": 34}, []),
    ("uses-permission", {"android:name": "android.permission.CAMERA"}, []),
    ("uses-feature", {"android:name": "android.hardware.camera", "android:required": False}, []),
    ("application", {"android:label": (REFERENCE, 0x7F010000), "android:hasCode": False}, []),
])
TABLE = [
    ("string", ["app_name", "greeting", "only_here"], [
        (config(), {"app_name": "Tiny", "greeting": "Hello", "only_here": "one"}, ""), (config("de"), {"app_name": "Winzig"}, "sparse"), (config("fr"), {"greeting": "Bonjour"}, "short"),
        (config("it"), {"greeting": "Ciao"}, "compact"),
    ]),
    ("color", ["accent"], [(config(), {"accent": (COLOR, 0xFF336699)}, "")]),
    ("style", ["Theme"], [(config(density=320), {"Theme": [0x01030005, (0x01010001, "a label"), (0x01010098, (REFERENCE, 0x7F020000))]}, "")]),
    ("array", ["names"], [(config(), {"names": [0, (0x02000000, "one"), (0x02000001, "Tiny")]}, "")]),
]


def tiny():
    cert = certificate()
    return package([
        ("AndroidManifest.xml", axml(MANIFEST), True, {}), ("resources.arsc", arsc("org.example.tiny", TABLE), False, {"align": 4}), ("assets/model.json", b'{"weights": [1, 2, 3]}', False, {"align": 4}),
        ("lib/arm64-v8a/libtiny.so", b"this is not a program", False, {"align": 4096}), ("lib/x86_64/libtiny.so", b"this is not a program either", True, {}),
        ("META-INF/CERT.SF", b"Signature-Version: 1.0\r\n\r\n", True, {}), ("META-INF/CERT.RSA", pkcs7(cert), True, {}),
    ], signing_block(cert))


def odd():
    """What makes some tools stumble, and Android not: made-up methods, false flags, a name that comes twice."""
    return package([
        ("AndroidManifest.xml", axml(MANIFEST, utf8=True), False, {"method": 0x1234}), ("assets/hidden.json", b'{"hidden": true}', True, {"flags": 1}), ("assets/twice.json", b"[1]", False, {}),
        ("assets/twice.json", b"[2]", False, {}),
    ])


def main():
    to = sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, "..", "android")
    os.makedirs(to, exist_ok=True)
    for name, data in {"tiny.apk": tiny(), "odd.apk": odd(), "manifest.axml": axml(MANIFEST), "resources.arsc": arsc("org.example.tiny", TABLE)}.items():
        with open(os.path.join(to, name), "wb") as f:
            f.write(data)


if __name__ == "__main__":
    main()
