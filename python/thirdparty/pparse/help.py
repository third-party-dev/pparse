"""What ``pparse help`` prints: help.txt, a page for each command. It is a copy of spec/help.txt, which the host in Rust has inside."""

import os
from typing import Dict, Optional

_MARK = "=== "
#: What is different in this host, below a page.
_HERE = {
    "hunt": """
This pparse is in Python. It finds the same as the one in Rust, and takes
about 20 times as long. Its --jobs is 1 for folders, too.""",
    "scan": """
This pparse is in Python. It has no --memory-cap, and a "-" in the place of
the bytes in memory.""",
    "version": """
This pparse is in Python, and has no sources inside. They are programs beside
the plugins.""",
}


def pages() -> Dict[str, str]:
    with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "help.txt"), encoding="ascii") as f:
        parts = [p.partition("\n") for p in f.read().split(_MARK)[1:]]
    return {name: text.rstrip() for name, _, text in parts}


def page(command: Optional[str] = None) -> str:
    """The page of a command, or the first one."""
    from .cli import CliError

    all = pages()
    name = command or "pparse"
    if name not in all:
        raise CliError("no help about %s; there is help about %s" % (name, ", ".join(list(all)[1:])))
    return all[name] + ("\n" + _HERE[name] if name in _HERE else "")


def hint(command: Optional[str] = None) -> str:
    """What an error about the use of a command ends with."""
    return "see: pparse help" + (" " + command if command in pages() else "")
