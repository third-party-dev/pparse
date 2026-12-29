# The pparse loop

On July 20, 1969, a few minutes before the first landing on the Moon, the computer of the lunar module reported a program alarm. "1202", said the display. Nobody on board knew the number. It came again, and then there was a 1201.

The computer had more to do than it had time for. A radar that wasn't needed for landing was stealing a part of every second. A lesser program would have fallen further and further behind and then done something unpredictable. This one threw out all its jobs, started over, and picked up only the important
ones, close to where each had been. It did so several times in four minutes. The engine kept burning, the numbers for the descent kept coming, and the crew landed.

It could do that because the jobs had been written for it. Each of them left a note at certain points that said: if you have to start me again, start here.

> **The question.** Inside pparse there's one loop that everything passes through, millions of times for a large file. How does it go on when one of the jobs in it stops, waits, crashes or lies?

## What goes round

First, one parse with the lid off. A recording holds every message between the host and a plugin, and a small script prints one line for each step:

```console
$ pparse parse model.safetensors --record rec | head -1
node @1:0+130 = 40003([["header_length", 112], ["data_offset", 120], ["tensor_count", 2]])
$ python3 trace.py rec/safetensors.steps
 1  gets -          writes -       asks for 1 bytes   wait
 2  gets 1 window   writes 1 set   asks for -         again
 3  gets -          writes -       asks for 1 child   wait
 4  gets 1 child    writes -       asks for -         again
 5  gets -          writes -       asks for 1 bytes   wait
 6  gets 1 window   writes -       asks for -         again
 7  gets -          writes -       asks for 1 deref   wait
 8  gets 1 deref    writes -       asks for -         again
 9  gets -          writes -       asks for 10 deref  wait
10  gets 10 deref   writes 2 add   asks for -         again
11  gets -          writes -       asks for -         again
12  gets -          writes -       asks for 1 deref   wait
13  gets 1 deref    writes 1 set   asks for -         done
```

That's the whole conversation about a file of 130 bytes. Read it slowly, because everything that follows is in there:

- **Step 1** knows only that there's a file. It asks for bytes and says `wait`.
- **Step 2** has them. They're the length of the header. It writes that into its node and says `again`, which means: I'm not done, call me.
- **Step 3** wants a child. "At byte 8 there's some JSON. I'd like somebody to parse it." Then it waits.
- **Steps 7 to 10** look things up in that finished JSON (`deref`), and at step 10 the two tensors are written down with two `add` operations.
- **Step 13** is `done`.

The parser never calls anything. It returns, thirteen times, and each time it says what should happen before it's called again. Between the steps, it isn't running. It's not waiting inside a function either. There's nothing there but some notes.

## The stack is a list

Step 3 asked for a child. Now the JSON has to be parsed before the Safetensors parser can go on, and the JSON might ask for something in turn. In an ordinary program, that's one function calling another, and the computer keeps track of who called whom on its **call stack**.

*What breaks this?* A call stack is a small piece of memory, a few megabytes. A file that nests one thing in another a hundred thousand times costs its author a few bytes per level, and it costs the reader a function call per level. When the stack is full, the program is over. No error message, no result, no chance to clean up.

So the driver keeps its own stack. It's an ordinary list, and it can grow as long as there's memory:

<figure>

![The driver's loop: the node on top of the stack gets a step, its output is checked and committed, its requests answered, and then its children come first](../../diagrams/pparse-loop.svg)

<figcaption>One round. The loop itself is about seventy lines, in the function <code>drive</code>.</figcaption>
</figure>

In Python, and without the special cases, the loop would look like this:

```python
while stack:
    top = stack[-1]
    if top.needs_step:
        output = run_step(top.node)      # checks, commits, answers
        top.queue += output.children
        top.after = output.status
        top.needs_step = False
    elif top.queue:
        stack.append(Entry(top.queue.pop(0)))   # children first
    elif top.after == "again" or answers_are_there(top.node):
        top.needs_step = True
    elif top.after == "wait":
        park(stack.pop())                # its notes are saved
    else:
        finish(stack.pop())              # whoever asked is told
```

Everything that a call stack does for you is here in the open. That has a second advantage. A list can be put aside. If the bytes for the node on top aren't there yet, the node is **parked**: its notes go into the store, and the loop looks for something else to do. When the bytes arrive, the node goes back on the stack. A chain of function calls can't be put in a drawer.

## Check everything, then write

Step 10 sent two operations: add a tensor `a`, add a tensor `b`. Suppose the first is fine and the second is nonsense. What should be in the store afterwards?

The obvious thing is to go through the operations and carry them out until one fails. Then the store has half of a step in it, and no one can say what that means. Should the node be tried again? Then `a` would be there twice.

So the driver goes through the output twice. The first pass, in the function `plan`, only looks. It asks of every operation and every request:

- Does this node belong to the plugin's own part of the tree?
- Was this reference really given to it, or did it guess the number?
- Does the source exist? Is the place that's to be changed there?
- Are the numbers of the requests new? If it says `wait`, is there anything to wait for?
- Is it `done` while a container is still open?

Only when the last answer is yes does the second pass begin. That's `commit`, and it writes everything: nodes, notes, requests. If a single answer was no, nothing is written at all, and the node is marked as failed with the reason.

> **Rule.** Look at all of it before you touch any of it. Then a step has either happened or it hasn't, and there's no third state to clean up after.

This is also where the hot path is. The two passes run for every step of every parse, so they work with references into the message instead of copies. A value is copied once, on its way into the store.

## Notes that stay, notes that travel

In the simplest form of this scheme, a plugin's notes travel with every message: out with the answer, back with the next question. The plugin can be replaced at any time, because it has nothing that the host doesn't have too.

*What breaks this?* Nothing breaks. It's slow. A JSON parser halfway through a large file has notes about every container it's inside of, and about every key it has seen in them. Writing all of that down and reading it back for each small step can cost more than the parsing.

So a plugin may keep its notes for the time being. This is called **live state**:

<figure>

![Left: the notes travel in every message. Right: the notes stay with the plugin until the host asks for them](../../diagrams/pparse-notes.svg)

<figcaption>The host may say "save" at any time. It does so before it parks a node.</figcaption>
</figure>

The host can also have no use for the notes any more, for example because nobody will read the rest of a packed file. Then it says "save" with a budget of 0 bytes, which means: let go, and don't write anything down. For a codec that would've been a window of up to 128 MiB.

Now there's something that can be lost. If the plugin crashes, its notes are gone, and the host has none that are current. This is where the lunar module comes back in. The host throws away everything that this node has produced so far, including its children, and starts it again from the beginning. The rest of the tree isn't touched.

It does that **once**. A crash that comes from a passing problem won't come again. A crash that comes from the file will, and trying forever would be the worst of all answers. The second time, the node fails, with the message `plugin trapped twice`.

How do we know that it makes no difference which way the notes went? By forcing it. With `--fresh-contexts`, the host makes a new copy of the plugin for every single step:

```console
$ pparse parse model.safetensors | sha256sum
c586b64c2be1add5d56f34738c092ae1b62c7e090bce96c9a79c2db3ef92cbab  -
$ pparse parse model.safetensors --fresh-contexts --record fresh | sha256sum
c586b64c2be1add5d56f34738c092ae1b62c7e090bce96c9a79c2db3ef92cbab  -
$ pparse replay rec/safetensors.steps --plugin safetensors
13 step(s) in 1 context(s) replayed against safetensors
$ pparse replay fresh/safetensors.steps --plugin safetensors
25 step(s) in 13 context(s) replayed against safetensors
```

Many copies instead of one, twice as many messages, the same tree.

## How much is one step?

A step has to end soon, or the host loses control: it can't stop, can't show anything, can't save. But every step has a cost of its own, so very short ones waste time. The host settles it with a **budget** that goes along with every message: so many units of work, so many operations, so many bytes. The default is generous. You can make it as tight as you like:

```console
$ pparse parse model.safetensors --budget 1 --record tight | sha256sum
c586b64c2be1add5d56f34738c092ae1b62c7e090bce96c9a79c2db3ef92cbab  -
$ pparse replay tight/json.steps --plugin json
90 step(s) in 1 context(s) replayed against json
```

The JSON parser took two steps before, and now it takes 90, one for each token of the text. The tree is still the same. That's what the budget has to be: a matter of speed and never of the result. The tests run nearly everything with a budget of one, since a parser that forgets something between two steps can hardly hide it then.

> **Aside.** The host can count operations and bytes itself, and refuses an output with too many. The units of work are counted by the plugin, and the host has to take its word for them. What it does about plugins that don't keep their word is the subject of another chapter.

## Where it is in the code

| What | Where, in `pparse-core/src/driver.rs` |
| --- | --- |
| the loop | `drive` |
| one step from message to message | `try_step` |
| calling a plugin, and trying again if it crashes | `call` |
| the checks | `plan` |
| the writing | `commit` |
| getting the notes, starting over | `take_session`, `save_session`, `restart` |
| telling those who waited | `finish`, `deposit` |

In the Python host, all of this is in `driver.py`.

## Summary

The driver has a list of nodes that are being worked on, and the one on top gets the next step. A step's output is checked completely and then written completely. If a node has to wait, its notes are saved and it's parked. If a plugin crashes, its node starts over, once. How long the steps are and where the notes are kept makes a difference to the time and never to the result.

The driver answers requests, too. Most of them are for bytes, and that's where we go next.

## Try it

1. Record a parse of `nested.json` with budgets of 1, 10 and 1000. How does the number of steps change? Does the output?
2. In the trace, step 9 asks for ten things at once. Why not one after the other? *(Every round of question and answer costs a step. What doesn't depend on another answer can be asked together.)*
3. Say a plugin crashes on its fifth step because of a bug that a certain byte triggers. How often does that byte get parsed before the node fails?
