"""Generate catalog.json: catalogs of formats without a parser, good and bad (hunting.md, "The catalog"). Standard library only; the output is deterministic."""
import json
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "tools"))
from validate import diagnostic  # noqa: E402

files = []
TAG = '{"name": "magic", "at": 0, "bytes": h\'89504e47\'}'


def row(name='"png"', title='"PNG image data"', tags=TAG, sweep="true", source="0", more=""):
    return '{"name": %s, "tags": [%s], "sweep": %s, "title": %s, "source": %s%s}' % (name, tags, sweep, title, source, more)


def file(name, rows, reason=None, cddl=None, id="formats", sources='"x"', version='"1"'):
    """``cddl``: "reject" if the schema alone finds what is wrong."""
    item = '{"id": "%s", "rows": [%s], "sources": [%s], "version": %s}' % (id, rows, sources, version)
    files.append(dict(name=name, diagnostic=item, hex=diagnostic(item).hex(), valid=reason is None, reason=reason, cddl=cddl))


file("empty", "")
file("one", row())
file("all-fields", row(more=', "mime": "image/png", "extensions": ["png", "apng"]'))
file("no-tags", row(name='"iso"', tags="", sweep="false", more=', "extensions": ["iso"]'))
file("a-name-twice", row() + ", " + row(tags='{"name": "magic", "at": 512, "mask": h\'ffff00ff\', "bytes": h\'89500047\'}'))
file("a-check", row(tags='{"name": "magic", "at": 4, "bytes": h\'66747970\', "checks": [["required", -4, "u32be", ["range", 8, 256]]]}'))
file("names", ", ".join(row(name='"%s"' % n) for n in ("7z", "x.y", "a_b", "c++", "a-b", "9" * 63)))
file("title-80", row(title='"%s"' % ("t" * 80)))
file("source-1", row(source="1"), sources='"x", "y"')
file("no-source", row(), "a source is given", "reject", sources="")
file("source-that-is-not-there", row(source="1"), "a row has a source that is not there")
file("id", row(), "an id is that of a plugin", "reject", id="My-Formats")
file("name-capital", row(name='"PNG"'), "a name has small letters", "reject")
file("name-dot-first", row(name='".png"'), "a name begins with a letter or digit", "reject")
file("name-empty", row(name='""'), "a name is not empty", "reject")
file("name-64", row(name='"%s"' % ("a" * 64)), "a name has 63 bytes at most", "reject")
file("name-with-a-line", row(name='"png\\n"'), "a name has no line in it")
file("title-81", row(title='"%s"' % ("t" * 81)), "a title has 80 bytes at most", "reject")
file("title-empty", row(title='""'), "a title is not empty", "reject")
file("title-that-moves", row(title='"a\\u001b[2J"'), "a title is printable ASCII")
file("title-not-ascii", row(title='"caf\\u00e9"'), "a title is printable ASCII")
file("no-place", row(tags='{"name": "magic", "at": null, "bytes": h\'89504e47\'}'), "a tag of a catalog has a place")
file("a-shape", row(tags='{"name": "fb", "shape": "flatbuffer"}'), "a tag of a catalog has bytes")
file("two-tags-of-a-name", row(tags=TAG + ", " + TAG), "the names of tags are unique")
file("no-extensions", row(more=', "extensions": []'), "a list of extensions is not empty", "reject")
file("mime", row(more=', "mime": "png"'), "a MIME type has two parts")
file("more", row(more=', "url": "x"'), "a field is unknown", "reject")
file("sweep-number", row(sweep="1"), "sweep is a bool", "reject")

# What a frame has to be. What it says about bytes is in frames.json.
def frame(name, size, reason=None, cddl=None, sums=""):
    file("frame-" + name, row(more=', "frame": {"size": %s%s}' % (size, sums)), reason, cddl)


def deep(n):
    return "[\"add\", 1, " * n + "1" + "]" * n


CHUNKS = '"at": 8, "add": 12, "align": 1, "length": [0, "u32be"]'
SUM = '"kind": "crc32", "from": 0, "length": 4, "at": [4, "u32le"]'
frame("number", '["number", ["swap", ["align", ["shl", ["sub", ["mul", ["field", 4, "u16le"], 2], 1], 3], 4], 0, 9]]')
frame("chunks", '["chunks", {%s, "sum": ["crc32c", 4, "u32be"], "last": [4, h\'49454e44\'], "long": [1, 8, "u64be"], "mark": h\'ffd9\', "only": [0, [h\'01\', h\'02\']]}]' % CHUNKS)
frame("bytes", '["chunks", {"at": 0, "add": 27, "align": 1, "count": 3, "length": ["bytes", 26, 27]}]')
frame("table", '["table", {"at": 12, "each": 16, "align": 4, "count": ["field", 4, "u8"], "length": [12, "u32be"], "offset": [8, "u32be"]}]')
frame("mark-and-sums", '["mark", h\'2525\', 1, "last"]', sums=', "sums": [{%s}, {%s, "zero": [0, 4]}]' % (SUM, SUM))
frame("depth-6", '["number", %s]' % deep(6))
frame("depth-7", '["number", %s]' % deep(7), "a num is at most 6 deep")
frame("operation", '["number", ["div", 4, 2]]', "an operation is known", "reject")
frame("type", '["number", ["field", 4, "u24le"]]', "a type is known", "reject")
frame("negative", '["number", -1]', "a num is not negative", "reject")
frame("field-with-more", '["number", ["field", 4, "u8", 1]]', "a field has a place and a type", "reject")
frame("size", '["file"]', "a size is known", "reject")
frame("align-0", '["chunks", {"at": 0, "add": 1, "align": 0, "length": [0, "u8"]}]', "nothing is aligned to 0", "reject")
frame("mark-without-last", '["chunks", {%s, "mark": h\'ffd9\'}]' % CHUNKS, "a mark is behind a last chunk")
frame("last-and-count", '["chunks", {%s, "last": [4, h\'49\'], "count": 2}]' % CHUNKS, "chunks end by one thing")
frame("only-none", '["chunks", {%s, "only": [0, []]}]' % CHUNKS, "there are some that a chunk can be", "reject")
frame("mark-1", '["mark", h\'25\', 0, "last"]', "a mark has 2 bytes at least", "reject")
frame("mark-any", '["mark", h\'2525\', 0, "any"]', "the first or the last", "reject")
frame("table-more", '["table", {"at": 12, "each": 16, "align": 4, "count": 1, "length": [12, "u32be"], "offset": [8, "u32be"], "more": 1}]', "a field is unknown", "reject")
frame("sum-kind", '["number", 4]', "a sum is known", "reject", sums=', "sums": [{"kind": "md5", "from": 0, "length": 4, "at": [4, "u32le"]}]')
frame("no-sums", '["number", 4]', "a list of sums is not empty", "reject", sums=', "sums": []')
frame("sums-9", '["number", 4]', "8 sums at most", "reject", sums=', "sums": [%s]' % ", ".join(["{%s}" % SUM] * 9))

if __name__ == "__main__":
    assert len({f["name"] for f in files}) == len(files)
    text = json.dumps(dict(files=files), indent=1) + "\n"
    out = HERE / "catalog.json"
    if "--check" in sys.argv:
        sys.exit(0 if out.exists() and out.read_text() == text else "catalog.json is not what generate_catalog.py makes")
    out.write_text(text)
    print(len(files), "catalogs")
