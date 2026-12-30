"""Generate frames.json: what the frame of a row of a catalog says about bytes (hunting.md, "Frames"). What is expected is written here by hand, and not asked of a host. Standard
library only; the output is deterministic."""
import binascii
import json
import sys
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "tools"))
from validate import diagnostic  # noqa: E402

cases = []


def case(name, size, data, says, sums=()):
    """``says``: None, or (length, end, confidence, evidence)."""
    frame = '{"size": %s%s}' % (size, ', "sums": [%s]' % ", ".join(sums) if sums else "")
    if says is not None:
        says = dict(length=says[0], end=says[1], confidence=says[2], evidence=says[3].split())
    cases.append(dict(name=name, frame=diagnostic(frame).hex(), data=data.hex(), says=says))


def chunks(at=0, add=2, length='[1, "u8"]', align=1, more=""):
    return '["chunks", {"at": %d, "add": %d, "align": %d, "length": %s%s}]' % (at, add, align, length, ", " + more if more else "")


def table(count="2", align=1, at="4", add=""):
    return '["table", {"at": %s%s, "each": 4, "align": %d, "count": %s, "length": [2, "u16le"], "offset": [0, "u16le"]}]' % (at, add, align, count)


def total(kind="crc32", start="4", length="8", at='[0, "u32le"]', more=""):
    return '{"at": %s, "from": %s, "kind": "%s", "length": %s%s}' % (at, start, kind, length, more)


def number(num):
    return '["number", %s]' % num


def le(n, width=4):
    return n.to_bytes(width, "little")


CUT = (None, "open", "weak", "cut")

# ----- numbers -----
D = bytes([4, 3, 2, 1, 5, 6, 7, 8, 9, 10, 11, 12])
case("a-number", number("7"), D, (7, "claimed", "likely", "size"))
case("all-of-it", number("12"), D, (12, "claimed", "likely", "size"))
case("too-far", number("13"), D, CUT)
case("nothing", number("0"), D, None)
case("u8", number('["field", 1, "u8"]'), D, (3, "claimed", "likely", "size"))
case("u16", number('["sub", ["field", 0, "u16le"], 768]'), D, (4, "claimed", "likely", "size"))
case("u16be", number('["sub", ["field", 0, "u16be"], 1024]'), D, (3, "claimed", "likely", "size"))
case("u24be", number('["sub", ["field", 0, "u24be"], 262912]'), D, (2, "claimed", "likely", "size"))
case("u32", number('["sub", ["field", 0, "u32le"], 16909056]'), D, (4, "claimed", "likely", "size"))
case("u32be", number('["sub", ["field", 0, "u32be"], 67305984]'), D, (1, "claimed", "likely", "size"))
case("u64", number('["sub", ["field", 0, "u64le"], 578431077140398080]'), bytes([5, 0, 0, 0, 0, 0, 7, 8, 9]), (5, "claimed", "likely", "size"))
case("u64be", number('["field", 0, "u64be"]'), bytes(7) + b"\x09" + bytes(4), (9, "claimed", "likely", "size"))
case("field-behind-the-end", number('["field", 9, "u32le"]'), D, None)
case("field-far-behind", number('["field", 18446744073709551615, "u64le"]'), D, None)
case("add-mul", number('["add", 2, ["mul", 2, ["field", 1, "u8"]]]'), D, (8, "claimed", "likely", "size"))
case("add-too-large", number('["add", 18446744073709551615, 1]'), D, None)
case("mul-too-large", number('["mul", 4294967296, 4294967296]'), D, None)
case("sub-below-0", number('["sub", 1, 2]'), D, None)
case("shl", number('["shl", 1, ["field", 1, "u8"]]'), D, (8, "claimed", "likely", "size"))
case("shl-64", number('["shl", 0, 64]'), D, None)
case("shl-too-large", number('["shl", 2, 63]'), D, None)
case("align", number('["align", 5, 4]'), D, (8, "claimed", "likely", "size"))
case("align-0", number('["align", 5, 0]'), D, None)
case("swap", number('["swap", ["field", 0, "u8"], 4, 11]'), D, (11, "claimed", "likely", "size"))
case("swap-another", number('["swap", ["field", 0, "u8"], 5, 11]'), D, (4, "claimed", "likely", "size"))

# ----- chunks: a letter, a length and that much -----
C = b"H\2xyA\1zE\0"
last = "\"last\": [0, h'45']"
case("to-the-last", chunks(more=last), C + b"more", (9, "exact", "likely", "chunks"))
case("no-last", chunks(more=last), C[:-2], CUT)
case("cut-in-a-chunk", chunks(more=last), C[:6], CUT)
case("to-the-end", chunks(), C, (9, "claimed", "likely", "chunks"))
case("to-the-end-with-more", chunks(), C + b"mo", CUT)
case("counted", chunks(more='"count": 2'), C, (7, "exact", "likely", "chunks"))
case("counted-0", chunks(at=3, more='"count": 0'), C, (3, "exact", "likely", "chunks"))
case("counted-too-far", chunks(more='"count": 4'), C, CUT)
case("count-without-a-value", chunks(more='"count": ["field", 99, "u8"]'), C, None)
case("only-these", chunks(more="\"only\": [0, [h'48', h'41']]"), C, (7, "claimed", "likely", "chunks"))
case("only-others", chunks(more="\"only\": [0, [h'41']]"), C, None)
case("only-these-to-the-last", chunks(more=last + ", \"only\": [0, [h'48', h'45']]"), C, None)
case("only-these-cut", chunks(more=last + ", \"only\": [0, [h'48', h'41', h'45']]"), C[:7], CUT)
case("nothing-in-it", chunks(add=0), b"H\0" * 4, None)
case("aligned", chunks(align=4, more=last), b"H\3abc\0\0\0E\1a\0..", (12, "exact", "likely", "chunks"))
case("long", chunks(more=last + ', "long": [255, 2, "u16be"]'), b"H\xff\0\6abcdE\0..", (10, "exact", "likely", "chunks"))
case("bytes", chunks(add=2, length='["bytes", 1, 2]', more=last), b"H\2\3\1" + b"abcd" + b"E\0..", (10, "exact", "likely", "chunks"))
case("bytes-cut", chunks(add=2, length='["bytes", 1, 2]', more=last), b"H\4\3\1", CUT)
case("mark", chunks(more="\"last\": [0, h'41'], \"mark\": h'ffd9'"), C + b"\xff\0\xff\xd9..", (13, "exact", "likely", "chunks"))
case("mark-cut", chunks(more="\"last\": [0, h'41'], \"mark\": h'ffd9'"), C + b"\xff\0\xff", CUT)

WITHIN = '"within": [%d, %s]'
case("within", chunks(more=WITHIN % (1, "2")), C + b"rest", (7, "claimed", "likely", "chunks"))
case("too-long-behind-the-first", chunks(more=WITHIN % (0, "1")), b"A\1zH\2xy", (3, "claimed", "likely", "chunks"))
case("the-first-is-too-long", chunks(more=WITHIN % (0, "1")), C, None)
case("the-first-is-too-short", chunks(more=WITHIN % (3, "9")), C, None)
case("within-and-cut", chunks(more=WITHIN % (1, "2")), C[:3], CUT)
case("within-to-the-last", chunks(more=last + ", " + WITHIN % (1, "2")), C, None)
case("within-a-field", chunks(at=1, more=WITHIN % (1, '["field", 0, "u8"]')), b"\2" + C, (8, "claimed", "likely", "chunks"))
case("within-without-a-value", chunks(more=WITHIN % (1, '["field", 99, "u8"]')), C, None)


def summed(kind="crc32", wrong=()):
    out = b""
    for n, (letter, data) in enumerate(((b"H", b"xy"), (b"A", b"z"), (b"E", b""))):
        c = letter + bytes([len(data)]) + data
        v = zlib.adler32(c) if kind == "adler32" else binascii.crc32(c)
        out += c + (v ^ (n in wrong)).to_bytes(4, "big")
    return out


EACH = last + ', "sum": ["%s", 0, "u32be"]'
case("sums-of-chunks", chunks(add=6, more=EACH % "crc32"), summed() + b"..", (21, "exact", "sure", "chunks sum"))
case("adler-of-chunks", chunks(add=6, more=EACH % "adler32"), summed("adler32"), (21, "exact", "sure", "chunks sum"))
case("a-wrong-sum", chunks(add=6, more=EACH % "crc32"), summed(wrong=(1,)), (21, "exact", "weak", "chunks sum-wrong"))
case("sums-and-cut", chunks(add=6, more=EACH % "crc32"), summed()[:16], (None, "open", "likely", "cut"))
case("a-wrong-sum-and-cut", chunks(add=6, more=EACH % "crc32"), summed(wrong=(0,))[:16], (None, "open", "weak", "cut sum-wrong"))
case("no-room-for-a-sum", chunks(add=2, more=EACH % "crc32"), C, (9, "exact", "weak", "chunks sum-wrong"))

# ----- tables -----
T = b"head" + le(14, 2) + le(3, 2) + le(12, 2) + le(2, 2) + b"abcdefgh"
case("table", table(), T, (17, "claimed", "likely", "table"))
case("table-aligned", table(align=4), T, (20, "claimed", "likely", "table"))
case("table-and-more", table(at='4, "add": 2'), T + b"..", (19, "claimed", "likely", "table"))
case("table-0", table(count="0"), T, (4, "claimed", "likely", "table"))
case("table-not-before-its-end", table(count="1", at="8"), b"." * 8 + bytes(4) + b"....", (12, "claimed", "likely", "table"))
case("table-cut", table(), T[:15], CUT)
case("table-cut-in-an-entry", table(), T[:10], CUT)
case("table-4097", table(count="4097"), T, None)
case("table-count-without-a-value", table(count='["field", 99, "u8"]'), T, None)

# ----- marks -----
M = b"a%%b%%%c"
case("first-mark", '["mark", h\'2525\', 0, "first"]', M, (3, "claimed", "weak", "mark"))
case("last-mark", '["mark", h\'2525\', 0, "last"]', M, (7, "claimed", "weak", "mark"))
case("mark-and-more", '["mark", h\'2525\', 1, "last"]', M, (8, "claimed", "weak", "mark"))
case("mark-and-too-much", '["mark", h\'2525\', 2, "last"]', M, CUT)
case("no-mark", '["mark", h\'2526\', 0, "last"]', M, CUT)

# ----- cases -----
CASES = '["cases", [[0, h\'4c\', %s], [0, h\'42\', %s]]]' % (number('["field", 1, "u16le"]'), number('["field", 1, "u16be"]'))
case("the-first-case", CASES, b"L\5\0abc", (5, "claimed", "likely", "size"))
case("the-second-case", CASES, b"B\0\5abc", (5, "claimed", "likely", "size"))
case("no-case", CASES, b"X\0\5abc", None)
case("no-bytes-for-a-case", CASES, b"", None)
case("a-case-and-its-chunks", '["cases", [[9, h\'00\', %s], [3, h\'79\', %s]]]' % (number("1"), chunks(more=last)), C[:8] + b"\0", (9, "exact", "likely", "chunks"))
case("a-case-behind-the-end", '["cases", [[90, h\'00\', %s], [0, h\'48\', %s]]]' % (number("1"), number("2")), C, (2, "claimed", "likely", "size"))
# ----- sums -----
B = bytes(range(8))
S = le(binascii.crc32(B)) + B
case("sum", number("12"), S + b"..", (12, "claimed", "sure", "size sum"), [total()])
case("sum-crc32c", number("13"), le(0xE3069283) + b"123456789", (13, "claimed", "sure", "size sum"), [total("crc32c", length="9")])
case("sum-adler32", number("13"), le(0x091E01DE) + b"123456789", (13, "claimed", "sure", "size sum"), [total("adler32", length="9")])
case("sum-wrong", number("12"), S[:-1] + b"x", (12, "claimed", "weak", "size sum-wrong"), [total()])
case("sum-with-zeros", number("8"), le(binascii.crc32(bytes(4) + b"abcd")) + b"abcd", (8, "claimed", "sure", "size sum"), [total(start="0", more=', "zero": [0, 4]')])
case("sum-of-less", number("100"), S + bytes(88), (100, "claimed", "likely", "size sum-of-header"), [total()])
case("sum-to-the-end", number("80"), le(binascii.crc32(bytes(16))) + bytes(76), (80, "claimed", "sure", "size sum"), [total(start="64", length="16")])
case("sum-from-65", number("81"), le(binascii.crc32(bytes(16))) + bytes(77), (81, "claimed", "likely", "size sum-of-header"), [total(start="65", length="16")])
case("two-sums-with-a-gap", number("90"), le(binascii.crc32(bytes(10))) + bytes(86), (90, "claimed", "likely", "size sum-of-header"), [total(length="10", start="50"), total(length="10", start="80")])
case("sum-too-far", number("12"), S, (12, "claimed", "weak", "size sum-wrong"), [total(length="9")])
case("sum-without-a-value", number("12"), S, (12, "claimed", "weak", "size sum-wrong"), [total(length='["field", 99, "u8"]')])
case("sum-and-mark", '["mark", h\'0607\', 0, "first"]', S, (12, "claimed", "sure", "mark sum"), [total()])

if __name__ == "__main__":
    assert len({c["name"] for c in cases}) == len(cases)
    text = json.dumps(dict(cases=cases), indent=1) + "\n"
    out = HERE / "frames.json"
    if "--check" in sys.argv:
        sys.exit(0 if out.exists() and out.read_text() == text else "frames.json is not what generate_frames.py makes")
    out.write_text(text)
    print(len(cases), "cases")
