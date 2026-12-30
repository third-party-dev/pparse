# Parsers that stop anywhere

A parser in pparse can be interrupted after any byte and go on later, even in another process. This chapter shows three ways to write one, with an example of each.

> **The question.** A parser in pparse may be interrupted after any byte, and may be asked to go on in another process a week later. How do you write a program like that without going mad?

## What's difficult about it

Here's an ordinary parser at work, from the inside. It's reading a list in JSON:

```python
def read_list(f):
    items = []
    while f.peek() != "]":
        items.append(read_value(f))   # may be a list again
        skip_comma(f)
    return items
```

Where in the file is it? You could ask `f`. What has it found so far? That's in `items`. What is it inside of? That isn't written down anywhere. It's in the fact that this function was called by another one, which was called by another one. If you stop this program in the middle of `read_value`, everything that it knows is spread over the call
stack. You can't save that, and you can't send it to anybody.

In 1922, José Raúl Capablanca, the world champion of chess, played 103 people in Cleveland at the same time, walking along the rows from board to board. *How do you keep 103 games in your head?* You don't. Each board keeps its own game. Everything that matters for the next move is in the position of the pieces.

So the rule for a parser in pparse is this: whatever you know has to be on the board. A step begins with the notes and some bytes. It ends with new notes and some findings. In between, the parser may use as many variables and functions as it likes. When the step is over, they're gone.

There are three ways of doing this among the plugins, and each fits a different kind of format.

## First way: a list of phases

The Safetensors parser does things in a fixed order. Read the length. Have the JSON parsed. Read the names, 64 at a time. For each name, read the details. Check what's left over. So its most important note is a single number that says where in this order it is:

```rust
const PREFIX: u8 = 0;
const CHILD: u8 = 1;
const KEYS: u8 = 2;
const FIELDS: u8 = 3;
const METADATA: u8 = 4;
```

Each step looks at the number and does the piece that belongs to it. Together with the length of the header and the position in the list of names, that's nearly the whole board.

This parser has no code for JSON. It asks for a child, and then looks things up in the finished tree. That saves it from solving a problem that's already solved, and it has a second effect. The names come in pages of 64. A header with 100,000 tensors is never in the parser's memory as a whole:

```text
tensors in the file      time
             12,500      0.57 s
             25,000      1.09 s
             50,000      2.12 s
            100,000      4.09 s
```

Twice the tensors, twice the time, and no more than that. This is something to measure for every parser. If the time had grown fourfold, there'd be a loop hidden inside a loop somewhere, and a file could be made that keeps the program busy for a day.

## Second way: a stack in the notes

JSON has no fixed order. A list can hold a list that holds a list. The parser has to know what it's inside of, or it wouldn't know whether `]` or `}` is right when one comes.

So it does what the driver does, and keeps a stack of its own. For each container that's still open there's an entry: is it a list or an object, where did it start, how many children has it had. A `[` puts an entry on the stack and a `]` takes one off. No function calls itself.

It pays off with files like this one, which is nothing but 200,000 opening brackets, `deep.json`:

```console
$ python3 -c "import json; json.load(open('deep.json'))" 2>&1 | tail -1 | cut -c1-30
RecursionError: Stack overflow
$ pparse parse deep.json | grep '!'
  ! limit: containers nested too deeply
```

Python's own library runs out of stack and says so. Other programs crash. pparse has a limit of 10,000 levels, which it chose itself, and reaching it is an ordinary error with a message. No memory was in danger.

*What about a piece of text that's cut in half by the end of the bytes?* The parser was given `"data_off`, and the rest is in the next window. Here lies the most tedious part of every such parser. The JSON plugin keeps the beginning of the word in its notes, along with what it was doing: in the middle of a string, just after a backslash, two digits into a `\u` code. Its `lexer.rs`
is 466 lines long, and a good part of that is about stopping in awkward places.

Its windows, by the way, start small and grow: 256 bytes first, then twice as many each time, up to 64 KiB. Most JSON in model files is short, and for the rest a few small steps don't matter.

## Third way: start over with more

Many formats are neither a sequence nor a nest. They're a web: at byte 8 there's a pointer to byte 90,000, where there's a table with pointers into the middle. A parser for these would need notes about half-read tables inside half-read tables.

The SDK has a tool for this that turns the problem around. You write the parser as if the whole file were in memory. When you ask for bytes that aren't there yet, you don't get them. You get "not yet", and the request is remembered:

```python
def header(data):
    count = data.get(0, 4)               # there after the first round
    table = data.get(data.get(4, 4), 64) # not there yet: asked for
    name = data.get(100, 16)             # asked for as well
```

At the end of the step, everything that was missing is requested in one go. In the next step, the function runs **again from the start**. This time it gets further. After three or four rounds, everything's there.

That sounds wasteful, and it is, a little. The same short piece of code runs a few times. But it costs microseconds, and what you get is a parser that reads like a description of the format. The struct is called `Reads`, and FlatBuffers, GGUF, HDF5 and a dozen others use it.

The two kinds of "no" are worth a look:

```rust
pub enum Miss {
    /// They have not been read yet.
    Need,
    /// The file ends before them.
    Cut,
}
```

"Not yet" and "never" are different answers, and mixing them up is a classic mistake. A parser that takes the first for the second reports damage in a file that's merely still arriving. The other way around, it waits forever.

> **Rule.** Everything that a parser knows is in its notes. Everything it finds is in the store. If there's a third place, there's a bug.

## Numbers from strangers

Whichever way a parser is written, it computes with numbers from the file. It multiplies the sizes of a tensor, adds a length to an offset, uses a count to set aside memory. Each of these is an invitation.

Take a tensor whose shape is said to be 1,099,511,627,776 by 1,099,511,627,776. The product has 25 digits. A 64-bit integer has room for 19 or 20, and in many languages the rest is dropped without a word. What's left over may be a small and harmless number. This one, for example, would come out as exactly 0. Memory for zero elements is set aside, and then the program begins to write.

The file `lies.safetensors` has such a tensor, and three others that don't quite tell the truth:

```console
$ pparse parse lies.safetensors | grep '^  [!t]' | sed 's/ = 40003//; s/"dtype.*"nbytes"/... "nbytes"/'
  ! malformed: tensor data offsets overlap
  tensor @1:295+8([["name", "fine"], [... "nbytes", 8]])
  tensor @1:295+8([["name", "huge"], [... "nbytes", null], ["error", "the shape has too many elements"]])
  tensor @1:299+8([["name", "over"], [... "nbytes", 8]])
  tensor @1:307+8([["name", "short"], [... "nbytes", 12], ["error", "shape and dtype imply a different length than data_offsets"]])
```

The rules behind that output are the same in every plugin:

- **Multiply with care.** The product of a shape is computed in 128 bits with a check at each step. Too large is an answer: `the shape has too many elements`.
- **Subtract, don't add.** Not "is offset plus length beyond the end?", because the sum can wrap around, but "is the length more than what's left?"
- **Never set aside memory for a count you've only read.** Make room for what has really arrived.
- **Compare the claims.** Do the tensors overlap? Is there a gap between them that nobody mentions? Neither has to be an attack, but both are worth a line.
- **Report and go on.** One tensor is nonsense, and the others are still listed. You'd want to see them.

## When it's over too soon

Cut the file anywhere, and the parser should give all that can be known from what's left. Here's the same small model with 130, 125 and 100 of its bytes:

```console
$ for n in 130 125 100; do head -c $n model.safetensors > part.safetensors; echo "$n bytes"; pparse parse part.safetensors | grep '^  [!t]' | cut -c1-70; done
130 bytes
  tensor @1:120+8 = 40003([["name", "a"], ["dtype", "F32"], ["shape",
  tensor @1:128+2 = 40003([["name", "b"], ["dtype", "I8"], ["shape", [
125 bytes
  ! truncated: tensor data extends past the end of the file
  tensor @1:120+8 = 40003([["name", "a"], ["dtype", "F32"], ["shape",
  tensor @1:128+2 = 40003([["name", "b"], ["dtype", "I8"], ["shape", [
100 bytes
  ! truncated: the header is longer than the node
```

With five bytes missing, both tensors are still listed, along with a warning. When the header itself is incomplete, there are no tensors, because their list isn't complete either. In between, nothing is ever guessed.

## The same frame for every disk

The parsers for disks and file systems and firmware, 30 of them, are all of the third kind, and they have more in common than that. Each lists parts or files, puts files together from pieces, has names that lead nowhere, and gets disks that end too early. That's in the SDK, and a plugin says only what is special about its format.

**Partition tables and images of disks** implement the trait `Table`, which is one function: read the table, and return a `Layout`. It has the values of the root and a list of `Item`s, parts and areas, with offset and length. `Layout::gaps` adds what nobody mentioned.

**File systems** implement the trait `Volume`. Its `next` is called again and again, and each time returns some `Give`s: a value for the root, an error, or a file as a `Node`. The bytes of a node are a list of `Piece`s:

| A piece | Its bytes |
| --- | --- |
| `Disk(offset, length)` | are on the disk as they are |
| `Zeros(length)` | aren't anywhere: a hole |
| `Packed` | come out of a codec |
| `Rows` | are in a pattern, such as 2,048 of every 2,352 bytes on a CD |

One piece on the disk becomes a range. For everything else the frame asks the host for a source. If listing the pieces would mean reading a large index, a node gets an `Own` in place of them: a note with a few numbers. When somebody reads the file, `Volume::map` gets that note back and says where the bytes are.

`plugins/logfs/src/lib.rs` is the smallest complete one, with 152 lines, and `plugins/vfat` the smallest with files.

What the frame does for you, so that no plugin has to:

- It cuts pieces at the end of the disk, and says `truncated`.
- It refuses names like `..` and an empty one, and follows no directory twice.
- It writes down and reads back what it has, between the steps.
- It doesn't look into a file that is the whole disk. A damaged image can say that, and then it would have itself in it, without an end. This was found with files that were damaged at random, which is a good way to test a new parser.

## Where it is in the code

| What | Where |
| --- | --- |
| phases | `plugins/safetensors/src/lib.rs`, the function `advance` |
| a stack in the notes | `plugins/json/src/state.rs` and `lib.rs` |
| cut-off words | `plugins/json/src/lexer.rs` |
| starting over with more | `pparse-sdk/src/reads.rs` |
| notes that stay between steps | `pparse-sdk/src/live.rs`, the trait `State`: how to write them down, how to read them back |
| partition tables and images of disks | `pparse-sdk/src/disk.rs`, the trait `Table` |
| file systems | `pparse-sdk/src/fs.rs`, the trait `Volume` |
| all of it in the smallest form | `plugins/example/src/lib.rs`, 49 lines |

## Summary

A parser's knowledge has to fit into its notes, so that anyone can go on from there. Formats with a fixed order get a phase number, nested ones a stack, and webs of pointers a parser that starts over with more bytes each time. Numbers from the file are checked before they're used for anything, "not yet" isn't "never", and one bad entry doesn't take the others with it.

That's what a well-behaved plugin does. Not all of them are.

## Try it

1. Cut `model.safetensors` after 121 bytes. Before you run pparse, write down what it should say.
2. Which of the three ways would you choose for a format that's a list of records, each with its length in front? *(The first, or the third with one record at a time. There's nothing to nest.)*
3. The parser in the first example of this chapter calls itself for a list in a list. Rewrite it with a stack of its own. How would you save it halfway?
