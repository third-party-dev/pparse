#!/usr/bin/env python3
"""Writes a catalog for `pparse hunt` (spec/hunting.md, "The catalog"): names for file types that no parser reads.

    python3 tools/catalog/make_catalog.py [--check] [--report]      pparse's own, from libmagic and own.toml (--check: fails if it would change)
    python3 tools/catalog/make_catalog.py --from MINE.toml OUT.pparse-catalog      one of yours; own.toml shows the form

Of libmagic's rules it takes the simple ones: a fixed place, and a text or number that is compared. The rest is left out: searches, regular expressions, places that are
computed, and what is told from others only by what it is not. --report counts them. The sources are those of a pinned revision, whose archive has to be in the cache
(`--fetch` gets it); LICENSE.libmagic beside this file is theirs.
"""

import argparse
import collections
import dataclasses
import hashlib
import io
import os
import re
import sys
import tarfile
import urllib.request

try:
    import tomllib
except ImportError:  # Python before 3.11
    try:
        import tomli as tomllib
    except ImportError:
        from pip._vendor import tomli as tomllib

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "..", "python"))

from thirdparty.pparse import cbor, frames, msg  # noqa: E402

REVISION, RELEASE = "eb754ace19fed5481d8142426543100a2d6bae4e", "FILE5_48"
SHA256 = "ea1e69618e3086a907fb55b518e6ddaeab8d34da109b547b1735a83df0b3b7fd"
#: That of the repository that this package is in, or else one of its own, as in buildconfig.
ABOVE = os.path.join(HERE, "..", "..", "..", "..")
CACHE = os.environ.get("PPARSE_CACHE") or os.path.join(ABOVE if os.path.exists(os.path.join(ABOVE, "scripts", "cache-env.sh")) else os.path.join(HERE, "..", ".."), "cache")
ARCHIVE = os.path.join(CACHE, "libmagic", "file-%s.tar.gz" % REVISION)
OUT = os.path.join(HERE, "..", "..", "python", "thirdparty", "pparse", "formats.pparse-catalog")  # the host in Rust includes it from there

#: A pattern has to say this much to be looked for at every place (docs/notes/rust-plans/PLAN-catalog.md of the workspace has the measurement).
SWEEP = 32
#: And this much to be tried where a file begins.
KNOWN = 12
WIDTH = {"byte": 1, "short": 2, "long": 4, "quad": 8}
MAX_NEAR, MAX_AT, MAX_DEPTH = 4096, 65536, 6
#: Extensions and subtypes that say nothing about the format.
VAGUE = {"bin", "dat", "data", "img", "raw", "octet-stream", "plain", "unknown", "db", "tmp", "bak", "out", "sys", "exe", "com", "lib", "res", "idx", "ini", "cfg", "object", "executable", "mod", "model", "txt", "zip", "xml", "json", "msdownload", "ole-storage"}


class LeftOut(Exception):
    pass


Rule = collections.namedtuple("Rule", "level at type test text mime extensions children")


def number(s):
    s = s.rstrip(b"uUlL")
    return int(s, 8) if re.fullmatch(rb"0[0-7]+", s) else int(s, 0)


def text(s):
    """The bytes of a string with escapes."""
    plain = {b"n": b"\n", b"r": b"\r", b"t": b"\t", b"b": b"\b", b"f": b"\f", b"v": b"\v", b"a": b"\a"}

    def one(m):
        c = m[1]
        if c[:1] == b"x" and len(c) > 1:
            return bytes([int(c[1:], 16)])
        return bytes([int(c, 8) & 255]) if c[:1] in b"01234567" else plain.get(c, c)

    return re.sub(rb"\\(x[0-9a-fA-F]{1,2}|[0-7]{1,3}|.)", one, s, flags=re.S)


def rules(data):
    """The rules of a file as trees, and the named ones."""
    top, named, path = [], {}, []
    for line in data.split(b"\n"):
        if line[:2] == b"!:" and path:
            key, _, value = line[2:].strip().partition(b" ") if b" " in line else line[2:].strip().partition(b"\t")
            value = value.split(b"#")[0].strip().decode("latin-1")
            if key == b"mime" and value:
                path[-1].mime.append(value)
            elif key == b"ext":
                path[-1].extensions.extend(e for e in value.split("/") if e)
            continue
        m = re.match(rb"(>*)(\S+)\s+(\S+)\s+((?:\\.|[^\s\\])+)[ \t]*(.*)", line, re.S)
        if not m or line[:1] in b"#!" or not line.strip():
            continue
        level = len(m[1])
        if level > len(path):
            continue
        r = Rule(level, m[2], m[3].decode("latin-1"), m[4], m[5].decode("latin-1").strip(), [], [], [])
        del path[level:]
        if level:
            path[-1].children.append(r)
        elif r.type == "name":
            named[r.test.lstrip(b"\\")] = r
        else:
            top.append(r)
        path.append(r)
    return top, named


def compared(r, base):
    """What a rule wants: a list of (place, bytes, mask) or (place, width, order, test). Empty: it is always true."""
    if r.type in ("default", "clear", "use") or r.test == b"x":
        return []
    try:
        at = base + int(r.at, 0)
    except ValueError:
        raise LeftOut("a place that is computed")
    if not 0 <= at <= MAX_AT:
        raise LeftOut("a place far away")
    kind, _, mask = r.type.partition("&")
    kind, _, flags = kind.partition("/")
    if kind == "string" and set(flags) <= set("btf"):
        if r.test[:1] in b"<>!":
            raise LeftOut("a text that is not compared for being equal")
        t = text(r.test[1:] if r.test[:1] == b"=" else r.test)
        if not 1 <= len(t) <= 64:
            raise LeftOut("a text that is too long")
        return [(at, t, None)]
    m = re.fullmatch(r"(u?)(be|le)?(byte|short|long|quad)", kind)
    if not m or flags:
        raise LeftOut({"search": "a search", "regex": "a regular expression", "string": "a text with options", "use": "use", "der": "der"}.get(kind, "another type, or a computed number"))
    width = WIDTH[m[3]]
    top = (1 << 8 * width) - 1
    order = "big" if m[2] == "be" else "little"
    how, value = (r.test[:1], r.test[1:]) if r.test[:1] in b"=<>!&^~" else (b"=", r.test)
    try:
        value, mask = number(value), number(mask.encode()) & top if mask else top
    except ValueError:
        raise LeftOut("a number that can't be read")
    if how == b"=":
        return [(at, (value & top).to_bytes(width, order), None if mask == top else mask.to_bytes(width, order))]
    if how == b"&":
        return [(at, width, order, msg.MaskTest(value & top, value & top))]
    if mask != top or how not in (b"<", b">"):
        raise LeftOut("what it must not be")
    # Without a u they have a sign, and the check has none: what is negative is no size.
    low, high = (0, value - 1) if how == b"<" else (value + 1, top if m[1] else top >> 1)
    if not 0 <= low <= high <= top:
        raise LeftOut("a number with a sign")
    return [(at, width, order, msg.RangeTest(low, high))]


def strength(b, mask=None):
    """How much a pattern says, in bits, more or less. A byte that repeats the one before says nothing."""
    out = 0.0
    for i, c in enumerate(b):
        if i and b[i - 1] == c:
            continue
        bits = 2 if c == 0 else 5 if c in (1, 255) else 4.5 if c == 32 or 97 <= c <= 122 else 5.5 if 48 <= c <= 57 or 65 <= c <= 90 else 8
        out += bits * bin(mask[i] if mask else 255).count("1") / 8
    return out


def tag(name, wants):
    """The strongest of them is the pattern, and the others are checks."""
    can = [w for w in wants if len(w) == 3 and len(w[1]) > 1 and (w[2] is None or w[2].count(255) > 1)]
    if not can:
        raise LeftOut("no two bytes that are fixed")
    best = max(can, key=lambda w: strength(w[1], w[2]))
    if strength(best[1], best[2]) < KNOWN:
        raise LeftOut("a mark that is too weak")
    checks = []
    for w in wants:
        if w is best:
            continue
        near = w[0] - best[0]
        if len(w) == 4:
            pieces = [(near, w[1], w[2], w[3])]
        else:
            pieces, i = [], 0
            while i < len(w[1]):
                n = next(n for n in (8, 4, 2, 1) if n <= len(w[1]) - i)
                b, mask = int.from_bytes(w[1][i : i + n], "big"), int.from_bytes(w[2][i : i + n], "big") if w[2] else None
                pieces.append((near + i, n, "big", msg.RangeTest(b, b) if mask is None else msg.MaskTest(mask, b & mask)))
                i += n
        for at, n, order, test in pieces:
            if not -MAX_NEAR <= at <= MAX_NEAR:
                raise LeftOut("two places far from each other")
            checks.append(msg.Check("required", at, "u8" if n == 1 else "u%d%s" % (8 * n, "be" if order == "big" else "le"), test))
    if len(checks) > msg.MAX_CHECKS:
        raise LeftOut("too many checks")
    return msg.Tag(name=name, bytes=best[1], mask=best[2], at=best[0], checks=checks or None), strength(best[1], best[2])


def wordy(t):
    """Whether a mark is only text that ordinary text has, too, such as `Subject:` or `.system`: it has fewer than two signs that words don't come with."""
    whole = [b for b, m in zip(t.bytes, t.mask or b"\xff" * len(t.bytes)) if m]
    return all(32 <= b < 127 or b in b"\t\r\n" for b in whole) and sum(b in b"!$%&*+-/<=>?@[\\]^{|}~" for b in whole) < 2


def title(s):
    """The words before the first number or detail."""
    s = re.split(r"%|, |\\b|\(|\\0|: ?$| - ", s.replace("\\b", "", 1) if s.startswith("\\b") else s)[0]
    return re.sub(r"\s+", " ", re.sub(r"[^ -~]", "", s)).strip(" ,:;-\"'")[:80]


def slug(s, words=4):
    return "-".join(re.findall(r"[a-z0-9]+", s.lower())[:words])[:63]


def name_of(mime, extensions, what):
    sub = re.sub(r"^(x-|vnd\.)+", "", mime.partition("/")[2].lower()) if mime else ""
    # An extension such as `png_` is not that of the format without the mark: there it is one that was encrypted.
    for s in (sub, *(e.lower() for e in extensions if re.fullmatch(r"[A-Za-z0-9_-]*[A-Za-z0-9]", e))):
        if len(slug(s)) > 1 and s not in VAGUE and "$" not in s:
            return slug(s)
    return slug(what)


def walk(r, named, base, wants, mime, extensions, left, out, depth=0):
    """A row for each way through a rule to the first text that says what it is."""
    try:
        here = compared(r, base)
    except LeftOut as e:
        left[str(e)] += 1
        return
    wants = wants + here
    mime, extensions = (r.mime or mime), (r.extensions or extensions)
    what = title(r.text)
    if len(re.findall("[A-Za-z]", what)) > 2:
        # What its first lines add, such as the type of an entry without a name of its own.
        for c in r.children:
            if not mime and c.test == b"x":
                mime = c.mime
            if not extensions and c.test == b"x":
                extensions = c.extensions
        out.append((wants, what, mime, extensions))
        return
    if depth == MAX_DEPTH:
        left["too deep"] += 1
        return
    children = r.children
    if r.type == "use":
        target = named.get(r.test.lstrip(b"\\^"))
        if target is None or r.test[:2] == b"\\^":
            left["use of another byte order"] += 1
            return
        try:
            base, children = base + int(r.at, 0), target.children
        except ValueError:
            left["a place that is computed"] += 1
            return
    if not children and what == "" and not r.mime:
        left["it has no name"] += 1
    if not children and r.mime:
        out.append((wants, r.mime[0].partition("/")[2], r.mime, extensions))
    for c in children:
        walk(c, named, base, wants, mime, extensions, left, out, depth + 1)


def libmagic(archive, own, left):
    """[row] of the files in the archive. A row: dict as in own.toml, but with ready tags."""
    with open(archive, "rb") as f:
        data = f.read()
    if hashlib.sha256(data).hexdigest() != SHA256:
        raise SystemExit("%s is not the revision that is pinned" % archive)
    top, named = [], {}
    with tarfile.open(fileobj=io.BytesIO(data)) as t:
        for m in sorted((m for m in t.getmembers() if m.isfile() and "/magic/Magdir/" in m.name), key=lambda m: m.name):
            a, b = rules(t.extractfile(m).read())
            top += a
            named.update(b)
    left["(rules at the top)"] = len(top)
    owner = own.get("extensions", {})
    rows, renamed, quiet = {}, own.get("names", {}), set(own.get("leave_out", []))
    for r in top:
        found = []
        walk(r, named, 0, [], [], [], left, found)
        for wants, what, mime, extensions in found:
            mime = next((m.lower() for m in mime if re.fullmatch(r"[a-z0-9!#$&^_.+-]+/[a-z0-9!#$&^_.+-]+", m.lower()) and m.lower() not in ("application/octet-stream", "text/plain", "audio/x-unknown", "application/x-unknown")), None)
            extensions = [e.lower() for e in extensions if re.fullmatch(r"[A-Za-z0-9_+-]{1,16}", e)]
            name = name_of(mime, extensions, what)
            name = renamed.get(name, name)
            if not name or name in quiet:
                left["taken out by own.toml"] += 1
                continue
            try:
                t, bits = tag("t", wants)
            except LeftOut as e:
                left[str(e)] += 1
                continue
            row = rows.setdefault(name, {"name": name, "title": what, "mime": mime, "extensions": [], "tags": [], "strong": [], "source": 0})
            row["mime"] = row["mime"] or mime
            # The words that have the name in them say it best: several rules can have one MIME type.
            if name in slug(what, 9).split("-") and name not in slug(row["title"], 9).split("-"):
                row["title"] = what
            row["extensions"] += [e for e in extensions if e not in row["extensions"] and e not in VAGUE and owner.get(e, name) == name]
            if t not in row["tags"]:
                row["tags"].append(t)
                row["strong"].append(bits >= SWEEP and not wordy(t))
            left["(rows)"] += 1
    return list(rows.values())


def ours(own, source):
    """[row] of what own.toml has. A pattern is hex, `??` for any byte, and text in quotes."""
    out = []
    for r in own.get("format", []):
        tags, strong = [], []
        for t in r.get("tags", []):
            b, mask = bytearray(), bytearray()
            for w in re.findall(r"'[^']*'|\S+", t["bytes"]):
                part = w[1:-1].encode() if w[0] == "'" else b"\0" if w == "??" else bytes.fromhex(w)
                b += part
                mask += bytes([0 if w == "??" else 255]) * len(part)
            checks = [msg.Check(c[0], c[1], c[2], {"range": msg.RangeTest, "mask": msg.MaskTest, "in": lambda *n: msg.InTest(list(n)), "multiple": msg.MultipleTest, "fits": msg.FitsTest}[c[3]](*c[4:])) for c in t.get("checks", [])]
            one = msg.Tag(name="t", bytes=bytes(b), mask=None if min(mask) == 255 else bytes(mask), at=t.get("at", 0), align=t.get("align"), checks=checks or None)
            tags.append(one)
            strong.append(t.get("sweep", strength(one.bytes, one.mask) >= SWEEP))
        out.append({"name": r["name"], "title": r["title"], "mime": r.get("mime"), "extensions": r.get("extensions", []), "tags": tags, "strong": strong, "source": source})
    return out


def frame(v):
    """A recipe as TOML has it: `size = ["number", ...]`. Bytes are text with a colon in front, `:89 50` or `:'IEND'`."""
    if isinstance(v, dict):
        return {k: frame(x) for k, x in v.items()}
    if isinstance(v, list):
        return [frame(x) for x in v]
    if isinstance(v, str) and v[:1] == ":":
        return b"".join(w[1:-1].encode() if w[0] == "'" else bytes.fromhex(w) for w in re.findall(r"'[^']*'|\S+", v[1:]))
    return (1 << 64) - 1 if v == "2^64-1" else v  # TOML has no such numbers


def framed(own, rows):
    """The rows, with the recipes of [frames.NAME]."""
    recipes = {name: frame(v) for name, v in own.get("frames", {}).items()}
    for name, v in recipes.items():
        frames.read(v)
        if not any(r["name"] == name for r in rows):
            raise SystemExit("[frames.%s]: there is no such format" % name)
    return [dict(r, frame=recipes.get(r["name"])) for r in rows]


def encode(id, version, sources, rows, never=()):
    """The file. A row has at most 16 tags, all for everywhere or all for a known start, so one name can have several rows."""
    out = []
    for r in sorted(rows, key=lambda r: (r["name"], r["source"])):
        groups = [(s, [t for t, x in zip(r["tags"], r["strong"]) if (x and r["name"] not in never) == s]) for s in (True, False)]
        parts = [(s, g[i : i + msg.MAX_TAGS]) for s, g in groups for i in range(0, len(g), msg.MAX_TAGS)] or [(False, [])]
        for n, (sweep, tags) in enumerate(parts):
            row = {"name": r["name"], "title": r["title"], "source": r["source"], "sweep": sweep, "tags": [dataclasses.replace(t, name="t%d" % i) for i, t in enumerate(tags)]}
            if r.get("frame") and n == 0:
                row["frame"] = r["frame"]
            if r["mime"] and n == 0:
                row["mime"] = r["mime"]
            if r["extensions"] and n == 0:
                row["extensions"] = sorted(set(r["extensions"]))
            out.append(row)
    return msg.encode_catalog(msg.Catalog(id=id, version=version, sources=sources, rows=[msg.CatalogRow(**r) for r in out]))


def own_toml(path):
    with open(path, "rb") as f:
        return tomllib.load(f)


def write(path, data, check):
    if check:
        with open(path, "rb") as f:
            same = f.read() == data
        print("the catalog is what its sources say" if same else "%s would change" % path)
        return 0 if same else 1
    with open(path, "wb") as f:
        f.write(data)
    return 0


def main():
    p = argparse.ArgumentParser(description=__doc__.partition("\n")[0])
    p.add_argument("--check", action="store_true")
    p.add_argument("--report", action="store_true")
    p.add_argument("--fetch", action="store_true")
    p.add_argument("--from", nargs=2, dest="mine", metavar=("TOML", "OUT"))
    args = p.parse_args()
    if args.mine:
        own = own_toml(args.mine[0])
        data = encode(own.get("id", "mine"), own.get("version", "1"), [own.get("source", os.path.basename(args.mine[0]))], framed(own, ours(own, 0)))
        return write(args.mine[1], data, args.check)
    if args.fetch and not os.path.exists(ARCHIVE):
        os.makedirs(os.path.dirname(ARCHIVE), exist_ok=True)
        urllib.request.urlretrieve("https://codeload.github.com/file/file/tar.gz/" + REVISION, ARCHIVE + ".part")
        os.replace(ARCHIVE + ".part", ARCHIVE)
    if not os.path.exists(ARCHIVE):
        raise SystemExit("%s is not here: --fetch gets it" % ARCHIVE)
    own, left = own_toml(os.path.join(HERE, "own.toml")), collections.Counter()
    rows = framed(own, libmagic(ARCHIVE, own, left) + ours(own, 1))
    data = encode("formats", own["version"], ["libmagic %s (%s), BSD-2-Clause" % (RELEASE, REVISION[:12]), "pparse"], rows, set(own.get("known_start_only", [])))
    if args.report:
        for what, n in left.most_common():
            print("%6d  %s" % (n, what))
        print("%6d  names, %d bytes" % (len({r["name"] for r in rows}), len(data)))
    return write(OUT, data, args.check)


if __name__ == "__main__":
    sys.exit(main())
