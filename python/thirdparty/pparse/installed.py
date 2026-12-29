"""Plugins of installed packages, found by their entry points (spec/abi-v1.md, "Installed packages").

A wheel names them in the group ``pparse.plugins``. The name begins with the language that the plugins were written in; the value says how
they are read:

    [pparse.plugins]
    rust = thirdparty.pparse.plugins.rust            a package without code: its folder has compiled plugins and bundles
    python.mug = mugs.parser:Mug                     a Python plugin: what is called to make one (``sdk.Plugin``)
"""

from __future__ import annotations

import importlib
import importlib.util
import re
from dataclasses import dataclass
from importlib import metadata
from typing import List

GROUP = "pparse.plugins"


@dataclass
class Installed:
    package: str  # as pip calls it
    version: str
    name: str
    value: str

    @property
    def language(self) -> str:
        return self.name.partition(".")[0]

    @property
    def is_python(self) -> bool:
        return ":" in self.value

    def folders(self) -> List[str]:
        """Where the files of a package without code are. ``ImportError`` if it isn't there."""
        try:
            spec = importlib.util.find_spec(self.value)
        except (ImportError, ValueError, AttributeError):
            spec = None
        found = list(spec.submodule_search_locations or ()) if spec is not None else []
        if not found:
            raise ImportError("the package has no %s: it was installed without its plugins" % self.value)
        return found

    def factory(self):
        """What makes the Python plugin. Any error of its module can come from here."""
        module, _, name = self.value.partition(":")
        made = importlib.import_module(module)
        for part in name.split("."):
            made = getattr(made, part)
        return made


def installed() -> List[Installed]:
    """All entry points of the group, in the order of the packages' names. The first package of a name in ``sys.path`` hides the others."""
    out, seen = [], set()
    for d in metadata.distributions():
        name = d.metadata.get("Name")
        key = re.sub(r"[-_.]+", "-", name or "").lower()
        if not key or key in seen:
            continue
        seen.add(key)
        out += [Installed(name, d.version or "", e.name, e.value) for e in d.entry_points if e.group == GROUP]
    return sorted(out, key=lambda i: (i.package.lower(), i.name))
