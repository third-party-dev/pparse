# More objects on disk

Every programming language gets there sooner or later. Somebody has an object in memory, wants it back tomorrow, and asks why the language can't take care of that. So Python got pickle, Java got `Serializable`, and Lua's Torch wrote its own. Each was convenient. And each found out, some years on, that convenience had left a window open.

This chapter is about the models that were stored like this. Many of them aren't neural networks. They are decision trees, forests and regressions, the kind that decide in a bank or a hospital, and they tend to stay in service for a long time.

> **The question.** What does a model look like when it's stored as the objects of a program? And what do you need to know to read it?

## Python: scikit-learn

If you've ever trained a random forest, you've used **scikit-learn**. It has no file format. Its documentation says to use pickle, so a scikit-learn model is a pickle of the model object.

<figure>

![A scikit-learn model: a pickle with a class, settings and learned arrays](../../diagrams/pparse/formats/sklearn.svg)

<figcaption>scikit-learn: the class says what it is, and a dictionary has the rest.</figcaption>
</figure>

There's a lovely convention that helps the reader. Everything you *set* has a plain name, such as `n_estimators`. Everything the model *learned* ends with an underscore: `coef_`, `classes_`, `feature_importances_`. So you can separate the settings from the knowledge just by looking at the names.

There's also `_sklearn_version`. Mind it. The classes change from one version to the next, and an old model in a new version may fail, or worse, work a little differently.

## Python: joblib

Pickle isn't good with large arrays. **joblib** is a small library that does something about it, and scikit-learn users love it.

<figure>

![A joblib file: a pickle interrupted by raw arrays](../../diagrams/pparse/formats/joblib.svg)

<figcaption>joblib: the leaflet is interrupted by the bags.</figcaption>
</figure>

It writes a pickle until it reaches an array. Then it puts down a note with the shape and type, and right after it the raw bytes, *in the middle of the pickle*. Then the pickle goes on. Python's own `pickle` can't read that, since it takes the weights for instructions. A reader has to know what the note means, and jump over the bytes.

The whole may be compressed. So a `.joblib` file can start like a pickle, or like gzip, zlib, bzip2, xz or LZ4.

## Python: Lasagne

**Lasagne** was a library for neural networks on top of Theano, in the years when both were popular. It had no format either. What you find today are pickles of `NeuralNet` objects, from a helper called nolearn.

<figure>

![A Lasagne network: a pickle of a NeuralNet object](../../diagrams/pparse/formats/lasagne.svg)

<figcaption>Lasagne: layers, each with its W and b.</figcaption>
</figure>

To load one you'd need Theano, which is hardly maintained, in the right version, with the right Python. To *read* one you need nothing of the kind. It's a good example of why it pays to have a reader that doesn't need the original program.

## Lua: Torch7

The ancestor of PyTorch had its own way of storing objects, and it's quite pretty. A `.t7` file is one value. In front of each value is a number that says what it is: 1 is a number, 2 a text, 3 a table, 4 a Torch object, 5 is yes or no.

<figure>

![A Torch7 file: tagged values, tensors and storages](../../diagrams/pparse/formats/torch.svg)

<figcaption>Torch7: a tensor has sizes, strides and an offset, and points to a storage. You know that from PyTorch.</figcaption>
</figure>

You'll recognize a tensor at once. Storage, offset, sizes and strides: PyTorch inherited all of it.

There's no signature. A typical file starts with `04 00 00 00 01 00 00 00`, for "a Torch object, and it's number 1". Whether whole numbers have four or eight bytes depends on the computer that wrote the file, and the file doesn't say. The reader has to try. There's also a text version of the same thing.

## Java: serialized objects

Java stores objects with a signature that you'd better remember: `AC ED 00 05`. Security people know it by heart, since it has caused them much work.

<figure>

![Java serialized objects: a header and tokens](../../diagrams/pparse/formats/java-serialization.svg)

<figcaption>Java: every token begins with a byte from 70 up. 73 is an object, 74 a text, 75 an array, 71 "the same as before".</figcaption>
</figure>

It's better behaved than pickle. The file can't name a function to call. It can only name classes, and give values for their fields. But a class may bring its own code for being read, and Java runs that. With the right classes, in the right order, one could build a chain that ends with a command. In 2015 this was shown for Apache Commons Collections, a library that a great many Java programs contain, and a long season of repairs began.

There's a second difficulty for the reader. When a class writes its own bytes, only that class knows what they mean. A general reader can say how many there are, and not much more.

**Weka**, a workshop for machine learning from the University of Waikato in New Zealand, stores its models this way.

<figure>

![A Weka model: a classifier and the header of its training data](../../diagrams/pparse/formats/weka.svg)

<figcaption>Weka: first the classifier, then a description of the data it was trained on, with the names of all columns.</figcaption>
</figure>

The second part is worth a look. It's the training data's heading without the data. The names of the columns alone often tell you what a model is for.

## What to do with an object file

They all ask the same of you, whatever the language:

1. **Don't load it to see what it is.** Read it.
2. **List the classes.** They're the best description you'll get: `weka.classifiers.trees.J48`, `sklearn.ensemble._forest.RandomForestClassifier`, `nn.Sequential`.
3. **Look for the arrays.** In each of these formats there's an array type with a shape, a type and bytes.
4. **Look for a version.** The objects only make sense with the program that wrote them.

## Summary

A model that's stored as objects has names of classes, values of fields, and arrays among them. To read it, you need to know how the language writes objects, and what the classes mean. The first is a format like any other. The second is only in the program, and that's why such files don't age well.

Two of the formats in this chapter could be wrapped in a compressed file, and PyTorch came in a ZIP. Time to look at the wrapping paper.

## Try it

1. A file starts with `1f 8b`, and is called `j48.model`. What would you do? *(Unpack it with gzip, and look for `ac ed 00 05`.)*
2. In a scikit-learn pickle you find `max_depth` and `tree_`. Which one was learned? *(`tree_`.)*

## Reference

| Format | Starts with | Extensions | Arrays |
| --- | --- | --- | --- |
| scikit-learn | a pickle | `.pkl`, `.joblib` | NumPy, in the pickle or as joblib does |
| joblib | a pickle, or a compressed file | `.joblib`, `.pkl` | raw, after `NumpyArrayWrapper`; padded with `FF` to 16 bytes since 1.2 |
| Lasagne | a pickle | `.pkl` | NumPy, in the pickle |
| Torch7 | `04 00 00 00` or `03 00 00 00`; text version `4` and a line break | `.t7`, `.net` | storages |
| Java | `AC ED 00 05` | `.ser`, `.model` | tokens `75`, large end first |
| Weka | as Java, or gzip | `.model` | fields of the classifier |
