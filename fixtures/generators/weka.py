"""Weka models as Java serialization streams, written by hand (no Weka, no JDK): the classes and fields that Weka 3.8 writes for them, with
numbers made up here. ``python3 weka.py DIRECTORY`` writes weka/linear.model, weka/logistic.model and weka/j48.model.

- linear.model: weka.classifiers.functions.LinearRegression, a double[] of coefficients (one per attribute, the intercept last) and a boolean[].
- logistic.model: weka.classifiers.functions.Logistic, a double[][] of parameters (the intercept and each predictor, by class but the last).
- j48.model: weka.classifiers.trees.J48 with its options only, no arrays.
"""

import os
import struct
import sys


class Stream:
    def __init__(self):
        self.out = bytearray(b"\xac\xed\x00\x05")
        self.handles = {}
        self.next = 0x7E0000

    def utf(self, text):
        raw = text.encode()
        self.out += struct.pack(">H", len(raw)) + raw

    def handle(self, key=None):
        h = self.next
        self.next += 1
        if key is not None:
            self.handles[key] = h
        return h

    def string(self, text):
        if ("s", text) in self.handles:
            self.out += b"\x71" + struct.pack(">I", self.handles[("s", text)])
            return
        self.out += b"\x74"
        self.utf(text)
        self.handle(("s", text))

    def desc(self, name, suid, fields):
        """fields: (type code, name, class name of an object field); primitives first, as Java sorts them."""
        if ("c", name) in self.handles:
            self.out += b"\x71" + struct.pack(">I", self.handles[("c", name)])
            return
        self.out += b"\x72"
        self.utf(name)
        self.out += struct.pack(">qBH", suid, 2, len(fields))
        self.handle(("c", name))
        for code, field, cls in fields:
            self.out += code.encode()
            self.utf(field)
            if cls:
                self.string(cls)
        self.out += b"\x78\x70"  # no annotations, no superclass

    def array(self, cls, code, values):
        self.out += b"\x75"
        self.desc(cls, 1, [])
        self.handle()
        self.out += struct.pack(">i", len(values))
        if code == "[":
            for v in values:
                self.array(cls[1:], cls[2], v)
        else:
            self.out += struct.pack(">%d%s" % (len(values), {"D": "d", "Z": "?", "I": "i", "F": "f"}[code]), *values)

    def object(self, name, suid, fields, values):
        self.out += b"\x73"
        self.desc(name, suid, fields)
        self.handle()
        for (code, _, cls), v in zip(fields, values):
            if code == "[":
                self.array(cls, cls[1], v)
            else:
                self.out += struct.pack(">" + {"D": "d", "Z": "?", "I": "i", "F": "f"}[code], v)


def linear():
    s = Stream()
    s.object("weka.classifiers.functions.LinearRegression", -6909519787245553522,
             [("D", "m_Ridge", None), ("I", "m_ClassIndex", None), ("[", "m_Coefficients", "[D"), ("[", "m_SelectedAttributes", "[Z")],
             [1e-8, 3, [0.5, -1.25, 2.0, 0.75], [True, True, True, False]])
    return bytes(s.out)


def logistic():
    s = Stream()
    s.object("weka.classifiers.functions.Logistic", 3932117032546553727,
             [("D", "m_Ridge", None), ("I", "m_NumClasses", None), ("I", "m_NumPredictors", None), ("[", "m_Par", "[[D")],
             [1e-8, 3, 2, [[0.25, -0.5], [1.5, 0.125], [-2.0, 3.0]]])
    return bytes(s.out)


def j48():
    s = Stream()
    s.object("weka.classifiers.trees.J48", -217733168393644444,
             [("F", "m_CF", None), ("I", "m_minNumObj", None), ("Z", "m_unpruned", None)],
             [0.25, 2, False])
    return bytes(s.out)


if __name__ == "__main__":
    out = os.path.join(sys.argv[1], "weka")
    os.makedirs(out, exist_ok=True)
    for name, make in (("linear.model", linear), ("logistic.model", logistic), ("j48.model", j48)):
        with open(os.path.join(out, name), "wb") as f:
            f.write(make())
