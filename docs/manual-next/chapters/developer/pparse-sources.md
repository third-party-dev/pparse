# Bytes from anywhere

On April 26, 1956, the *Ideal X* left Newark for Houston with 58 metal boxes on its deck. Ships had always carried cargo, but every barrel and every sack had been handled by itself. Malcom McLean's boxes all had the same corners. The crane didn't have to know what was in them, and the box didn't have to know the crane.

pparse reads files. But bytes are also in the memory of a program, in a store on the network, or behind a cable at a device. The host shouldn't have to know all of these, and a parser shouldn't know any.

> **The question.** How do bytes that are in no file get into pparse, and how do you write something that brings them?

What brings them is a **source**: a program that answers a few questions about bytes. The rules are in `spec/source.md`, and this chapter shows the smallest source that works.

## Seven questions

The host starts a source and asks. Each request is a CBOR array with a name and a number, and gets one answer with the same name and number:

| Request | What the host wants to know |
|---|---|
| `hello` | who are you, what can you do, and what becomes of the target when you end? |
| `open` | here is a name such as `dump:/tmp/core`: can you open it? |
| `about` | how long is it, can it change, and how should I read? |
| `map` | which addresses are there? |
| `read` | give me these bytes |
| `list` | which names are in it? |
| `close` | I'm done |

There's also `cancel`, for a request that takes too long. A source needs only what it has: one that is like a file has no `map`, and only a store with names has `list`.

`write` is missing on purpose. The name is reserved, and a source that says it can write is refused. pparse looks at things, and doesn't change them.

## The smallest one

Suppose you have the contents of a chip, and somebody has combined each byte with `5a`, as cheap devices do to hide what they hold. No parser recognizes anything there. This source undoes it:

```python
# xored.py
import sys

from thirdparty.pparse.source_process import SourceError, serve

KEY = 0x5A


class Xored:
    """A source for xored:FILE, in which each byte was combined with 5a."""

    def answer(self, name, args, stop):
        if name == "hello":
            return [1, "xored", "1", ["read"], ["xored"], "untouched"]
        if name == "open":
            try:
                self.file = open(args[0][1].partition(":")[2], "rb")
            except OSError as e:
                raise SourceError("not-found", e.strerror) from None
            self.size = self.file.seek(0, 2)
            return [1, "bytes"]
        if name == "about":
            return [self.size, "still", b"1", 65536, 1, "fast"]
        if name == "read":
            handle, snapshot, offset, length, unsafe = args
            self.file.seek(offset)
            data = bytes(b ^ KEY for b in self.file.read(length))
            why = "complete" if len(data) == length else "end"
            return [data, why, None]
        if name == "close":
            return []
        raise SourceError("unsupported", name)


serve(Xored().answer, sys.stdin.buffer, sys.stdout.buffer)
```

What does it have to say about itself? Look at `hello`: version 1 of the protocol, a name and a version of its own, that it can `read`, that names for it begin with `xored:`, and that it leaves the target `untouched`. `about` gives the length, says that nothing changes, names the state that the bytes are in, and how much to ask for at once.

`serve` does the rest: the frames, the numbers, `cancel`, and a `close` if the host goes away without a word. In Rust there's a function with the same name in `pparse-platform`, and a source implements the trait `Source`.

To install it, put it among the plugins with the right name, and with a first line that says what runs it. The name is all that pparse needs, so it's never started just to see what it is:

```console
$ mkdir sources
$ (echo '#!/usr/bin/env python3'; cat xored.py) > sources/pparse-source-xored
$ chmod +x sources/pparse-source-xored
$ PPARSE_PLUGINS=$PPARSE_PLUGINS:sources pparse hunt xored:flash.bin
xored:flash.bin
  0x0-0x662
    @0x3e8                                      zip, sure, 134 bytes
      labels.json                               json, sure
# 1 region of memory in 1 source, 0 not read
# 2 sure, 0 likely, 0 weak; 2 places looked at, 22 bytes skipped
$ PPARSE_PLUGINS=$PPARSE_PLUGINS:sources pparse get 'xored:flash.bin#dat+slice:/?offset=1000&length=134#ns+zip:/labels.json' --bytes
["cat", "dog"]
```

The ZIP parser knows nothing of this. It asked for bytes and got them.

A source is a program that pparse starts, so it's treated as one. If you demand signatures, it needs one like a plugin. From a remote store that you don't trust, no source is used at all.

## Names, and a password

A store with names answers `open` with `namespace` instead of `bytes`, and `list` gives the names, a page at a time. The host then opens each by its name, copies it and closes it. `python/thirdparty/pparse/source_s3.py` is one of about 300 lines, without any library beside Python's own.

What about the key to the store? It must not be in the locator, because a locator ends up in reports, in logs and in the history of a shell. So it has a field of its own in `open`, and is nowhere else. The user writes a file with lines `NAME=VALUE`, and `PPARSE_CREDENTIALS_S3` names it. For another scheme the end of that name is another. The host reads the file and passes the pairs on without knowing what they mean. Your source should do its part: an error says that a key is wrong, and never which one it was.

## Say what you couldn't read

If a source has fewer bytes than it was asked for, it has to say why. `end` is the end. `unreadable` means that there is something, and it can't be read. `changed` means that the bytes aren't those that the host knows any more, and then it gives none.

*Why not just give zeros?* Because zeros are data. A tensor of zeros and a page that nobody could read would look the same, and a hunt would report that it had looked where it hadn't. This is the rule that makes a report worth something.

`about` says how far the bytes can be trusted to stay:

- **`still`**: the source holds the target, and nothing changes.
- **`watched`**: it can change, and the source notices.
- **`moving`**: it can change, and nobody notices. The host copies each region before it hunts there, since a parser that reads a place twice has to see the same.

## Leave the target alone

Two of the sources that come with pparse are in `rust/sources`. `dump` reads core files. `process` halts a running program on Linux, and that takes more care than all the reading.

The obvious way is to send the program a stop signal, and another to go on. But if the source is killed in between, the second signal never comes, and a server stands still until somebody finds out why. So `process` uses `PTRACE_SEIZE`. The program is then halted *by* the source, and when the source is gone, for whatever reason, the kernel lets it go on. There's no code for the case that matters most.

One detail is easy to get wrong. The kernel ties this to the **thread** that asked, and not to the whole program. A source inside pparse can be called from any thread, so each halt has a thread of its own, which does nothing but hold on and let go (`halt.rs`).

The tests halt a program of our own, end the source in three ways, one of them `SIGKILL`, and look whether the program goes on.

If your source can't promise that, as with some bridges to a debugger, it says so: `at-exit` is `left` in its `hello`, and pparse warns the user before it opens anything.

## Into the build

A source in Rust that belongs to pparse is a crate in `rust/sources`. Its `Cargo.toml` says which schemes it has and on which systems it can be built, and the build menu makes an entry from that. It can then be a program beside the plugins, or inside pparse. For the second, `pparse-host` needs a feature `source-NAME`, and a line in `INSIDE` in its `source.rs`. A default build has none.

Neither host trusts a source. Every answer is checked against the rules: a map whose ranges overlap, more bytes than were asked for, or a word that isn't in the specification ends the session, and the message says which rule it was. `spec/vectors/source.json` has whole sessions, right and wrong ones, which both hosts replay.

## Summary

A source answers a few questions about bytes and knows nothing about formats. It's found by its name, says what it can do and what becomes of the target, and gives a reason for every byte that's missing. The host checks each answer. So a parser that was written for files works in the memory of a program, as the crane in Houston lifted boxes from Newark.

## Try it

1. Change `KEY` in `sources/pparse-source-xored` to another number. What does the hunt say?
2. Let `read` answer with `complete` even if it has fewer bytes. Which rule does the host name?
