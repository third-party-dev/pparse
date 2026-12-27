# A store that never forgets

In 1494, a Franciscan friar named Luca Pacioli printed a large book on mathematics in Venice. One part of it explained how merchants kept their accounts. It's still, more or less, how everybody does.

One of its short chapters is about mistakes. Suppose you've written an entry in the wrong place. You don't scratch it out. You write the same amount on the other side to cancel it, mark both entries, and then make the right one. Anyone who reads the book later sees the mistake, the correction and the
result. Pacioli was easy on the clerk: whoever does nothing makes no mistakes, he wrote, and whoever makes no mistakes learns nothing.

> **The question.** A large model gives millions of small facts. They have to fit in memory, they have to be found again quickly, and some of them will turn out to be contradicted by the file itself. How do you keep a book like that?

## A tree, and what it's made of

Here's a tree that any programmer has built before:

```python
class Node:
    def __init__(self, kind, value, parent):
        self.kind = kind
        self.value = value
        self.parent = parent
        self.children = []
```

It's clear and it works. Let's fill it from a file and see. A small BERT has 100 tensors, and pparse finds this many facts in it:

```python
# facts.py
"""Counts the nodes of a saved parse, and their different values."""
import collections
import json
import sys

nodes = [row[1] for row in json.load(sys.stdin) if row[0] == "node"]
values = [json.dumps(node[8]) for node in nodes]
print(len(nodes), "nodes")
print(len(set(values)), "different values")
for value, times in collections.Counter(values).most_common(5):
    print("%6d times %s" % (times, value))
```

```console
$ pparse parse bert.safetensors --dump json | python3 facts.py
1249 nodes
320 different values
   302 times null
   112 times 32
   100 times "dtype"
   100 times "shape"
   100 times "data_offsets"
```

1,249 facts for a file of half a megabyte. Now think of a model with a hundred thousand tensors, or a JSON file with a vocabulary. Each node of ours is an object with a dictionary, a list and pointers, scattered over the memory. In Python that's hundreds of bytes for a fact as small as "2".

But look at the second line. Of 1,249 values, only 320 are different. The word `dtype` is there a hundred times, once for each tensor. So is `shape`. Most tensors have the same number type. Files repeat themselves, and a store that notices can save most of the space.

## Columns

pparse doesn't store nodes as objects. It stores one long list for each *property*: all the kinds, all the parents, all the places, all the values.

<figure>

![A small tree on the left, the same nodes as columns in the middle, the distinct values on the right](../../diagrams/pparse-store.svg)

<figcaption>A node is a position in all the lists at once.</figcaption>
</figure>

A node's number is its position. To find the parent of node 15, look at entry 15 in the list of parents. There's no search and no pointer to follow.

There's a second reason, and it has to do with how memory works. A processor fetches it in pieces of 64 bytes or so. If you walk up a tree of objects, each step brings in a piece full of things you don't want, only for one number. If all the parents are next to each other, one piece has eight of them.

> **Aside.** This arrangement is known as a *struct of arrays*. Computer games made it popular, since they have to move ten thousand things sixty times a second. Databases built for analysis do the same and call it columnar.

## Each value once

The values are in a store within the store, the **arena**. It's a single long row of bytes. A new value is written at the end, and the node keeps its number.

Before that, the arena checks if the value is there already. It computes a **hash**, a short number that's made from all the bytes, and looks up which values have the same one. That's quick, but different values can share a hash. So what does the code do with a match?

```rust
if (t >> 32) as u32 == h && self.encoded(id) == enc {
    return Ok(id);
}
```

Here `h` is the hash, and `enc` are the bytes of the new value. When the hashes are equal, it compares the bytes themselves. This one comparison is worth more than its size. The hash here is a fast and simple one, and somebody who wants to can make two values that share it. If the store trusted the hash, a file could be made in which one tensor's name silently turns into another's. With the comparison, the worst that a clever
file can do is to be slow.

And once each value is there only once, comparing two of them means comparing two numbers.

*What breaks the idea?* Things that change. The arena keeps everything forever. That's fine for facts, which don't change. But a parser's notes do, on every step, and each version would stay. For a parser with large notes, the arena would grow and grow with nothing in it that anybody needs. So notes above 1,024
bytes are kept outside and replaced in place. It's an exception, and exceptions in a simple design are worth a comment. This one has it.

## Contradictions

Now to Pacioli's problem. Here's a JSON file with the same key twice:

```console
$ cat duplicates.json; echo
{"x":1,"x":2}
$ pparse parse duplicates.json
node @1:0+13
  object @1:0+13
    member @1:1+5 = "x"
      int @1:5+1 = 1
    member @1:7+5 = "x"
      int @1:11+1 = 2
```

Is `x` 1 or 2? JSON's standard doesn't really say. Most libraries keep the last one and don't mention the other. If somebody hid something in the first, you'd never know.

pparse keeps both. That a later entry replaces an earlier one is a fact too, and it's written down as one. In a saved parse you can see it:

```console
$ pparse parse duplicates.json --dump json | python3 -c 'import json, sys; [print(r) for r in json.load(sys.stdin) if r[0] == "overlay"]'
['overlay', ['supersedes', [3, 0], [5, 0], None, 1, None, 0]]
```

That's an **overlay**: node 5 takes the place of node 3. Whoever asks for the value of `x` gets 2, because the lookup follows the overlay. Whoever asks what's in the file sees both.

The same mechanism takes care of other cases of "not what it looks like at first". Some formats can blank out a part or patch another. In each case, the old fact stays and a new one is put on top. Nothing that was in the file gets lost only because the file changed its mind.

> **Rule.** Record what you found, and record separately what it means. If you only keep the meaning, no one can check it.

## References that go stale

There's one way in which something does disappear. You can unload a part of the tree to save memory, and load it again later. Then position 4,711 may belong to a different node from before. If somebody still has the old number, they'd get a perfectly good answer about the wrong thing.

So a reference isn't only a position. It's a position and a **generation**, a counter that goes up whenever the position is given to somebody new. If the two don't match, the store says `stale` and gives nothing. You may know the idea from hotel key cards: the number on the door stays, but last week's card doesn't open it.

## Who may write

Only the driver. Plugins send operations, the driver checks them, and the store carries them out. The store itself checks nothing about *who* is asking, and its first comment says so. It guarantees structure: every node has a parent that exists, every value can be read back, and no reference silently means something else.

Being able to say in one sentence what a part does *not* do is a sign of a good cut.

## Where it is in the code

| What | Where, in `pparse-core/src/` |
| --- | --- |
| the columns | the struct `Store` in `store.rs`, fields that start with `n_` |
| the arena | `values.rs`, about a hundred lines, a good place to start reading |
| overlays, errors, sources | `store.rs`, each a table of its own |
| looking things up through overlays | `driver/deref.rs` |
| writing it all to a file | `dump.rs` |

## Summary

The store keeps one list for each property, so a node is a position and nothing has to be searched. Each different value exists once, and a hash is never trusted without comparing the bytes. When a file contradicts itself, both facts stay, with a third one that says which counts. A reference carries a generation, so it can go stale but can't lie.

## Try it

1. Run `facts.py` on `mobilenet.tflite` and on `nested.json`. In which file does sharing values help the most?
2. Two values have the same hash but different bytes. What does the arena store? *(Both, under the same hash, in a list of candidates.)*
3. Think of a program you've written that overwrites something. What could you no longer explain afterwards?
