# Saving, resuming, exporting

Some people fold down the corner of the page. Others use a train ticket, a receipt, or the flap of the cover, and swear by it. Everyone who reads
books longer than one evening has a way to put them down and find the place again.

What makes a bookmark work is how little it has to hold. It doesn't contain the story so far. That's in your head, and the rest is in the book. All that has to be remembered is a place.

A parse is a bit like reading a very long book, and it can be interrupted for the same reasons. The file is still downloading. It's the end of
the day. Somebody else should go on with it, on another machine. This chapter is about what has to be kept so that nothing is
read twice.

> **The question.** What must be written down so that a parse can go on later? And how do the results get into another program?

## A file that's still arriving

Start with the interruption itself. The file in this script arrives in three portions, as a slow download would. It's the JSON
from the chapter on broken files, except that this time the rest does come:

```python
# watch.py
import os

from thirdparty.pparse.cbor import Span
from thirdparty.pparse.discovery import Discovery
from thirdparty.pparse.driver import Driver
from thirdparty.pparse.scanner import ScanPolicy
from thirdparty.pparse.sources import SourceSet
from thirdparty.pparse.store import Store

found = Discovery()
for folder in os.environ["PPARSE_PLUGINS"].split(":"):
    found.add_directory(folder)
store, sources = Store(), SourceSet()
driver = Driver(store, found.scan().plugin_set()[0], sources, ScanPolicy())

whole = open("report.json", "rb").read()
with open("arriving.json", "wb") as f:
    f.write(whole[:20])

source = sources.add_file(store, "arriving.json", growing=True)
root = driver.add_root("json", None, None, Span(source, 0, len(whole)))
driver.load(root)
for end in (30, len(whole)):
    members = store.children(store.children(root)[0])
    print(driver.run_state(root), [store.node(m).value for m in members])
    with open("arriving.json", "ab") as f:
        f.write(whole[len(open("arriving.json", "rb").read()):end])
    sources.refresh(store, source)
    if end == len(whole):
        sources.seal(store, source)
    driver.source_changed(source)
    driver.resume()
members = store.children(store.children(root)[0])
print(driver.run_state(root), [store.node(m).value for m in members])
```

The first dozen lines set up a host. (`pparse` does the same when it starts, only you don't see it.) What matters is the loop: more bytes are written to the file, the
host is told about them, and `resume` goes on.

```console
$ python3 watch.py
waiting ['name']
waiting ['name', 'layers']
done ['name', 'layers', 'done']
```

Look at the first word on each line. After 20 bytes the parser isn't finished, and it hasn't failed either. It's `waiting`. The name was read and is there to be used. When more bytes came, `layers`
appeared, and after the last portion everything was there and the parse was `done`.

Nobody started over. The word "layers" was even cut in half by the end of the first portion, and it made no difference.

## What a bookmark holds

*What was kept while it waited?* Very little, for the reasons in the last chapter. A plugin's notes travel with each step, so the host has them anyway. It adds them to the tree. Together
these are everything there is:

| Kept | So that |
| --- | --- |
| the nodes, with their places | what's known is known |
| the notes of each plugin that isn't done | it can go on from there |
| what each is waiting for | the host knows when to wake it |
| where every source came from | the bytes can be found, or made again |
| a few checksums and sizes | a different file with the same name is noticed |

One thing isn't on the list: the bytes. The dump of a 200 GB model has places in it, not weights, and it's as small as the tree.

## Out of memory, onto the disk

The tree can be written out as it is, with `--dump`. There are four forms, and they hold the same thing:

| `--dump` | Is | For |
| --- | --- | --- |
| `bin` | CBOR, a compact binary cousin of JSON | keeping it, and other programs |
| `json` | JSON | a quick script |
| `diag` | CBOR written out as readable text | your eyes, when something's odd |
| `xml` | XML | tools that speak it |

Here are the last lines of one, for a small file:

```console
$ pparse parse report.json --dump diag | grep '"int"\|"bool"' | cut -c1-75
["node", [7, 0, 40004([6, 0]), 0, "int", 40002([1, 28, 1]), ["json", "0.2.0
["node", [8, 0, 40004([6, 0]), 1, "int", 40002([1, 31, 1]), ["json", "0.2.0
["node", [9, 0, 40004([6, 0]), 2, "int", 40002([1, 34, 1]), ["json", "0.2.0
["node", [11, 0, 40004([10, 0]), 0, "bool", 40002([1, 46, 4]), ["json", "0.
```

It's not pretty, and it doesn't have to be. Every row has the same fields in the same order.

One property is worth testing for yourself. A dump can be turned into XML, and back:

```console
$ pparse parse report.json --dump bin > a.bin
$ pparse xml a.bin > a.xml
$ pparse xml a.xml > b.bin
$ cmp a.bin b.bin && echo identical
identical
```

Identical means to the last byte. That sounds like a parlor trick until you consider how conversions usually go. A number becomes a rounded number. A key that was
there twice is there once. The order changes. If the way there and back gives the same bytes, nothing was lost on the way, in either direction.

> **Aside.** Why XML, in this day and age? Because of what grew up around it. There are query languages, schemas that check a document against a definition, and
> archives and offices that require it. You can dislike the angle brackets and still like the tools.

XML is wordy, so you can ask for less. `--fidelity index` writes the outline with only the small values. `values` writes all the values that were read. `resume` writes everything, including the plugins' notes. Only
the last can be turned back into a dump.

```console
$ for f in index values resume; do echo "$f $(pparse parse stories260K.gguf --dump xml --fidelity $f | wc -c)"; done
index 237216
values 259659
resume 259707
```

## What works today

A dump contains all that's needed to pick up a parse on another machine, and that's what it was designed for. The `pparse` command can't do that part yet. It writes dumps and converts them. You can load one in Python and
read everything in it. But to continue an interrupted parse, the host has to stay running, like `watch.py` does.

For most purposes you won't miss it. The files that take long to *parse* are rare; the big ones are mostly weights, and those aren't read at all.

> **Rule.** Keep the place, not the pages. A result that says where it found everything can be small, and can be checked against the file later.

## Summary

To go on later, a parse needs its nodes, its plugins' notes, what they're waiting for and where the bytes came from. It doesn't need the bytes. A dump holds just that, in four forms with the same content.
From XML you can come back without losing a bit.

That's the machinery: small steps, sources made from sources, paths, a host, plugins and a bookmark. It was described with whatever file was at hand. In the next part the files themselves
take the stage.

## Try it

1. Change `watch.py` so that the file arrives one byte at a time. Does the last line change?
2. Which of the three fidelities would you keep in an archive for ten years, and why? *(`resume`: it's the only one from which the others can be made.)*
