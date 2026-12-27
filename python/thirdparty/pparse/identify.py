"""``identify`` requests: what a range of a source is, by the rules a file is identified with
(spec/identification.md, "Inside containers"), and the fixed state of profiles. The twin of the Rust
driver's ``identify.rs``."""

from __future__ import annotations

from typing import List, Optional, Tuple

from . import cbor
from .cbor import Span

#: The most bytes read for the signatures.
HEAD = 1 << 16


class IdentifyMixin:
    def _table(self):
        if self._scanner is None:
            self._scanner = self.plugins.scanner()
        return self._scanner

    def identify(self, name: str, r) -> List[Tuple[str, Optional[str]]]:
        """What opens the range ``r``, as (plugin, profile): empty when nothing matches, several when the
        rules do not decide. ``name`` may be a path; only its last part counts."""
        from .probe import PluginProber
        from .scanner import Sample

        table = self._table()
        if table is None:
            return []
        want = min(max(table.sample_len(), 16), HEAD, r.length)
        head = self.read_range(Span(r.source, r.offset, want))
        prober = PluginProber(self.plugins, self.read_range, r, lambda e: self.plugins.bundle_file(e.name))
        found = table.identify(Sample(name.rsplit("/", 1)[-1], head), prober)
        return [(m.plugin, None if m.name == m.plugin else m.name) for m in found]

    def _entry(self, plugin: str, name: str):
        table = self._table()
        e = table.entry(name) if table is not None else None
        return e if e is not None and e.plugin == plugin else None

    def _profile_plugin(self, name: str) -> Optional[str]:
        """The plugin of the entry with exactly this name."""
        table = self._table()
        e = table.entry(name) if table is not None else None
        return e.plugin if e is not None and e.name == name else None

    def _has_profile(self, plugin: str, name: str) -> bool:
        return self._entry(plugin, name) is not None

    def _profile_fixed(self, plugin: str, name: str) -> Optional[bytes]:
        """The encoded fixed state of a profile of ``plugin``."""
        e = self._entry(plugin, name)
        return None if e is None else self._entry_fixed(e)

    def _entry_fixed(self, e) -> Optional[bytes]:
        if e.fixed.kind == "none":
            return self._given(e.plugin)
        if e.fixed.kind == "value":
            return e.fixed.data
        data = self.plugins.bundle_file(e.name)
        return None if data is None else cbor.encode(bytes(data))
