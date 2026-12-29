# Bytes, numbers and hex dumps

A file is a row of bytes, and everything in a model file has to be written with them: names, sizes, and billions of weights. This chapter shows how text, whole numbers and
fractions become bytes, and how to read them back from a **hex dump**, a file printed as numbers. Every later chapter prints dumps, so this is the one to
read first if you've never seen one.

> **The question.** How does a row of bytes become the number 1000, or minus two, or 0.1? And given only the bytes, how can you tell which one was meant?

## One wheel of the odometer

An old car has an odometer, a row of little wheels that counts the miles. Each wheel has ten digits. When one
has gone all the way around, it returns to 0 and nudges its neighbor on by one.

A **byte** is a wheel with 256 positions, 0 to 255. That is the only thing a file is made of. To count
further, take several and let them nudge each other: two bytes reach 65,535, and four reach a little under 4.3
billion.

It's awkward to write a wheel with 256 positions in ordinary digits, because 256 isn't a power of ten. It is 16 times 16, though.
With sixteen digits instead of ten, every byte takes exactly two of them. This is **hexadecimal**, or hex, and it
borrows the letters `a` to `f` for the digits after 9:

| Decimal | 0 | 9 | 10 | 15 | 16 | 100 | 255 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Hex | `00` | `09` | `0a` | `0f` | `10` | `64` | `ff` |

You don't need to be quick at this. Nobody checks out groceries in hex. It's enough to know that `10` is sixteen, that
`ff` is a byte with every wheel at its last position, and that Python will do the rest: `0x3e8` gives 1000 and
`hex(1000)` gives `0x3e8`.

## A file with four secrets

Here is a file of 19 bytes. Somebody put a word and four numbers in it, and didn't leave a note.

```console
$ xxd -g1 mystery.dat
00000000: 73 63 6f 72 65 e8 03 00 00 00 00 03 e8 fe ff cd  score...........
00000010: cc cc 3d                                         ..=
```

On the left is the **offset** of each line, the number of bytes before it. In the middle are the bytes, and on the right the same
bytes shown as text. A dot stands for a byte that isn't a character one can print. This view is called a **hex dump**,
and you'll be seeing a lot of it.

The word gives itself away: `73 63 6f 72 65` is "score". Text is the easy part of any file, because there has been a
common agreement since the 1960s that 65 is `A` and 97 is `a`. Most text today uses an extension of that agreement called **UTF-8**, where
the plain English letters kept their old numbers.

The remaining 14 bytes don't give themselves away. Here is where one thing ends and the next begins:

<!-- $ xxd -g1 mystery.dat -->
```hexdump 0-4=text 5-8=first_number 9-12=second_number 13-14=third_number 15-18=fourth_number
00000000: 73 63 6f 72 65 e8 03 00 00 00 00 03 e8 fe ff cd  score...........
00000010: cc cc 3d                                         ..=
```

## Which end first?

The first number is `e8 03 00 00`. The second is `00 00 03 e8`. Those are the same wheels in opposite order, and that is no
accident: both of them are 1000.

In the second, the bytes stand the way you would write them, largest part first: `03 e8` is 3 times 256, plus 232. That
order is called **big-endian**. In the first, the smallest part comes first, and it's called **little-endian**. An odometer
read from right to left still shows the same distance, provided that you know which way to read it.

*Why would anyone put the small end first?* It has a small advantage for the hardware, since adding starts at the small end, as it does on paper.
The real answer is that both work, different companies chose differently, and then they had to talk to each other.

> **Story. The war over the egg.** In *Gulliver's Travels*, the empire of Lilliput has fought for years about whether a boiled egg is
> to be opened at the big end or the little end. On April 1, 1980, the engineer Danny Cohen published a note about byte order
> with the title "On Holy Wars and a Plea for Peace". "This is an attempt to stop a war," it begins. Cohen called
> the two camps Big-Endians and Little-Endians, after Swift, and the names stuck. The war went on.
> The advice was that agreeing on an order matters more than which order you agree on.

In practice little-endian has won on the machines you're likely to own, and nearly all model formats use it. You'll still
meet the other order in files that began on older systems, and one of them sometimes turns up in the middle of
a little-endian file.

## Numbers below zero

The third number is `fe ff`. Little-endian, so it's hex `fffe`, or 65,534. Except that the file's author swears it's minus two.

Picture the odometer again, at 00000, and drive one mile backwards. It shows 99999. If you agree in advance that the upper half of
the range stands for distances driven in reverse, then 99999 is minus one and 99998 is minus two. That is
exactly how computers do it, and it's called **two's complement**. In two bytes `ff ff` is -1, and `fe ff` is -2.

The price is half of the range. Four bytes can count to 4,294,967,295, but if half of the positions stand for negative numbers, they
stop at 2,147,483,647.

That number once made headlines. In December 2014 YouTube announced that a pop video, *Gangnam Style*, had outgrown its view counter. "We never thought a video would be watched
in numbers greater than a 32-bit integer," the company wrote, "but that was before we met PSY." Nothing had stopped working, since the counter had been given more room
months before. But the limit was real, and now you can see why it's that number and no rounder one: four bytes, with half of the positions set aside for negative
numbers. A counter of views has no use for those, but a signed integer is what programmers reach for by habit.

## Numbers with a point

The last four bytes are `cd cc cc 3d`, and they stand for 0.1.

A **float** works like scientific notation. Instead of 0.00000123 one writes 1.23 × 10⁻⁶: a few digits, and a separate
note about where the point goes. A 32-bit float has one bit for the sign, eight for the position of the point and
23 for the digits. Everything is in powers of two instead of ten.

That has a consequence you can see in the dump. One tenth can't be written exactly in powers of two, just as one third can't be
written exactly in decimal, where it turns into 0.3333 and never ends. The repeating `cc cc` is that tail, cut off where the room ran out. So
the file doesn't quite contain 0.1:

```console
$ python3 -c "import struct; print(struct.unpack('<f', bytes.fromhex('cdcccc3d'))[0])"
0.10000000149011612
```

Nothing is broken. This is as close as four bytes get, and it's why you should never be surprised by a stray digit at
the end of a weight.

You'll see one float more than any other: 1.0, which is `00 00 80 3f`. When every fourth byte of a dump
falls between `3c` and `3f` or between `bc` and `bf`, you're almost certainly looking at weights. Those are the last bytes of numbers from about
0.01 to 2 and from -0.01 to -2, where most weights live.

## The bytes don't say

Now the uncomfortable part. Suppose there were no note at all about `cd cc cc 3d`. Is it 0.1? All of these are just as
valid:

```python
# readings.py
import struct

raw = bytes.fromhex("cdcccc3d")
for name, code in [("float", "<f"), ("whole number", "<I"), ("the same, big-endian", ">I"),
                   ("two small numbers", "<hh"), ("four bytes", "4B")]:
    print(f"{name:22}", *struct.unpack(code, raw))
```

```console
$ python3 readings.py
float                  0.10000000149011612
whole number           1036831949
the same, big-endian   3452750909
two small numbers      -13107 15820
four bytes             205 204 204 61
```

All five answers are correct. The meaning isn't in the bytes. It's in an agreement between whoever wrote the file and whoever reads it, and that
agreement is what we call a **file format**.

> **Rule.** Bytes have no type. Every number you read out of a file is a number only because some rule told you
> how to read it, so always know which rule that was.

This is why the rest of this book is mostly about formats, and also why guessing from a dump is a skill and not a lookup. Text that reads like words,
floats that fall between -2 and 2, lengths that match what follows: a reading that makes sense many times in a row is
probably the right one.

## Summary

A byte is a number from 0 to 255, written as two hex digits. Larger numbers take several bytes, in one of two orders. Negative
numbers use the top half of the range, and fractions use a scientific notation in powers of two. Given only the bytes, you
can't tell which was meant. You need the format, or a very good guess.

One float is easy enough now. A model has billions of them, though, and they aren't in a heap. They stand in
rows and columns, and in the file the rows and columns are gone. Getting them back is next.

## Try it

1. What are `2a 00` and `00 2a`, if both are little-endian? *(42 and 10,752.)*
2. A dump shows `ff ff ff ff`. Give two whole numbers it could be. *(4,294,967,295 or -1.)*
3. Find the bytes of 2.0 with Python. Which one of them differs from 1.0, and by how much? *(`struct.pack("<f", 2.0).hex()` gives `00000040`, so two of them do: `80 3f` became `00 40`. As one little-endian
   number, that's a step of a single bit in the note about the point.)*
