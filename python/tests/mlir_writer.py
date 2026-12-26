"""Writes modules of MLIR bytecode for tests. It needs nothing else, so that the tests of yanntnxt can use it too."""


def varint(n):
    for extra in range(8):
        if n < 1 << 7 * (extra + 1):
            return (((n << 1) | 1) << extra).to_bytes(extra + 1, "little")
    return b"\0" + n.to_bytes(8, "little")


def svarint(n):
    return varint((n << 1 ^ n >> 63) & (1 << 64) - 1)


def orders(uses, values):
    out = varint(len(uses)) if values > 1 else b""
    return out + b"".join((varint(i) if values > 1 else b"") + varint(len(o) << 1) + b"".join(map(varint, o)) for i, o in uses)


def block(types, ops, uses=None):
    head = varint(len(ops) << 1 | bool(types))
    if types:
        head += varint(len(types)) + b"".join(varint(t << 1) for t in types) + (b"\1" + orders(uses, len(types)) if uses else b"\0")
    return head + b"".join(ops)


class Module:
    """Writes a module of version 6."""

    def __init__(self):
        self.strings, self.attrs, self.types, self.names, self.dialects = ["builtin"], [], [], [], ["builtin"]

    def string(self, s):
        if s not in self.strings:
            self.strings.append(s)
        return self.strings.index(s)

    def attr(self, data, custom=True):
        self.attrs.append((data, custom))
        return len(self.attrs) - 1

    def type(self, data, custom=True):
        self.types.append((data, custom))
        return len(self.types) - 1

    def op(self, name, operands, results, regions=(), isolated=False, successors=(), attributes=None, uses=None, values=None, blocks=None):
        dialect, _, name = name.partition(".")
        if dialect not in self.dialects:
            self.dialects.append(dialect)
        name = (self.dialects.index(dialect), self.string(name))
        if name not in self.names:
            self.names.append(name)
        mask = bool(results) << 1 | bool(operands) << 2 | bool(successors) << 3 | bool(regions) << 4 | bool(uses) << 5 | (attributes is not None)
        out = varint(self.names.index(name)) + bytes([mask]) + varint(1 << 20 if not self.attrs else 0) + (varint(attributes) if attributes is not None else b"")
        out += b"".join(varint(len(x)) + b"".join(map(varint, x)) for x in (results, operands, successors) if x)
        out += orders(uses, len(results)) if uses else b""
        if regions:
            body = b"".join(varint(blocks[i] if blocks else 1) + varint(values[i] if values else defined(b, blocks[i] if blocks else 1)) + b for i, b in enumerate(regions))
            out += varint(len(regions) << 1 | isolated) + (section(4, body) if isolated else body)
        return out

    def done(self, *ops):
        numbers = lambda items: b"".join(map(varint, items))  # noqa: E731
        dialects = [self.string(d) << 1 for d in self.dialects]
        text = b"".join(s.encode() + b"\0" for s in self.strings)
        dialect = numbers([len(dialects)] + dialects + [len(self.names)] + [x for d, n in self.names for x in (d, 1, n << 1 | 1)])
        sizes = numbers([len(self.attrs), len(self.types)]) + b"".join(numbers([0, 1, len(d) << 1 | c]) for d, c in self.attrs + self.types)
        parts = [(1, dialect), (3, sizes), (2, b"".join(d for d, _ in self.attrs + self.types)), (4, varint(len(ops) << 1) + b"".join(ops)), (0, numbers([len(self.strings)] + [len(s.encode()) + 1 for s in reversed(self.strings)]) + text), (8, varint(0))]
        return b"ML\xefR" + varint(6) + b"test\0" + b"".join(section(i, d) for i, d in parts)


def section(number, data):
    return bytes([number]) + varint(len(data)) + data


def defined(body, blocks):
    """How many values the blocks of a region have: their arguments and the results of their operations, not of those further in."""
    at = 0

    def number():
        nonlocal at
        first = body[at]
        n = (first & -first).bit_length()
        at += n
        return int.from_bytes(body[at - n : at], "little") >> n

    def uses(values):
        nonlocal at
        for _ in range(number() if values > 1 else 1):
            if values > 1:
                number()
            for _ in range(number() >> 1):
                number()

    def many(count):
        nonlocal at
        total = 0
        for _ in range(count):
            head = number()
            if head & 1:
                n = number()
                total += n
                for _ in range(n):
                    number()
                at += 1
                if body[at - 1]:
                    uses(n)
            for _ in range(head >> 1):
                number()
                mask = body[at]
                at += 1
                number()
                if mask & 1:
                    number()
                lists = [[number() for _ in range(number())] if mask & bit else [] for bit in (2, 4, 8)]
                total += len(lists[0])
                if mask & 32:
                    uses(len(lists[0]))
                if mask & 16:
                    n = number()
                    if n & 1:
                        at += 1
                        size = number()
                        at += size
                    else:
                        for _ in range(n >> 1):
                            count_ = number()
                            number()
                            many(count_)
        return total

    return many(blocks)
