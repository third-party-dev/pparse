"""Reads CDDL (RFC 8610) into plain objects, for generators. Standard library only.

It is not a validator (spec/README.md says which one is used). It knows what the specifications here use: rules, type choices,
literals, ranges, tags, controls, arrays, maps, groups, occurrences and member keys. Anything else, such as generics,
sockets or group choices, is an error and never skipped.
"""
import json
import re
from dataclasses import dataclass, fields, is_dataclass
from typing import Any, Dict, List, NamedTuple, Optional, Tuple


class CddlError(ValueError):
    pass


# Dataclasses and not tuples: a name and a text that look the same must not be equal.


@dataclass(frozen=True)
class Ref:
    """A rule or a type of the prelude, by name."""
    name: str


@dataclass(frozen=True)
class Literal:
    value: Any


@dataclass(frozen=True)
class Range:
    low: Any
    high: Any


@dataclass(frozen=True)
class Choice:
    types: Tuple[Any, ...]


@dataclass(frozen=True)
class Tag:
    number: int
    type: Any


@dataclass(frozen=True)
class Control:
    type: Any
    name: str  # without the dot
    argument: Any


class Member(NamedTuple):
    """An entry of an array, map or group. key: a text for `"a":` and `a:`, a type for `tstr =>`, else None.
    most: None for no limit."""
    key: Any
    type: Any
    least: int
    most: Optional[int]


@dataclass(frozen=True)
class Array:
    members: Tuple[Member, ...]


@dataclass(frozen=True)
class Map:
    members: Tuple[Member, ...]


@dataclass(frozen=True)
class Group:
    members: Tuple[Member, ...]


PRELUDE = {"null", "nil", "bool", "true", "false", "uint", "nint", "int", "float", "float16", "float32", "float64", "number", "tstr", "text", "bstr",
           "bytes", "any", "undefined"}

_TOKEN = re.compile(r"""(?P<space>\s+|;[^\n]*)
    |(?P<string>"(?:[^"\\\n]|\\.)*")
    |(?P<tag>\#6\.\d+)
    |(?P<number>-?\d+(?:\.\d+)?(?:[eE][-+]?\d+)?)
    |(?P<name>[A-Za-z_@$](?:[-.]*[A-Za-z0-9_@$])*)
    |(?P<control>\.[a-z]+)
    |(?P<mark>=>|\.\.|[=/()\[\]{},:?*+])""", re.X)


class _Reader:
    def __init__(self, text: str, file: str):
        self.file, self.text = file, text
        self.tokens: List[Tuple[str, str, int]] = []
        at = 0
        while at < len(text):
            m = _TOKEN.match(text, at)
            if m is None:
                raise self.error("%r is not known" % text[at:at + 10], at)
            if m.lastgroup != "space":
                self.tokens.append((m.lastgroup, m.group(), at))
            at = m.end()
        self.tokens.append(("end", "the end", at))
        self.i = 0

    def error(self, message: str, at: Optional[int] = None) -> CddlError:
        at = self.tokens[self.i][2] if at is None else at
        return CddlError("%s:%d: %s" % (self.file, self.text.count("\n", 0, at) + 1, message))

    def sees(self, *texts: str, ahead: int = 0) -> bool:
        i = self.i + ahead
        return i < len(self.tokens) and self.tokens[i][0] != "string" and self.tokens[i][1] in texts

    def take(self, *texts: str) -> bool:
        if self.sees(*texts):
            self.i += 1
            return True
        return False

    def need(self, text: str) -> None:
        if not self.take(text):
            raise self.error("%s was expected, not %s" % (text, self.tokens[self.i][1]))

    def rules(self) -> Dict[str, Any]:
        found: Dict[str, Any] = {}
        while self.tokens[self.i][0] != "end":
            kind, name, _ = self.tokens[self.i]
            if kind != "name" or not self.sees("=", ahead=1):
                raise self.error("a rule was expected, not %s" % name)
            if name in found or name in PRELUDE:
                raise self.error("%s is defined twice" % name)
            self.i += 2
            found[name] = self.type()
        return found

    def type(self) -> Any:
        types = [self.controlled()]
        while self.take("/"):
            types.append(self.controlled())
        return types[0] if len(types) == 1 else Choice(tuple(types))

    def controlled(self) -> Any:
        t = self.single()
        if self.take(".."):
            return Range(t, self.single())
        if self.tokens[self.i][0] == "control":
            name = self.tokens[self.i][1][1:]
            self.i += 1
            return Control(t, name, self.single())
        return t

    def single(self) -> Any:
        kind, text, _ = self.tokens[self.i]
        self.i += 1
        if kind == "string":
            return Literal(json.loads(text))
        if kind == "number":
            return Literal(int(text) if re.fullmatch(r"-?\d+", text) else float(text))
        if kind == "tag":
            self.need("(")
            t = self.type()
            self.need(")")
            return Tag(int(text[3:]), t)
        if kind == "name":
            return Literal(text == "true") if text in ("true", "false") else Ref("null" if text == "nil" else text)
        if text == "[":
            return Array(self.members("]"))
        if text == "{":
            return Map(self.members("}"))
        if text == "(":
            members = self.members(")")
            alone = len(members) == 1 and members[0].key is None and members[0][2:] == (1, 1)
            return members[0].type if alone else Group(members)
        self.i -= 1
        raise self.error("a type was expected, not %s" % text)

    def members(self, close: str) -> Tuple[Member, ...]:
        found = []
        while not self.take(close):
            found.append(self.member())
            self.take(",")
        return tuple(found)

    def member(self) -> Member:
        least, most = self.occurrence()
        kind, text, _ = self.tokens[self.i]
        if kind in ("name", "string") and self.sees(":", ahead=1):
            self.i += 2
            return Member(json.loads(text) if kind == "string" else text, self.type(), least, most)
        t = self.type()
        if self.take("=>"):
            return Member(t, self.type(), least, most)
        return Member(None, t, least, most)

    def occurrence(self) -> Tuple[int, Optional[int]]:
        if self.take("?"):
            return 0, 1
        if self.take("+"):
            return 1, None
        least = 0
        if self.tokens[self.i][0] == "number" and self.sees("*", ahead=1):
            least = int(self.tokens[self.i][1])
            self.i += 1
        elif not self.sees("*"):
            return 1, 1
        self.need("*")
        kind, text, _ = self.tokens[self.i]
        if kind == "number":
            self.i += 1
            return least, int(text)
        return least, None


def _names(x: Any):
    if isinstance(x, Ref):
        yield x.name
    elif isinstance(x, tuple):
        for y in x:
            yield from _names(y)
    elif is_dataclass(x):
        for f in fields(x):
            yield from _names(getattr(x, f.name))


def parse(text: str, file: str = "cddl") -> Dict[str, Any]:
    """The rules of one text, in order. Names that are not defined in it are not checked."""
    return _Reader(text, file).rules()


def load(*paths: Any) -> Dict[str, Any]:
    """The rules of files that are compiled together. A name that no file defines is an error."""
    rules: Dict[str, Any] = {}
    for path in paths:
        with open(path, encoding="utf-8") as f:
            for name, type in parse(f.read(), str(path)).items():
                if name in rules:
                    raise CddlError("%s: %s is defined in another file too" % (path, name))
                rules[name] = type
    for name, type in rules.items():
        for used in _names(type):
            if used not in rules and used not in PRELUDE:
                raise CddlError("%s uses %s, which is not defined" % (name, used))
    return rules
