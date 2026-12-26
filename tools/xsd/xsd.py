"""What generators of XSD 1.0 schemas from CDDL share: elements, patterns, named types and the text of the schema.

make_xsd.py uses it for pparse's store, and yanntnxt for its results. Standard library only.
"""
from xml.sax.saxutils import quoteattr

from cddl import Ref


class Unmapped(Exception):
    pass


def element(kind, /, *children, **attributes):
    """An XSD element as (name, attributes, children); an attribute that is None is left out."""
    return "xs:" + kind, {k: str(v) for k, v in attributes.items() if v is not None}, [c for c in children if c is not None]


def lines(x, indent=1):
    name, attributes, children = x
    head = "  " * indent + "<" + name + "".join(" %s=%s" % (k, quoteattr(v)) for k, v in attributes.items())
    if not children:
        return [head + "/>"]
    return [head + ">"] + [line for c in children for line in lines(c, indent + 1)] + ["  " * indent + "</%s>" % name]


def up_to(n):
    """A pattern for the decimals from 1 to n, without leading zeros."""
    s = str(n)
    found = ["[1-9][0-9]{0,%d}" % (len(s) - 2)] if len(s) > 1 else []
    for i, c in enumerate(s):
        low = "1" if i == 0 else "0"
        high = chr(ord(c) - 1)
        rest = len(s) - i - 1
        if high >= low:
            found.append(s[:i] + ("[%s-%s]" % (low, high) if high > low else low) + ("[0-9]{%d}" % rest if rest else ""))
    return "|".join(found + [s])


class Schema:
    """The named types of a schema, each written once, in the order of first use."""

    def __init__(self, rules):
        self.rules = rules  # as cddl.load gives them
        self.simple = {}
        self.complex = {}

    def resolved(self, t):
        while isinstance(t, Ref) and t.name in self.rules:
            t = self.rules[t.name]
        return t

    def define(self, name, *rules):
        made = element("simpleType", element("restriction", *rules, base="xs:string"), name=name)
        if self.simple.setdefault(name, made) != made:
            raise Unmapped("two different types would be named %s; give one of them a rule in the CDDL" % name)
        return name

    def pattern(self, name, pattern):
        return self.define(name, element("pattern", value=pattern))

    def words(self, name, words):
        return self.define(name, *[element("enumeration", value=w) for w in words])

    def base64(self):
        return self.pattern("base64", "([A-Za-z0-9+/]{4})*([A-Za-z0-9+/]{2}==|[A-Za-z0-9+/]{3}=)?")

    def text(self, header, *parts):
        """The schema. parts: (title, definitions), after the simple types."""
        out = header + '<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" elementFormDefault="unqualified">\n'
        for title, made in (("Attributes and character data", self.simple.values()), *parts):
            out += "\n  <!-- %s -->\n" % title + "".join(line + "\n" for x in made for line in lines(x))
        return out + "</xs:schema>\n"
