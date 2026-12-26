"""Writes the pickle fixtures: python3 generators/pickle_fixtures.py  (standard library; deterministic).
sample-p0.pkl, sample-p2.pkl, sample-p4.pkl, sample-p5.pkl: the same object at four protocols (data of every
common type, a global call (collections.OrderedDict), a set, bytes, a long integer and a class instance);
list100k.pkl: a list of 100 000 integers (state bound test)."""
import collections
import os
import pickle


class Point:
    def __init__(self):
        self.x = 1
        self.y = [2, 3]


OBJ = {
    "ints": [0, 1, -1, 255, 256, 65535, 65536, -2**31, 2**31, 2**63, 2**100],
    "floats": [0.0, 1.5, -2.25, 1e300],
    "text": ["", "a", "héllo", "x" * 300],
    "bytes": [b"", b"\x00\xff", bytes(range(200))],
    "misc": [None, True, False, (), (1,), (1, 2), (1, 2, 3), (1, 2, 3, 4)],
    "nested": {"a": {"b": {"c": [1, [2, [3]]]}}},
    "set": {1, 2, 3},
    "frozen": frozenset([4, 5]),
    "ordered": collections.OrderedDict([("k", 1), ("j", 2)]),
    "point": Point(),
    "shared": None,
}
shared = [1, 2]
OBJ["shared"] = [shared, shared]

root = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
for proto in (0, 2, 4, 5):
    with open(os.path.join(root, "sample-p%d.pkl" % proto), "wb") as f:
        f.write(pickle.dumps(OBJ, protocol=proto))
with open(os.path.join(root, "list100k.pkl"), "wb") as f:
    f.write(pickle.dumps(list(range(100000)), protocol=4))
