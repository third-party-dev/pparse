# How to read this book

You need to be able to read a little Python and to run a command in a terminal. You don't need to have
seen the inside of a binary file before. Bytes, offsets and tensors are each explained at the point where
they are first needed.

You'll also meet some people along the way: an engineer who tried to end a war about eggs, a programmer who
learned a secret protocol by pretending to sit in a French café, and a dinosaur with its thumb on its nose. Formats
are made by somebody, usually in a hurry and for a good reason, and they're much easier to remember once you know the reason.

Every command in this book was run, and what follows it is what it printed. A line with `...` marks a cut.
Most of the sample files are toys, small enough to print whole, and each chapter comes with the script that
makes its own. Chapters on file formats end with a reference section, which you can skip until the day you have a
real file open.

## Reading the pages

A file printed as numbers is called a **hex dump**, and there are many of them here. The parts under
discussion are marked in both columns, and a key below the dump names them:

```hexdump 0-3=a_first_part 4-15=a_second_part
00000000: 67 6f 6f 64 20 6d 6f 72 6e 69 6e 67 2c 20 79 6f  good morning, yo
00000010: 75                                               u
```

Four kinds of box appear in the text, and each always means the same thing.

> **The question.** What a chapter sets out to answer. It comes right after the first lines, which say what the chapter is about, and the
> summary answers it.

> **Rule.** A principle to take away. It only appears after the case that earned it.

> **Story. Something that happened.** Where an idea came from, or what went wrong once. True as far as it could be checked.

> **Aside.** True, interesting, and safe to skip.

## Which parts to read

The parts build on each other, but you don't have to read all of them. If you only want to use the tools, you can stop before the last part, *For developers*. It's about how they're built inside: the design, a walk
through the components, and a map of the code. Read it if you want to change something, or if you like to know what's behind the panel.
