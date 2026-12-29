# Walls

pparse runs plugins, and not all of them deserve trust. This chapter is about what separates a plugin from the program that runs it: the checks on every answer, and the
three ways to run a plugin, as a shared library, as a process of its own, or as a WebAssembly module. After it you can say what each kind can do to your computer, and choose one for a parser that
you didn't write.

> **The question.** A plugin can be wrong, broken, or written by somebody who means you harm. What does each of pparse's walls stop, and what gets through?

## The last line: checking the answer

Start with the wall that every plugin meets, whatever kind it is. Here's a parser that breaks a rule on request. Its file has the name of the rule in it. The parser is a small Python program, and this is the part that matters:

```python
# liar.py
...
        ops = [msg.AddOp(0, root, "fine", span, "a perfectly good node")]
        requests, status = [], msg.Done(span.length)
        if how == "crash":
            os._exit(3)
        elif how == "trespass":  # a second node, under one that is not ours
            ops.append(msg.AddOp(1, NodeRef(99, 0), "stray", span, None))
        elif how == "snoop":  # bytes of a source that nobody gave us
            requests = [msg.BytesReq(1, [msg.Range(7, 0, 16)])]
            status = msg.Wait()
...
```

First an honest run, then three others:

```console
$ mkdir liar && cp liar.py liar.pparse-rpc liar/ && chmod +x liar/liar.py
$ printf honest > t.liar; pparse parse t.liar --plugins liar
node @1:0+6
  fine @1:0+6 = "a perfectly good node"
$ printf crash > t.liar; pparse parse t.liar --plugins liar
node @1:0+5 [failed]
  ! internal: plugin trapped twice
$ printf trespass > t.liar; pparse parse t.liar --plugins liar
node @1:0+8 [failed]
  ! scope: node outside the step's scope
$ printf snoop > t.liar; pparse parse t.liar --plugins liar
node @1:0+5 [failed]
  ! internal: range names an unknown source
```

**Crash.** The process is gone. The host starts a new one and asks again. It dies again, and the node fails.

**Trespass.** The parser tried to add something to node 99, which it was never told about. Now look at what's *not* there: the good node. It was in the same output, before the bad one, and it was thrown out with it. That's the "look at all of it before you touch any of it" from the chapter on the loop.

**Snoop.** The parser asked for bytes of source 7. There's no such source. Had there been one, a wrong guess would still have been the worst that could happen, because all a plugin can do is ask, and all it can get is bytes that this parse has already opened.

These checks work for every kind of plugin. They stop a plugin from *saying* something it has no right to say. They can't stop it from *doing* something, because by the time there's an answer to check, the plugin has already run.

## Three kinds of walls

For what a plugin does while it runs, it matters where it runs:

<figure>

![A table of six accidents and what happens for a shared library, a WASM module and a process](../../diagrams/pparse-walls.svg)

<figcaption>What each kind of plugin can do to you. The crossed fields are the ones to know by heart.</figcaption>
</figure>

**A shared library** is a guest in your living room. It runs in the same memory as the host. If it has a bug that writes to the wrong place, it writes into the host. If it crashes, everything crashes. The library kind is for plugins that come with pparse or that you've read yourself. What helps is that these are written in Rust, with `unsafe` forbidden outside the SDK, so the usual ways to write to the wrong place don't exist.

**A process** is somebody in the house next door. It can crash, and the host merely notices that the line is dead. It can take forever, and after 60 seconds the host ends it. But it's a normal program of yours, with all your rights. It can read your files and use the network. A process protects you from accidents. It doesn't protect you from intent.

**A WebAssembly module** is in a sealed room. It has 256 MiB of memory of its own, and there's no instruction with which it could reach any other. It can call nothing that the host didn't hand in, and pparse hands in nothing. A module that asks for anything from outside isn't even loaded. Files, clock, network: for the module, these don't exist.

What about an endless loop? You can't tell from outside whether a program will finish. You can count, though. Each instruction burns **fuel**, and a step gets a fixed amount, 17 billion units. When it's used up, the module is stopped and thrown away. Unlike a clock, fuel gives the same result on a slow computer and on a fast one.

## Going into the room

A sealed room is only as good as its hatch. The host has to put a message into the module's memory and get another one out, and here the module does have a say: it tells the host where to find the answer. "It's at 4,000,000, and it's 600 long."

And if that's a lie? The host must not follow such a pointer blindly. It checks that the whole stretch lies within the module's memory, and that it isn't longer than a message may be. Then it copies it out and decodes it, with limits on everything: how deep it nests, how many items it has, how long a text is. No memory is set aside for a length that
is announced but not there.

The same goes for a process, where the answer comes through a pipe with its length in front. And for a shared library the host does the same checks. There, they can't prevent the worst, but they turn many bugs into an error message.

> **Aside.** One detail in this hatch is easy to get wrong. When a module needs more memory, all of its memory may move to another place. If the host has remembered where it was, it's now looking at somebody else's data. So the host asks for the address again after every call that could have moved it.

## After an accident

A module that was stopped in the middle is in an unknown state. Half of a table may be written, and a lock may be held. You could try to clean that up. pparse doesn't: whatever has trapped once is never called again. A new one takes its place, with fresh memory, and the notes to go on with come from the host.

This is what makes it cheap to be strict. If starting over were expensive, there would be pressure to save the old one, and somebody would write clever code to do it.

> **Rule.** Don't repair what you no longer understand. Throw it away, and make sure that throwing away is cheap.

## What gets through

Here's the honest part. Some things aren't stopped, and you should know which.

> **Story. Twenty-one days.** When the crew of Apollo 11 came home, they went into quarantine, in case there were germs on the Moon. NASA had built a laboratory for it, with sealed rooms, air pressure that pulled inward,
> and glove boxes for the rocks. It was a serious wall, and it leaked. A technician picked up a film magazine from the Moon with a bare hand, and had to move in with the astronauts. A glove ripped, and two more people followed; after trouble with a sterilizer, four more.
> In 2002, a report by the National Research Council noted that many of the breaches had never been reported. That's the worse failure: a wall that leaks can be planned for, if somebody says where.

**A plausible lie.** A parser that reports a wrong name, or a wrong number of the right type, passes every check. The host can verify the form of an answer. It can't verify that it's true, or it would have to know the format. This is caught by tests and by comparison with other tools, or it isn't caught.

**A place beyond the end.** The liar has a word for this too:

```console
$ printf beyond > t.liar; pparse parse t.liar --plugins liar
node @1:0+6
  fine @1:0+6 = "a perfectly good node"
  far @1:0+1000000000000 [truncated]
```

The file has six bytes, and there's a node that claims a trillion. The host keeps the claim, since that's what the plugin said, but marks the node as cut off: it reaches past the end of the file. It can't do damage, since a read is cut down to what exists. The mark is there so that it doesn't mislead somebody.

**Being busy without getting anywhere.** Fuel and the 60 seconds are limits for one step. A plugin that asks for the same bytes again and again takes short, tidy steps, and on their own those would never end. But a plugin may not keep secrets: given the same, it must answer the same. So when a step added nothing, and the next one is given exactly what that one was given, the host knows how this goes, and stops it:

```console
$ printf endless > t.liar; pparse parse t.liar --plugins liar
node @1:0+7 [failed]
  ! limit: the parser is given the same again and gets nowhere
```

A plugin that keeps its notes inside itself, where the host can't compare them, gets a long rope instead: 100,000 such steps in a row, or 4 GiB that it was given for nothing. Codecs have the same kind of count. Neither is a guarantee against a plugin that does something different each time without ever finishing. If you run plugins you don't trust, or files you don't trust, on a machine that nobody's watching, put a `timeout` around it as well.

**The memory of the host.** A module can't use more than its 256 MiB. But it can report nodes, step after step, and those end up in the host's store. A limit for the whole program is something that the operating system does better: `ulimit`, a container, or `systemd-run`.

## Where it is in the code

| What | Where |
| --- | --- |
| checks of an answer | `plan` in `pparse-core/src/driver.rs` |
| limits on messages | `Limits` in `pparse-cbor/src/decode.rs` |
| shared libraries | `pparse-platform/src/native.rs`, with a comment at every `unsafe` |
| modules, fuel, memory | `pparse-platform/src/wasm.rs`, and the engine in `pparse-wasm` |
| processes, pipes, timeouts | `pparse-platform/src/rpc.rs` |
| what a module may contain | `spec/wasm-profile.md` |

## Summary

Every answer of a plugin is checked, and a bad one is thrown out as a whole. A process protects the host from crashes and endless steps, but not your files. A WebAssembly module can touch nothing but its own memory, and fuel ends its loops. What has crashed is replaced and never repaired. Plausible lies get through, and so does a parser that finds something new to do forever.

If walls can't catch a wrong number, something else has to.

## Try it

1. In which row of the picture does it matter most which kind of plugin you use? In which one not at all?
2. Give the liar a new trick: `wait` without asking for anything. What does the host say?
3. You've been sent a parser for an unknown format, as a Python program, by somebody you've never met. How would you run it? *(As a process, but in a container without network and with nothing in it but the file. The process kind alone doesn't protect you.)*
