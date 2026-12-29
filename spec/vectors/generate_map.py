"""Generate map.json: what a host reads from a mapped source (step-contract.md, "Maps"), with the answers of a good and of a hostile plugin. Standard library only; the
output is deterministic. `--check` only compares.

A case is a list of texts: its name, `length N` of the source, then in turn
  `out HEX`       an output of the plugin `m`, one for each step; the last one again and again; `out trap` is a trap
  `read O N`, `scan HEX O N`, `sweep HEX FROM TO MAX`, `skip O N`    what is asked of the source
  `asked`         the offset and the length of each question since the last `asked`
and behind each of these, `= ` and what is said.

The file is source 1: 4096 bytes, that at i being the lowest 8 bits of i * i * 31 >> 5. The inputs are its 1000 bytes from 100 on, and 500 from 2000 on. The codec `xor` waits for all of its span, and
then emits each byte xor 0x55, and ends."""
import json
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "tools"))
from validate import diagnostic  # noqa: E402

cases = []


def F(offset, length):
    return bytes((i * i * 31 >> 5) & 255 for i in range(offset, offset + length))


def X(offset, length):
    return bytes(b ^ 0x55 for b in F(offset, length))


def output(state, status='["done", 0]', requests="", ops="", live="false"):
    return "out " + diagnostic('{"live": %s, "state": %s, "ops": [%s], "requests": [%s], "status": %s}' % (live, state, ops, requests, status)).hex()


def wait(requests, state='["map", 0, 10]'):
    return output(state, '["wait"]', requests)


def are(*pieces):
    return output("[%s]" % ", ".join(pieces))


def span(offset, length, n=None, source=1):
    return '[%d, ["span", 40002([%d, %d, %d])]]' % (length if n is None else n, source, offset, length)


def fill(n, value=0):
    return '[%d, ["fill", %d]]' % (n, value)


def codec(n, offset, length, skip=0, name="xor", params="null"):
    return '[%d, ["codec", "%s", %s, 40002([1, %d, %d]), %d]]' % (n, name, params, offset, length, skip)


def missing(n, code="truncated", message="cut"):
    return '[%d, ["missing", ["%s", "%s"]]]' % (n, code, message)


def case(name, length, outputs, *does):
    assert len(does) % 2 == 0
    cases.append([name, "length %d" % length, *outputs, *(t if n % 2 == 0 else "= " + t for n, t in enumerate(does))])


def read(offset, length, data, why=None):
    return "read %d %d" % (offset, length), data.hex() + (" " + why if why else "")


BAD = "internal: malformed map output"
GOOD = are(span(100, 10), fill(5, 7), span(2490, 10), codec(8, 300, 20, 4), missing(4), span(200, 63))
ALL = F(100, 10) + b"\7" * 5 + F(2490, 10) + X(304, 8)

case("each-kind", 100, [GOOD],
     *read(0, 33, ALL), *read(8, 9, ALL[8:17]), *read(30, 10, ALL[30:], "truncated: cut"), *read(34, 2, b"", "truncated: cut"), *read(37, 5, F(200, 5)),
     "skip 0 100", "33", "skip 37 100", "63", *read(98, 9, F(261, 2)), *read(100, 5, b""), *read(1000, 5, b""), "asked", "0,33")
case("the-end-cuts-pieces", 12, [are(span(100, 10), span(2000, 500), fill(9))], *read(0, 100, F(100, 10) + F(2000, 2)), "skip 0 100", "12", "asked", "0,12")
case("questions-go-on", 40, [are(span(100, 10)), are(fill(10, 1)), are(fill(100, 2))],
     *read(0, 40, F(100, 10) + b"\1" * 10 + b"\2" * 20), "asked", "0,40 10,30 20,20", *read(5, 30, F(105, 5) + b"\1" * 10 + b"\2" * 15), "asked", "")
case("an-answer-ends-where-the-next-is", 100, [are(fill(50, 1)), are(fill(100, 2)), are(fill(100, 3))],
     *read(50, 10, b"\1" * 10), *read(10, 50, b"\2" * 40 + b"\1" * 10), *read(0, 12, b"\3" * 10 + b"\2" * 2), "asked", "50,10 10,50 0,12")
case("empty", 0, [GOOD], *read(0, 5, b""), "skip 0 5", "0", "asked", "")
case("reads-tables", 1000, [wait('["bytes", 7, [[1, 100, 4], [1, 2000, 500]]]'), are(fill(1000, 9))], *read(0, 2, b"\x09\x09"), "asked", "0,2")
case("reads-are-clamped", 1000, [wait('["bytes", 7, [[1, 99, 4], [1, 1090, 50], [2, 0, 9]]]'), are(fill(1000, 9))], *read(0, 2, b"\x09\x09"))
case("eight-steps", 1000, [wait('["bytes", 1, [[1, 100, 1]]]')] * 7 + [are(fill(1))], *read(0, 1, b"\0"))
case("nine-steps", 1000, [wait('["bytes", 1, [[1, 100, 1]]]')] * 8 + [are(fill(1))], *read(0, 1, b"", "limit: the map asks for too much"))
MANY = '["bytes", 1, [%s]]' % ", ".join(["[1, 100, 1000]"] * 1048)
case("one-mib", 1000, [wait(MANY + ', ["bytes", 2, [[1, 100, 576]]]'), are(fill(1))], *read(0, 1, b"\0"))
case("more-than-one-mib", 1000, [wait(MANY + ', ["bytes", 2, [[1, 100, 577]]]'), are(fill(1))], *read(0, 1, b"", "limit: the map asks for too much"))
case("4096-pieces", 5000, [are(*[fill(1, n % 256) for n in range(4096)])], *read(0, 1, b"\0"), *read(4090, 6, bytes(range(250, 256))))
case("failed", 1000, [output("null", '["failed", ["unsupported", "encrypted"]]'), are(fill(1000))], *read(0, 1, b"", "unsupported: encrypted"), "skip 0 9", "0", *read(1, 1, b"\0"), *read(0, 2, b"", "unsupported: encrypted"))
case("behind-a-good-part", 1000, [are(fill(10)), "out trap"], *read(0, 20, b"\0" * 10, "internal: map trapped"), "skip 0 1000", "10")
case("trap", 1000, ["out trap"], *read(0, 1, b"", "internal: map trapped"))
case("a-span-of-every-byte", 1000, [are(span(100, 1000))], *read(0, 3, F(100, 3)), *read(999, 3, F(1099, 1)))
for name, answer in (
    ("no-list", output("1")), ("no-pieces", are()), ("4097-pieces", are(*[fill(1)] * 4097)), ("length-0", are(fill(1), fill(0))), ("length-negative", are(fill(-1))),
    ("fill-256", are(fill(1, 256))), ("fill-negative", are(fill(1, -1))), ("fill-of-bytes", are("[1, [\"fill\", h'00']]")), ("span-before", are(span(99, 2))), ("span-behind", are(span(1099, 2))),
    ("span-elsewhere", are(span(0, 1, source=2))), ("span-of-another-length", are(span(100, 5, 6))), ("span-overflow", are(span(18446744073709551615, 18446744073709551615))),
    ("codec-outside", are(codec(1, 2499, 2))), ("codec-too-far", are(codec(1, 100, 20, 16777216))), ("codec-without-skip", are('[1, ["codec", "xor", null, 40002([1, 100, 1])]]')),
    ("missing-without-a-word", are('[1, ["missing"]]')), ("missing-of-another-kind", are(missing(1, "oops"))), ("another-kind", are('[1, ["join", 1]]')), ("three-parts", are('[1, ["fill", 0], 1]')),
    ("a-true-length", are('[true, ["fill", 0]]')), ("one-is-bad", are(fill(1), "1")), ("live", output("null", '["again"]', live="true")), ("ops", output("[%s]" % fill(1), ops='["set", ["self"], [], 1]')),
    ("done-with-a-request", output("[%s]" % fill(1), requests='["bytes", 1, [[1, 100, 1]]]')), ("again", output('["map", 0, 1]', '["again"]')), ("waits-for-nothing", wait("")),
    ("another-request", wait('["digest", 1, "crc32", [1, 100, 1]]')), ("no-cbor", "out ff"),
):
    case(name, 1000, [answer], *read(0, 1, b"", BAD), "skip 0 1000", "0")
# Blocks that a codec makes.
case("blocks", 100, [are(codec(10, 100, 30), codec(20, 100, 30, 10), codec(9, 100, 5), fill(61))],
     *read(0, 30, X(100, 30)), *read(5, 25, X(105, 25)), *read(25, 9, X(125, 5) + X(100, 4)), *read(30, 9, X(100, 5), "truncated: the data of a block ends too early"), *read(39, 1, b"\0"), "skip 0 100", "35")
case("no-codec", 100, [are(codec(10, 100, 30, name="nope"))], *read(0, 1, b"", "unsupported: no plugin for the codec nope"))
# A disk of a terabyte.
T = 1 << 40
BIG = are(fill(T - 5000), span(100, 1000), missing(3000), span(2000, 500), fill(500, 255))
case("a-terabyte", T, [BIG],
     *read(0, 1, b"\0"), *read(T - 5001, 3, b"\0" + F(100, 2)), "scan %s 0 %d" % (F(300, 6).hex(), T), str(T - 5000 + 200), "scan 0000%s 0 %d" % (F(100, 2).hex(), T), str(T - 5002),
     "scan 0000 0 %d" % T, "0", "scan %s 0 %d" % (F(2000, 4).hex(), T), "null", "scan ffff %d 1000" % (T - 1000), str(T - 500), "asked", "0,1")
S = "sweep %s %d %d %d"
case("sweep-of-a-terabyte", T, [BIG],
     S % (F(300, 6).hex(), 0, T, 9), "%d null" % (T - 5000 + 200), S % ("0000" + F(100, 2).hex(), 0, T, 9), "%d null" % (T - 5002), S % (F(2100, 6).hex(), 5, T, 9), "%d null" % (T - 900),
     S % (F(2100, 6).hex(), T - 9000, T - 900, 9), " null", S % (F(300, 4).hex(), 0, T, 1), "%d %d" % (T - 4800, T - 4799), S % ("0000", 0, T, 2), "0,1 2", S % ("ffff", T - 502, T, 2), "%d,%d %d" % (T - 500, T - 499, T - 498),
     S % ("abcd", 0, T - 5000, 0), " null", "asked", "0,%d" % T)
case("sweep-stops-where-nobody-knows", 1000, [are(span(100, 600)), "out trap"], S % (F(300, 4).hex(), 0, 1000, 9), "200 null")
case("sweep-of-short-runs", 200000, [are(span(100, 500), fill(65791), span(2000, 500), missing(65792), span(2000, 500), fill(66917, 3))], S % (F(2000, 5).hex(), 0, 200000, 9), "%d,%d null" % (66291, 132583))
case("the-work-of-one-reply", 1 << 28, [are(*["[16777216, [\"codec\", \"xor\", null, 40002([1, 100, 1000]), 0]]"] * 8, fill(1 << 27))], S % (X(100, 6).hex(), 0, 1 << 28, 9), "0,16777216,33554432,50331648 67108864", S % (X(100, 6).hex(), 1 << 26, 1 << 28, 0),
     "67108864,83886080,100663296,117440512 134217728", S % ("abcd", 1 << 27, 1 << 28, 9), " null")

text = "[\n%s\n]\n" % ",\n".join(json.dumps(c) for c in cases)
if "--check" in sys.argv:
    sys.exit((HERE / "map.json").read_text() != text)
(HERE / "map.json").write_text(text)
