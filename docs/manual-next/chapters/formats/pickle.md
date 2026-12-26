# Pickle

In February 2025, researchers at the security firm ReversingLabs found two models on Hugging Face that weren't what they seemed. Whoever loaded one opened a connection to a stranger's computer, and the stranger could then type commands on theirs.

The odd thing was that the files were broken. Loading them ended with an error message, and one might think that a file that doesn't load can't do any harm. But by the time the error appeared, the harm was done. The commands were at the front of the file, and the damage was behind them.

To see how a file can do that, you have to know that this one isn't really data. It's a list of instructions.

> **The question.** Why would anyone store a model as a program? And how can you look at one without running it?

## Flat-pack furniture

Most files are like a photograph of a cupboard. They show how it looks.

A pickle is the leaflet with the assembly steps. *Take a board. Take another board. Put the second on the first. Fetch the drill from the cellar.* If you follow it faithfully, a cupboard stands in the room at the end.

It's a clever idea, since a leaflet can describe any piece of furniture, even one that nobody thought of when leaflets were invented. The trouble is with "follow it faithfully". Nothing keeps the leaflet from saying *open the front door*.

## A whole file, all 60 bytes

Python's `pickle` module can store nearly any object. Here's a dictionary with a name and two weights:

```console
$ xxd -g1 toy.pkl
00000000: 80 02 7d 71 00 28 58 04 00 00 00 6e 61 6d 65 71  ..}q.(X....nameq
00000010: 01 58 03 00 00 00 74 6f 79 71 02 58 01 00 00 00  .X....toyq.X....
00000020: 77 71 03 5d 71 04 28 47 3f f0 00 00 00 00 00 00  wq.]q.(G?.......
00000030: 47 40 00 00 00 00 00 00 00 65 75 2e              G@.......eu.
```

There's `name`, `toy` and `w`, with odd things in between. Those are the instructions. Each is a single byte, some with a value behind it. Python has a tool that lists them without doing them:

```console
$ python3 -m pickletools toy.pkl
    0: \x80 PROTO      2
    2: }    EMPTY_DICT
    3: q    BINPUT     0
    5: (    MARK
    6: X        BINUNICODE 'name'
   15: q        BINPUT     1
   17: X        BINUNICODE 'toy'
   25: q        BINPUT     2
   27: X        BINUNICODE 'w'
   33: q        BINPUT     3
   35: ]        EMPTY_LIST
   36: q        BINPUT     4
   38: (        MARK
   39: G            BINFLOAT   1.0
   48: G            BINFLOAT   2.0
   57: e            APPENDS    (MARK at 38)
   58: u        SETITEMS   (MARK at 5)
   59: .    STOP
highest protocol among opcodes = 2
```

## Following the leaflet

The instructions are for a very small machine. It has a **stack**, which is a pile of things: you put things on top and take them from the top. And it has a **memo**, a shelf with numbered places, where it can keep something for later.

Let's follow along, and leave out the shelf (all the `BINPUT`):

| At | Instruction | The pile afterwards |
| ---: | --- | --- |
| 0 | PROTO 2: these are the rules of version 2 | empty |
| 2 | EMPTY_DICT: put down an empty dictionary | `{}` |
| 5 | MARK: put down a marker | `{}` ▪ |
| 6 | a text | `{}` ▪ `'name'` |
| 17 | another | `{}` ▪ `'name'` `'toy'` |
| 27 | another | `{}` ▪ `'name'` `'toy'` `'w'` |
| 35 | EMPTY_LIST | `{}` ▪ `'name'` `'toy'` `'w'` `[]` |
| 38 | MARK, then the numbers 1.0 and 2.0 | … `[]` ▪ `1.0` `2.0` |
| 57 | APPENDS: everything above the marker goes into the list | `{}` ▪ `'name'` `'toy'` `'w'` `[1.0, 2.0]` |
| 58 | SETITEMS: everything above the marker goes into the dictionary, in pairs | `{'name': 'toy', 'w': [1.0, 2.0]}` |
| 59 | STOP: what's on top is the result | |

There's no step here that you couldn't trust. It's a handful of instructions about boards and screws.

## Fetching the drill

Two more instructions change everything.

**GLOBAL** says: fetch the thing called *this* from the Python module called *that*. **REDUCE** says: take the thing below, and call it with the arguments on top.

They're there for a good reason. A list and a dictionary can be made from parts, but what about a date, or a NumPy array, or a layer of a neural network? The pickle machine can't know every class in the world. So it lets the file say which function makes the object, and calls it.

`surprise.pkl` has a dictionary too. For its `w`, it asks for a call:

```console
$ python3 -m pickletools surprise.pkl | sed -n '/GLOBAL/,/REDUCE/p'
   35: c        GLOBAL     '__builtin__ print'
   54: q        BINPUT     4
   56: X        BINUNICODE 'Hello from inside the file!'
   88: q        BINPUT     5
   90: \x85     TUPLE1
   91: q        BINPUT     6
   93: R        REDUCE
```

So: fetch `print`, put down a text, wrap it into a group of one, and call. Let's load the file, and do nothing else with it:

```console
$ python3 -c "import pickle; pickle.load(open('surprise.pkl', 'rb'))"
Hello from inside the file!
```

The program didn't print anything. The *file* did.

And `print` is only polite. The file could just as well fetch the function that runs a shell command. That's all there is to the attack. There's no trick, no overflow and no hole in the program. The pickle machine does precisely what it was made for.

> **Rule.** Loading a pickle means running it. Never load one from somebody you wouldn't let type on your keyboard.

## Being broken doesn't help

Now you can explain the odd models from the beginning. In `broken.pkl` the last two bytes are nonsense:

```console
$ python3 -u -c "import pickle; pickle.load(open('broken.pkl', 'rb'))" 2>&1 | grep -v '^ '
Hello from inside the file!
Traceback (most recent call last):
_pickle.UnpicklingError: invalid load key, '\xff'.
```

The greeting comes first, and the error later. The machine doesn't check the leaflet before it starts. It follows it line by line, and when it gets to the smudged one, the front door has been open for a while.

The researchers called it "nullifAI", since it also nullified a scanner: the tool that was meant to find such files gave up at the damage.

## Reading a leaflet without building

*Then how do you look inside at all?* Read the instructions, and don't follow the two dangerous ones.

pparse has a small machine of its own. It has the pile and the shelf, so it can work out the result. But when it gets to GLOBAL, it only writes down the name. And at REDUCE it writes down that there would've been a call:

```console
$ pparse get 'surprise.pkl#ns+pickle:/w'
array = "call"
  global = 40003([["module", "__builtin__"], ["name", "print"]])
  array = "tuple"
    string @1:61+27 = "Hello from inside the file!"
```

There it is in plain sight: a call of `print` from `__builtin__`, with this text. Nothing was fetched and nothing was called. The part of pparse that reads pickles isn't even written in Python, so there wouldn't be a `print` to call.

For harmless content you get the values as they are:

```console
$ pparse get 'toy.pkl#ns+pickle:/w'
array
  float = 1.0_3
  float = 2.0_3
$ pparse parse broken.pkl | tail -6
  op @1:56+32 = 40003([["op", "BINUNICODE"], ["pos", 56], ["arg", "Hello from inside the file!"]])
  op @1:88+2 = 40003([["op", "BINPUT"], ["pos", 88], ["arg", 5]])
  op @1:90+1 = 40003([["op", "TUPLE1"], ["pos", 90]])
  op @1:91+2 = 40003([["op", "BINPUT"], ["pos", 91], ["arg", 6]])
  op @1:93+1 = 40003([["op", "REDUCE"], ["pos", 93]])
  op @1:94+2 = 40003([["op", "BINPUT"], ["pos", 94], ["arg", 7]])
```

The broken file could be read up to where it breaks.

## What does a pickle ask for?

The most useful thing you can ask of any pickle is the list of names it wants to fetch. It takes a few lines of Python, and it's safe, since `genops` only lists:

```python
# names.py
import pickletools, sys

strings = []
for op, arg, pos in pickletools.genops(open(sys.argv[1], "rb")):
    if op.name == "GLOBAL":
        print(arg)
    elif op.name == "STACK_GLOBAL":        # takes the two texts before it
        print(*strings[-2:])
    elif isinstance(arg, str):
        strings.append(arg)
```

```console
$ python3 names.py surprise.pkl
__builtin__ print
$ python3 names.py toy.pkl
```

For a model you'd expect names from `torch` or `numpy`, and `collections OrderedDict`. If you see `os system`, `subprocess Popen`, `builtins exec` or `eval`, you know enough.

*Is a list without these safe, then?* No. There are thousands of functions in Python and its packages, and it takes only one that can be misused in a way nobody has thought of. A list of forbidden names is a list of what has happened so far. A list of *allowed* names is much better. That's what PyTorch does now, as you'll see in the next chapter.

The script has a weakness as well. Newer pickles use STACK_GLOBAL, which takes the names from the pile. We've assumed that they're the last two texts, and normally that's so. A file that wants to hide can put them on the shelf earlier, and fetch them from there. Then only a real machine, with a pile and a shelf, can follow.

## The map

<figure>

![A pickle: a version, then instructions, ending with STOP](../../diagrams/pparse/formats/pickle.svg)

<figcaption>A pickle has no table of contents. To know what's in the middle, you have to follow it from the beginning.</figcaption>
</figure>

> **Aside.** A pickle ends at STOP, and not at the end of the file. What comes after it, nobody looks at. A second pickle is allowed there, and some formats use that. So do people who'd like to hide something.

## Summary

A pickle stores a recipe, because a recipe can make any object, including those of classes that the format has never heard of. The price is that loading it is the same as running it, and a damaged end doesn't undo what the beginning did. You can look at one safely with a machine that follows the harmless steps, and only takes notes of the others.

Millions of models have been shared like this. They were called PyTorch files, and their extension was `.pt`, `.pth` or `.bin`.

## Try it

1. Change `print` in `surprise.pkl` into a name that doesn't exist, such as `prinz`. What does Python say, and what does pparse say? *(Python can't find it. pparse doesn't care, as it never looks.)*
2. Why does `toy.pkl` store `1.0` in eight bytes, and in an unusual order? *(A Python float is a 64-bit float, and pickle stores it with the large end first.)*

## Reference

| Byte | Name | Does |
| --- | --- | --- |
| `80 n` | PROTO | version of the rules, 2 to 5 |
| `(` | MARK | puts down a marker |
| `X` | BINUNICODE | text with a 4-byte length |
| `K` `M` `J` | BININT1, BININT2, BININT | whole number of 1, 2 or 4 bytes |
| `G` | BINFLOAT | float of 8 bytes, large end first |
| `}` `]` `)` | EMPTY_DICT, _LIST, _TUPLE | an empty container |
| `s` `u` | SETITEM, SETITEMS | into a dictionary |
| `a` `e` | APPEND, APPENDS | into a list |
| `q` `h` | BINPUT, BINGET | to the shelf, from the shelf |
| `c` | GLOBAL | fetches a name: module, line break, name, line break |
| `93` | STACK_GLOBAL | the same, with names from the pile |
| `R` | REDUCE | **calls** |
| `81` | NEWOBJ | makes an object of a class: **also calls** |
| `b` | BUILD | fills an object with its values: **may call** `__setstate__` |
| `Q` | BINPERSID | asks the surrounding program for something |
| `.` | STOP | the end |

These are the common ones, as described in Python's `pickletools.py`, read in December 2026.
