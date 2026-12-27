"""Identities (spec/identity.md): the UUIDs by which an index across many parses refers to things. The twin of
``pparse-core``'s ``identity.rs``.

Data is identified by what it is (its digest), a node by the parse that made it, and a path can be turned into a
locator, which says where something was looked for and not what it is.
"""

from __future__ import annotations

import os
import uuid
from typing import Optional
from urllib.parse import quote_from_bytes

from .cbor import NodeRef
from .unipath import SOURCE, Part, parse

#: ``uuid5(NAMESPACE_URL, "unipath:")``: the namespace of data and locators.
NAMESPACE = uuid.UUID("3a4b0ef0-11e0-561a-9d6d-f414d8d502f9")


def data_id(sha256: bytes) -> uuid.UUID:
    """The UUID of a piece of data, from the SHA-256 of its (decoded) bytes. Equal bytes have equal ids wherever they are."""
    return uuid.uuid5(NAMESPACE, "sha256:" + bytes(sha256).hex())


def node_id(parse_id: uuid.UUID, r: NodeRef) -> uuid.UUID:
    """The UUID of a node: from the id of its parse and its row, so that nothing has to be kept per node."""
    return uuid.uuid5(parse_id, "%d.%d" % (r.id, r.generation))


def locator(path: str) -> uuid.UUID:
    """The UUID of a canonical path (see :func:`canonical`)."""
    return uuid.uuid5(NAMESPACE, path)


def canonical(chain, folder: Optional[str] = None) -> str:
    """The one spelling of a unipath that a locator is made from. A relative path starts at ``folder``, by default the
    current one."""
    out = []
    for p in parse(chain):
        keys = _keys(p)
        if p.type == "dat" and not p.driver and not keys:
            continue  # it only holds checks: it selects nothing
        if p.driver == SOURCE:
            s = p.name.decode("utf-8", "replace")
        elif p.type == "file" and p.name.startswith((b"http://", b"https://")):
            s = _web(p.text)
        elif p.type == "file":
            path = p.name if p.name.startswith(b"/") else os.fsencode(os.getcwd() if folder is None else folder) + b"/" + p.name
            s = "file://" + "".join("/" + quote_from_bytes(step, "") for step in path.split(b"/") if step not in (b"", b"."))
        else:
            s = "%s%s:/%s" % (p.type, "+" + p.driver if p.driver else "", quote_from_bytes(p.name, "/"))
        out.append(s + ("?" + "&".join(keys) if keys else ""))
    return "#".join(out)


def _keys(p: Part) -> list:
    """The keys that choose an object, sorted: ``id.*`` and those of the driver, without the ones that only say the default."""
    ids = [kv for kv in p.filters if kv[0].startswith("id.") and kv != ("id.occurrence", "last")]
    return sorted("%s=%s" % tuple(quote_from_bytes(x.encode("utf-8"), "") for x in kv) for kv in [*ids, *p.native])


def _web(url: str) -> str:
    """A web address with its scheme and host in lowercase and without the port that the scheme has anyway."""
    scheme, _, rest = url.partition("://")
    at = min((i for i in (rest.find("/"), rest.find("?")) if i >= 0), default=len(rest))
    host = "".join(c.lower() if c.isascii() else c for c in rest[:at])
    host = host.removesuffix(":80" if scheme == "http" else ":443")
    return "%s://%s%s%s" % (scheme, host, "" if rest[at:].startswith("/") else "/", rest[at:])
