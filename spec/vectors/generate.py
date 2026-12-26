"""Generate deterministic CBOR profile vectors without external packages."""
import json
import struct
from pathlib import Path


def head(major, n):
    if n < 24:
        return bytes([major << 5 | n])
    for flag, fmt, maximum in ((24, ">B", 255), (25, ">H", 65535),
                               (26, ">I", 0xFFFFFFFF), (27, ">Q", 0xFFFFFFFFFFFFFFFF)):
        if n <= maximum:
            return bytes([major << 5 | flag]) + struct.pack(fmt, n)
    raise ValueError(n)


def tag(n, data):
    return head(6, n) + data


def array(*items):
    return head(4, len(items)) + b"".join(items)


def text(s):
    raw = s.encode()
    return head(3, len(raw)) + raw


def binary(raw):
    return head(2, len(raw)) + raw


def uint(n):
    return head(0, n)


cases = []


def add(name, diagnostic, encoded, valid=True, reason=None, limits=None, cddl=None):
    """cddl="reject": CDDL alone can detect the violation (checked by tools/validate.py)."""
    cases.append(dict(name=name, diagnostic=diagnostic, hex=encoded.hex(), valid=valid,
                      reason=reason, limits=limits, cddl=cddl))


# ----- valid: integers -----
for n in (0, 1, 10, 23):
    add(f"uint-{n}", str(n), uint(n))
    add(f"negative-{n + 1}", str(-1 - n), head(1, n))
for value in (24, 255, 256, 65535, 65536, 2**32 - 1, 2**32, 2**64 - 1):
    add(f"boundary-{value}", str(value), uint(value))
for magnitude in (24, 255, 256, 65535, 65536, 2**32 - 1, 2**32, 2**64 - 1):
    add(f"boundary-negative-{magnitude + 1}", str(-1 - magnitude), head(1, magnitude))

# ----- valid: simple values, strings -----
for name, diag, data in (
    ("null", "null", b"\xf6"), ("false", "false", b"\xf4"), ("true", "true", b"\xf5"),
    ("text-empty", '""', text("")), ("text", '"é"', text("é")),
    ("text-24", '"' + "a" * 24 + '"', text("a" * 24)),
    ("bytes-empty", "h''", binary(b"")), ("bytes", "h'00ff'", binary(b"\x00\xff")),
    ("bytes-256", "h'" + "00" * 256 + "'", binary(bytes(256))),
    ("encoded-text", '40001(["latin-1", h\'e9\'])', tag(40001, array(text("latin-1"), binary(b"\xe9")))),
    ("encoded-text-empty", '40001(["cp1252", h\'\'])', tag(40001, array(text("cp1252"), binary(b"")))),
):
    add(name, diag, data)

# ----- valid: containers and profile tags -----
for name, diag, data in (
    ("list-empty", "[]", array()),
    ("list", "[true, 2]", array(b"\xf5", uint(2))),
    ("list-nested", "[[], [[]]]", array(array(), array(array()))),
    ("list-24", "[" + ", ".join(["0"] * 24) + "]", array(*[uint(0)] * 24)),
    ("pairs-empty", "40003([])", tag(40003, array())),
    ("pairs", '40003([["a", 1], ["a", 2]])',
     tag(40003, array(array(text("a"), uint(1)), array(text("a"), uint(2))))),
    ("pairs-nonstring-keys", "40003([[1, null], [[1], h'00']])",
     tag(40003, array(array(uint(1), b"\xf6"), array(array(uint(1)), binary(b"\x00"))))),
    ("pairs-nested", '40003([["m", 40003([["k", [1, 2]]])]])',
     tag(40003, array(array(text("m"), tag(40003, array(array(text("k"), array(uint(1), uint(2))))))))),
    ("span", "40002([1, 4, 8])", tag(40002, array(uint(1), uint(4), uint(8)))),
    ("span-large", "40002([3, 200000000000, 18446744073709551615])",
     tag(40002, array(uint(3), uint(200000000000), uint(2**64 - 1)))),
    ("noderef", "40004([12, 1])", tag(40004, array(uint(12), uint(1)))),
    ("list-of-tags", "[40002([1, 0, 0]), 40004([0, 0])]",
     array(tag(40002, array(uint(1), uint(0), uint(0))), tag(40004, array(uint(0), uint(0))))),
):
    add(name, diag, data)

# ----- valid: bigints -----
for name, diag, data in (
    ("bigint-2^64", "2(h'010000000000000000')", tag(2, binary(b"\x01" + bytes(8)))),
    ("bigint-large", "2(h'0123456789abcdef0123456789abcdef')", tag(2, binary(bytes.fromhex("0123456789abcdef0123456789abcdef")[0:]))),
    ("negative-bigint", "3(h'010000000000000000')", tag(3, binary(b"\x01" + bytes(8)))),
):
    add(name, diag, data)

# ----- valid: floats at every width -----
for width, code, fmt, suffix in ((16, 0xF9, ">e", "_1"), (32, 0xFA, ">f", "_2"), (64, 0xFB, ">d", "_3")):
    for label, value, diag in (("one", 1.0, "1.0"), ("one-half", 1.5, "1.5"), ("minus-two", -2.0, "-2.0"),
                               ("zero", 0.0, "0.0"), ("negative-zero", -0.0, "-0.0"),
                               ("infinity", float("inf"), "Infinity"),
                               ("negative-infinity", float("-inf"), "-Infinity")):
        add(f"float{width}-{label}", diag + suffix, bytes([code]) + struct.pack(fmt, value))
add("float16-smallest-subnormal", "5.960464477539063e-08_1", bytes.fromhex("f90001"))
add("float32-pi", "3.1415927410125732_2", bytes.fromhex("fa40490fdb"))
add("float64-pi", "3.141592653589793_3", bytes.fromhex("fb400921fb54442d18"))
add("float64-one-third", "0.3333333333333333_3", bytes.fromhex("fb3fd5555555555555"))
add("nan16", "NaN_1", bytes.fromhex("f97e00"))
add("nan32", "NaN_2", bytes.fromhex("fa7fc00000"))
add("nan64", "NaN_3", bytes.fromhex("fb7ff8000000000000"))
add("float-width-kept", "[1.0_1, 1.0_2, 1.0_3]",
    array(bytes.fromhex("f93c00"), bytes.fromhex("fa3f800000"), bytes.fromhex("fb3ff0000000000000")))

# ----- invalid: encoding (CDDL cannot see these; decoder conformance only) -----
for name, data, reason in (
    ("nonminimal-int", "1817", "nonminimal integer argument"),
    ("nonminimal-int-16", "190017", "nonminimal integer argument"),
    ("nonminimal-negative", "3817", "nonminimal integer argument"),
    ("nonminimal-text-length", "780161", "nonminimal string length"),
    ("nonminimal-bytes-length", "580100", "nonminimal string length"),
    ("nonminimal-array-length", "980100", "nonminimal array length"),
    ("nonminimal-tag", "d9000241 00".replace(" ", ""), "nonminimal tag number"),
    ("nonminimal-tag-40002", "da00009c4283010408", "nonminimal tag number"),
    ("indefinite-array", "9fff", "indefinite-length array"),
    ("indefinite-bytes", "5f4100ff", "indefinite-length byte string"),
    ("indefinite-text", "7f6161ff", "indefinite-length text string"),
    ("break-alone", "ff", "break outside an indefinite item"),
    ("reserved-ai-28", "1c", "reserved additional information 28"),
    ("reserved-ai-29", "3d", "reserved additional information 29"),
    ("reserved-ai-30", "5e", "reserved additional information 30"),
    ("utf8", "61ff", "invalid UTF-8"),
    ("utf8-overlong", "62c0af", "overlong UTF-8"),
    ("utf8-surrogate", "63eda080", "UTF-8 encoded surrogate"),
    ("truncated-int", "1a0000", "truncated integer"),
    ("truncated-array", "820101".removesuffix("01"), "truncated array"),
    ("truncated-bytes", "4400", "truncated byte string"),
    ("trailing-bytes", "0000", "trailing bytes after the item"),
    ("nan16-payload", "f97e01", "noncanonical NaN payload"),
    ("nan16-sign", "f9fe00", "noncanonical NaN sign"),
    ("nan16-signaling", "f97c01", "noncanonical NaN (signaling)"),
    ("nan32-payload", "fa7fc00001", "noncanonical NaN payload"),
    ("nan64-payload", "fb7ff8000000000001", "noncanonical NaN payload"),
    ("bigint-leading-zero", "c24a00010000000000000000", "bigint magnitude has a leading zero"),
    ("bigint-small", "c24101", "bigint fits a native integer"),
    ("bigint-zero", "c240", "bigint fits a native integer"),
    ("negative-bigint-small", "c34101", "bigint fits a native integer"),
    ("negative-bigint-leading-zero", "c34a00010000000000000000", "bigint magnitude has a leading zero"),
    ("length-beyond-input", "5bffffffffffffffff", "length exceeds the remaining input"),
    # CDDL tools decode tags 2 and 3 to integers before validating, so only a decoder sees this.
    ("bigint-of-text", "c26130", "bigint tag content is not a byte string"),
):
    add(name, "", bytes.fromhex(data), False, reason)

# ----- invalid: structure (CDDL also rejects these) -----
for name, data, reason in (
    ("native-map", "a0", "a native map is not a Value"),
    ("native-map-nonempty", "a16161 01".replace(" ", ""), "a native map is not a Value"),
    ("unknown-tag", "d903e800", "unknown tag"),
    ("tag-0-datetime", "c06130", "unknown tag (standard date/time)"),
    ("tag-24-embedded", "d81841f6", "unknown tag (embedded CBOR)"),
    ("undefined", "f7", "simple value undefined"),
    ("simple-16", "f0", "unassigned simple value"),
    ("simple-255", "f8ff", "unassigned simple value"),
    ("span-two-fields", "d99c42820102", "span needs exactly three fields"),
    ("span-four-fields", "d99c428401020304", "span needs exactly three fields"),
    ("span-negative", "d99c42830120 02".replace(" ", ""), "span fields are unsigned"),
    ("span-not-array", "d99c4201", "span content is not an array"),
    ("noderef-text", "d99c44826161 01".replace(" ", ""), "noderef fields are unsigned integers"),
    ("encoded-text-swapped", "d99c41824100 6161".replace(" ", ""), "encoded text is [text, bytes]"),
    ("pairs-short-pair", "d99c43818101", "a map pair has exactly two items"),
    ("pairs-not-array", "d99c43a0", "map-of-pairs content is not an array"),
):
    add(name, "", bytes.fromhex(data), False, reason, cddl="reject")

# ----- invalid: limits (defaults in cbor-profile.md apply when limits is null) -----
for name, data, reason, limits in (
    ("depth", "818100", "depth exceeds limit", {"depth": 2}),
    ("depth-tags", "d99c4381820000", "depth exceeds limit (tags count)", {"depth": 3}),
    ("string-bytes", "43010203", "string exceeds limit", {"string_bytes": 2}),
    ("text-bytes", "63616263", "string exceeds limit", {"string_bytes": 2}),
    ("items", "820102", "item count exceeds limit", {"items": 2}),
    ("items-tag", "d99c4283000000", "item count exceeds limit (the tag counts)", {"items": 4}),
    ("total", "43010203", "total size exceeds limit", {"total_bytes": 3}),
    ("depth-default", "81" * 64 + "00", "depth exceeds the default limit of 64", None),
):
    add(name, "", bytes.fromhex(data), False, reason, limits)

names = [case["name"] for case in cases]
assert len(names) == len(set(names)), "duplicate vector names"
Path(__file__).with_name("cases.json").write_text(json.dumps(cases, indent=2) + "\n")
