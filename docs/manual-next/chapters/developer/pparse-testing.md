# Two of everything

In the 1760s, a sailor who wanted to know how far east or west he was could work it out from the position of the Moon. It took hours of arithmetic. Nevil Maskelyne, the Astronomer Royal, had most of it done in advance and printed in a book, the *Nautical Almanac*. One wrong digit in there could put a ship on the rocks.

The digits came from people who worked at home, all over England, with pen and paper. For each month, two of them computed the same tables, without knowing each other's results. A third, the comparer, got both by mail and laid them side by side. Where the two differed, somebody had made a mistake, and it was looked for. The comparer didn't have to know the right number. They only had to see that there were two.

> **The question.** pparse reads formats that nobody has fully documented, from files that may be damaged. Often there's no answer book to check against. How do you test a program if you don't know what's right?

## Same file, different road

You don't always need to know the right answer. It's often enough to know that two answers have to be equal. A result in pparse mustn't depend on how it was reached. So get there by several roads, and compare:

<figure>

![Eight ways to parse a file, all leading to the same result](../../diagrams/pparse-agree.svg)

<figcaption>Every road is chosen to break a different hidden assumption.</figcaption>
</figure>

You can do this yourself, with any file. Each line here is a different road, and the number is a checksum of the whole result:

```console
$ cat roads.sh
road() { printf '%-22s ' "$1"; shift; "$@" | sha256sum | cut -c1-16; }

road 'as it comes'          pparse parse "$1"
road 'a token at a time'    pparse parse "$1" --budget 1
road 'a new plugin a step'  pparse parse "$1" --fresh-contexts
road 'both of these'        pparse parse "$1" --budget 1 --fresh-contexts
road 'Python host'          python3 -m thirdparty.pparse parse "$1"
export PPARSE_PLUGINS="$WASM:${PPARSE_PLUGINS##*:}"
road 'WebAssembly'          pparse parse "$1"
$ sh roads.sh model.safetensors
as it comes            c586b64c2be1add5
a token at a time      c586b64c2be1add5
a new plugin a step    c586b64c2be1add5
both of these          c586b64c2be1add5
Python host            c586b64c2be1add5
WebAssembly            c586b64c2be1add5
$ sh roads.sh tiny.tflite
as it comes            ebf914cbbdc5f323
a token at a time      ebf914cbbdc5f323
a new plugin a step    ebf914cbbdc5f323
both of these          ebf914cbbdc5f323
Python host            ebf914cbbdc5f323
WebAssembly            ebf914cbbdc5f323
```

Think about what each one would reveal:

- **One token at a time.** A parser that forgets something between two steps usually gets away with it, because most files fit into one step. Not here.
- **A new plugin for each step.** If the parser keeps something in a variable instead of in its notes, it's gone now.
- **WebAssembly.** There, a machine word has 32 bits and not 64. Code that puts a file offset into a machine word works on your computer and fails here.
- **Python host.** Two programs that share no code. If both read the specification the same way, it was probably clear. When they differ, the first question isn't "who is wrong?" but "what does the document really say?", and sometimes the answer is that it doesn't say.

In the project's own tests, this is `test_two_host.py`. It takes dozens of pairs of a plugin and a file, sends each down all these roads, and compares not the printed tree but the whole saved store, byte for byte. That works because the saved form has no freedom: the same facts always give the same bytes.

> **Rule.** If the same thing can be written in two ways, comparing is work. Make sure there's only one way, and comparing is free.

## Every place to cut

The second promise was that more bytes only ever add to a result. To test it, cut a file after every single byte:

```python
# cuts.py
"""Cuts a file after every byte, and parses what is left."""
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

data = open(sys.argv[1], "rb").read()


def look(length):
    name = "cut%d.%s" % (length, sys.argv[1].rpartition(".")[2])
    open(name, "wb").write(data[:length])
    r = subprocess.run(["pparse", "parse", name], capture_output=True, text=True)
    lines = r.stdout.splitlines()
    notes = sum(line.lstrip().startswith("!") for line in lines)
    warned = notes > 0 or "[truncated]" in r.stdout
    return len(lines) - notes, warned, r.returncode in (0, 1, 3)  # fine, failed, waiting


with ThreadPoolExecutor(8) as pool:
    results = list(pool.map(look, range(len(data) + 1)))
pairs = zip(results, results[1:])
print(len(results), "lengths from 0 to", len(data))
print(sum(not fine for _, _, fine in results), "crashes")
print(sum(b[0] < a[0] for a, b in pairs), "times fewer nodes than one byte earlier")
print(sum(not warned for _, warned, _ in results), "lengths without a word that something is missing")
```

```console
$ python3 cuts.py model.safetensors
131 lengths from 0 to 130
0 crashes
0 times fewer nodes than one byte earlier
1 lengths without a word that something is missing
$ python3 cuts.py tiny.tflite
1717 lengths from 0 to 1716
0 crashes
0 times fewer nodes than one byte earlier
1 lengths without a word that something is missing
```

For each length, the script checks three things. The one length without a word is the whole file, which is as it should be. pparse didn't crash. The tree isn't smaller than it was one byte earlier. And if something's missing, there's a word about it.

`test_truncation.py` does this for every sample file in the project, with stricter rules: every node of the shorter file has to be in the longer one's tree, at the same place with the same content. It's a dull test and it takes a while. But the interesting mistakes are at the edges, and a file of 1,700 bytes has 1,700 of them.

## Against somebody else

All roads can lead to the same wrong place. If the parser has misunderstood the format, then it does so in one step or in ninety, in Rust and in WebAssembly. This calls for an outsider.

For many formats there's a library from the people who invented it. A test that uses one is called an **oracle** test. It parses a file with both and compares: names, shapes, types, and the bytes of the tensors. You'll recognize these tests by their names, such as `test_safetensors_oracle.py` or `test_json_oracle.py`.

The outsider isn't always right. When NumPy and pparse disagree about a strange file, somebody has to open the file and look. But the disagreement tells you which of ten thousand files to look at, and that's most of the work.

## Damage on purpose

The files so far were whole or cut. Real damage is more creative. A **fuzzer** changes bytes at random, runs the program, and does so again, thousands of times a minute. It doesn't check that the answer is right, since there's no right answer for a scrambled file. It checks that there *is* one: a result or an error, but no crash, no endless loop, and no gigabytes.

In pparse, fuzzing concentrates on code that touches raw bytes first: the decoder for messages, one step of a plugin, and all the codecs. It runs with a build that checks every addition for overflow. The normal build doesn't, because the checks take time. So the fuzzer sees mistakes that would otherwise pass silently.

> **Story. Noise on the line.** In the fall of 1988, Barton Miller was at home, connected to the university's Unix computer by telephone. It was a stormy night, and the rain put noise on the line: stray characters among those that were typed. That was to be expected. That these characters made programs crash was not. Miller turned it into a
> class project: feed random characters to the standard tools of Unix. The paper that came of it, published in 1990, tested almost 90 of them, and more than 24 percent went down. The noise also gave the method its name, *fuzz*.

## When you've changed something

The whole set of tests takes minutes, and few people run something that takes minutes after every small change. So there's a quick way for the plugin you're working on. It builds only this one, for the computer and for WebAssembly, and runs only the tests that have to do with it:

```text
python3 tools/quick.py zip     one plugin, in under a minute
python3 tools/quick.py         every plugin that you've changed
python3 tools/quick.py host    after a change in the host
../../do test-full             everything, before you call it done
```

Two warnings from the project's own notes. The Python tests use the *built* plugins, so an old build gives results that make no sense. And two test runs at the same time overwrite each other's files.

If you add a format, you get most of these tests for free. Put a small sample into `fixtures/`, add one line to `python/tests/cases.py` and one to the truncation test in Rust. From then on, your parser goes down every road and is cut at every byte.

What if your sample is a program, such as a library with a model in it? Then encode it first. A virus scanner may stop at a tiny library that nobody has ever seen, and a double click may run it. `python3 tools/xor_fixtures.py encode FILE --remove` XORs it with a few bytes and puts them into the name: `tiny.dll` becomes `tiny.dll.9cc65684.xor`. The tests still open it as `tiny.dll`. They get it decoded, in a file that is only in memory.

The same goes for what a test makes up. An archive that would unpack to gigabytes, or a pickle that calls `eval`, stays in memory. `tools/harmless.py` checks the files that would be committed, and is one of the tests.

## What tests like these can't do

Two computers in the *Almanac* could both misread the same instruction. The comparer would see two equal numbers and be content. All tests of the kind "these must be equal" share that weakness, and more roads don't cure it. Only something from outside does: the format's own library, a file whose content you know because you made it, or a
person with a hex dump and patience.

## Summary

Results are compared with each other when there's no answer book. The same file goes down many roads, with small steps, fresh plugins, WebAssembly and a second host, and the saved results have to be equal to the byte. Every sample is cut at every byte. Where a library by the format's inventors exists, it's asked for its opinion. And a fuzzer makes sure that nonsense gives an error and never a crash.

## Try it

1. Add a road to `roads.sh`: `--order depth`. Why should the order in which parts are loaded make no difference?
2. In which of the tests would you notice that a parser counts the lines of a file from 1 where the format counts from 0? *(Only in one with an outsider. All the roads agree on the wrong number.)*
3. Take a file from your own work and send it through `roads.sh` and `cuts.py`. If something differs, you've found a bug, and you have the smallest possible report for it.
