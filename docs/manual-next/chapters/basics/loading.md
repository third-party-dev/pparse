# Why not just load it?

At the back of the shelf in a shared kitchen stands a jar without a label. It might be honey. There is one quick way to find out, and
most of us know better than to use it.

Early in 2025 the security firm ReversingLabs described two such jars. They were models on Hugging Face, the site where
most of the world's open models are shared, and the automatic scanner there hadn't marked them as unsafe. Inside
each was a small program that opened a connection to somebody else's computer and handed over control. You didn't have to run
the model for that to happen. You only had to load it.

> **The question.** Every format has a library that opens it in one line. When is that line fine, when is it dangerous, and
> what can you learn from a file without it?

## Loading is running

For a long time the usual way to save a Python model was **pickle**, a format that comes with the language. Pickle can save nearly any object,
which is why everyone liked it. It manages that with a trick: it doesn't store the object. It stores instructions
for building the object again. To load a pickle is to follow the instructions, and one of the things they can say is
*call this function*.

Here is a harmless one. It claims to be a small dictionary of weights:

```console
$ python3 -c "import pickle; print(pickle.load(open('jar.pkl', 'rb')))"
Hello! This file is now running code.
{'weights': [0.1, 0.2], 'note': None}
```

That first line of output didn't come from the command. It came out of the file. In place of `print`, the file could have named any function that Python
can find, including the ones that delete folders or start programs. The Python manual doesn't mince words
about it. The page on pickle opens with a red box that says never to unpickle data from someone you don't trust.

The two models from the beginning had a further twist. Their pickles were broken on purpose, partway through. Loading them ended in an error, and
that was part of how they got past the scanner. But pickle follows its instructions as it reads them. By the time it reached the
broken part, the harmful instruction had long been carried out.

> **Aside.** PyTorch has fought back. Its loader has an option, `weights_only`, that refuses all but a short list of
> functions, and since version 2.6 that's the default. It's a real improvement and still not a wall. In
> April 2025 a flaw was published that got around the option in all versions up to 2.5.1.

## Reading isn't running

A recipe can be read without cooking it. Here is the same file with pparse, which reads the instructions
and never follows them:

```console
$ pparse parse jar.pkl | sed -n '/^  value/,$p'
  value
    object
      member = "weights"
        array
          float = 0.1_3
          float = 0.2_3
      member = "note"
        array = "call"
          global = 40003([["module", "__builtin__"], ["name", "print"]])
          array = "tuple"
            string @1:80+37 = "Hello! This file is now running code."
```

There's the dictionary, there are the two weights, and there is the surprise: something that would be a `call` of `print`
with a sentence to print. (The `_3` after a number only says that it was stored in eight bytes.) pparse writes down that the file *asks* for a call. Nobody gets called.

This is what security people call **static analysis**: studying a thing without setting it off. The opposite, dynamic analysis, is to
run it somewhere safe and watch. Both are useful. But only one of them can be done to a file you found
five minutes ago, on the laptop that also has your email on it.

## It isn't only about villains

Most files you'll open weren't made by criminals, and there are duller reasons not to reach for the loader. You'll
probably meet these more often.

**You don't have the kitchen.** A pickled model names the classes it was built from, and loading it needs those classes, in about the right
version. A model saved by a research project in 2019 may need a library that no longer installs. The numbers in it are fine, and
reading them takes nothing but the format.

**It doesn't fit.** A loader usually wants the whole model in memory. If you only want to know which tensors are in a 200 GB
file, that's a lot of memory to rent for a list of names.

**It's broken.** A download stopped at 90%. Loaders are built to give you a working model, so without all of it they
give you nothing. But 90% of the tensors are in there, whole and readable.

**You want to know what's really in there.** A loader's job is to hide the file from you. It will quietly convert, rename, skip what it
doesn't know and fill in what's missing. That's a kindness when you want to use a model, and a problem when you want to
examine one.

## What reading can't do

It would be wrong to stop here, because the loader knows things that a reader of files doesn't. Reading won't tell you how well a model answers, whether it's
biased, or whether it was trained to misbehave when it sees a certain phrase. Those are questions about behavior, and to
answer them the model has to run.

Nor is a file harmless just because nothing in it can run. The weights themselves could be poisoned, and the program that uses them might
have flaws of its own. What reading gives you is knowledge about the file: what's in it, what it asks for, whether it agrees with itself, and how it differs from
another. Quite often that's all you wanted. When it isn't, you'll at least choose the next step knowing what's in the jar.

> **Rule.** Read first, run later. What you learn by reading costs nothing and commits you to nothing.

## Summary

The one line is fine for a file you made yourself or got from someone you trust, in a format that can only hold data. It's dangerous when the format can
hold instructions, and pickle can. Reading the file as data gives you its contents without following them. It also works
when the original software is gone, when the file is too large and when part of it is missing.

That last claim ought to sound suspicious. How do you read a file that's too large for memory, or one that has a hole in it? Programs normally fall
over at that point. Part 2 is about a parser that was designed not to.

## Try it

1. Python comes with a tool that prints the instructions of a pickle without following them. Try `python3 -m pickletools jar.pkl` and find the
   instruction that names the function, and the one that calls it. *(`GLOBAL` and `REDUCE`.)*
2. Name one question about a model that reading can answer and running can't, and one the other way around.
