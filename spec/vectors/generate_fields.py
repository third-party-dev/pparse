"""Generate fields.json: what a host makes of the answers to the fields step (fields.md). Standard library only; the output is deterministic.

The node asked for is a child (kind "entry", span 150+20) of the root, whose parser is `p` with the span 100+2097152 in source 1. Its value is VALUE."""
import json
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "tools"))
from validate import diagnostic  # noqa: E402

VALUE = '40003([["size", 5], ["list", [7, 40003([["a", "b"]])]], ["size", [1]]])'
STATE = '["fields", 1, "entry", 40002([1, 150, 20]), %s]' % VALUE
cases = []


def output(state, status='["done", 0]', requests="", ops="", live="false"):
    return diagnostic('{"live": %s, "state": %s, "ops": [%s], "requests": [%s], "status": %s}' % (live, state, ops, requests, status)).hex()


def wait(requests, state=STATE):
    return output(state, '["wait"]', requests)


def case(name, outputs, answer):
    cases.append(dict(name=name, outputs=outputs, answer=answer))


def field(name='"n"', path="null", span="40002([1, 100, 1])"):
    return "[%s, %s, %s]" % (name, path, span)


GOOD = output("[%s]" % field())
OK = "100 1 \"n\" null"

case("nothing", [output("[]")], "")
case("null", [output("null")], "unknown")
case("order-is-kept", [output("[%s, %s]" % (field('"b"', '["size"]', "40002([1, 2097251, 1])"), field('"a"', '["list", 1, "a"]', "40002([1, 100, 2097152])")))],
     '2097251 1 "b" ["size"]\n100 2097152 "a" ["list", 1, "a"]')
case("the-first-of-two-keys", [output("[%s]" % field(path='["size", 0]'))], "invalid")
case("4096", [output("[%s]" % ", ".join([field()] * 4096))], "\n".join([OK] * 4096))
case("4097", [output("[%s]" % ", ".join([field()] * 4097))], "limit")
case("name-200", [output("[%s]" % field('"%s"' % ("x" * 200)))], '100 1 "%s" null' % ("x" * 200))
for name, state in (
    ("a-number", "1"), ("name-empty", "[%s]" % field('""')), ("name-201", "[%s]" % field('"%s"' % ("x" * 201))), ("name-number", "[%s]" % field("1")),
    ("name-201-bytes", "[%s]" % field('"%s"' % ("\u00e9" * 101))),
    ("path-empty", "[%s]" % field(path="[]")), ("path-nowhere", "[%s]" % field(path='["nope"]')), ("path-too-far", "[%s]" % field(path='["list", 2]')),
    ("path-negative", "[%s]" % field(path='["list", -1]')), ("path-true", "[%s]" % field(path='["list", true]')), ("path-into-a-number", "[%s]" % field(path='["size", "x"]')),
    ("span-empty", "[%s]" % field(span="40002([1, 100, 0])")), ("span-before", "[%s]" % field(span="40002([1, 99, 1])")),
    ("span-behind", "[%s]" % field(span="40002([1, 2097252, 1])")), ("span-elsewhere", "[%s]" % field(span="40002([2, 100, 1])")),
    ("span-overflow", "[%s]" % field(span="40002([1, 18446744073709551615, 18446744073709551615])")), ("span-null", "[%s]" % field(span="null")),
    ("two-parts", '[["n", null]]'), ("one-is-bad", "[%s, 1]" % field()),
):
    case(name, [output(state)], "invalid")
case("trap", [None], "trap")
case("no-cbor", ["ff"], "invalid")
case("again", [output(STATE, '["again"]'), GOOD], "invalid")
case("failed", [output("null", '["failed", ["internal", "no"]]')], "invalid")
case("live", [output("null", live="true")], "invalid")
case("ops", [output("[]", ops='["set", ["self"], [], 1]')], "invalid")
case("done-with-a-request", [output("[]", requests='["bytes", 1, [[1, 100, 1]]]')], "invalid")
case("another-request", [wait('["digest", 1, "crc32", [1, 100, 1]]')], "invalid")
case("read", [wait('["bytes", 1, [[1, 100, 4], [1, 2097251, 1]]], ["scan", 2, h\'6869\', [1, 100, 2097152]]'), GOOD], OK)
case("read-outside", [wait('["bytes", 1, [[1, 2097251, 2]]]'), GOOD], "invalid")
case("scan-outside", [wait("[\"scan\", 1, h'00', [1, 99, 2]]"), GOOD], "invalid")
HALF = '["bytes", 1, [[1, 100, 524288]]]'
case("read-1-mib", [wait(HALF), wait(HALF), GOOD], OK)
case("read-more", [wait(HALF + ", " + HALF), wait('["bytes", 1, [[1, 100, 1]]]'), GOOD], "limit")
SCAN = "[\"scan\", 1, h'ff', [1, 100, 2097152]]"
case("scan-256-mib", [wait(", ".join([SCAN] * 128)), GOOD], OK)
case("scan-more", [wait(", ".join([SCAN] * 128)), wait("[\"scan\", 1, h'ff', [1, 100, 1]]"), GOOD], "limit")
case("sixteen-steps", [wait("")] * 15 + [GOOD], OK)
case("seventeen-steps", [wait("")] * 16 + [GOOD], "limit")

(HERE / "fields.json").write_text("[\n%s\n]\n" % ",\n".join(json.dumps(c) for c in cases))
