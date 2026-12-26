#!/usr/bin/env python3
"""Load a pparse store dump into a Python object graph, to explore interactively.

    python3 -i explore_graph.py FILE [--plugins DIR] [--depth N]   # runs `pparse parse FILE --dump json`
    python3 -i explore_graph.py --dump store.json                  # or reads a saved dump

Then, in the prompt:

    g.root                      # the root Node
    g.root.children             # list of Nodes (parent -> children is built from the parent field)
    g.node(15)                  # a node by id
    g.find(kind="member")       # every node of a kind (also: value=, loaded=, failed=)
    n.parent, n.children, n.path(), n.span, n.value, n.state, n.parser, n.thunk, n.errors
    n.text()                    # the source bytes of n.span (needs the file; sources of kind "file")
    n["key"], n[0]              # walk down: a key of an object, the name of an archive's entry, or a position;
                                # gives a Node. What was parsed from an entry is inside it, so in a checkpoint
                                # g.root[0]["torch/data.pkl"]["weight"] goes on into the pickle
    n.keys(), len(n)            # the keys of an object; how many items or children
    n.to_python()               # the node as plain Python data (dict/list/scalars); last duplicate key wins.
                                # A root with several parts is a list of them; an entry with a parsed
                                # document has it as "content" beside its own fields
    g.show()                    # indented tree

Only the standard library is used. The JSON dump loses CBOR types: a big integer is a plain int and a
decimal fraction is a float. Use `--dump diag` yourself if you need the exact encoding.
"""
import json
import os
import subprocess
import sys
from urllib.parse import unquote, urlparse


class Source:
    def __init__(self, row):
        (self.id, self.generation, self.unipath, self.kind, self.end,
         self.verification, self.derivation, self.holes, self.checkpoints) = row

    @property
    def path(self):
        u = urlparse(self.unipath)
        return unquote(u.path) if u.scheme == "file" else None

    def __repr__(self):
        return f"<Source {self.id} {self.kind} {self.unipath} end={self.end}>"


class Overlay:
    def __init__(self, g, row):
        (self.kind, target, by, self.detail, self.source,
         self.source_order, self.emission_order) = row
        self.target_ref, self.by_ref, self._g = tuple(target), tuple(by), g

    @property
    def target(self):
        return self._g.nodes.get(self.target_ref[0])

    @property
    def by(self):
        return self._g.nodes.get(self.by_ref[0])

    def __repr__(self):
        return f"<Overlay {self.kind} node {self.by_ref[0]} over node {self.target_ref[0]}>"


class Node:
    def __init__(self, g, row):
        (self.id, self.generation, parent, self.ordinal, self.kind, span, parser,
         self.state, self.value, self.loaded, self.truncated, self.failed, self.required) = row
        self.graph = g
        self.parent_id = parent[0] if parent else None
        self.span = tuple(span) if span else None  # (source id, offset, length)
        self.parser = tuple(parser) if parser else None  # (id, version, digest)
        self.children = []
        self.thunk = None  # (init-state, span, required) while the node is unloaded
        self.errors = []
        self.overlays_on = []  # overlays that name this node as their target
        self.overlays_by = []  # overlays this node emitted

    @property
    def parent(self):
        return self.graph.nodes.get(self.parent_id) if self.parent_id is not None else None

    def path(self):
        """Node ids from the root down to this node."""
        out, n = [], self
        while n is not None:
            out.append(n.id)
            n = n.parent
        return out[::-1]

    def walk(self):
        yield self
        for c in self.children:
            yield from c.walk()

    @property
    def source(self):
        return self.graph.sources.get(self.span[0]) if self.span else None

    def raw(self):
        """The bytes of this node's span, or None when the source is not a readable file."""
        s = self.source
        if not s or not s.path or not os.path.exists(s.path):
            return None
        with open(s.path, "rb") as f:
            f.seek(self.span[1])
            return f.read(self.span[2])

    def text(self):
        b = self.raw()
        return None if b is None else b.decode("utf-8", "replace")

    def _live_children(self):
        # Resolved view: a "supersedes" overlay hides the node it targets.
        hidden = {o.target_ref[0] for c in self.children for o in c.overlays_by if o.kind == "supersedes"}
        return [c for c in self.children if c.id not in hidden]

    def _target(self):
        """The node that indexing means: a member stands for its value, and an entry for the document
        parsed from it (through its raw data), when there is one."""
        n = self
        while n.kind not in ("object", "array"):
            kids = n._live_children()
            if len(kids) != 1 or not (n.kind == "member" or kids[0].kind in ("object", "array", "data") or kids[0].thunk):
                break
            n = kids[0]
        if self.kind != "member" and n.kind == "data":
            return self  # raw data and nothing parsed from it
        return n

    def names(self):
        """The names of the entries under this node, by the ``name`` in their value."""
        return [c.name for c in self._target()._live_children()]

    @property
    def name(self):
        return self.value.get("name") if isinstance(self.value, dict) else None

    def keys(self):
        t = self._target()
        if t.kind != "object":
            raise TypeError(f"{t!r} has no keys")
        return [m.value for m in t._live_children()]

    def __len__(self):
        return len(self._target()._live_children())

    def __bool__(self):  # a node without children is still a node
        return True

    def __iter__(self):
        """The items or children; the keys of an object, like a dict."""
        t = self._target()
        return iter(t.keys() if t.kind == "object" else t._live_children())

    def __getitem__(self, key):
        t = self._target()
        kids = t._live_children()
        if t.kind != "object":
            if isinstance(key, (int, slice)):
                return kids[key]
            for c in reversed(kids):
                if c.name is not None and c.name == key:
                    return c
            raise KeyError(key)
        for m in reversed(kids):
            if m.value == key:
                return m._target()
        raise KeyError(key)

    def to_python(self):
        """object -> dict, array -> list, scalars -> values, a root with several parts -> a list of them.
        Unloaded nodes give an Unloaded. Another node gives its value, with "content" added when a
        document was parsed from it."""
        if self.kind == "member":
            v = [c for c in self._live_children()]
            return v[0].to_python() if v else Unloaded(self)
        if self.kind == "object":
            out = {}
            for m in self._live_children():
                # A key can be a list or a map (a tuple key of a pickled dict).
                key = m.value if not isinstance(m.value, (list, dict)) else repr(m.value)
                out[key] = m.to_python()
            return out
        if self.kind == "array":
            return [c.to_python() for c in self._live_children()]
        if self.kind == "node" and self.children:
            t = self._target()
            return t.to_python() if t is not self else [c.to_python() for c in self._live_children()]
        if not self.loaded and self.thunk:
            return Unloaded(self)
        t = self._target()
        if t is not self and isinstance(self.value, dict):
            return {**self.value, "content": t.to_python()}
        return self.value

    def __repr__(self):
        v = "" if self.value is None else f" = {self.value!r}"
        flags = "".join(f for f, on in (("U", not self.loaded), ("T", self.truncated), ("F", self.failed)) if on)
        span = f" @{self.span[0]}:{self.span[1]}+{self.span[2]}" if self.span else ""
        return f"<Node {self.id} {self.kind}{span}{v}{' [' + flags + ']' if flags else ''}>"


class Unloaded:
    def __init__(self, node):
        self.node = node

    def __repr__(self):
        return f"<unloaded node {self.node.id}>"


class Graph:
    def __init__(self, records):
        self.sources, self.nodes, self.overlays, self.errors, self.requests = {}, {}, [], [], []
        self.fixed = {}
        thunks, errors = [], []
        for kind, *rest in records:
            row = rest[0] if rest else None
            if kind == "source":
                self.sources[row[0]] = Source(row)
            elif kind == "node":
                self.nodes[row[0]] = Node(self, row)
            elif kind == "thunk":
                thunks.append(row)
            elif kind == "overlay":
                self.overlays.append(Overlay(self, row))
            elif kind == "error":
                errors.append(row)
            elif kind == "request":
                self.requests.append(row)
            elif kind == "fixed":
                self.fixed[row[0]] = row[1]
        for n in sorted(self.nodes.values(), key=lambda n: (n.parent_id is not None, n.ordinal)):
            if n.parent_id in self.nodes:
                self.nodes[n.parent_id].children.append(n)
        for row in thunks:
            n = self.nodes.get(row[0][0])
            if n is not None:
                n.thunk = (row[2], tuple(row[3]), row[4])
        for ref, ordinal, err in errors:
            n = self.nodes.get(ref[0])
            if n is not None:
                n.errors.append(err)
            self.errors.append((ref, ordinal, err))
        for o in self.overlays:
            if o.target:
                o.target.overlays_on.append(o)
            if o.by:
                o.by.overlays_by.append(o)
        roots = [n for n in self.nodes.values() if n.parent_id is None]
        self.roots = sorted(roots, key=lambda n: n.id)
        self.root = self.roots[0] if self.roots else None

    def node(self, id):
        return self.nodes[id]

    def find(self, kind=None, **attrs):
        out = []
        for n in self.nodes.values():
            if kind is not None and n.kind != kind:
                continue
            if all(getattr(n, k) == v for k, v in attrs.items()):
                out.append(n)
        return sorted(out, key=lambda n: n.id)

    def show(self, node=None, depth=None, file=None):
        def go(n, d):
            print("  " * d + repr(n), file=file)
            if depth is None or d < depth:
                for c in n.children:
                    go(c, d + 1)
        for r in [node] if node else self.roots:
            go(r, 0)

    def __repr__(self):
        return f"<Graph {len(self.nodes)} nodes, {len(self.sources)} sources, {len(self.overlays)} overlays, {len(self.errors)} errors>"


def load(file=None, dump=None, plugins=None, depth=None, pparse=None):
    """Build a Graph from a dump file, or by running pparse on FILE."""
    if dump:
        with open(dump) as f:
            return Graph(json.load(f))
    pparse = pparse or os.environ.get("PPARSE") or os.path.join(
        os.path.dirname(os.path.abspath(__file__)), "..", "rust", "target", "release", "pparse")
    cmd = [pparse, "parse", file, "--dump", "json"]
    for p in plugins or []:
        cmd += ["--plugins", p]
    if depth is not None:
        cmd += ["--depth", str(depth)]
    out = subprocess.run(cmd, capture_output=True, check=False)
    if out.returncode != 0:
        sys.exit(out.stderr.decode("utf-8", "replace"))
    return Graph(json.loads(out.stdout))


def main(argv):
    import argparse
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("file", nargs="?")
    ap.add_argument("--dump", help="read a saved `pparse parse --dump json` output instead of parsing")
    ap.add_argument("--plugins", action="append", help="plugin directory (or set PPARSE_PLUGINS)")
    ap.add_argument("--depth", type=int)
    ap.add_argument("--pparse", help="path to the pparse binary (or set PPARSE)")
    a = ap.parse_args(argv)
    if not a.file and not a.dump:
        ap.error("give FILE or --dump")
    return load(a.file, a.dump, a.plugins, a.depth, a.pparse)


if __name__ == "__main__":
    g = main(sys.argv[1:])
    print(g)
    print("g is the Graph; try g.show(), g.root, g.find(kind='member'), g.root.to_python()")
    breakpoint()