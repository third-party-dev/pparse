# JSON

In April 2001, two people at a small company wanted to send some data from a web server to a browser, without loading the page again. Douglas Crockford and Chip Morningstar had an idea. A browser can already read JavaScript. So why not send the data as a piece of JavaScript?

The first message didn't work. One of the names in it was `do`, and in JavaScript `do` is a reserved word. They could have made a list of names that nobody may use. Instead they decided that *all* names go in quotes, and the matter was settled for good.

That's how many of the rules of JSON came about. Crockford never claimed to have invented it. It was a discovery, Crockford says, since it had been there all along.

> **The question.** JSON is meant for people to read. What do you need to know when a *program* reads it, and it decides where the weights are?

## You can read it already

Here's a complete file:

```console
$ cat toy.json
{"name": "toy", "w": [1.0, 2.5e-3], "w": [7]}
```

Curly brackets hold pairs of names and values, and square ones hold lists. There are texts, numbers, `true`, `false` and `null`, and nothing else. The whole grammar fits on a business card, and Crockford did have such a card.

You've met JSON in every other chapter: as the header of Safetensors, in the attributes of HDF5, as `config.json`, in Zarr. It's the usual language for whatever goes *around* the weights.

It's rarely the language of the weights themselves, and there's a good reason. The number 0.0025 takes 4 bytes as a float, and 6 as text. With all its digits, a float needs about 12. Reading it means multiplying by ten again and again. For a setting that doesn't matter. For ten billion weights, it does.

## Where simple things get complicated

JSON looks as if nothing could go wrong. That's what makes the following interesting.

### The same name twice

Did you see it? `toy.json` has `w` two times. Is that allowed?

The standard says that names *should* be unique, and that if they aren't, the behavior is "unpredictable". So everybody does what they like. Python takes the last one:

```console
$ python3 -c "import json; print(json.load(open('toy.json')))"
{'name': 'toy', 'w': [7]}
```

Other programs take the first, and some refuse. If one program checks a file and another uses it, they may have seen different things. You know the pattern from the ZIP with two lists.

pparse keeps both, and says that there's a conflict:

```console
$ pparse parse toy.json | cut -c1-110
node @1:0+45
  object @1:0+45
    member @1:1+13 = "name"
      string @1:9+5 = "toy"
    member @1:16+18 = "w"
      array @1:21+13
        float @1:22+3 = 1.0_3
        float @1:27+6 = 0.0025_3
    member @1:36+8 = "w"
      array @1:41+3
        int @1:42+1 = 7
```

The Safetensors format forbids double names expressly, and now you know what for.

### How large can a number be?

JSON doesn't say. JavaScript turns every number into a 64-bit float, and that has room for whole numbers up to about 9 quadrillion. Beyond that, neighbors become the same:

```console
$ python3 -c "import json; print(json.loads('9007199254740993', parse_int=float))"
9007199254740992.0
```

The file said ...993, and we got ...992. For the offset in a file it's never mattered so far. For a checksum or an ID that somebody stored as a number, it matters every time.

### NaN

A training that goes wrong produces `NaN`, "not a number", and it can end up in a setting or a statistic. JSON has no way to write that. Python writes `NaN` all the same, without quotes, and reads it again. Other programs stop at that point and complain. The file isn't JSON, strictly speaking, even if it's called so.

### Brackets in brackets

A file with a hundred thousand opening brackets and nothing else is 100 KB in size. Many readers open each bracket by calling themselves again, and after some thousands of those, the program falls over. That's an old way of bringing a server to its knees. Python has a limit, and so has pparse.

> **Rule.** Simple to read isn't the same as simple to agree on. Where a standard says "should", programs will differ.

## Text, but where?

pparse doesn't only give you the values. It says where each is in the file:

```console
$ pparse get 'toy.json#ns+json:/name'
string @1:9+5 = "toy"
$ pparse get 'toy.json#ns+json:/w'
array @1:41+3
  int @1:42+1 = 7
```

Which of the two `w` did you get? *(The last, as in Python.)*

*What's a position good for in a text?* You can show the exact place that somebody should look at. And when the JSON is a list of a million numbers, you can find it without reading it into memory.

A text also has room for things that no value shows: spaces, line breaks and the order of the names. Two files can say the same and differ in every line. So if you want to know whether two models have the same settings, compare the values, and not the files.

## Which JSON is it?

As `.json` can be anything, you go by the names at the top level. Here are a few you'll meet:

| Names | It's |
| --- | --- |
| `architectures`, `model_type`, `hidden_size` | the `config.json` of a Hugging Face model |
| `metadata`, `weight_map` | the index of a model in several Safetensors files |
| `learner`, `version` | an XGBoost model |
| `nodes`, `arg_nodes`, `heads` | a graph from MXNet or TVM |
| `format`, `generatedBy`, `modelTopology` | TensorFlow.js |
| `version`, `truncation`, `added_tokens`, `model` | a `tokenizer.json` |
| `zarr_format` | Zarr |
| `engine_kind`, `fpmath_mode`, `graph` | a graph that Intel's oneDNN has written out |

<figure>

![A JSON file: an object with names and values](../../diagrams/pparse/formats/json.svg)

<figcaption>JSON has no signature. It has an opening bracket, and good manners.</figcaption>
</figure>

## Summary

For a program, JSON has a few traps under a friendly surface. Names can come twice, large numbers lose their last digits, `NaN` isn't allowed and appears nevertheless, and deep nesting can knock over a reader. If a JSON text decides what's done with the rest of the file, the reader has to be stricter than the standard.

And since many like the idea of JSON, and not its size, there's a whole family that says the same in binary.

## Try it

1. Which values can a JSON text have on its own, without brackets? *(Any of them. `42` is a complete JSON file.)*
2. Is `{"a": 1,}` valid? *(No. The comma at the end is allowed in Python and JavaScript, and not in JSON.)*

## Reference

| Thing | Written as |
| --- | --- |
| object | `{"name": value, …}` |
| list | `[value, …]` |
| text | `"…"`, with `\n`, `\"`, `\\`, `\u0041` for special characters |
| number | `-12.5e3`, with no zero in front, no `+`, no hexadecimal |
| others | `true`, `false`, `null` |

The encoding is UTF-8. Current standard: RFC 8259, read in December 2026.
