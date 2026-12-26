# Hosts and plugins

In a busy restaurant kitchen, the cooks don't leave their stations. If one needs onions, they call for onions, and
somebody brings them. The cook chops, cooks, puts the plate on the pass and calls for the next thing. They never see the storeroom, the bills or the guests.

It looks like a waste of a pair of legs. But a cook who never leaves can't get lost in the cellar, and can be replaced
between two orders. And when the storeroom moves across the street, no one at the stove has to know.

pparse is organized like that kitchen, and for much the same reasons.

> **The question.** A parser for a file format never gets to open a file. Who does it, then? And what is gained by such a
> strict separation?

## Two roles

The **host** is the program you start when you type `pparse`. It opens files, reads bytes, decides what to do next, and keeps the tree of
results. It knows nothing about any format. If you removed all the plugins, it could still open your file, and would then have no idea what to make of it.

A **plugin** knows one format and nothing else. It's handed bytes and says what they mean. It can't open a file, reach the network or
read the clock. It can't look at the tree of results either. All it can do is answer and ask.

<figure>

![A pparse host with its store, driver and scanner, and three kinds of plugins below it](../../diagrams/pparse-overview.svg)

<figcaption>Everything that touches the outside world is in the host. What crosses the line are messages.</figcaption>
</figure>

## A conversation

Here is what goes on between them. Think of a plugin that has just been given a file of eight bytes. Leaving out the bookkeeping, it runs like this:

```text
host     There's something for you. It's 8 bytes long. Your notes so far: none.
plugin   I'd like bytes 0 to 3, please. Then I'll go on.
host     Here they are: 01 02 03 04. Your notes so far: none.
plugin   Write down a "magic" at 0, 4 bytes long. I'm done.
```

Every exchange is one **step**. Look at what the host sends back each time: the plugin's own notes. The plugin doesn't have to remember anything
between two steps, because its memory travels with the question. That's what makes the tricks of the last chapters possible. If the bytes aren't there yet, the host keeps the notes and asks again tomorrow.

You can watch the traffic. `--record` saves every step of a parse, and `replay` plays the host's side again and checks that the plugin gives the same answers:

```console
$ pparse parse tiny.tflite --record steps | head -1
node @1:0+1716
$ pparse replay steps/flatbuffers.steps --plugin flatbuffers
345 step(s) in 1 context(s) replayed against flatbuffers
```

A strange file that makes a parser stumble can be reported as such a recording. Whoever fixes the plugin doesn't need your machine, your version of the host or your patience.

> **Aside.** Programmers call this style *sans-IO*, French for "without IO". The idea spread in the Python world around 2016, when people noticed they
> had written the same HTTP parser over and over, once for every way of reading from a network.

## What the separation buys

**The rules are kept in one place.** Reading in small pieces, stopping when memory gets tight, never following a path out of the folder: all of it is in the host. An author of a plugin
can't forget a safety rule they never had to know.

**The same plugin works everywhere.** There are two hosts, one written in Rust for speed and one in Python for reading and experiments. They were written separately, and they
have to agree to the letter:

```console
$ pparse parse tiny.tflite | sha256sum
ebf914cbbdc5f323dc8d0395356f256d43e3fb794156fe8c894630610bea45b0  -
$ python3 -m thirdparty.pparse parse tiny.tflite | sha256sum
ebf914cbbdc5f323dc8d0395356f256d43e3fb794156fe8c894630610bea45b0  -
```

Those are checksums of the two outputs. Whenever they differ, at least one of the programs is wrong, and it's rare that you find a mistake that cheaply.

**Results don't depend on circumstances.** How large the pieces are is up to the host, and it must make no difference. Here the plugin gets a starvation diet, and the tree comes out the same:

```console
$ pparse parse tiny.tflite --budget 1 | sha256sum
ebf914cbbdc5f323dc8d0395356f256d43e3fb794156fe8c894630610bea45b0  -
```

## Three ways to be a plugin

You might write a parser in Rust to be quick, or in Python on a Sunday afternoon because you've found a strange file. Or you might get one from somebody you don't know. These call for different
kinds of plugin.

| Kind | It runs | Good for |
| --- | --- | --- |
| Native library | inside the host, at full speed | the plugins that come with pparse |
| WebAssembly | inside the host, in a sealed box | plugins from people you don't know |
| Separate program | next to the host, in any language | trying things out |

**WebAssembly** was made so that web browsers could run fast programs from strangers. A module can only use what it's handed. A pparse plugin is handed nothing: no files, no network, not even a clock. If it goes wrong, the host throws it away and gets
a fresh one.

A native library isn't in a box, and a crash there takes the host along. That's a fair price for speed when you trust the author. It's a poor one when you don't.

The messages are the same for all three, so the host hardly cares which one it's talking to. You can write the first version in Python and the final one in Rust, and check one against the other.

> **Rule.** The one who understands the data doesn't get to touch the world, and the one who touches the world doesn't interpret the data.

## Where the comparison ends

A cook in a kitchen like this still has opinions about the menu. A plugin does too, a little: it can recommend that some part be left unread until it's wanted, such as a table of a million numbers. But it's a
recommendation. The host decides, because only the host knows whether you asked for one tensor or for everything.

## Summary

The host opens files, reads bytes, makes the decisions and keeps the results. A plugin turns bytes into meaning, one step at a time, and its notes travel with each question. That's why a parse can stop
anywhere, why two hosts can check each other, and why a plugin from a stranger can be locked in a box.

If the notes travel with the question, they can also be put in a drawer. That's the last piece of the machinery.

## Try it

1. Run `pparse parse tiny.tflite --record steps` with and without `--budget 1`, and replay both. How many steps does each have?
2. A plugin wants to know today's date to decide whether a certificate has expired. Why can't it, and who should answer that question?
