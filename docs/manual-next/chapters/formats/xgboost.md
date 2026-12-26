# XGBoost

In 2014 the physicists at CERN did something unusual. They put the data from a search for the Higgs boson on the web, and invited everybody to do better than they could. More than 1,700 teams took part. Deep neural networks were all the rage that year, and one did win.

But when the organizers looked at who had come close, they kept finding the same tool, by a student named Tianqi Chen. It didn't have a network in it, or a single matrix. It asked questions that you could answer with yes or no. Chen and a partner were given a prize of their own for it, and in the following years it won so many competitions that people got bored.

It's called XGBoost. If a bank has turned down your loan, there's a fair chance that such a model had a say.

> **The question.** What does a model look like in a file if it isn't made of tensors, but of questions?

## Twenty questions

You know the game. *Is it an animal? Can it fly? Is it larger than a cat?* After a few answers you're there. A **decision tree** is that game, written down. At each fork there's a question about a single number, and at each end there's a verdict.

One tree isn't very smart. XGBoost has hundreds, and they work like strokes in golf. The first gets you roughly near the hole. The second doesn't start from the beginning. It starts where the ball is, and only corrects what's missing. So does the third. In the end, you add up all the strokes.

That's called **boosting**, and it's all the theory that you need to read the file.

## A whole model

`gbtree.json` has two small trees, and four features called alpha, beta, gamma and delta. It was trained on random numbers, so there's no deeper sense in it. Here's the first tree, a bit rearranged:

```python
# tree.py
import json, sys

model = json.load(open("gbtree.json"))
tree = model["learner"]["gradient_booster"]["model"]["trees"][0]
for key in "left_children", "right_children", "split_indices", "split_conditions", "default_left":
    print(f"{key:17}", *(f"{v:>6.3g}" for v in tree[key]))
```

```console
$ python3 tree.py
left_children          1      3      5     -1     -1     -1     -1
right_children         2      4      6     -1     -1     -1     -1
split_indices          0      1      1      0      0      0      0
split_conditions   0.079  0.492  -1.31 -0.463 -0.106     -0  0.483
default_left           1      1      0      0      0      0      0
```

*Where's the tree?* It's lying on its side. Each **column** is one fork or end, numbered from 0. So you read from top to bottom:

**Number 0** has its left child at 1, and its right child at 2. It asks about feature 0, alpha, and compares with 0.079.

**Number 1** goes to 3 and 4. It asks about feature 1, beta, and compares with 0.492.

**Number 3** has -1 for its children. So it's an end, a **leaf**. Then the number in `split_conditions` isn't something to compare with. It's the verdict: -0.463.

Drawn upright, it looks like this:

```text
alpha < 0.079 ?
├─ yes: beta < 0.492 ?
│        ├─ yes: -0.463
│        └─ no:  -0.106
└─ no:  beta < -1.309 ?
         ├─ yes: -0
         └─ no:   0.483
```

## Playing it through

Take a customer with alpha 0.5 and beta 0. The first tree asks: is alpha less than 0.079? No. Is beta less than -1.309? No. So we're at number 6, and the verdict is 0.483.

The second tree does the same, and gives 0.425. Together that's 0.908. Is that a probability? Not yet. The file says `binary:logistic` as its objective. That means one more step, a curve that squeezes any number into the range from 0 to 1.

Here's the complete program, with all there is to it:

```python
# predict.py
import json, math

model = json.load(open("gbtree.json"))["learner"]
row = [0.5, 0.0, 0.0, 0.0]                              # alpha, beta, gamma, delta
score = 0.0
for tree in model["gradient_booster"]["model"]["trees"]:
    n = 0
    while tree["left_children"][n] != -1:
        value = row[tree["split_indices"][n]]
        go_left = tree["default_left"][n] if math.isnan(value) else value < tree["split_conditions"][n]
        n = tree["left_children"][n] if go_left else tree["right_children"][n]
    score += tree["split_conditions"][n]
    print("leaf", n, "score so far", round(score, 3))
print("probability", round(1 / (1 + math.exp(-score)), 3))
```

```console
$ python3 predict.py
leaf 6 score so far 0.483
leaf 6 score so far 0.908
probability 0.713
```

This is a model that you can follow with a pencil. Try that with a neural network.

> **Aside.** There's usually a starting value too, the `base_score`. Here it's 0.5, and for this objective that means a probability of one half, which is a score of 0. So we could leave it out.

## The question nobody answered

What if the bank doesn't know alpha for this customer? A neural network needs a number there. A tree doesn't. `default_left` says for each fork where to go if the answer is missing. It was learned, too: the training tried both ways, and kept the better one.

That's one of the reasons why these models are so popular in the real world, where forms have gaps.

## Why lie on the side?

A tree with children in children would be the natural thing to write in JSON. XGBoost takes parallel lists: one with all left children, one with all right ones, one with all features.

Lists like these are quick. There's no jumping about in memory, and a graphics card can deal with them. And they can be stored compactly, as rows of numbers of the same kind. You've seen the format that does that well, a chapter ago: UBJSON. Since version 2.1 XGBoost uses it unless you ask for JSON.

```console
$ xxd -g1 -l 64 gbtree.ubj
00000000: 7b 4c 00 00 00 00 00 00 00 07 6c 65 61 72 6e 65  {L........learne
00000010: 72 7b 4c 00 00 00 00 00 00 00 0a 61 74 74 72 69  r{L........attri
00000020: 62 75 74 65 73 7b 4c 00 00 00 00 00 00 00 0e 62  butes{L........b
00000030: 65 73 74 5f 69 74 65 72 61 74 69 6f 6e 53 4c 00  est_iterationSL.
```

It has the same names and the same lists, with letters for markers. `{`, then `L` and eight bytes for a length of 7, then `learner`.

<figure>

![An XGBoost model: a learner with trees as parallel lists](../../diagrams/pparse/formats/xgboost.svg)

<figcaption>XGBoost: place 5 of each list belongs to fork 5.</figcaption>
</figure>

## What goes wrong

**Numbers in quotes.** `"num_feature": "4"` is a text. So are all the settings, while the data of the trees is made of real numbers. If you compare the settings of two models, turn them into numbers first: "5E-1" and "0.5" are the same thing.

**An old format without a name.** Before version 1.0 there was only a binary format of XGBoost's own, often with the extension `.model`. Some of these files start with `binf`, and some have no signature at all. Version 3.1 can't read them anymore. If you have one that matters, convert it while you still can.

**A dump isn't a model.** There's a function that prints the trees as text, starting with `booster[0]:`. It's nice for reading. XGBoost can't load it.

> **Rule.** When a value's meaning depends on another field, a table of names isn't enough. `split_conditions` is a limit in a fork, and a verdict in a leaf.

## What can you learn from it?

More than from most models. The names of the features are often in there. The limits are real values: if a tree asks "income < 23,400", then 23,400 was somewhere near the incomes in the training data. And `sum_hessian` gives a rough idea of how many examples came past each fork.

So such a file tells you something about the *people* in the data, and one should think of that before passing it on.

## Summary

A tree model is a list of trees, and each tree is a few lists side by side, one place per fork. A fork has a feature, a limit, two children, and a way to go if the value is missing. A leaf has a verdict. The verdicts of all trees are added up, and the objective says how to turn the sum into an answer.

Two others do the same thing in their own ways, and comparing them is instructive.

## Try it

1. In the first tree, which way does a customer go whose alpha is missing? *(Left, to number 1: `default_left` is 1.)*
2. Change `row` so that the first tree ends in leaf 3. *(Any alpha below 0.079, and beta below 0.492.)*

## Reference

| Field of a tree | For each fork or leaf |
| --- | --- |
| `left_children`, `right_children` | number of the child, -1 in a leaf |
| `parents` | number of the parent, 2147483647 for the root |
| `split_indices` | which feature |
| `split_conditions` | the limit, or the verdict in a leaf |
| `default_left` | 1: go left if the value is missing |
| `split_type` | 0 for numbers, 1 for categories |
| `base_weights`, `loss_changes`, `sum_hessian` | from the training |

| Place in the file | Says |
| --- | --- |
| `learner.objective.name` | how the sum becomes an answer |
| `learner.gradient_booster.name` | `gbtree`, `dart` (trees with weights) or `gblinear` (no trees) |
| `learner.learner_model_param.base_score` | the starting value |
| `learner.feature_names` | names, if there were any |
| `version` | the version of XGBoost |

This follows XGBoost's documentation, read in December 2026, and files written by versions 1.7.6 and 3.5.0.
