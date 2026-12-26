# MessagePack

When you send a telegram, you pay by the word. People who sent many had books of codes, in which a single word stood for "arrived safely, letter follows". Nothing was lost, provided that both sides had the same book.

MessagePack is JSON by telegram. Sadayuki Furuhashi began it in 2008, and it does something very simple: it takes the same values, with the same meaning, and writes them so that each takes as little room as possible.

> **The question.** How small can you make a value, and still be able to say what it is?

## A whole file, all 31 bytes

This is `{"name": "toy", "layers": 5, "w": [1.0, 2.0]}`, which has 45 characters as JSON:

```console
$ xxd -g1 toy.msgpack
00000000: 83 a4 6e 61 6d 65 a3 74 6f 79 a6 6c 61 79 65 72  ..name.toy.layer
00000010: 73 05 a1 77 92 ca 3f 80 00 00 ca 40 00 00 00     s..w..?....@...
```

<!-- $ xxd -g1 toy.msgpack -->
```hexdump 0-0=map 1-9=pair 10-17=pair 18-30=pair
00000000: 83 a4 6e 61 6d 65 a3 74 6f 79 a6 6c 61 79 65 72  ..name.toy.layer
00000010: 73 05 a1 77 92 ca 3f 80 00 00 ca 40 00 00 00     s..w..?....@...
```

Take the first byte, `83`. It says *two* things: "a map", and "with three pairs". Then comes `a4`: "a text, of 4 letters", and there it is, `name`. Then `a3` and `toy`.

After `a6` and `layers` comes the byte `05`. It's the number 5. There's no marker, no length, nothing. The byte *is* the number.

That's the whole art of it. The first byte of every value is divided like a town into districts:

| First byte | Means |
| --- | --- |
| `00` to `7f` | the number itself, 0 to 127 |
| `80` to `8f` | a map with up to 15 pairs |
| `90` to `9f` | a list with up to 15 items |
| `a0` to `bf` | a text with up to 31 bytes |
| `c0` to `df` | everything else: a marker, then a length or a value |
| `e0` to `ff` | the number itself, -32 to -1 |

The small and common things get by without any extra byte. Only the rare and large ones need a longer form. If that sounds familiar, it's Huffman's idea, done by hand.

`ca` is a float, and the four bytes after it are the number. Look closely: `3f 80 00 00`. That's 1.0 with the *large end first*. MessagePack does it like the network, and unlike every model format so far.

## Skipping

*Can you jump to the weights?* Not directly, for there's no table of contents. But every value begins with its kind and its size. So you can step over a list of a gigabyte once you've seen its first five bytes. To find something, you hop from name to name.

That's why formats that use MessagePack for weights put them in as one block of bytes, and not as a list of numbers. A list with a million floats would have a million `ca`.

## Flax

**Flax** is a library for neural networks in JAX, and that's how it stored its weights for years. You'll find such files on Hugging Face as `flax_model.msgpack`.

```console
$ xxd -g1 -l 64 state.msgpack
00000000: 85 a6 70 61 72 61 6d 73 83 a5 64 65 6e 73 65 82  ..params..dense.
00000010: a6 6b 65 72 6e 65 6c c7 26 01 93 92 02 03 a7 66  .kernel.&......f
00000020: 6c 6f 61 74 33 32 c4 18 00 00 00 00 00 00 80 3f  loat32.........?
00000030: 00 00 00 40 00 00 40 40 00 00 80 40 00 00 a0 40  ...@..@@...@...@
```

`85` is a map of five. `params` is a map again, within it `dense`, and in that `kernel`. So far it's MessagePack as we know it.

Then comes `c7 26 01`. `c7` is a value of a kind that MessagePack doesn't know: an **extension**. The program that writes it can choose a number for its own kind. Here 38 bytes follow (`26`), of kind 1. For Flax, 1 is an array.

And what's in the 38 bytes? MessagePack again: a list of three (`93`) with the shape `92 02 03`, that's (2, 3), the text `float32`, and a block of 24 bytes (`c4 18`) with the numbers. These are stored with the small end first, as NumPy has them.

So within one file, the lengths have the large end first, and the weights the small end. It's a reader's delight.

<figure>

![A MessagePack value: a type byte, often a length, then the contents](../../diagrams/pparse/formats/msgpack.svg)

<figcaption>MessagePack: small things fit into the first byte.</figcaption>
</figure>

<figure>

![A Flax checkpoint: maps in maps, with arrays as extensions](../../diagrams/pparse/formats/flax.svg)

<figcaption>Flax: the names of the weights are a path through the maps.</figcaption>
</figure>

Arrays that are larger than about 1 GB are cut into pieces, and stored as a map with the piece's numbers as names. There's a trace of this in the names: `__msgpack_chunked_array__`.

## No signature

How do you recognize a MessagePack file? You don't, at first sight. Nearly any byte may be the first one. The only one that never occurs is `c1`, which the specification calls "never used".

So you try it. Read it as MessagePack, and see whether it comes out *exactly* at the end of the file, with texts that are texts. For a long file, that doesn't happen by chance.

> **Rule.** Without a signature, the best evidence is a file that adds up: every length leads to a sensible next value, and the last one ends where the file does.

## Summary

You can make a value so small that kind and size share one byte with it, and sometimes that byte is all there is. MessagePack does that for the values of JSON, and leaves room for kinds of one's own. Flax uses one of these for arrays. There's no table of contents, but you can skip what you don't need.

It isn't the only one that had this idea. The next chapter has the siblings.

## Try it

1. What does `93 01 02 a1 78` say? *(The list `[1, 2, "x"]`.)*
2. How many bytes does the number 128 take? *(Two: `cc 80`. The marker says "a whole number of 8 bits, without a sign".)*

## Reference

| Marker | Value | Followed by |
| --- | --- | --- |
| `c0`, `c2`, `c3` | nothing, false, true | – |
| `c4`, `c5`, `c6` | bytes | length (1, 2, 4), bytes |
| `c7`, `c8`, `c9` | extension | length (1, 2, 4), kind (1), bytes |
| `ca`, `cb` | float of 32 or 64 bits | value |
| `cc` to `cf` | whole number without sign | 1, 2, 4 or 8 bytes |
| `d0` to `d3` | whole number with sign | 1, 2, 4 or 8 bytes |
| `d4` to `d8` | extension of 1, 2, 4, 8 or 16 bytes | kind (1), bytes |
| `d9`, `da`, `db` | text | length (1, 2, 4), bytes |
| `dc`, `dd` | list | count (2, 4), items |
| `de`, `df` | map | count (2, 4), pairs |

All numbers have the large end first. In Flax, extension 1 is an array, 2 a complex number, and 3 a single NumPy value. This follows the MessagePack specification, read in December 2026.
