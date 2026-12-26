"""DOT, which frameworks write for Graphviz, against the current pparse."""

import unittest

from tests.files import Files, damage, there
from tests.old import asked, number, records
from tests.test_formats import both, errors, opened


class Dot(Files):
    PATHS = there("dot", "fx.dot", "grammar.dot", "onnx.dot", "undirected.gv")
    OLD = """
def ask(p):
    from thirdparty.pparse.view.dot import Dot
    v = Dot(tolerant=False).open_fpath(p).root_node().value
    return {k: v[k] for k in ("strict", "directed", "name", "nodes", "edges", "subgraphs")}
"""

    def ends(self, kids):
        """The nodes that each end of a chain stands for."""
        return [[k[1]["name"]] if k[0] == "node" else sorted(self.inside(k[3])) for k in kids if k[0] in ("node", "subgraph")]

    def inside(self, kids):
        out = set()
        for i, (kind, value, _, below) in enumerate(kids):
            if kind == "node":
                out.add(value["name"])
            elif kind == "subgraph":
                out |= self.inside(below)
            elif kind == "edges":
                out |= {n for e in self.ends(below) for n in e}
        return out

    def walk(self, kids, nodes, edges, names):
        for i, (kind, value, _, below) in enumerate(kids):
            if kind == "node":
                nodes[value["name"]] = True
            elif kind == "subgraph":
                names.append(value["name"])
                self.walk(below, nodes, edges, names)
            elif kind == "edges":
                ends = ([sorted(self.inside(kids[i - 1][3]))] if value else []) + self.ends(below)
                for a, b in zip(ends, ends[1:]):
                    edges += [(x, y) for x in a for y in b]
                for e in ends:
                    nodes.update(dict.fromkeys(e))
                self.walk([k for k in below if k[0] == "subgraph"], nodes, edges, names)

    def test_against_the_current_pparse(self):
        for path, old in zip(self.PATHS, asked(self, self.OLD, *self.PATHS)):
            r, n = opened(path, "ns+dot:")
            self.assertEqual(errors(r, n), [])
            root, nodes, edges, names = number(r.store.node(n).value), {}, [], []
            self.assertEqual(root, {k: old[k] for k in root}, path)
            self.walk(records(r, n), nodes, edges, names)
            self.assertEqual(sorted(nodes), sorted(x["id"] for x in old["nodes"]), path)
            theirs = [(e["source"], e["target"]) for e in old["edges"]]
            self.assertEqual(sorted(set(edges)) if root["strict"] else sorted(edges), sorted(theirs), path)
            self.assertEqual([x for x in names if x], [s["name"] for s in old["subgraphs"] if s["name"]], path)

    def test_statements(self):
        text = b'/* a */ digraph { # no\n"a\\"b" + "c" [x=1, y; z=<<i>d</i>>]; rankdir = LR a:p:n -> {b c} -> d [w=-.5] }  digraph { ignored }'
        r, n = opened(self.file(text, "a.gv"), "ns+dot:")
        node, attribute, chain = records(r, n)
        self.assertEqual(node[1], {"name": 'a"bc', "attributes": {"x": "1", "y": "", "z": "<<i>d</i>>"}})
        self.assertEqual(attribute[1:3], ({"name": "rankdir", "value": "LR"}, (text.index(b"rankdir"), 12)))
        self.assertEqual([(k, v) for k, v, _, _ in chain[3]], [("node", {"name": "a", "port": "p:n"}), ("subgraph", {"name": None}), ("node", {"name": "d"}), ("attributes", {"w": "-.5"})])
        self.assertEqual(r.store.node(n).span.length, text.index(b"}  digraph") + 1)

    def test_what_is_wrong(self):
        for text, code in ((b"digraph { a -- b }", "malformed"), (b"graph { a -> b }", "malformed"), (b"digraph { a [x", "truncated"), (b"digraph { \x01 }", "malformed"), (b"digraph {" + b"{" * 300, "limit"), (b'digraph { a [x="' + b"y" * (3 << 20), "limit")):
            r, n = opened(self.file(text, "a.dot"), "ns+dot:")
            self.assertEqual([c for c, _ in errors(r, n)], [code], text[:30])
        damage(self, self.PATHS[1], "ns+dot:", 5)

    def test_paths(self):
        both(self, ["ns+dot:/x"], [self.PATHS[0]])


if __name__ == "__main__":
    unittest.main()
