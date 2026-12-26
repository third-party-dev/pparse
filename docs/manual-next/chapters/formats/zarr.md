# Zarr

Malaria is carried by mosquitoes, and some mosquitoes have learned to survive the poison we use against them. To find out how, a group of scientists read the genomes of hundreds of them, letter by letter. That gives a very large table: places in the genome one way, mosquitoes the other.

In 2015, Alistair Miles had such a table and a computer with many cores, and most of the cores were bored. HDF5 kept the data in one file, and only one of them could work with it at a time. So Miles took the array and cut it into pieces, and stored each piece as a file. All the cores could then read and write their own pieces, and nobody had to wait for anybody.

It's a format that you could have invented. It might be the simplest in this book.

> **The question.** How far do you get with nothing but folders, small files and a bit of JSON?

## Tiles

You've used the principle today if you looked at a map online. The map of the world isn't one picture. It's millions of square tiles, each a small file whose name says where it belongs. Your phone only loads the ones that you're looking at.

Zarr does that with arrays. The tiles are called **chunks**, and here's an array with its complete contents:

```console
$ find zarr/ -type f
zarr/c/0/0
zarr/zarr.json
```

Two files. One describes the array, and the other is a chunk.

```console
$ python3 -m json.tool zarr/zarr.json
{
    "zarr_format": 3,
    "node_type": "array",
    "shape": [
        3,
        4
    ],
    "data_type": "int16",
    "chunk_grid": {
        "name": "regular",
        "configuration": {
            "chunk_shape": [
                3,
                2
            ]
        }
    },
    "chunk_key_encoding": {
        "name": "default"
    },
    "fill_value": -7,
    "codecs": [
        {
            "name": "bytes",
            "configuration": {
                "endian": "little"
            }
        }
    ],
    "attributes": {
        "made": "by hand"
    }
}
```

You can read it aloud. An array of 3 × 4 whole numbers of 16 bits, cut into chunks of 3 × 2. The `codecs` say how a chunk was turned into bytes, and here they weren't compressed, only stored with the small end first.

And the chunk:

```console
$ xxd -g2 -e zarr/c/0/0
00000000: 0001 0002 0003 0004 0005 0006            ............
```

Six numbers, 1 to 6: three rows and two columns.

## Which tile is where?

The array has four columns and a chunk has two. So there are two chunks, a left and a right one, `c/0/0` and `c/0/1`. To find an element, divide: column 3 is in chunk 3 ÷ 2 = 1, at place 1 within it. The name of the file is the answer to the division.

There's no index, no table and no tree. The file system does all of that, and it's very good at it.

## The missing tile

*But where's `c/0/1`?* It isn't there, and nothing's broken.

A chunk that doesn't exist counts as filled with the **fill value**. In our description that's -7. So the array is:

```text
1  2  -7  -7
3  4  -7  -7
5  6  -7  -7
```

It's a fine idea for large arrays with a lot of nothing in them. You don't store the sea, only the islands.

It has a downside, and it's a serious one. If a chunk gets lost, in a copy that was interrupted, say, there's no error. There are just a few more -7s, or zeros. The format can't tell "never written" from "gone".

> **Rule.** When a missing part has a meaning, a lost part looks like that meaning. Count the parts.

## In the cloud

Zarr was made for a folder. It turned out that a folder isn't even needed. All it takes is something that gives you the bytes for a name. A web server can do that, and so can the storage services of the cloud providers, and a ZIP file.

That's the real reason for its success. A single file of 10 TB in the cloud is unwieldy. A million small objects with clear names are just what these services are made for, and a thousand machines can fetch them at the same time.

*Aren't a million files too many?* They can be. Copying takes forever, and some file systems give up. So version 3 has **shards**: several chunks in one file, with a small index at the end that says where each one is. That takes us back to the ZIP, on a small scale.

## The map

<figure>

![A Zarr store: a JSON description and chunks named by their position](../../diagrams/pparse/formats/zarr.svg)

<figcaption>Zarr: the description, the chunks, and what's in a shard.</figcaption>
</figure>

## Three versions

Version 2 is still very common, and looks a little different. There, the description is called `.zarray`, notes are in `.zattrs`, and a folder has a `.zgroup`. The names begin with a dot, which makes `ls` hide them. A chunk is called `0.0`. Version 3 has one `zarr.json` for everything.

With pparse, you open the description:

```console
$ pparse parse zarr/zarr.json | sed -n '1,2p'
node @1:0+322 = 40003([["zarr_format", 3], ["node_type", "array"]])
  tensor = 40003([["name", "data"], ["folder", ""], ["dtype", "I16"], ["type", "int16"], ["shape", [3, 4]], ["chunks", [3, 2]], ["key", "c/{0}/{1}"], ["fill", -7]])
```

`"key"` is the pattern by which the names of the chunks are made.

## Where are the models?

You won't often find a model that's called `.zarr`. But look into a checkpoint from JAX, and you'll see `zarr.json` or `.zarray` in it, once for each tensor. That's the work of a library called Orbax, which uses Zarr to store arrays that are spread over many machines.

You may also open such a checkpoint and find no chunks at all, just a few files with meaningless names. Then the tiles were put in a box. What the box looks like is next.

## Summary

You get remarkably far. An array is a JSON description and one file for each chunk, and the chunk's name is its position. Many programs can read and write at the same time, on a disk or over the network. A missing chunk stands for the fill value, so a lost one goes unnoticed.

## Try it

1. An array of 1,000 × 1,000 has chunks of 100 × 100. Which file has element (250, 999)? *(`c/2/9`.)*
2. Delete `zarr/c/0/0` in your mind. What's the array now? *(All -7.)*

## Reference

| Version 3 | Version 2 | Is |
| --- | --- | --- |
| `zarr.json`, `node_type` `array` | `.zarray` | description of an array |
| `zarr.json`, `node_type` `group` | `.zgroup` | description of a folder |
| in `zarr.json`, `attributes` | `.zattrs` | notes |
| `c/0/1` | `0.1` or `0/1` | a chunk |
| `codecs` | `compressor`, `filters`, `order` | how a chunk becomes bytes |

A chunk at the edge has the same size as the others, and the part outside of the array is ignored. This follows the Zarr specifications, versions 2 and 3, read in December 2026.
