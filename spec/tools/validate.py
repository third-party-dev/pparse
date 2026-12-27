"""Validate every specification example against the CDDL.

Runs inside the validation container (tools/Dockerfile), or anywhere with
the Ruby cddl gem 0.12.14 command on PATH as `pparse-cddl` (override with
PPARSE_CDDL). Standard library only. Exits non-zero on any unexpected result.

Checked:
- every valid Value vector in vectors/cases.json (root `value`);
- every invalid vector marked `"cddl": "reject"` must be rejected;
- the messages, identifications and verdicts of vectors/hunt.json, and the tags in hunting.md;
- the records of vectors/hunt-report.json, valid and not, and the rows of vectors/relate.json;
- the messages of vectors/source.json, and those of its sessions;
- the files of vectors/catalog.json;
- the manifest example, the step examples in step-contract.md (input and
  output alternately), each record of store-dump-example.cbor-diag;
- NEGATIVE: messages that must be rejected, so a validator that accepts
  everything is caught.

With arguments, only the examples whose names begin with one of them: `validate.py catalog report`.

Also usable as a library: `validate(rule, cbor_bytes)` returns (ok, detail).
"""
import json
import os
import re
import struct
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

SPEC = Path(__file__).resolve().parents[1]
CHECK = os.environ.get("PPARSE_CDDL", "pparse-cddl")
UNITS = ("value.cddl", "step.cddl", "store.cddl", "manifest.cddl", "report.cddl", "source.cddl", "catalog.cddl")
D = "h'" + "00" * 32 + "'"


# ----- CBOR encoding -------------------------------------------------------

def head(major, value):
    if value < 24:
        return bytes([(major << 5) | value])
    for code, width in ((24, 1), (25, 2), (26, 4), (27, 8)):
        if value < 1 << (width * 8):
            return bytes([(major << 5) | code]) + value.to_bytes(width, "big")
    raise ValueError("integer exceeds CBOR range")


class Tag:
    def __init__(self, number, item):
        self.number, self.item = number, item


class Float:
    def __init__(self, width, value):
        self.width, self.value = width, value


def encode(item):
    if item is None:
        return b"\xf6"
    if item is True:
        return b"\xf5"
    if item is False:
        return b"\xf4"
    if isinstance(item, int):
        return head(0, item) if item >= 0 else head(1, -1 - item)
    if isinstance(item, Float):
        code, fmt = {16: (0xF9, ">e"), 32: (0xFA, ">f"), 64: (0xFB, ">d")}[item.width]
        if item.value != item.value:  # the profile's single quiet NaN
            return bytes([code]) + {16: b"\x7e\x00", 32: b"\x7f\xc0\x00\x00",
                                    64: b"\x7f\xf8" + bytes(6)}[item.width]
        return bytes([code]) + struct.pack(fmt, item.value)
    if isinstance(item, bytes):
        return head(2, len(item)) + item
    if isinstance(item, str):
        raw = item.encode("utf-8")
        return head(3, len(raw)) + raw
    if isinstance(item, list):
        return head(4, len(item)) + b"".join(map(encode, item))
    if isinstance(item, dict):  # message map: canonical key order
        pairs = sorted((encode(key), encode(value)) for key, value in item.items())
        return head(5, len(pairs)) + b"".join(key + value for key, value in pairs)
    if isinstance(item, Tag):
        return head(6, item.number) + encode(item.item)
    raise TypeError(type(item))


# ----- RFC 8949 section 8 diagnostic notation (the subset the spec uses) ----

TOKEN = re.compile(r"""\s*(?:
    (?P<hex>h'(?P<hexdigits>[0-9a-fA-F\s]*)')
  | (?P<str>"(?:[^"\\]|\\.)*")
  | (?P<float>-?(?:\d+\.\d+(?:[eE][-+]?\d+)?|Infinity|NaN)(?:_(?P<fw>[123]))?)
  | (?P<tag>\d+)\(
  | (?P<int>-?\d+)
  | (?P<word>true|false|null|D)
  | (?P<punct>[\[\]{}(),:])
)""", re.VERBOSE)


def parse_diagnostic(source):
    tokens, position = [], 0
    while position < len(source):
        if source[position:].strip() == "":
            break
        match = TOKEN.match(source, position)
        if not match:
            raise ValueError(f"bad diagnostic notation at {source[position:position + 30]!r}")
        tokens.append(match)
        position = match.end()
    index = 0

    def take():
        nonlocal index
        index += 1
        return tokens[index - 1]

    def expect(punct):
        token = take()
        if token["punct"] != punct:
            raise ValueError(f"expected {punct!r}, got {token[0]!r}")

    def peek(punct):
        return index < len(tokens) and tokens[index]["punct"] == punct

    def item():
        token = take()
        if token["hex"]:
            return bytes.fromhex(re.sub(r"\s", "", token["hexdigits"]))
        if token["str"]:
            return json.loads(token["str"])
        if token["float"]:
            text = token["float"].split("_")[0]
            width = {None: 64, "1": 16, "2": 32, "3": 64}[token["fw"]]
            value = {"NaN": float("nan"), "Infinity": float("inf"),
                     "-Infinity": float("-inf")}.get(text)
            return Float(width, float(text) if value is None else value)
        if token["tag"]:
            inner = item()
            expect(")")
            return Tag(int(token["tag"]), inner)
        if token["int"]:
            return int(token["int"])
        if token["word"]:
            return {"true": True, "false": False, "null": None,
                    "D": bytes(32)}[token["word"]]
        if token["punct"] == "[":
            items = []
            while not peek("]"):
                items.append(item())
                if not peek("]"):
                    expect(",")
            take()
            return items
        if token["punct"] == "{":
            members = {}
            while not peek("}"):
                key = item()
                expect(":")
                members[key] = item()
                if not peek("}"):
                    expect(",")
            take()
            return members
        raise ValueError(f"unexpected {token[0]!r}")

    result = item()
    if index != len(tokens):
        raise ValueError("trailing tokens in diagnostic notation")
    return result


def diagnostic(source):
    return encode(parse_diagnostic(source))


# ----- validation ----------------------------------------------------------

# Seconds for one validation; a valid message takes about half a second.
TIMEOUT = int(os.environ.get("PPARSE_CDDL_TIMEOUT", "60"))


def schemas():
    return "".join((SPEC / "cddl" / name).read_text() + "\n" for name in UNITS)


def validate(rule, encoded, _cache={}):
    """Return (ok, detail) for one CBOR item against one CDDL rule."""
    with tempfile.TemporaryDirectory(prefix="pparse-cddl-") as directory:
        temporary = Path(directory)
        schema = temporary / "schema.cddl"
        schema.write_text(f"root = {rule}\n" + schemas())
        payload = temporary / "item.cbor"
        payload.write_bytes(encoded)
        try:
            result = subprocess.run([CHECK, str(schema), "validate", str(payload)], timeout=TIMEOUT,
                                    text=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        except subprocess.TimeoutExpired:
            raise RuntimeError(f"{CHECK} took over {TIMEOUT} s on one {rule} item (see README, "
                               "'Validator limits')") from None
    detail = (result.stdout + result.stderr).strip()
    # The gem exits 0 only on success and prints nothing then; anything else is a failure.
    # A schema it cannot parse is a tooling error, not an invalid example.
    if result.returncode and "validation failure" not in detail.lower():
        raise RuntimeError(f"{CHECK} failed on the schema or tool (exit {result.returncode}, "
                           f"rule {rule}): {detail[-2000:]}")
    return result.returncode == 0, detail[:500]


# Messages that must be accepted beyond the specification's examples: every form added with deref.
POSITIVE = [
    ("dump-record", '["stopped", [[40004([1, 0]), "breadth", null, 4096], [], [[1, 30, [D]]], [["json", "0.3.0"]], [[40004([1, 0]), 0, "wait", []]], [[40004([1, 0]), false, false, false, [], [[2, null], [3, ["skipped", 8]]], [4], null]], [], [], []]]',
     "a parse that has stopped"),
    # One request or op per message: see README.md, Validator limits.
    ("output", '{"live": false, "state": 0, "ops": [["thunk", 0, ["self"], "json", ["inherit"], ["o"], 40002([1, 4, 9]), false, "object"]], "requests": [], "status": ["again"]}',
     "a thunk with a kind"),
    ("output", '{"live": false, "state": 0, "ops": [["thunk", 1, ["self"], "json", ["inherit"], ["a"], 40002([1, 13, 2]), false, null]], "requests": [], "status": ["again"]}',
     "a thunk without a kind"),
    ("output", '{"live": false, "state": 0, "ops": [], "requests": [["child", 1, "json", ["empty"], null, 40002([1, 0, 64]), true, true, "object"]], "status": ["again"]}',
     "a child with a kind"),
    ("output", '{"live": false, "state": 0, "ops": [], "requests": [["deref", 2, 40004([9, 0]), [], "len", false]], "status": ["again"]}',
     "a deref of len"),
    ("output", '{"live": false, "state": 0, "ops": [], "requests": [["deref", 2, 40004([9, 0]), [3], "content", true]], "status": ["again"]}',
     "a loading deref of an entry's content"),
    ("output", '{"live": false, "state": 0, "ops": [], "requests": [["deref", 3, 40004([7, 0]), [null, null, "a", 0], ["keys", 0, 10], true]], "status": ["again"]}',
     "a loading deref of keys, walking up"),
    ("output", '{"live": false, "state": 0, "ops": [], "requests": [["deref", 4, 40004([9, 0]), ["x"], ["values", 2, 1], false]], "status": ["again"]}',
     "a deref of values"),
    ("output", '{"live": true, "state": null, "ops": [], "requests": [], "status": ["again"]}', "a live output"),
    ("output", '{"live": false, "state": 1, "ops": [["at", 0, ["self"], 4]], "requests": [], "status": ["again"]}', "an at op"),
    ("output", '{"live": false, "state": 1, "ops": [["open", 2]], "requests": [], "status": ["again"]}', "an open op"),
    ("output", '{"live": false, "state": 1, "ops": [["close", ["local", 2], 9]], "requests": [], "status": ["again"]}', "a close op"),
    ("input", '{"node": 40004([7, 0]), "span": 40002([1, 0, 8]), "fixed": ["digest", D], "live": true, "save": true, '
              '"state": null, "windows": [], "replies": [], "ends": [[1, ["final", 8]]], "budget": [1, 1, 1]}',
     "a save input"),
    ("output", '{"state": 0, "live": false, "ops": [], "requests": [["identify", 2, "a/b.pt", [1, 0, 9]]], "status": ["wait"]}', "identify"),
    ("output", '{"state": 0, "live": false, "ops": [["thunk", 0, ["self"], "flatbuffers", ["profile", "tflite"], null, 40002([1, 2, 3]), false, null]], "requests": [], "status": ["again"]}', "a profile"),
    # The rules that NEGATIVE uses alone: they must accept a good item too.
    ("scan-request", '["scan", 1, h\'0a\', [1, 0, 100]]', "a scan request"),
    ("bytes-request", '["bytes", 1, [[1, 0, 100]]]', "a bytes request"),
    ("child-request", '["child", 1, "json", ["inherit"], 0, 40002([1, 0, 1]), false, false, null]', "a child request"),
    ("deref-request", '["deref", 1, 40004([2, 0]), ["a"], ["keys", 0, 1], false]', "a deref request"),
    ("operation", '["close", ["self"], 9]', "a close operation"),
    ("deref-result", '["scalar", 40002([1, 2, 3])]', "a span leaf"),
    ("deref-result", '["scalar", 40004([4, 0])]', "a noderef leaf"),
    ("deref-result", '["array", 3, 40004([8, 0]), false, 40003([["type", "call"]])]', "an incomplete array"),
    ("deref-result", '["object", 0, 40004([8, 1]), true, null]', "a complete object"),
    ("deref-result", '["len", 12, true]', "a length"),
    ("deref-result", '["list", [["scalar", "a"], ["object", 2, 40004([3, 0]), true, null], '
                     '["unloaded", 40004([5, 0]), "array"]]]', "a list of items"),
    ("deref-result", '["unloaded", 40004([5, 0]), "object"]', "an unloaded node"),
    ("deref-result", '["missing"]', "missing"),
    ("reply", '[2, ["deref", ["missing"]]]', "a deref reply"),
    ("reply", '[1, ["child", 40004([9, 0]), null, 48]]', "a child reply with consumed"),
]


# Messages that must be rejected. Each is (rule, diagnostic, why).
NEGATIVE = [
    ("value", "{}", "a native map is not a Value"),
    ("value", "40002([1, 2])", "span needs three fields"),
    ("value", "40004([1, -1])", "noderef fields are unsigned"),
    ("value", "1000(0)", "unknown tag"),
    ("value", "40003([[1]])", "a map pair has two items"),
    ("input", '{"node": 40004([7, 0]), "span": 40002([1, 0, 8]), "fixed": ["full", D, null], '
              '"live": false, "save": false, "state": 0, "windows": [], "replies": [], "ends": [[1, ["final", 8]]]}',
     "input without budget"),
    ("input", '{"node": 40004([7, 0]), "span": 40002([1, 0, 8]), "fixed": ["full", D, null], '
              '"live": false, "save": false, "state": 0, "windows": [], "replies": [], "ends": [], "budget": [1, 1, 1]}',
     "ends must name the node's source"),
    ("output", '{"state": 0, "ops": [], "requests": [], "status": ["again"]}', "output without live"),
    ("operation", '["open", ["self"]]', "open names a local"),
    ("operation", '["close", ["self"]]', "close without a length"),
    ("operation", '["at", 0, ["self"]]', "at without an ordinal"),
    ("output", '{"live": false, "state": 0, "ops": [], "requests": [], "status": ["done"]}',
     "done without consumed"),
    ("bytes-request", '["bytes", 1, []]', "bytes with no ranges"),
    ("scan-request", '["scan", 1, h\'0a\', 100]', "scan without a range"),
    ("child-request", '["child", 1, "json", null, 0, 40002([1, 0, 1]), false, false, null]', "child fixed must be a fixed-source"),
    ("child-request", '["child", 1, "json", ["inherit"], 0, 40002([1, 0, 1]), false, false]', "child without kind (pre-deref form)"),
    ("operation", '["thunk", 0, ["self"], "json", ["inherit"], 0, 40002([1, 0, 1]), false]', "thunk without kind (pre-deref form)"),
    ("deref-request", '["deref", 1, 40004([2, 0]), ["a"], "value"]', "deref without load"),
    ("deref-request", '["deref", 1, 40004([2, 0]), [1.5], "value", false]', "deref path step must be text, an integer or null"),
    ("deref-request", '["deref", 1, 40004([2, 0]), [], "items", false]', "unknown deref op"),
    ("deref-request", '["deref", 1, 40004([2, 0]), [], ["keys", 0], false]', "keys needs from and count"),
    # Invalid requests, ops and replies are checked against the smallest rule that holds the error (`scan-request`, `operation`,
    # `reply`, `deref-result`), never inside an `output` or `input` map: the cddl gem's
    # backtracking over map members makes a rejected item inside a message cost seconds to
    # gigabytes (README, "Validator limits").
    ("child-result", '["child", 40004([8, 0]), null]', "child reply without consumed"),
    ("deref-result", '["array", 3, 40004([8, 0]), false]', "array result needs the node's value"),
    ("deref-result", '["unloaded", 40004([8, 0])]', "unloaded result needs a kind"),
    ("dump-record", '["header", 2]', "unknown dump version"),
    ("dump-record", '["stopped", [[40004([1, 0]), "breadth", null, 4096], [], [[1, 30, [D]]], [["json", "0.3.0"]], [[40004([1, 0]), 0, "later", []]], [[40004([1, 0]), false, false, false, [], [[2, null], [3, ["skipped", 8]]], [4], null]], [], [], []]]', "a stopped parse with an unknown state"),
    ("manifest", '{"id": "Bad-Id", "version": "1", "kind": "wasm", "abi-version": 1, '
                 '"architecture": null, "roles": ["parser"], "identification": {"extensions": [], '
                 '"magic": [], "rank": "structure", "supersedes": [], "load-policy": ["full"], '
                 '"claims": [], "container": null}, "profiles": [], "unipath-drivers": [], '
                 '"value-layout-cddl": null, "runtime-requirements": []}',
     "plugin id is not a C identifier suffix"),
]


def pieces(rule, item):
    """An identification or a tag as (rule, cbor) pairs: itself with at most one check in each tag, and every check alone. The gem's
    backtracking over the choices in several checks costs gigabytes, also for a good item. A bad one has a bad piece."""
    tags = item.get("tags", []) if rule == "identification" else [item]
    out = [("check", encode(c)) for t in tags for c in t.get("checks", [])]
    short = [{**t, "checks": t["checks"][:1]} if "checks" in t else t for t in tags]
    if rule == "tag" or len(tags) > 1:
        out += [("tag", encode(t)) for t in short]
    if rule == "identification":
        out.append((rule, encode({**item, "tags": short[:1]} if "tags" in item else item)))
    return out


def examples():
    """Yield (label, rule, cbor, valid) for every example in the specification; or (label, pieces, None, valid)."""
    vectors = json.loads((SPEC / "vectors" / "cases.json").read_text())
    for vector in vectors:
        if vector["valid"]:
            if diagnostic(vector["diagnostic"]).hex() != vector["hex"]:
                raise ValueError(f"vector {vector['name']}: diagnostic does not encode to its hex")
            yield f"vector {vector['name']}", "value", bytes.fromhex(vector["hex"]), True
        elif vector.get("cddl") == "reject":
            yield f"vector {vector['name']}", "value", bytes.fromhex(vector["hex"]), False
    hunt = json.loads((SPEC / "vectors" / "hunt.json").read_text())
    for v in hunt["messages"]:
        if v["valid"] or v["cddl"] == "reject":
            # The other alternatives of `reply-result` cost the gem up to 8 GB for `["judge", []]` (README, "Validator limits").
            if v["name"].startswith("reply-contents-"):
                # So do the choices of several items. Each is checked alone, and the reply with none.
                kind, items, *more = parse_diagnostic(v["diagnostic"])
                parts = [("content-item", encode(i)) for i in items] + [('["contents", [* content-item], u64 / null, u64]', encode([kind, [], *more]))]
                yield f"hunt message {v['name']}", parts, None, v["valid"]
                continue
            rule = '["judge", [+ verdict]]' if v["name"].startswith("reply-judge-") else v["rule"]
            yield f"hunt message {v['name']}", rule, bytes.fromhex(v["item"]), v["valid"]
    for v in hunt["identifications"]:
        if v["valid"] or v["cddl"] == "reject":
            yield f"hunt identification {v['name']}", pieces("identification", parse_diagnostic(v["diagnostic"])), None, v["valid"]
    # fields.json is about what hosts make of the answers; the schema has the form of one.
    question = '["fields", 1, "entry", 40002([1, 150, 20]), 40003([["size", 5]])]'
    yield "fields question", "fields-question", diagnostic(question), True
    yield "fields question, no span", "fields-question", diagnostic(question.replace("40002([1, 150, 20])", "null")), True
    yield "fields question without a value", "fields-question", diagnostic('["fields", 1, "entry", null]'), False
    for name, item, good in (
        ("nothing", "[]", True), ("unknown", "null", True), ("one", '[["size", ["a", 1], 40002([1, 2, 3])], ["magic", null, 40002([1, 0, 2])]]', True),
        ("an empty path", '[["size", [], 40002([1, 2, 3])]]', False), ("no name", '[["", null, 40002([1, 2, 3])]]', False), ("no span", '[["size", null]]', False),
    ):
        yield f"fields answer: {name}", "fields-answer", diagnostic(item), good
    for v in hunt["judges"]:
        yield f"hunt judge {v['name']}", "verdict", bytes.fromhex(v["verdict"]), True
    source = json.loads((SPEC / "vectors" / "source.json").read_text())
    said = {}
    for v in source["messages"]:
        if v["valid"] or v["cddl"] == "reject":
            said.setdefault((v["rule"], v["hex"]), (f"source message {v['name']}", v["valid"]))
    for v in source["sessions"]:
        for n, step in enumerate(v["steps"], 1):
            asks = [step["ask_hex"], step["cancel_hex"]] if "cancel" in step else [step["ask_hex"]]
            for hex_ in asks:
                # A host never sends a write; the session is about the answer to one.
                said.setdefault(("source-request", hex_), (f"source session {v['name']}, request {n}", not step["ask"].startswith('["write"')))
            if step["outcome"] in ("ok", "error"):
                said.setdefault(("source-reply", step["say_hex"]), (f"source session {v['name']}, reply {n}", True))
    for (rule, hex_), (label, good) in said.items():
        yield label, rule, bytes.fromhex(hex_), good
    for v in json.loads((SPEC / "vectors" / "catalog.json").read_text())["files"]:
        if v["valid"] or v["cddl"] == "reject":
            yield f"catalog {v['name']}", "catalog", bytes.fromhex(v["hex"]), v["valid"]
    report = json.loads((SPEC / "vectors" / "hunt-report.json").read_text())
    # Each against the rule of its own kind: the gem's cost grows with the number of alternatives.
    for number, r in enumerate(report["records"], 1):
        yield f"report record {number}", "report-" + r["record"], encode(r), True
    relate = json.loads((SPEC / "vectors" / "relate.json").read_text())
    bytes_of = lambda v: bytes.fromhex(v["hex"]) if isinstance(v, dict) else [bytes_of(i) for i in v] if isinstance(v, list) else v  # noqa: E731
    seen = {encode(bytes_of(row)): case["name"] for case in relate["cases"] for row in case["rows"]}
    json_of = {encode(bytes_of(row)): row for case in relate["cases"] for row in case["rows"]}
    for row, name in seen.items():
        kind, *rest = json_of[row]
        # A claim at a time: several have choices that the gem goes through together.
        parts = [("relate-claims", encode([kind, rest[0], [c]])) for c in rest[1]] if kind == "claims" else [("relate-file", row)]
        yield f"row of {name}", parts, None, True
    for r, why in report["invalid"]:
        yield f"report: {why}", "report-" + r["record"], encode(r), False
    for number, block in enumerate((SPEC / "hunting.md").read_text().split("```cbor-diag\n")[1:], 1):
        yield f"tag example {number}", pieces("tag", parse_diagnostic(block.split("```", 1)[0])), None, True
    yield "manifest example", "manifest", diagnostic((SPEC / "manifest-example.cbor-diag").read_text()), True
    blocks = (SPEC / "step-contract.md").read_text().split("```cbor-diag\n")[1:]
    if len(blocks) < 4 or len(blocks) % 2:
        raise ValueError(f"expected step examples in input/output pairs, found {len(blocks)}")
    for number, block in enumerate(blocks):
        rule = ("input", "output")[number % 2]
        yield f"step example {number + 1}", rule, diagnostic(block.split("```", 1)[0]), True
    lines = (SPEC / "store-dump-example.cbor-diag").read_text().splitlines()
    for number, line in enumerate(filter(str.strip, lines), 1):
        yield f"dump record {number}", "dump-record", diagnostic(line), True
    for rule, source, why in POSITIVE:
        yield f"positive: {why}", rule, diagnostic(source), True
    for rule, source, why in NEGATIVE:
        yield f"negative: {why}", rule, diagnostic(source), False


def main():
    counts = {True: 0, False: 0}
    failures = []

    def check(example):
        label, rule, encoded, _ = example
        try:
            results = [validate(r, e) for r, e in (rule if encoded is None else [(rule, encoded)])]
        except RuntimeError as e:
            raise RuntimeError(f"{label}: {e}") from None
        return next((r for r in results if not r[0]), results[0])

    everything = [e for e in examples() if e[0].startswith(tuple(sys.argv[1:]) or "")]
    # Each is a process of its own that this thread waits for. They share the memory of the container.
    with ThreadPoolExecutor(int(os.environ.get("PPARSE_CDDL_JOBS", "6"))) as pool:
        for (label, rule, _, expected), (ok, detail) in zip(everything, pool.map(check, everything)):
            if ok != expected:
                failures.append(f"{label} ({rule if isinstance(rule, str) else rule[-1][0]}): expected {'valid' if expected else 'invalid'}: {detail}")
            else:
                counts[expected] += 1
    for failure in failures:
        print("FAIL", failure)
    print(f"{counts[True]} valid and {counts[False]} invalid examples behaved as expected; "
          f"{len(failures)} failures")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
