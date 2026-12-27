"""Which native plugins a PE or Mach-O library exports, without loading it (for ELF: ``loaders.elf_symbols``); the Python twin of
``pparse-platform``'s object.rs."""

from __future__ import annotations

import os
import re
import struct
import sys
from typing import List, Optional

#: The endings of native plugins: Linux, Windows, macOS.
NATIVE = (".so", ".dll", ".dylib")
#: The one of this system.
OWN = ".dll" if sys.platform == "win32" else ".dylib" if sys.platform == "darwin" else ".so"

PREFIX = "pparse_plugin_v1_"
#: IMAGE_FILE_MACHINE_* and CPU_TYPE_*, by what platform.machine() says.
PE_MACHINES = {"amd64": 0x8664, "x86_64": 0x8664, "arm64": 0xAA64, "aarch64": 0xAA64}
MACHO_MACHINES = {"x86_64": 0x01000007, "arm64": 0x0100000C, "aarch64": 0x0100000C}


class Refusal(Exception):
    pass


def _machine(file: int, host: int) -> Refusal:
    return Refusal("the plugin was built for another CPU (machine %d, this host is %d)" % (file, host))


def _u32(b: bytes, at: int) -> int:
    return struct.unpack_from("<I", b, at)[0]


def _text(b: bytes, at: int) -> str:
    end = b.find(b"\0", at)
    if at > len(b) or end < 0:
        raise ValueError
    return b[at:end].decode("ascii", "replace")


def pe_symbols(b: bytes, machine: int) -> List[str]:
    """The ``pparse_plugin_v1_*`` exports of a 64-bit DLL for this machine."""
    no = Refusal("not a 64-bit DLL for this system")
    try:
        pe = _u32(b, 0x3C)
        if b[:2] != b"MZ" or b[pe : pe + 4] != b"PE\0\0":
            raise no
        file, sections = struct.unpack_from("<HH", b, pe + 4)
        optional, flags, magic = struct.unpack_from("<HHH", b, pe + 20)
        if file != machine:
            raise _machine(file, machine)
        if magic != 0x20B or not flags & 0x2000:  # PE32+, and a DLL
            raise no
        count, exports = struct.unpack_from("<I", b, pe + 24 + 108)[0], _u32(b, pe + 24 + 112)
    except struct.error:
        raise no from None
    if not count or not exports:
        return []

    def place(rva: int) -> int:
        for i in range(sections):
            size_and_place = struct.unpack_from("<III", b, pe + 24 + optional + 40 * i + 12)
            if 0 <= rva - size_and_place[0] < size_and_place[1]:
                return size_and_place[2] + rva - size_and_place[0]
        raise ValueError

    try:
        table = place(exports)
        n, names = _u32(b, table + 24), _u32(b, table + 32)
        at = place(names) if n else 0
        if at + 4 * n > len(b):
            raise ValueError
        found = [_text(b, place(_u32(b, at + 4 * i))) for i in range(n)]
    except (ValueError, struct.error):
        raise Refusal("its export table is damaged") from None
    return sorted({s for s in found if s.startswith(PREFIX)})


def macho_symbols(b: bytes, machine: int) -> List[str]:
    """The ``pparse_plugin_v1_*`` exports of a 64-bit Mach-O library, for this processor if it is for several."""
    no = Refusal("not a 64-bit Mach-O library for this system")
    try:
        magic, count = struct.unpack_from(">II", b)
        if magic in (0xCAFEBABE, 0xCAFEBABF):
            wide = magic == 0xCAFEBABF
            first: Optional[int] = None
            for i in range(min(count, 64)):
                cpu, _, offset, size = struct.unpack_from(">IIQQ" if wide else ">IIII", b, 8 + (32 if wide else 20) * i)
                first = cpu if first is None else first
                if cpu == machine:
                    if offset + size > len(b):
                        raise no
                    b = b[offset : offset + size]
                    break
            else:
                raise no if first is None else _machine(first, machine)
        magic, cpu, _, kind, commands = struct.unpack_from("<5I", b)
    except struct.error:
        raise no from None
    if magic != 0xFEEDFACF:
        raise no
    if cpu != machine:
        raise _machine(cpu, machine)
    if kind not in (6, 8):  # MH_DYLIB, MH_BUNDLE
        raise no
    found = set()
    try:
        at = 32
        for _ in range(commands):
            command, size = struct.unpack_from("<II", b, at)
            if size < 8:
                raise ValueError
            if command == 2:  # LC_SYMTAB
                symbols, n, strings, length = struct.unpack_from("<4I", b, at + 8)
                if symbols + 16 * n > len(b) or strings + length > len(b):
                    raise ValueError
                names = b[strings : strings + length]
                for i in range(n):
                    name, kind = struct.unpack_from("<IB", b, symbols + 16 * i)
                    # External, not private, not for debugging, and defined in a section. C names begin with '_'.
                    if kind == 0x0F and names.startswith(b"_" + PREFIX.encode(), name):
                        found.add(_text(names, name)[1:])
            at += size
    except (ValueError, struct.error):
        raise Refusal("its symbol table is damaged") from None
    return sorted(found)


def source_scheme(name: str) -> Optional[str]:
    """The scheme of a program that is a source (spec/source.md): ``pparse-source-SCHEME``."""
    m = re.fullmatch(r"pparse-source-([a-z0-9+-]+)" + (r"\.exe" if os.name == "nt" else ""), name)
    return m and m[1]
