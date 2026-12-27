"""Generate source.json: messages between a host and a source, and sessions with good and hostile sources (source.md). Standard library only; the output
is deterministic.

What a host makes of each answer is written here by hand. ``Checker`` below follows the numbered rules of "What the host checks" as closely as it can, and has
to come to the same. The hosts have their own."""
import json
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "tools"))
from validate import diagnostic, parse_diagnostic  # noqa: E402

TOP = (1 << 64) - 1
MIB = 1 << 20
OWN = ("file", "http", "https", "data")  # what hosts open by themselves


class Checker:
    """One session. ``check`` gives the number of the rule that an answer breaks, or None. It takes answers that fit the schema."""

    def __init__(self):
        self.handles, self.given = {}, set()
        self.capabilities = ()

    def check(self, ask, say):
        if say[0] not in (ask[0], "error") or say[1] != ask[1]:
            return 1
        return None if say[0] == "error" else getattr(self, say[0])(ask, *say[2:])

    def hello(self, ask, version, name, release, capabilities, schemes, at_exit):
        self.capabilities = capabilities
        one = len(set(capabilities)) == len(capabilities) and len(set(schemes)) == len(schemes)
        if not one or not {"read", "list"} & set(capabilities) or "map" in capabilities and "read" not in capabilities or set(schemes) & set(OWN):
            return 2

    def open(self, ask, handle, kind):
        if handle in self.given:
            return 3
        self.given.add(handle)
        self.handles[handle] = {"cursors": set()}

    def about(self, ask, length, stability, snapshot, block, align, speed):
        if length is None and "map" not in self.capabilities or (snapshot is None) != (stability == "moving") or align & (align - 1) or align > block:
            return 4
        self.handles[ask[2]].update(length=length, stability=stability)

    def read(self, ask, data, reason, message):
        about, offset, length = self.handles[ask[2]], ask[4], ask[5]
        there = about["length"]
        if len(data) > length or (reason == "complete") != (len(data) == length) or reason == "changed" and (data or about["stability"] == "moving"):
            return 5
        if there is not None and (offset + len(data) != max(there, offset) if reason == "end" else data and offset + len(data) > there):
            return 5

    def map(self, ask, ranges, following):
        _, _, handle, _, start, most = ask
        if len(ranges) > most:
            return 6
        at, there = start, self.handles[handle]["length"]
        for begin, length, _, _ in ranges:
            if begin < at or not length or begin + length > (TOP if there is None else there):
                return 6
            at = begin + length
        if following is not None and (following < at or following <= start):
            return 6

    def list(self, ask, entries, cursor):
        before = self.handles[ask[2]]["cursors"]
        if ask[3] is None:
            before.clear()
        if len(entries) > ask[4] or cursor in before:
            return 7
        if cursor is not None:
            before.add(cursor)

    def close(self, ask):
        if ask[2] is None:
            self.handles = {}
        else:
            self.handles.pop(ask[2])


messages, sessions = [], []


def message(name, rule, item, valid=True, cddl="reject"):
    """``cddl="accept"``: only the numbered rules find it."""
    assert valid or rule.startswith("source-")
    messages.append(dict(name=name, rule=rule, diagnostic=item, hex=diagnostic(item).hex(), valid=valid, cddl=None if valid else cddl))


ASK, SAY = "source-request", "source-reply"
for name, item in (
    ("hello", '["hello", 1, 1]'), ("open", '["open", 2, ["locator", "process:1234"], [], null]'),
    ("open-options", '["open", 18446744073709551615, ["locator", "x:"], [["wait", "5"], ["", ""]], null]'),
    ("open-credentials", '["open", 2, ["locator", "s3://bucket"], [], [["key", h\'00ff\'], ["token", h\'\']]]'), ("open-entry", '["open", 2, ["entry", 0, h\'2f2e2eff00\'], [], null]'),
    ("about", '["about", 3, 0]'), ("map", '["map", 4, 1, h\'01\', 0, 4096]'), ("map-moving", '["map", 4, 1, null, 18446744073709551615, 1]'),
    ("read", '["read", 5, 1, h\'01\', 0, 16777216, false]'), ("read-unsafe", '["read", 5, 1, null, 18446744073709551614, 1, true]'), ("list", '["list", 6, 1, null, 1]'),
    ("list-on", '["list", 6, 1, h\'00\', 4096]'), ("cancel", '["cancel", 6]'), ("close", '["close", 7, 1]'), ("close-all", '["close", 7, null]'),
):
    message("ask-" + name, ASK, item)
for name, item in (
    ("write", '["write", 5, 1, h\'01\', 0, h\'00\']'), ("hello-version", '["hello", 1, 2]'), ("open-path", '["open", 2, "process:1234", [], null]'), ("open-nothing", '["open", 2, ["locator", ""], [], null]'),
    ("open-no-credentials", '["open", 2, ["locator", "x:"], [], []]'), ("open-text-credentials", '["open", 2, ["locator", "x:"], [], [["key", "secret"]]]'),
    ("open-text-name", '["open", 2, ["entry", 0, "a"], [], null]'), ("map-none", '["map", 4, 1, h\'01\', 0, 0]'), ("map-many", '["map", 4, 1, h\'01\', 0, 4097]'),
    ("read-nothing", '["read", 5, 1, h\'01\', 0, 0, false]'), ("read-much", '["read", 5, 1, h\'01\', 0, 16777217, false]'), ("read-before", '["read", 5, 1, h\'01\', -1, 1, false]'),
    ("read-empty-snapshot", '["read", 5, 1, h\'\', 0, 1, false]'), ("list-empty-cursor", '["list", 6, 1, h\'\', 1]'), ("cancel-nothing", '["cancel"]'),
):
    message("ask-" + name, ASK, item, valid=False)
HELLO = '["hello", 1, 1, "debugger", "0.1.0", ["read", "map"], ["process"], "resumed"]'
for name, item in (
    ("hello", HELLO), ("hello-all", '["hello", 1, 1, "a", "1", ["list", "read", "map"], ["s3", "a+b.c-1"], "left"]'), ("open", '["open", 2, 0, "both"]'),
    ("about", '["about", 3, 4096, "watched", h\'00\', 16777216, 1, "network"]'), ("about-unknown", '["about", 3, null, "moving", null, 4, 4, "slow"]'),
    ("map", '["map", 4, [[4096, 4096, "readable", "/bin/a"], [8192, 1, "unsafe", h\'ff\'], [9000, 10, "unreadable", null]], 9010]'), ("map-empty", '["map", 4, [], null]'),
    ("read", '["read", 5, h\'0102\', "complete", null]'), ("read-failed", '["read", 5, h\'\', "failed", "the bridge does not answer"]'),
    ("list", '["list", 6, [[h\'61\', "bytes", 0, -1], [h\'ff\', "special", null, null]], h\'00\']'), ("list-end", '["list", 6, [], null]'), ("close", '["close", 7]'),
    ("error", '["error", 5, "unavailable", ""]'),
):
    message("say-" + name, SAY, item)
for name, item in (
    ("hello-write", HELLO.replace('"map"', '"write"')), ("hello-unknown", HELLO.replace('"map"', '"halt"')), ("hello-nothing", HELLO.replace('["read", "map"]', "[]")),
    ("hello-version", '["hello", 1, 2, "debugger", "0.1.0", ["read", "map"], ["process"], "resumed"]'), ("hello-name", HELLO.replace("debugger", "De bugger")), ("hello-no-scheme", HELLO.replace('["process"]', "[]")),
    ("hello-exit", HELLO.replace("resumed", "killed")), ("open-link", '["open", 2, 0, "link"]'), ("about-block", '["about", 3, 1, "still", h\'00\', 0, 1, "fast"]'),
    ("about-speed", '["about", 3, 1, "still", h\'00\', 1, 1, "quick"]'), ("map-state", '["map", 4, [[0, 1, "maybe", null]], null]'), ("map-negative", '["map", 4, [[-1, 1, "readable", null]], null]'),
    ("read-no-reason", '["read", 5, h\'0102\']'), ("read-null-reason", '["read", 5, h\'0102\', null, null]'), ("read-text", '["read", 5, "ab", "complete", null]'),
    ("list-text-name", '["list", 6, [["a", "bytes", 0, null]], null]'), ("list-no-name", '["list", 6, [[h\'\', "bytes", 0, null]], null]'), ("list-empty-cursor", '["list", 6, [], h\'\']'),
    ("write", '["write", 5, 1]'), ("cancel", '["cancel", 5]'), ("error-code", '["error", 5, "oops", ""]'),
):
    message("say-" + name, SAY, item, valid=False)


SCHEMA = ("schema",)


def session(name, *steps):
    """``steps`` are (request, answer, outcome). An outcome is "ok", "error", or the number of the rule that is broken, which ends the session. The answer is
    diagnostic notation, or ``bytes`` that no message can be. With a fourth item, the host sends that ``cancel`` before the answer comes."""
    checker, out = Checker(), []
    for ask, say, outcome, *cancel in steps:
        step = dict(ask=ask, ask_hex=diagnostic(ask).hex())
        if cancel:
            step.update(cancel=cancel[0], cancel_hex=diagnostic(cancel[0]).hex())
        step.update(say=say, say_hex=diagnostic(say).hex()) if isinstance(say, str) else step.update(say=None, say_hex=say.hex())
        if outcome == SCHEMA:
            outcome = 1  # The message itself is wrong.
        else:
            found = checker.check(parse_diagnostic(ask), parse_diagnostic(say))
            assert found == (outcome if isinstance(outcome, int) else None), (name, ask, say, "rule", found, "and not", outcome)
            assert outcome == 1 or (outcome == "error") == (parse_diagnostic(say)[0] == "error"), (name, say)
        step["outcome"] = {"refused": outcome} if isinstance(outcome, int) else outcome
        out.append(step)
    refused = [n for n, s in enumerate(out) if isinstance(s["outcome"], dict)]
    assert refused in ([], [len(out) - 1]), name
    sessions.append(dict(name=name, steps=out))


def hello(capabilities, scheme, at_exit, outcome="ok"):
    return ('["hello", 1, 1]', '["hello", 1, 1, "test", "0.1.0", [%s], [%s], "%s"]' % (", ".join('"%s"' % c for c in capabilities.split()), ", ".join('"%s"' % s for s in scheme.split()), at_exit), outcome)


# ----- the four cases of source.md -----

session(
    "file",
    hello("read", "copy", "untouched"),
    ('["open", 2, ["locator", "copy:/tmp/a.bin"], [], null]', '["open", 2, 1, "bytes"]', "ok"),
    ('["about", 3, 1]', '["about", 3, 6, "watched", h\'0006\', 1048576, 1, "fast"]', "ok"),
    ('["read", 4, 1, h\'0006\', 0, 4, false]', '["read", 4, h\'504b0304\', "complete", null]', "ok"),
    ('["read", 5, 1, h\'0006\', 4, 4, false]', '["read", 5, h\'1400\', "end", null]', "ok"),
    ('["read", 6, 1, h\'0006\', 6, 4, false]', '["read", 6, h\'\', "end", null]', "ok"),
    ('["read", 7, 1, h\'0006\', 100, 4, false]', '["read", 7, h\'\', "end", null]', "ok"),
    # Somebody writes another file there.
    ('["read", 8, 1, h\'0006\', 0, 4, false]', '["read", 8, h\'\', "changed", null]', "ok"),
    ('["about", 9, 1]', '["about", 9, 9, "watched", h\'0109\', 1048576, 1, "fast"]', "ok"),
    ('["read", 10, 1, h\'0109\', 0, 4, false]', '["read", 10, h\'47475546\', "complete", null]', "ok"),
    ('["close", 11, null]', '["close", 11]', "ok"),
)
session(
    "bucket",
    hello("read list", "s3", "untouched"),
    ('["open", 2, ["locator", "s3://models"], [], null]', '["error", 2, "credentials", "the bucket is not public"]', "error"),
    ('["open", 3, ["locator", "s3://models"], [["region", "eu-1"]], [["key", h\'6b6579\']]]', '["open", 3, 1, "namespace"]', "ok"),
    ('["about", 4, 1]', '["about", 4, 0, "watched", h\'00\', 8388608, 1, "network"]', "ok"),
    ('["list", 5, 1, null, 2]', '["list", 5, [[h\'612e676775663f\', "bytes", 6, 1700000000], [h\'64697200\', "namespace", null, null]], h\'02\']', "ok"),
    ('["list", 6, 1, h\'02\', 2]', '["list", 6, [], h\'03\']', "ok"),
    ('["list", 7, 1, h\'03\', 2]', '["list", 7, [[h\'2e2e2fff\', "link", null, null]], null]', "ok"),
    ('["open", 8, ["entry", 1, h\'612e676775663f\'], [], null]', '["open", 8, 2, "bytes"]', "ok"),
    ('["about", 9, 2]', '["about", 9, 6, "watched", h\'65746167\', 8388608, 1, "network"]', "ok"),
    ('["read", 10, 2, h\'65746167\', 0, 8388608, false]', '["read", 10, h\'474755460300\', "end", null]', "ok"),
    ('["open", 11, ["entry", 1, h\'676f6e65\'], [], null]', '["error", 11, "not-found", "it was deleted"]', "error"),
    ('["close", 12, 1]', '["close", 12]', "ok"),
    ('["close", 13, null]', '["close", 13]', "ok"),
)
session(
    "halted",
    hello("read map", "process", "resumed"),
    ('["open", 2, ["locator", "process:1234"], [], null]', '["open", 2, 1, "bytes"]', "ok"),
    ('["about", 3, 1]', '["about", 3, null, "still", h\'01\', 65536, 1, "fast"]', "ok"),
    ('["map", 4, 1, h\'01\', 0, 2]', '["map", 4, [[4194304, 4096, "readable", "/usr/bin/a"], [4198400, 8192, "readable", h\'2f746d702fff\']], 4206592]', "ok"),
    ('["map", 5, 1, h\'01\', 4206592, 2]', '["map", 5, [[140737488347136, 4096, "unreadable", "[vvar]"], [18446744073699065856, 4096, "readable", null]], null]', "ok"),
    ('["read", 6, 1, h\'01\', 4194304, 4, false]', '["read", 6, h\'7f454c46\', "complete", null]', "ok"),
    # The map was right when it was made. This page is not there any more, and that is no end.
    ('["read", 7, 1, h\'01\', 4202494, 4, false]', '["read", 7, h\'0000\', "unreadable", null]', "ok"),
    ('["read", 8, 1, h\'01\', 0, 4, false]', '["read", 8, h\'\', "unreadable", null]', "ok"),
    # Somebody else let the program go on.
    ('["read", 9, 1, h\'01\', 4194304, 4, false]', '["read", 9, h\'\', "changed", null]', "ok"),
    ('["close", 10, null]', '["close", 10]', "ok"),
)
session(
    "physical",
    hello("read map", "jtag", "untouched"),
    ('["open", 2, ["locator", "jtag:0"], [], null]', '["open", 2, 1, "bytes"]', "ok"),
    ('["about", 3, 1]', '["about", 3, null, "moving", null, 4096, 4, "slow"]', "ok"),
    ('["map", 4, 1, null, 0, 4096]', '["map", 4, [[0, 65536, "readable", "ram"], [1073741824, 4096, "unsafe", "uart"]], null]', "ok"),
    ('["read", 5, 1, null, 0, 4, false]', '["read", 5, h\'00000000\', "complete", null]', "ok"),
    ('["read", 6, 1, null, 1073741824, 4, false]', '["read", 6, h\'\', "unsafe", null]', "ok"),
    # The user allowed this range.
    ('["read", 7, 1, null, 1073741824, 4, true]', '["read", 7, h\'01000000\', "complete", null]', "ok"),
    # The time is up. In the second case the answer was on its way.
    ('["read", 8, 1, null, 4096, 4096, false]', '["read", 8, h\'00000000\', "cancelled", null]', "ok", '["cancel", 8]'),
    ('["read", 9, 1, null, 4096, 4, false]', '["read", 9, h\'00000000\', "complete", null]', "ok", '["cancel", 9]'),
    ('["map", 10, 1, null, 0, 1]', '["error", 10, "cancelled", ""]', "error", '["cancel", 10]'),
    ('["close", 11, null]', '["close", 11]', "ok"),
)


# ----- sources that are wrong -----

OPEN = ('["open", 2, ["locator", "x:1"], [], null]', '["open", 2, 1, "both"]', "ok")
ABOUT = ('["about", 3, 1]', '["about", 3, 100, "watched", h\'01\', 64, 4, "fast"]', "ok")
UNKNOWN = ('["about", 3, 1]', '["about", 3, null, "watched", h\'01\', 64, 4, "fast"]', "ok")
MOVING = ('["about", 3, 1]', '["about", 3, 100, "moving", null, 64, 4, "fast"]', "ok")
ALL = hello("read map list", "x", "untouched")


def one(name, ask, *cases, about=ABOUT):
    for more, say, outcome in cases:
        session("%s-%s" % (name, more), ALL, OPEN, about, (ask, say, outcome))


for name, h in (
    ("hello-map-without-read", hello("list map", "x", "left", 2)), ("hello-only-map", hello("map", "x", "left", 2)), ("hello-twice-the-same", hello("read read", "x", "left", 2)),
    ("hello-takes-files", hello("read", "x file", "left", 2)), ("hello-takes-the-web", hello("read", "https", "left", 2)), ("hello-scheme-twice", hello("read", "x x", "left", 2)),
    ("hello-can-write", hello("read write", "x", "left", SCHEMA)),
    ("hello-too-new", ('["hello", 1, 1]', '["error", 1, "unsupported", "only version 2"]', "error")),
):
    session(name, h)
session("open-a-handle-again", ALL, OPEN, ('["open", 3, ["locator", "x:2"], [], null]', '["open", 3, 1, "bytes"]', 3))
session("open-a-closed-handle", ALL, OPEN, ('["close", 3, 1]', '["close", 3]', "ok"), ('["open", 4, ["locator", "x:1"], [], null]', '["open", 4, 1, "bytes"]', 3))
session("about-no-length-and-no-map", hello("read", "x", "untouched"), OPEN, UNKNOWN[:2] + (4,))
for name, about in (
    ("moving-with-a-snapshot", '100, "moving", h\'01\', 64, 4, "fast"'), ("still-without-one", '100, "still", null, 64, 4, "fast"'), ("align-not-a-power", '100, "still", h\'01\', 64, 3, "fast"'),
    ("align-over-block", '100, "still", h\'01\', 64, 128, "fast"'),
):
    session("about-" + name, ALL, OPEN, ('["about", 3, 1]', '["about", 3, %s]' % about, 4))
READ = '["read", 4, 1, h\'01\', 96, 8, false]'
one("read", READ,
    ("to-the-end", '["read", 4, h\'00010203\', "end", null]', "ok"), ("nothing-readable", '["read", 4, h\'\', "unreadable", null]', "ok"), ("failed", '["read", 4, h\'00\', "failed", "why"]', "ok"),
    ("too-much", '["read", 4, h\'000102030405060708\', "complete", null]', 5), ("short-and-complete", '["read", 4, h\'00010203\', "complete", null]', 5),
    ("ends-too-early", '["read", 4, h\'000102\', "end", null]', 5), ("behind-the-end", '["read", 4, h\'0001020304\', "unreadable", null]', 5), ("goes-over-the-end", '["read", 4, h\'0001020304050607\', "complete", null]', 5),
    ("changed-with-bytes", '["read", 4, h\'00\', "changed", null]', 5), ("another-number", '["read", 3, h\'00010203\', "end", null]', 1), ("another-name", '["close", 4]', 1),
    ("error-for-another", '["error", 9, "internal", ""]', 1), ("no-reason", '["read", 4, h\'00\', null, null]', SCHEMA), ("cut", bytes.fromhex("8565"), SCHEMA),
    ("two-messages", diagnostic('["read", 4, h\'00010203\', "end", null]') * 2, SCHEMA), ("nothing", b"", SCHEMA))
FULL = '["read", 4, 1, h\'01\', 0, 8, false]'
one("read-all", FULL, ("full", '["read", 4, h\'0001020304050607\', "complete", null]', "ok"), ("full-and-a-reason", '["read", 4, h\'0001020304050607\', "unreadable", null]', 5),
    ("end-in-the-middle", '["read", 4, h\'\', "end", null]', 5))
one("read-unknown", FULL, ("end", '["read", 4, h\'00\', "end", null]', "ok"), about=UNKNOWN)
one("read-moving", FULL.replace("h'01'", "null"), ("changed", '["read", 4, h\'\', "changed", null]', 5), about=MOVING)
MAP = '["map", 4, 1, h\'01\', 16, 2]'
R = '"readable", null]'
one("map", MAP,
    ("two", f'["map", 4, [[16, 4, {R}, [20, 80, {R}], null]', "ok"), ("empty-page", '["map", 4, [], 17]', "ok"), ("three", f'["map", 4, [[16, 1, {R}, [17, 1, {R}, [18, 1, {R}], null]', 6),
    ("before-the-start", f'["map", 4, [[15, 4, {R}], null]', 6), ("overlap", f'["map", 4, [[16, 4, {R}, [19, 4, {R}], null]', 6), ("backwards", f'["map", 4, [[20, 4, {R}, [16, 4, {R}], null]', 6),
    ("empty-range", f'["map", 4, [[16, 0, {R}], null]', 6), ("over-the-length", f'["map", 4, [[16, 85, {R}], null]', 6), ("next-in-a-range", f'["map", 4, [[16, 4, {R}], 19]', 6), ("same-place", '["map", 4, [], 16]', 6),
    ("next-before", '["map", 4, [], 0]', 6))
one("map-unknown", MAP, ("to-the-top", f'["map", 4, [[16, {TOP - 16}, {R}], null]', "ok"), ("wraps", f'["map", 4, [[16, {TOP - 15}, {R}], null]', 6), ("wraps-far", f'["map", 4, [[{TOP}, {TOP}, {R}], null]', 6), about=UNKNOWN)
LIST = '["list", 4, 1, null, 1]'
A = "[h'61', \"bytes\", null, null]"
one("list", LIST, ("one", f'["list", 4, [{A}], null]', "ok"), ("two", f'["list", 4, [{A}, {A}], null]', 7))
session("list-goes-round", ALL, OPEN, ABOUT, (LIST, f'["list", 4, [{A}], h\'01\']', "ok"), ('["list", 5, 1, h\'01\', 1]', f'["list", 5, [{A}], h\'02\']', "ok"), ('["list", 6, 1, h\'02\', 1]', f'["list", 6, [{A}], h\'01\']', 7))
session("list-the-same-cursor", ALL, OPEN, ABOUT, (LIST, f'["list", 4, [], h\'01\']', "ok"), ('["list", 5, 1, h\'01\', 1]', '["list", 5, [], h\'01\']', 7))
session("list-begins-again", ALL, OPEN, ABOUT, (LIST, f'["list", 4, [{A}], h\'01\']', "ok"), (LIST.replace("4", "5", 1), f'["list", 5, [{A}], h\'01\']', "ok"))
session("write-is-refused", ALL, OPEN, ABOUT, ('["write", 4, 1, h\'01\', 0, h\'00\']', '["error", 4, "unsupported", "nobody writes"]', "error"), (READ.replace("4,", "5,", 1), '["read", 5, h\'00010203\', "end", null]', "ok"))
session("an-error-and-on", ALL, OPEN, ABOUT, (READ, '["error", 4, "internal", ""]', "error"), (READ.replace("4,", "5,", 1), '["read", 5, h\'00010203\', "end", null]', "ok"))

if __name__ == "__main__":
    assert len({s["name"] for s in sessions}) == len(sessions) and len({m["name"] for m in messages}) == len(messages)
    text = json.dumps(dict(messages=messages, sessions=sessions), indent=1) + "\n"
    out = HERE / "source.json"
    if "--check" in sys.argv:
        sys.exit(0 if out.exists() and out.read_text() == text else "source.json is not what generate_source.py makes")
    out.write_text(text)
    print(len(messages), "messages,", len(sessions), "sessions")
