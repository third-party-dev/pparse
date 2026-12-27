"""Generate hunt.json: the messages, identifications, sweeps and judges of hunting.md. Standard library only; the output is deterministic.

The expected hits come from ``sweep`` below, which is slow and as close to the words of the specification as it can be. A host has another
way to do it, and has to give the same."""
import json
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "tools"))
from validate import diagnostic, parse_diagnostic  # noqa: E402

D = "h'" + "00" * 32 + "'"
messages, identifications, sweeps, judges = [], [], [], []


def output(requests):
    return '{"live": false, "state": null, "ops": [], "requests": [%s], "status": ["wait"]}' % requests


def reply(result):
    return ('{"node": 40004([1, 0]), "span": 40002([1, 0, 4096]), "fixed": ["digest", %s], "live": false, "save": false, "state": null, "windows": [], '
            '"replies": [[7, %s]], "ends": [[1, ["final", 4096]]], "budget": [1, 16, 4096]}' % (D, result))


def message(name, rule, item, valid=True, reason=None, cddl=None, part=None):
    """``item`` is a request or the result of a reply; ``hex`` is the message that has it. cddl="reject": the schema alone finds it.
    ``part`` is (rule, item) of the piece that is wrong: a bad item deep inside another takes the CDDL tool gigabytes."""
    kind = "output" if rule.endswith("-request") else "input"
    whole = output(item) if kind == "output" else reply(item)
    rule, item = part or (rule, item)
    messages.append(dict(name=name, rule=rule, kind=kind, diagnostic=item, item=diagnostic(item).hex(), hex=diagnostic(whole).hex(), valid=valid, reason=reason, cddl=cddl))


R = "[1, 0, 4096]"
for name, item in (
    ("sweep-all", f'["sweep", 1, {R}, null, 1, 4096]'),
    ("sweep-some", f'["sweep", 18446744073709551615, {R}, [["zip", "end"], ["tflite", "magic-0"]], 8, 1]'),
    ("sweep-most", f'["sweep", 1, {R}, null, 18446744073709551615, 65536]'),
    ("judge", f'["judge", 1, {R}, [["zip", "end", 1326], ["zip", "local", 1000]]]'),
    ("judge-256", '["judge", 1, %s, [%s]]' % (R, ", ".join(f'["zip", "local", {n}]' for n in range(256)))),
    ("stats-least", f'["stats", 1, {R}, 256]'),
    ("stats-most", f'["stats", 1, {R}, 16777216]'),
    ("contents", '["contents", 1, 40004([2, 0]), 0, 256]'),
    ("contents-more", '["contents", 1, 40004([2, 0]), 256, 4096]'),
):
    message(name, name.split("-")[0] + "-request", item)
for name, item, reason, cddl in (
    ("sweep-no-tags", f'["sweep", 1, {R}, [], 1, 1]', "a list of tags is not empty", "reject"),
    ("sweep-align-0", f'["sweep", 1, {R}, null, 0, 1]', "align is 1 or more", "reject"),
    ("sweep-max-0", f'["sweep", 1, {R}, null, 1, 0]', "max is 1 or more", "reject"),
    ("sweep-max-65537", f'["sweep", 1, {R}, null, 1, 65537]', "max is 65536 at most", "reject"),
    ("sweep-short", f'["sweep", 1, {R}, null, 1]', "a field is missing", "reject"),
    ("judge-nothing", f'["judge", 1, {R}, []]', "a judge has a hit", "reject"),
    ("judge-257", '["judge", 1, %s, [%s]]' % (R, ", ".join(f'["zip", "local", {n}]' for n in range(257))), "256 hits at most", None),
    ("judge-two-fields", f'["judge", 1, {R}, [["zip", 1000]]]', "a hit has an entry, a tag and an offset", "reject"),
    ("stats-255", f'["stats", 1, {R}, 255]', "a block is 256 or more", "reject"),
    ("contents-max-0", '["contents", 1, 40004([2, 0]), 0, 0]', "max is 1 or more", "reject"),
    ("contents-max-4097", '["contents", 1, 40004([2, 0]), 0, 4097]', "max is 4096 at most", "reject"),
    ("contents-range", f'["contents", 1, {R}, 0, 1]', "the contents are those of a node", "reject"),
    ("stats-16777217", f'["stats", 1, {R}, 16777217]', "a block is 16777216 at most", "reject"),
):
    message(name, name.split("-")[0] + "-request", item, False, reason, cddl)

C = '["candidate", 1000, 348, "exact", 348, false, ["end-record", "directory"], "zip64"]'
for name, item in (
    ("sweep-nothing", '["sweep", [], null]'),
    ("sweep-hits", '["sweep", [["zip", "local", 1000, 1, 0], ["zip", "end", 1326, 0, 1]], 1327]'),
    ("judge-verdicts", f'["judge", [["no"], ["undecided", "trap"], {C}, ["candidate", 0, 4096, "open", 0, true, ["probe"], null]]]'),
    ("stats-nothing", '["stats", h\'\', null]'),
    ("contents-nothing", '["contents", [], null, 0]'),
    ("contents-items", f'["contents", [["entry", {R}, "a.zip", ["pytorch", "zip"], null, null, [0], null, 4096], ["entry", null, "b", [], "unsupported", null, [1], 2, null], ["entry", {R}, h\'62ff\', [], null, {R}, [2, 0], null, 0], '
                       f'["gap", {R}, null, [], null, null, [], null, null], ["rest", {R}, null, [], null, null, [], null, null]], 256, 3]'),
    ("stats-block", '["stats", h\'%s\', 4096]' % ("00010000" + "00" * 1020)),
):
    message("reply-" + name, "reply-result", item)
for name, rule, item, reason, cddl in (
    ("sweep-hit-short", "sweep-hit", '["zip", "local", 1000, 1]', "a hit has five fields", "reject"),
    ("judge-reason", "verdict", '["undecided", "Not sure"]', "a reason is a word", "reject"),
    ("judge-end", "verdict", '["candidate", 0, 1, "maybe", 0, false, ["x"], null]', "an end that is not known", "reject"),
    ("judge-no-evidence", "verdict", '["candidate", 0, 1, "open", 0, false, [], null]', "evidence is not empty", "reject"),
    ("judge-checked", "verdict", '["candidate", 0, 1, "open", 2, false, ["x"], null]', "checked is at most the length", None),
    ("judge-long-word", "verdict", '["undecided", "%s"]' % ("a" * 33), "a word has 32 characters at most", "reject"),
):
    message("reply-" + name, "reply-result", '["sweep", [%s], null]' % item if rule == "sweep-hit" else '["judge", [%s]]' % item, False, reason, cddl, (rule, item))
message("reply-judge-nothing", "reply-result", '["judge", []]', False, "one verdict for each hit", "reject")
message("reply-contents-kind", "reply-result", '["contents", [["file", null, null, [], null, null, [], null, null]], null, 0]', False, "a kind that is not known", "reject")
message("reply-stats-size", "reply-result", '["stats", h\'00\', null]', False, "a block has 1024 bytes", None)


BASE = '"extensions": [".x"], "magic": %s, "rank": "structure", "supersedes": %s, "load-policy": ["lazy"], "claims": [], "container": null'


def ident(magic="[]", supersedes="[]", more=""):
    return "{%s%s}" % (BASE % (magic, supersedes), ", " + more if more else "")


def tag(text):
    return ident(more='"tags": [%s]' % text)


def identification(name, text, valid=True, reason=None, cddl=None):
    identifications.append(dict(name=name, diagnostic=text, hex=diagnostic(text).hex(), valid=valid, reason=reason, cddl=cddl))


SAFETENSORS = '{"name": "header", "bytes": h\'7b22\', "at": 8, "checks": [["required", -8, "u64le", ["range", 2, 100000000]], ["supporting", -8, "u64le", ["fits", 8]]]}'
ZIP = '{"name": "local", "bytes": h\'504b0304\', "at": null, "checks": [["required", 4, "u16le", ["range", 0, 63]]]}, {"name": "end", "bytes": h\'504b0506\', "at": null, "checks": [["supporting", 20, "u16le", ["fits", 2]]]}'
ONNX = '{"name": "producer", "bytes": h\'080012\', "mask": h\'ff00ff\', "at": 0, "checks": [["required", 1, "u8", ["range", 1, 13]], ["required", 3, "u8", ["range", 1, 64]]]}'
SHAPE = '{"name": "table", "shape": "flatbuffer", "at": 0, "align": 4}'
for name, text in (
    ("without", ident()),
    ("no-tags", ident(more='"tags": []')),
    ("safetensors", tag(SAFETENSORS)),
    ("zip", tag(ZIP)),
    ("onnx", tag(ONNX)),
    ("shape", ident(more='"tags": [%s], "judge": "probe"' % SHAPE)),
    ("names", ident(more='"judge": "step", "aliases": ["old", "older"], "mime": "application/zip"')),
    ("every-test", tag('{"name": "t", "bytes": h\'0102\', "at": 65536, "align": 65536, "checks": [["required", -4096, "u8", ["in", [1, 2]]], ["required", 4096, "u16be", ["mask", 240, 16]], '
                       '["supporting", 2, "u32be", ["multiple", 4]], ["supporting", 2, "u32le", ["same", 6, "u64be"]], ["supporting", 0, "u64be", ["fits", 18446744073709551615]]]}')),
):
    identification(name, text)
B = '"bytes": h\'0102\''
for name, text, reason, cddl in (
    ("tag-without-name", '{%s, "at": 0}' % B, "a tag has a name", "reject"),
    ("tag-empty-name", '{"name": "", %s, "at": 0}' % B, "a name is not empty", "reject"),
    ("tag-short", '{"name": "t", "bytes": h\'01\', "at": 0}', "a pattern has 2 bytes or more", "reject"),
    ("tag-long", '{"name": "t", "bytes": h\'%s\', "at": 0}' % ("01" * 65), "a pattern has 64 bytes at most", "reject"),
    ("tag-mask-length", '{"name": "t", %s, "mask": h\'ffffff\', "at": 0}' % B, "a mask is as long as the pattern", None),
    ("tag-mask-weak", '{"name": "t", %s, "mask": h\'ff0f\', "at": 0}' % B, "two bytes of a mask are ff", None),
    ("tag-without-at", '{"name": "t", %s}' % B, "at is always there", "reject"),
    ("tag-at", '{"name": "t", %s, "at": 65537}' % B, "at is 65536 at most", "reject"),
    ("tag-align-1", '{"name": "t", %s, "at": 0, "align": 1}' % B, "1 is not written", "reject"),
    ("tag-align-anywhere", '{"name": "t", %s, "at": null, "align": 8}' % B, "align needs a start", None),
    ("tag-no-checks", '{"name": "t", %s, "at": 0, "checks": []}' % B, "an empty list of checks is left out", "reject"),
    ("tag-17-checks", '{"name": "t", %s, "at": 0, "checks": [%s]}' % (B, ", ".join(['["required", 0, "u8", ["multiple", 1]]'] * 17)), "16 checks at most", None),
    ("tag-same-names", '{"name": "t", %s, "at": 0}, {"name": "t", %s, "at": 1}' % (B, B), "two tags with one name", None),
    ("17-tags", ", ".join('{"name": "t%d", %s, "at": 0}' % (n, B) for n in range(17)), "16 tags at most", None),
    ("check-required-fits", '{"name": "t", %s, "at": 0, "checks": [["required", 0, "u8", ["fits", 0]]]}' % B, "fits never drops a hit", "reject"),
    ("check-far", '{"name": "t", %s, "at": 0, "checks": [["required", 4097, "u8", ["multiple", 1]]]}' % B, "a check is near the pattern", "reject"),
    ("check-type", '{"name": "t", %s, "at": 0, "checks": [["required", 0, "i8", ["multiple", 1]]]}' % B, "a type that is not known", "reject"),
    ("check-multiple-0", '{"name": "t", %s, "at": 0, "checks": [["required", 0, "u8", ["multiple", 0]]]}' % B, "nothing is a multiple of 0", "reject"),
    ("check-in-nothing", '{"name": "t", %s, "at": 0, "checks": [["required", 0, "u8", ["in", []]]]}' % B, "a list of numbers is not empty", "reject"),
    ("check-in-65", '{"name": "t", %s, "at": 0, "checks": [["required", 0, "u8", ["in", [%s]]]]}' % (B, ", ".join(map(str, range(65)))), "64 numbers at most", None),
    ("shape-and-bytes", '{"name": "t", %s, "shape": "flatbuffer", "at": 0, "align": 4}' % B, "bytes or a shape", "reject"),
    ("shape-unknown", '{"name": "t", "shape": "elf", "at": 0, "align": 4}', "a shape that is not known", "reject"),
    ("shape-align", '{"name": "t", "shape": "flatbuffer", "at": 0}', "the shape says its align", None),
    ("shape-at", '{"name": "t", "shape": "flatbuffer", "at": null, "align": 4}', "a shape is at the start", None),
    ("shape-checks", '{"name": "t", "shape": "flatbuffer", "at": 0, "align": 4, "checks": [["required", 0, "u8", ["multiple", 1]]]}', "a shape has no checks", None),
):
    identification(name, tag(text), False, reason, cddl)
for name, more, reason, cddl in (
    ("judge-other", '"judge": "guess"', "who can judge is not known", "reject"),
    ("no-aliases", '"aliases": []', "an empty list of aliases is left out", "reject"),
    ("mime-text", '"mime": "a zip file"', "a MIME type is type/subtype", None),
    ("mime-long", '"mime": "application/%s"' % ("a" * 116), "127 bytes at most", None),
    ("other-field", '"weight": 1', "a field that is not known", "reject"),
):
    identification(name, ident(more=more), False, reason, cddl)


# ----- what a sweep finds ---------------------------------------------------

WIDTH = {"u8": 1, "u16": 2, "u32": 4, "u64": 8}


def tags_of(i):
    if "tags" in i:
        return i["tags"]
    if i["supersedes"]:
        return []
    return [dict(name="magic-%d" % n, bytes=b, at=at) for n, (at, b) in enumerate(i["magic"]) if len(b) >= 4 and sum(c != 0 for c in b) >= 3]


def number(data, space, at, kind):
    n = WIDTH[kind.rstrip("lbe")]
    if at < space[0] or at + n > space[1]:
        return None
    return int.from_bytes(data[at:at + n], "big" if kind.endswith("be") else "little")


def passes(data, space, at, check):
    _, off, kind, test = check
    v = number(data, space, at + off, kind)
    if v is None:
        return None
    if test[0] == "range":
        return test[1] <= v <= test[2]
    if test[0] == "in":
        return v in test[1]
    if test[0] == "mask":
        return v & test[1] == test[2]
    if test[0] == "multiple":
        return v % test[1] == 0
    if test[0] == "fits":
        return at + off + v + test[1] <= space[1]
    other = number(data, space, at + test[1], test[2])
    return None if other is None else v == other


def is_flatbuffer(data, s, end):
    def read(at, n, signed=False):
        if at < s or at + n > end:
            raise EOFError
        return int.from_bytes(data[at:at + n], "little", signed=signed)
    try:
        root = read(s, 4)
        if not 4 <= root <= 65532 or root % 4:
            return False
        back = read(s + root, 4, True)
        v = root - back
        if back == 0 or not 4 <= v <= 65532 or v % 2:
            return False
        size, table = read(s + v, 2), read(s + v + 2, 2)
        if not 6 <= size <= 2048 or size % 2 or table < 4 or (v < root + table and root < v + size) or s + v + size > end or s + root + table > end:
            return False
        fields = [read(s + v + n, 2) for n in range(4, size, 2)]
    except EOFError:
        return False
    used = [f for f in fields if f]
    return fields[-1] != 0 and len(set(used)) == len(used) and all(4 <= f < table for f in used)


def sweep(entries, data, space, range_, only, align, most):
    hits = []
    for at in range(range_[0], min(range_[1], len(data))):
        here = []
        for entry, i in entries.items():
            for t in tags_of(i):
                if only is not None and [entry, t["name"]] not in only:
                    continue
                if t["at"] is not None and (at - t["at"] < space[0] or (at - t["at"] - space[0]) % align or (at - t["at"] - space[0]) % t.get("align", 1)):
                    continue
                if "shape" in t:
                    if is_flatbuffer(data, at, space[1]):
                        here.append([entry, t["name"], at, 0, 0])
                    continue
                b, m = t["bytes"], t.get("mask", b"\xff" * len(t["bytes"]))
                if at + len(b) > space[1] or any((data[at + n] ^ b[n]) & m[n] for n in range(len(b))):
                    continue
                results = [passes(data, space, at, c) for c in t.get("checks", [])]
                if any(r is False and c[0] == "required" for r, c in zip(results, t.get("checks", []))):
                    continue
                here.append([entry, t["name"], at, sum(1 << n for n, r in enumerate(results) if r), sum(1 << n for n, r in enumerate(results) if r is None)])
        hits += sorted(here, key=lambda h: (not entries[h[0]].get("supersedes"), h[0].encode(), h[1].encode()))
        if len(hits) >= most:
            return hits, at + 1 if at + 1 < range_[1] and at + 1 < len(data) else None
    return hits, None


def swept(name, entries, data, space=None, range_=None, only=None, align=1, most=65536):
    space = space or [0, len(data)]
    range_ = range_ or space
    hits, after = sweep({k: plain(diagnostic_value(v)) for k, v in entries.items()}, data, space, range_, only, align, most)
    sweeps.append(dict(name=name, entries={k: diagnostic(v).hex() for k, v in entries.items()}, data=data.hex(), space=space, range=range_, tags=only, align=align, max=most, hits=hits, next=after))


def diagnostic_value(text):
    return parse_diagnostic(text)


def plain(v):
    return {k: plain(x) for k, x in v.items()} if isinstance(v, dict) else [plain(x) for x in v] if isinstance(v, (list, tuple)) else v


def u(n, width, order="little"):
    return n.to_bytes(width, order)


st = u(64, 8) + b'{"' + bytes(62)
swept("safetensors", {"safetensors": tag(SAFETENSORS)}, bytes(5) + st)
swept("safetensors-cut", {"safetensors": tag(SAFETENSORS)}, bytes(5) + st[:20])
swept("safetensors-length", {"safetensors": tag(SAFETENSORS)}, u(1, 8) + b'{"' + bytes(20))
swept("start-before-the-space", {"safetensors": tag(SAFETENSORS)}, st, [8, len(st)])
zipped = bytes(7) + b"PK\3\4" + u(20, 2) + bytes(24) + b"PK\5\6" + bytes(18) + b"PK\3\4" + u(64, 2) + b"PK\3\4" + b"\x14"
swept("zip", {"zip": tag(ZIP)}, zipped)
swept("zip-one-tag", {"zip": tag(ZIP)}, zipped, only=[["zip", "end"], ["rar", "magic-0"]])
swept("zip-range", {"zip": tag(ZIP)}, zipped, range_=[8, 38])
swept("zip-range-behind", {"zip": tag(ZIP)}, zipped, range_=[38, len(zipped)])
two = {"b": ident('[[0, h\'01020304\']]'), "a": tag('{"name": "z", "bytes": h\'0102\', "at": 0}, {"name": "y", "bytes": h\'0102\', "at": 1}')}
swept("order", two, bytes([0, 1, 2, 3, 4, 1, 2, 3, 4]))
swept("order-of-one-that-supersedes", {"a": tag('{"name": "t", "bytes": h\'0102\', "at": 0}'), "b": ident(more='"tags": [{"name": "t", "bytes": h\'0102\', "at": 0}]', supersedes='["a"]')}, bytes([0, 1, 2, 1, 2]))
swept("max", two, bytes([0, 1, 2, 3, 4, 1, 2, 3, 4]), most=1)
swept("max-at-the-end", two, bytes([0, 1, 2, 3, 4, 1, 2, 3, 4]), range_=[2, 6], most=1)
swept("align", two, bytes([0, 1, 2, 3, 4, 1, 2, 3, 4]), align=5)
swept("align-from-the-space", two, bytes([0, 1, 2, 3, 4, 1, 2, 3, 4]), space=[1, 9], align=4)
swept("align-of-the-tag", {"t": tag('{"name": "t", "bytes": h\'0102\', "at": 2, "align": 4}')}, bytes([1, 2] * 9))
swept("mask", {"onnx": tag(ONNX)}, bytes([8, 7, 0x12, 5, 8, 14, 0x12, 5, 8, 7, 0x12, 65, 8, 7, 0x12]))
swept("over-each-other", {"t": tag('{"name": "t", "bytes": h\'0101\', "at": null}')}, bytes([1] * 6))
swept("tags-of-magic", {"m": ident('[[0, h\'7b\'], [0, h\'02000000\'], [4, h\'54464c33\'], [0, h\'504b0304\']]')}, bytes(4) + b"TFL3" + bytes(3) + b"PK\3\4{" + bytes(3))
swept("built-on-another", {"k": ident('[[0, h\'504b0304\']]', '["zip"]')}, b"PK\3\4")
swept("no-tags", {"k": ident('[[0, h\'504b0304\']]', more='"tags": []')}, b"PK\3\4")
tests = ['["supporting", 2, "u16be", ["range", 256, 258]]', '["supporting", 2, "u16le", ["in", [7, 513]]]', '["supporting", 2, "u8", ["mask", 1, 1]]', '["supporting", 3, "u8", ["multiple", 2]]',
         '["supporting", 2, "u8", ["same", 4, "u32le"]]', '["supporting", 3, "u8", ["fits", 5]]', '["supporting", 3, "u8", ["fits", 6]]', '["supporting", 4, "u64le", ["fits", 18446744073709551615]]', '["supporting", -1, "u8", ["multiple", 1]]', '["supporting", 9, "u16le", ["multiple", 1]]']
swept("tests", {"t": tag('{"name": "t", "bytes": h\'aabb\', "at": null, "checks": [%s]}' % ", ".join(tests))}, bytes([0xAA, 0xBB, 1, 2, 1, 0, 0, 0, 0, 0]))
swept("tests-later", {"t": tag('{"name": "t", "bytes": h\'aabb\', "at": null, "checks": [%s]}' % ", ".join(tests))}, bytes([9, 0xAA, 0xBB, 3, 3, 3, 0, 0, 0, 255, 255, 255, 255, 255]))


def table(root=16, vtable=6, size=6, length=8, fields=(4,), pad=0):
    b = bytearray(root + length + pad)
    b[0:4] = u(root, 4)
    b[vtable:vtable + 4] = u(size, 2) + u(length, 2)
    for n, f in enumerate(fields):
        b[vtable + 4 + 2 * n:vtable + 6 + 2 * n] = u(f, 2)
    b[root:root + 4] = (root - vtable).to_bytes(4, "little", signed=True)
    return bytes(b)


def flat(name, data, **more):
    swept("flatbuffer-" + name, {"f": tag(SHAPE)}, data, **more)


flat("least", table())
flat("behind", bytes(8) + table(pad=5))
flat("not-aligned", bytes(6) + table(pad=5))
flat("aligned-to-the-space", bytes(6) + table(pad=5), space=[6, 6 + 29])
flat("vtable-behind", table(root=4, vtable=12, length=8, pad=10))
flat("cut", table()[:-1])
flat("root", b"\x0e" + table()[1:])
flat("no-field", table(vtable=8, size=4, fields=()))
flat("last-field-0", table(vtable=6, size=8, fields=(4, 0)))
flat("gap", table(vtable=6, size=8, fields=(0, 4)))
flat("same-field", table(vtable=6, size=8, fields=(4, 4)))
flat("field-outside", table(fields=(8,)))
flat("over-the-table", table(root=8, vtable=6, fields=(4,)))


# ---------- judge: what a host makes of what a plugin does ----------

SPACE = [100, 1100]  # of a source with 2000 bytes
STATE = '["judge", "t", 300]'


def step(state=STATE, requests="", status='["wait"]', ops="", live="false"):
    return '{"live": %s, "state": %s, "ops": [%s], "requests": [%s], "status": %s}' % (live, state, ops, requests, status)


def ends(state):
    return step(state, status='["done", 0]')


def reads(offset, length, source=1):
    return '["bytes", 1, [[%d, %d, %d]]]' % (source, offset, length)


def candidate(start=292, length=808, end="open", checked=0, evidence='["magic"]', variant="null"):
    return '["candidate", %d, %d, "%s", %d, false, %s, %s]' % (start, length, end, checked, evidence, variant)


def judged(name, verdict, *outputs, judge="step", tag="t", offset=300, entry="f"):
    """The plugin of the entry ``f`` answers each step with the next of ``outputs``, the last one again and again; ``None`` is a trap. ``f`` has a tag ``t`` at
    8 and a tag ``u`` anywhere."""
    judges.append(dict(name=name, space=SPACE, judge=judge, entry=entry, tag=tag, offset=offset, outputs=[o and diagnostic(o).hex() for o in outputs],
                       diagnostic=verdict, verdict=diagnostic(verdict).hex()))


for name, verdict in (("no", '["no"]'), ("undecided", '["undecided", "too-long"]'), ("candidate", candidate()), ("exact", candidate(400, 1, "exact", 1, variant='"zip64"')),
                      ("up-to-the-end", candidate(100, 1000))):
    judged(name, verdict, ends(verdict))
judged("reads", candidate(), step(requests=reads(100, 1000)), step(requests=reads(1099, 1) + ", " + reads(1100, 0)), ends(candidate()))
judged("8-steps", '["no"]', *[step(requests=reads(300, 1))] * 7, ends('["no"]'))
judged("9-steps", '["undecided", "limit"]', *[step(requests=reads(300, 1))] * 8, ends('["no"]'))
judged("all-the-bytes", '["no"]', *[step(requests=", ".join([reads(100, 1000)] * 131)), step(requests=", ".join([reads(100, 1000)] * 131 + [reads(100, 144)]))], ends('["no"]'))
judged("too-many-bytes", '["undecided", "limit"]', *[step(requests=", ".join([reads(100, 1000)] * 131)), step(requests=", ".join([reads(100, 1000)] * 131 + [reads(100, 145)]))], ends('["no"]'))
judged("trap", '["undecided", "trap"]', None)
judged("trap-later", '["undecided", "trap"]', step(requests=reads(300, 1)), None)
for name, *bad in (
    ("before-the-space", step(requests=reads(99, 2))), ("behind-the-space", step(requests=reads(1100, 1))), ("another-source", step(requests=reads(300, 1, 2))),
    ("another-request", step(requests='["scan", 1, h\'78\', [1, 100, 9]]')), ("sweeps", step(requests='["sweep", 1, [1, 100, 9], null, 1, 1]')),
    ("again", step(status='["again"]')), ("failed", step(status='["failed", ["internal", "no"]]')), ("live", step('["no"]', status='["done", 0]', live="true")),
    ("ops", step('["no"]', status='["done", 0]', ops='["set", ["self"], [], 1]')), ("no-verdict", ends("true")), ("two-verdicts", ends('["no", "no"]')),
    ("word", ends('["undecided", "Too long"]')), ("no-evidence", ends(candidate(evidence="[]"))), ("start-before", ends(candidate(99))), ("start-at-the-end", ends(candidate(1100, 1))),
    ("no-length", ends(candidate(300, 0))), ("too-long", ends(candidate(292, 809))), ("wraps", ends(candidate(300, 18446744073709551615))), ("checked-more", ends(candidate(checked=809))),
):
    judged(name, '["undecided", "invalid"]', *bad)
for name, more in (("no-entry", dict(entry="g")), ("no-tag", dict(tag="v")), ("no-judge", dict(judge=None)), ("format-before-the-space", dict(offset=107)), ("hit-behind-the-space", dict(offset=1100)),
                   ("probe-of-a-tag-anywhere", dict(judge="probe", tag="u"))):
    judged(name, '["undecided", "unavailable"]', ends('["no"]'), **more)
judged("tag-anywhere", '["no"]', ends('["no"]'), tag="u", offset=100)
judged("at-the-first-byte", '["no"]', ends('["no"]'), offset=108)
for name, answer, verdict in (("yes", "true", '["candidate", 292, 808, "open", 0, false, ["probe"], null]'), ("no", "false", '["no"]'), ("null", "null", '["undecided", "probe"]')):
    judged("probe-" + name, verdict, ends(answer), judge="probe")
judged("probe-trap", '["undecided", "probe"]', None, judge="probe")

if __name__ == "__main__":
    (HERE / "hunt.json").write_text(json.dumps(dict(messages=messages, identifications=identifications, sweeps=sweeps, judges=judges), indent=1) + "\n")
    print(len(messages), "messages,", len(identifications), "identifications,", len(sweeps), "sweeps,", len(judges), "judges")
