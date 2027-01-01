# Browsing namespaces and parse fields

The Explorer lets you browse a file by object name while keeping its parsed fields within reach.

> **The question.** Where do you look when the tensor names are useful for browsing, but you also need to inspect the file's header?

The small `compact.h5` fixture in pparse has parsed fields and named datasets.
From a folder containing that fixture, list its two branches.

```console
$ pparse-view explore compact.h5 --depth 1
compact.h5
  node-tree
  ns+hdf5:/
```

Open the same file in pparse-view and choose Explorer. Select Auto, slash, dot, Both or None in the Fold by control. The original
object names determine their addresses even when several name segments share
one folder.

A format with both named objects and other parsed fields has two branches.
The italic *node-tree* opens the complete parse, including headers, metadata
and the named objects. The namespace branch groups the named objects for
browsing. Both appearances select the same parse node. The address bar copies
the same unipath from either appearance.

Click a breadcrumb to select that parse level. Ctrl+L edits the address.
Enter locates an address already present in the parse. A failure appears
in the status area and keeps the current selection.

For a terminal, run `pparse-view tui explorer FILE`. Use arrows to move,
Enter to open, Backspace to go up, f to change folding, Ctrl+F to find a name,
Ctrl+L to enter an address and y to copy the selected address.

For scripts, `pparse-view explore FILE --json --depth 2` writes one JSON
record per entry. Each record contains its depth and its Explorer entry.
Use `--fold none` for a flat namespace. The command reads the current parse
and lists entries up to the requested depth.
