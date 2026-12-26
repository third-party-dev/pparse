"""Stdlib-only writer of small TFLite files for the unit tests (no flatc, no samples).

``FB`` lays tables out front to back (vtable, table, then the objects it points to), so every
uoffset is forward. Field slots are the schema's field ids (``data/fbs/tflite/schema.fbs``);
the layouts were checked against ``flatc --json`` (tests/labs/tflite/README.md).
"""

from __future__ import annotations

import struct
import zipfile
import io
from typing import Any, Callable, Optional

# BuiltinOperator / BuiltinOptions ids used below (schema.fbs).
OP_ADD, OP_CUSTOM, OP_IF, OP_WHILE, OP_CALL_ONCE = 0, 32, 118, 119, 129
OPT_ADD, OPT_IF, OPT_CALL_ONCE = 11, 92, 103
# BuiltinOptions2: StablehloConcatenateOptions {dimension: long}.
OPT2_STABLEHLO_CONCATENATE = 1
# TensorType ids.
T_FLOAT32, T_FLOAT16, T_INT32, T_UINT8, T_INT8, T_BOOL, T_INT4, T_BFLOAT16 = 0, 1, 2, 3, 9, 6, 17, 18


class Scalar:
    def __init__(self, fmt: str, value: Any) -> None:
        self.fmt, self.value = fmt, value


class Ref:
    """A field pointing at another object: ``kind`` is table, string, scalars (fmt) or tables."""

    def __init__(self, kind: str, value: Any, fmt: str = "") -> None:
        self.kind, self.value, self.fmt = kind, value, fmt


def u8(v: int) -> Scalar:
    return Scalar("B", v)


def i8(v: int) -> Scalar:
    return Scalar("b", v)


def u32(v: int) -> Scalar:
    return Scalar("I", v)


def i32(v: int) -> Scalar:
    return Scalar("i", v)


def i64(v: int) -> Scalar:
    return Scalar("q", v)


def u64(v: int) -> Scalar:
    return Scalar("Q", v)


def boolean(v: bool) -> Scalar:
    return Scalar("?", v)


def table(fields: dict[int, Any]) -> Ref:
    return Ref("table", fields)


def string(text: str) -> Ref:
    return Ref("string", text)


def vec(fmt: str, values: list) -> Ref:
    return Ref("vector", values, fmt)


def tables(items: list[Ref]) -> Ref:
    return Ref("tables", items)


class FB:
    """Flatbuffers writer; ``build(root_fields, identifier)`` returns the bytes."""

    def __init__(self) -> None:
        self.buf = bytearray()


    def _align(self, n: int) -> None:
        while len(self.buf) % n:
            self.buf.append(0)


    def _put(self, fmt: str, value: Any) -> int:
        size = struct.calcsize("<" + fmt)
        self._align(size)
        pos = len(self.buf)
        self.buf += struct.pack("<" + fmt, value)
        return pos


    def _write(self, ref: Ref) -> int:
        """Write ``ref`` (and everything it points to) at the end; return its position."""
        if ref.kind == "string":
            data = ref.value.encode()
            self._align(4)
            pos = len(self.buf)
            self.buf += struct.pack("<I", len(data)) + data + b"\0"
            return pos
        if ref.kind == "vector":
            size = 1 if ref.fmt == "bytes" else struct.calcsize("<" + ref.fmt)
            self._align(max(4, size))
            pos = len(self.buf)
            self.buf += struct.pack("<I", len(ref.value))
            if ref.fmt == "bytes":
                self.buf += bytes(ref.value)
            else:
                self.buf += struct.pack(f"<{len(ref.value)}{ref.fmt}", *ref.value)
            return pos
        if ref.kind == "tables":
            self._align(4)
            pos = len(self.buf)
            self.buf += struct.pack("<I", len(ref.value)) + bytes(4 * len(ref.value))
            for i, item in enumerate(ref.value):
                child = self._write(item)
                slot = pos + 4 + 4 * i
                self.buf[slot : slot + 4] = struct.pack("<I", child - slot)
            return pos
        if ref.kind == "table":
            return self._write_table(ref.value)
        raise ValueError(ref.kind)


    def _write_table(self, fields: dict[int, Any]) -> int:
        count = max(fields, default=-1) + 1
        self._align(4)
        vt = len(self.buf)
        self.buf += bytes(4 + 2 * count)  # vtable, patched below
        self._align(4)
        pos = len(self.buf)
        self.buf += bytes(4)  # soffset to the vtable
        offsets = [0] * count
        pending = []
        for slot in sorted(fields):
            value = fields[slot]
            if isinstance(value, Scalar):
                size = struct.calcsize("<" + value.fmt)
                while (len(self.buf) - pos) % size:
                    self.buf.append(0)
                offsets[slot] = len(self.buf) - pos
                self.buf += struct.pack("<" + value.fmt, value.value)
            else:
                while (len(self.buf) - pos) % 4:
                    self.buf.append(0)
                offsets[slot] = len(self.buf) - pos
                pending.append((len(self.buf), value))
                self.buf += bytes(4)
        table_size = len(self.buf) - pos
        self.buf[vt : vt + 4 + 2 * count] = struct.pack(f"<HH{count}H", 4 + 2 * count, table_size, *offsets)
        self.buf[pos : pos + 4] = struct.pack("<i", pos - vt)
        for field_pos, ref in pending:
            child = self._write(ref)
            self.buf[field_pos : field_pos + 4] = struct.pack("<I", child - field_pos)
        return pos


    def build(self, root: dict[int, Any], identifier: bytes = b"TFL3") -> bytes:
        self.buf = bytearray(8)
        self.buf[4:8] = identifier
        root_pos = self._write_table(root)
        self.buf[0:4] = struct.pack("<I", root_pos)
        return bytes(self.buf)


def buffer_table(data: Optional[bytes] = None, offset: int = 0, size: int = 0) -> Ref:
    fields: dict[int, Any] = {}
    if data is not None:
        fields[0] = vec("bytes", data)
    if offset:
        fields[1] = u64(offset)
        fields[2] = u64(size)
    return table(fields)


def tensor_table(
    name: str,
    shape: list[int],
    type_id: int = T_FLOAT32,
    buffer: int = 0,
    quant: Optional[Ref] = None,
    variable: bool = False,
) -> Ref:
    fields: dict[int, Any] = {0: vec("i", shape), 3: string(name)}
    if type_id:
        fields[1] = i8(type_id)
    if buffer:
        fields[2] = u32(buffer)
    if quant is not None:
        fields[4] = quant
    if variable:
        fields[5] = boolean(True)
    return table(fields)


def operator_table(
    opcode_index: int,
    inputs: list[int],
    outputs: list[int],
    options: Optional[tuple[int, dict]] = None,
    custom: bytes = b"",
    options2: Optional[tuple[int, dict]] = None,
) -> Ref:
    fields: dict[int, Any] = {1: vec("i", inputs), 2: vec("i", outputs)}
    if opcode_index:
        fields[0] = u32(opcode_index)
    if options:
        fields[3] = u8(options[0])
        fields[4] = table(options[1])
    if custom:
        fields[5] = vec("bytes", custom)
    if options2:
        fields[11] = u8(options2[0])
        fields[12] = table(options2[1])
    return table(fields)


def opcode_table(builtin: int, custom: str = "", version: int = 1) -> Ref:
    fields: dict[int, Any] = {0: i8(min(builtin, 127)), 3: i32(builtin)}
    if custom:
        fields[1] = string(custom)
    if version != 1:
        fields[2] = i32(version)
    return table(fields)


def subgraph_table(
    name: str, tensors: list[Ref], inputs: list[int], outputs: list[int], operators: list[Ref]
) -> Ref:
    return table({0: tables(tensors), 1: vec("i", inputs), 2: vec("i", outputs), 3: tables(operators), 4: string(name)})


def with_appended_zip(prefix: bytes, members: dict[str, bytes]) -> bytes:
    """``prefix`` followed by a stored zip whose offsets are file-absolute (as the TFLite Metadata writers do)."""
    out = io.BytesIO()
    out.write(prefix)
    with zipfile.ZipFile(out, "w", zipfile.ZIP_STORED) as z:
        for name, data in members.items():
            z.writestr(name, data)
    return out.getvalue()


EXTERNAL_BYTES = bytes(range(16))
ZIP_MEMBERS = {"labels.txt": b"cat\ndog\n"}


def tiny_tflite(external: bool = True, appended_zip: bool = True, bad_subgraph_ref: bool = False) -> bytes:
    """Three subgraphs; ADD + IF + CUSTOM; per-channel int8 quantization; INT4; metadata; signature.

    Layout: flatbuffer, then (optionally) 16 external bytes referenced by ``Buffer.offset/size``, then
    a stored zip (labels.txt) appended as in TFLite Metadata files.
    """

    def build(ext_offset: int) -> bytes:
        quant = table({2: vec("f", [0.5, 0.25]), 3: vec("q", [0, 1]), 6: i32(0)})
        then_ref = 9 if bad_subgraph_ref else 1
        sg0 = subgraph_table(
            "main",
            [
                tensor_table("cond", [1], T_BOOL),
                tensor_table("x", [1, 4]),
                tensor_table("w", [1, 4], buffer=1),
                tensor_table("y", [1, 4]),
                tensor_table("q", [2, 2], T_INT8, buffer=2, quant=quant),
                tensor_table("n4", [3], T_INT4, buffer=3 if external else 0),
                tensor_table("z", [1, 4]),
            ],
            [0, 1],
            [6],
            [
                operator_table(0, [1, 2], [3], (OPT_ADD, {0: i8(1)})),
                operator_table(2, [0, 3], [6], (OPT_IF, {0: i32(then_ref), 1: i32(2)})),
            ],
        )
        sg1 = subgraph_table(
            "then",
            [tensor_table("a", [1, 4]), tensor_table("b", [1, 4])],
            [0],
            [1],
            [operator_table(1, [0], [1], custom=b"\x01\x02")],
        )
        sg2 = subgraph_table(
            "else",
            [tensor_table("a", [1, 4]), tensor_table("b", [1, 4])],
            [0],
            [1],
            [operator_table(1, [0], [1], custom=b"\x03", options2=(OPT2_STABLEHLO_CONCATENATE, {0: i64(-2)}))],
        )
        buffers = [
            buffer_table(),
            buffer_table(struct.pack("<4f", 1.0, 2.0, 3.0, 4.0)),
            buffer_table(bytes([1, 2, 3, 4])),
        ]
        if external:
            buffers.append(buffer_table(offset=ext_offset, size=len(EXTERNAL_BYTES)))
        else:
            buffers.append(buffer_table(b"\x12\x34"))
        buffers.append(buffer_table(b"1.5.0\0\0\0"))
        meta = [table({0: string("min_runtime_version"), 1: u32(len(buffers) - 1)})]
        signature = table(
            {
                0: tables([table({0: string("x"), 1: u32(1)})]),
                1: tables([table({0: string("z"), 1: u32(6)})]),
                2: string("serving_default"),
                4: u32(0),
            }
        )
        root = {
            0: u32(3),
            1: tables([opcode_table(OP_ADD), opcode_table(OP_CUSTOM, "MyOp"), opcode_table(OP_IF)]),
            2: tables([sg0, sg1, sg2]),
            3: string("pparse tiny"),
            4: tables(buffers),
            6: tables(meta),
            7: tables([signature]),
        }
        return FB().build(root)

    fb = build(0x10)
    if external:
        fb = build(len(fb))  # same size: offsets are fixed width
    out = fb
    if external:
        out += EXTERNAL_BYTES
    if appended_zip:
        out = with_appended_zip(out, ZIP_MEMBERS)
    return out
