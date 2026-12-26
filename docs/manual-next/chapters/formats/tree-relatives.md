# More trees

After XGBoost had won everything there was to win, the large companies took an interest. Microsoft brought out LightGBM in 2016, and Yandex in Russia published CatBoost in 2017, after using something like it for years to sort its search results.

All three grow trees that correct one another. But each has its own opinion on what a tree should look like, and you can see it in the file.

> **The question.** What changes in a file when the trees grow differently?

## LightGBM: the longest branch first

XGBoost normally grows a tree floor by floor. LightGBM looks for the one leaf where a split helps most, and splits that. So its trees are lopsided, with a long branch here and a short one there.

And it writes them into a text file. Not JSON, just lines. Here's the first tree of a small model:

```console
$ sed -n '/^Tree=0/,/^leaf_value/p' regression.txt | cut -c1-90
Tree=0
num_leaves=4
num_cat=0
split_feature=1 0 0
split_gain=127.023 59.5727 36.3131
threshold=-0.18119258501855154 0.2389173505790024 -0.61684718748731704
decision_type=2 8 8
left_child=2 -2 -1
right_child=1 -3 -4
leaf_value=-0.45287622372433545 -0.25626272040635484 -0.098712856821893236 -0.314163400051
```

You can read it with what you know: features, limits, children. But there's something odd about the children. They're *negative*.

A tree with four leaves has three forks. XGBoost numbers them all in one row, from 0 to 6. LightGBM has two rows, one for the forks and one for the leaves. A child that's 0 or more is a fork. A negative one is a leaf, counted -1, -2, -3. So -1 is leaf 0, and -3 is leaf 2.

Then comes `leaf_value`, one for each leaf. There's no field here with two meanings. That's tidier. In exchange you have to know about the trick with the minus sign.

> **Aside.** Why isn't leaf 0 simply written as -0? Because there's no such number. In a computer's whole numbers, -0 and 0 are the same. The -1 comes from turning over all bits of 0.

At the beginning of the file there's a line that looks harmless:

```console
$ grep -a tree_sizes regression.txt
tree_sizes=482 489
```

These are the lengths of the trees in bytes. So a program can jump straight to tree 500, and several can read at once. It's a table of contents in a text file.

But woe betide you if you open the file in an editor and tidy it up. One more space, and all jumps go wrong. The file *looks* as if it could be edited.

At the end are the settings of the training, and sometimes a line `pandas_categorical:` with the values that a column could have.

<figure>

![A LightGBM file: a header, one block of lines for each tree, and the parameters](../../diagrams/pparse/formats/lightgbm.svg)

<figcaption>LightGBM: a text with a table of contents.</figcaption>
</figure>

## CatBoost: everyone gets the same question

The "Cat" stands for *category*. CatBoost was made for data with words in it: cities, brands, professions. Others need them turned into numbers beforehand. CatBoost does that itself, and has to store how.

Its trees are the oddest of the three. On each floor, *every* fork asks the same question. A tree with three floors has only three questions, and always eight leaves.

That seems wasteful. But look what you get for it. Three answers, yes or no, are three bits: 1, 0, 1. And three bits are a number from 0 to 7, which is the number of the leaf. No walking from fork to fork, no children to store. You ask three questions, and you know the place.

So in the file there are no children. There's a list of all questions, a list that says how many belong to each tree, and a long list of leaf values:

```console
$ xxd -g1 -l 32 regression.cbm
00000000: 43 42 4d 31 e0 19 00 00 10 00 00 00 00 00 0a 00  CBM1............
00000010: 10 00 04 00 08 00 0c 00 0a 00 00 00 28 00 00 00  ............(...
```

It starts with `CBM1`. Then come four bytes with a length, and then a FlatBuffers file. (If your trees are allowed to be irregular, there are extra lists for that, too.)

<figure>

![A CatBoost file: a signature, a size, a FlatBuffers core and extra parts](../../diagrams/pparse/formats/catboost.svg)

<figcaption>CatBoost: tree sizes and start offsets cut the long lists into trees.</figcaption>
</figure>

There's also a place for texts, and CatBoost is talkative. The complete settings of the training are in there, an ID, and the error after each round:

```console
$ strings -n 8 regression.cbm | grep -o '"learn_metrics_history":.*' | cut -c1-120
"learn_metrics_history":[{"RMSE":1.0607677188015994},{"RMSE":0.8596285588797868},{"RMSE":0.7525116590080331}],"test_best
```

You see how the error went down in three rounds: three trees.

## Side by side

| | XGBoost | LightGBM | CatBoost |
| --- | --- | --- | --- |
| Grows | by floors | the best leaf first | by floors, one question each |
| File | UBJSON or JSON | text | FlatBuffers in a wrapper |
| Children | one row for all | negative for leaves | none: the answers *are* the place |
| Leaf values | in `split_conditions` | in `leaf_value` | in `LeafValues` |
| Starts with | `{L` or `{"learner"` | `tree` | `CBM1` |

All three can be found as pickles as well, when somebody saved the Python object. Then you'll find the same content *inside* of the pickle, as a block of bytes or a text.

## Summary

The shape of the tree decides the shape of the file. Regular floors make it easy to leave out the children. Lopsided trees need them, and a way to tell forks from leaves. In all three, a tree is spread over several lists that belong together place by place.

These were models that you can almost read aloud. The next ones have been made for a machine, and only for one.

## Try it

1. In LightGBM, a fork has the children 2 and -4. Where do you go? *(Left to fork 2, right to leaf 3.)*
2. A CatBoost tree has six questions. How many leaf values does it need for one output? *(64.)*

## Reference

| LightGBM, per tree | Is |
| --- | --- |
| `num_leaves` | leaves; there's one fork fewer |
| `split_feature`, `threshold` | question of each fork |
| `decision_type` | bits: 1 category, 2 missing goes left, then how "missing" is defined |
| `left_child`, `right_child` | a fork, or a leaf as -(number + 1) |
| `leaf_value` | verdicts |
| `shrinkage` | how much the tree was scaled down (already done in the values) |

| CatBoost, in `ModelTrees` | Is |
| --- | --- |
| `TreeSplits` | all questions, tree after tree |
| `TreeSizes`, `TreeStartOffsets` | which of them belong to which tree |
| `LeafValues` | 2 to the power of the tree's size, for each output |
| `FloatFeatures` | features with their limits |
| `Scale`, `Bias` | the last step of the sum |

This follows the source code of both, read in December 2026.
