# Compressed files

In 1951, Robert Fano offered the students of a class at MIT a choice. They could sit the final exam, or they could write a term paper. The topic was to find the best way of giving short codes to common symbols and long ones to rare ones.

David Huffman took the paper, and worked on it for months. In the end it seemed hopeless. The notes were on their way to the trash, and the exam was waiting after all, when suddenly Huffman saw how to do it. Fano hadn't told the class that nobody knew the answer, not even Fano.

You've used Huffman's idea today. It's in every ZIP, every PNG, and every web page that your browser loaded.

> **The question.** How does compression work, well enough to know what to expect of it? And why does it do so little for a model's weights?

## Two ideas

Take this line:

```text
the cat sat on the mat, the cat sat on the hat
```

If you had to write it down on a small piece of paper, you'd soon find the first idea. The second half is almost the same as the first. So: "the cat sat on the mat, ← *go back 24, copy 19* → hat". Instead of repeating something, you say where it was. This is called a **back reference**, and comes from Abraham Lempel and Jacob Ziv, in 1977.

The second idea is Huffman's. Of what is left, some letters come up much more often than others. Normally each takes eight bits. If `t` and `a` take three, and `m` takes six, you've saved something. Morse had the same thought: E is a single dot.

Both together are called **deflate**. It's what Phil Katz put into ZIP, and what most of the world still uses.

## gzip

Unix had a compression program before, called `compress`, but its method was patented. So Jean-loup Gailly and Mark Adler wrote a free one based on deflate, and released it on 31 October 1992. It's called gzip. Here's our line:

```console
$ printf 'the cat sat on the mat, the cat sat on the hat\n' | gzip -n | xxd -g1
00000000: 1f 8b 08 00 00 00 00 00 00 03 2b c9 48 55 48 4e  ..........+.HUHN
00000010: 2c 51 28 06 e2 fc 3c 85 12 20 37 37 b1 44 07 cc  ,Q(...<.. 77.D..
00000020: 40 13 cf 48 2c e1 02 00 b4 5a c6 d2 2f 00 00 00  @..H,....Z../...
```

<!-- $ printf 'the cat sat on the mat, the cat sat on the hat\n' | gzip -n | xxd -g1 -->
```hexdump 0-9=header 10-39=compressed 40-43=checksum 44-47=length
00000000: 1f 8b 08 00 00 00 00 00 00 03 2b c9 48 55 48 4e  ..........+.HUHN
00000010: 2c 51 28 06 e2 fc 3c 85 12 20 37 37 b1 44 07 cc  ,Q(...<.. 77.D..
00000020: 40 13 cf 48 2c e1 02 00 b4 5a c6 d2 2f 00 00 00  @..H,....Z../...
```

The header is ten bytes: the signature `1f 8b`, method 8 (deflate), flags, a time, and the kind of system. At the end is a checksum over the *unpacked* contents, and their length: `2f`, 47.

So 47 bytes became 30, plus 18 for the wrapping. That makes 48. We've compressed our file, and it's one byte longer.

Small files don't gain. That's the first thing to know about compression.

*What's in the 30 bytes?* You can't tell by looking. The codes are of different lengths and don't begin at byte boundaries. In a compressed file there's nothing to read by hand. That's the second thing.

## The family

| Name | First bytes | What it's good at |
| --- | --- | --- |
| gzip | `1f 8b` | being understood everywhere |
| zlib | often `78 9c` or `78 01` | the same deflate with a shorter header, used *inside* other files |
| bzip2 | `BZh` and a digit | smaller than gzip, and slow |
| xz | `fd 37 7a 58 5a 00` | very small, slow to write |
| Zstandard | `28 b5 2f fd` | small and fast; the usual choice today |
| LZ4 | `04 22 4d 18` | very fast, not so small |
| Snappy | `ff 06 00 00 73 4e 61 50 70 59` | very fast; Google uses it inside of other files |

They're all variations on the two ideas. What differs is how far back they look, how hard they search, and what they do with the letters.

<figure>

![A gzip file: a header, compressed data, a checksum and the length](../../diagrams/pparse/formats/gzip.svg)

<figcaption>gzip: the plainest of wrappers.</figcaption>
</figure>

<figure>

![A bzip2 file: a header and compressed blocks](../../diagrams/pparse/formats/bzip2.svg)

<figcaption>bzip2 works in blocks. Each starts with 31 41 59 26 53 59, the first digits of pi. The end marker is the square root of pi.</figcaption>
</figure>

<figure>

![An xz file: header, blocks, an index of the blocks, and a footer](../../diagrams/pparse/formats/xz.svg)

<figcaption>xz has a list of its blocks at the end. If there are several, a reader can jump to one of them.</figcaption>
</figure>

<figure>

![Three bare streams: zlib, old lzma and LZ4](../../diagrams/pparse/formats/compression-streams.svg)

<figcaption>Three wrappers with hardly any paper: zlib, the old LZMA, and LZ4.</figcaption>
</figure>

## Can you squeeze a model?

Let's try, with a small BERT and a real vision model:

```console
$ for f in bert.safetensors yolo11n.onnx; do echo $f $(cat $f | wc -c) $(gzip -9 < $f | wc -c) $(xz -9 < $f | wc -c); done
bert.safetensors 520212 459060 324152
yolo11n.onnx 10720228 9316382 9023780
```

The columns are the original size, gzip and xz. For the vision model it's 13 and 16 percent smaller. A text would've shrunk to a third or less.

*And what's with BERT?* gzip makes it 12 percent smaller, and xz 38. Such a gap has to have a reason, and here it's a nice one. This model uses its table of words twice, once at the way in and once at the way out. The two are the same, and the file has both, byte for byte. That's 143,872 bytes for nothing. xz notices, and stores one of them as a very long back reference. gzip doesn't, because deflate only looks back 32 KB, and the twin is much further away.

So leave the twin aside. *Why is there so little to gain from the rest?* Back references need something that comes up twice, and Huffman needs something that's common. The weights of a trained network are neither. To see it, take the four bytes of each float apart, and compress each kind on its own:

```python
# planes.py
import gzip, struct

data = open("bert.safetensors", "rb").read()
size = struct.unpack("<Q", data[:8])[0]
weights = data[8 + size:]
for i in range(4):
    plane = weights[i::4]                 # byte i of every float
    print(f"byte {i}: {len(plane):,} -> {len(gzip.compress(plane, 9)):,}")
```

```console
$ python3 planes.py
byte 0: 127,363 -> 123,273
byte 1: 127,363 -> 123,738
byte 2: 127,363 -> 123,743
byte 3: 127,363 -> 50,193
```

There it is. In every float, the last of the four bytes has the sign and most of the exponent: roughly how large the number is. The weights are all of similar size, so these bytes are much alike, and shrink to less than half. The three others are the digits after the point. They look like dice. Nothing makes dice smaller.

> **Rule.** Compression removes what can be predicted. Weights compress badly because training has put something in every one of them, and most of that looks like noise.

It's a useful thing to know the other way round, too. If a weight file compresses very *well*, something's unusual. Perhaps a tensor is all zeros, or is in there twice. Perhaps the weights were quantized and saved as floats, so that only a few values are left. We'll come back to that in the part on yannt.

(To make weights much smaller, one has to give up some of the digits. That's quantization, and it isn't compression: you don't get the same numbers back.)

## Jumping into the middle

Compressed files have one more drawback. A back reference points to what was there earlier. So to know byte 1,000,000, you have to unpack everything before it. A list of tensors with their offsets doesn't help when the offsets are inside of something compressed.

There are two ways around it. The format can compress in blocks that don't depend on each other: bzip2, xz and LZ4 can, and HDF5 and Zarr do it one level up. Or the reader can leave bookmarks. When pparse unpacks a deflate stream, it now and then writes down where it is and what the last 32 KB were. If you ask for something later in the file, it goes on from the nearest bookmark.

```console
$ pparse parse multi.gz
node @1:0+51 = 40003([["members", 2]])
  stream @1:0+25 = 40003([["index", 0], ["flags", 0], ["mtime", 0], ["xfl", 2], ["os", 255], ["data_length", 5], ["crc32", 2456940119], ["isize", 5], ["crc_ok", true], ["size_ok", true]])
    data @2:0+5
  stream @1:25+26 = 40003([["index", 1], ["flags", 0], ["mtime", 0], ["xfl", 2], ["os", 255], ["data_length", 6], ["crc32", 3055489385], ["isize", 6], ["crc_ok", true], ["size_ok", true]])
    data @3:0+6
```

This one shows a peculiarity of gzip: you can put two gzip files one behind the other, and the result is a gzip file. pparse shows both parts, and says whether the checksums agree.

## Summary

Compression says "as before" instead of repeating, and gives short codes to what's common. Both live off predictability. A model's weights have little of that, apart from their exponents, and so they shrink by perhaps a tenth or two. In exchange you lose the ability to jump to a tensor. That's why most model formats leave their weights as they are.

Many formats still come in a wrapper like these, or in a ZIP. In the next chapter we'll unwrap a few.

## Try it

1. Compress 1,000 times the letter `a` with gzip. How many bytes do you get, and how many of them are wrapping? *(29 in all with the gzip used here, and 18 of them are wrapping.)*
2. Then compress the result again. *(It gets larger. There's nothing left to predict.)*

## Reference

| gzip | At | Length |
| --- | ---: | ---: |
| `1f 8b` | 0 | 2 |
| method, 8 is deflate | 2 | 1 |
| flags: 4 extra field, 8 name, 16 comment, 2 checksum of the header | 3 | 1 |
| time | 4 | 4 |
| level, system | 8 | 2 |
| compressed data | 10, or after the optional fields | |
| CRC-32 of the contents | 8 before the end | 4 |
| length of the contents, modulo 4 GB | 4 before the end | 4 |

gzip follows RFC 1952, zlib RFC 1950, and deflate RFC 1951. Deflate looks back at most 32 KB, and copies 3 to 258 bytes at a time.
