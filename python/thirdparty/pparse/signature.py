"""Signatures of plugins (yannt-6wr3), the Python twin of ``pparse-platform``'s signature.rs: ``<file>.sig`` beside a file is an OpenSSH
signature of its bytes in the namespace ``pparse-plugin``, as ``ssh-keygen -Y sign -n pparse-plugin -f KEY FILE`` writes it. The keys that
are trusted are in a file of ``allowed_signers`` (ssh-keygen(1)), one for each source of plugins.

Ed25519 signatures are verified with the package ``cryptography`` where it is installed; without it, and for other kinds of keys and for
keys with options, ``ssh-keygen`` does it. Without both, a signature cannot be checked, and the file is refused."""

from __future__ import annotations

import base64
import binascii
import hashlib
import subprocess
from typing import List, Optional, Tuple

NAMESPACE = "pparse-plugin"
_ED25519 = b"ssh-ed25519"

NOT_TRUSTED = "its signature is not by a key that is trusted for its source"
NOT_FITTING = "its signature does not fit: the file was changed, or it was signed for something else"


class Refused(Exception):
    pass


def _strings(b: bytes, n: int) -> List[bytes]:
    """``n`` strings of the SSH wire format, and nothing behind them."""
    out = []
    for _ in range(n):
        size = int.from_bytes(b[:4], "big")
        if len(b) < 4 + size:
            raise ValueError
        out.append(b[4 : 4 + size])
        b = b[4 + size :]
    if b:
        raise ValueError
    return out


def _parse(signature: bytes) -> Tuple[bytes, bytes, bytes, str, bytes]:
    """The key, the namespace, the reserved field, the hash and the signature proper (PROTOCOL.sshsig)."""
    lines = signature.decode("ascii").strip().splitlines()
    if lines[0].strip() != "-----BEGIN SSH SIGNATURE-----" or lines[-1].strip() != "-----END SSH SIGNATURE-----":
        raise ValueError
    b = base64.b64decode("".join(x.strip() for x in lines[1:-1]), validate=True)
    if b[:10] != b"SSHSIG\0\0\0\1":
        raise ValueError
    key, namespace, reserved, hashed, sig = _strings(b[10:], 5)
    return key, namespace, reserved, hashed.decode("ascii"), sig


def _by_library(data: bytes, signature: bytes, keys: bytes) -> Optional[bool]:
    """Whether the signature is good; None if it is for ssh-keygen to say. ``Refused`` for a key that is not there."""
    try:
        from cryptography.exceptions import InvalidSignature
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey
    except ImportError:
        return None
    try:
        key, namespace, reserved, hashed, sig = _parse(signature)
        kind, public = _strings(key, 2)
        sig_kind, raw = _strings(sig, 2)
    except (ValueError, IndexError, binascii.Error):
        return None
    if kind != _ED25519 or sig_kind != _ED25519 or hashed not in ("sha256", "sha512") or len(public) != 32:
        return None
    text = base64.b64encode(key)
    lines = [x.split() for x in keys.splitlines() if x.strip() and not x.strip().startswith(b"#")]
    lines = [x for x in lines if text in x]
    if not lines:
        # A certificate, or nothing.
        return None
    # `principals type key [comment]` is all that is read here; options (dates, namespaces, …) are not.
    if any(len(x) < 3 or x[1] != _ED25519 or x[2] != text or x[0].startswith(b"!") or b'"' in x[0] for x in lines):
        return None
    if namespace != NAMESPACE.encode():
        return False
    field = lambda b: len(b).to_bytes(4, "big") + b  # noqa: E731
    signed = b"SSHSIG" + field(namespace) + field(reserved) + field(hashed.encode()) + field(hashlib.new(hashed, data).digest())
    try:
        Ed25519PublicKey.from_public_bytes(public).verify(raw, signed)
    except (InvalidSignature, ValueError):
        return False
    return True


def _keygen(args: List[str], data: bytes) -> Optional[bytes]:
    """``ssh-keygen -Y …`` with this input: what it wrote if it succeeded."""
    try:
        r = subprocess.run(["ssh-keygen", "-Y", *args], input=data, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    except OSError:
        raise Refused("its signature cannot be checked: ssh-keygen cannot be run, and the package cryptography is not there or not enough") from None
    return r.stdout if r.returncode == 0 else None


class Verifier:
    def __init__(self) -> None:
        #: signatures found good, by the digests of the file, the signature and the keys: a rescan does not verify them again.
        #: Only in memory, because a record on disk could be forged.
        self._good: set = set()

    def check(self, path: str, data: bytes, signers: Optional[str], required: bool) -> None:
        """``Refused`` if these bytes, read from ``path``, may not be used from a source with these keys."""
        if signers is None:
            if required:
                raise Refused("signatures are required, and no keys are given for its source")
            return
        sig = path + ".sig"
        try:
            with open(sig, "rb") as f:
                signature = f.read()
        except FileNotFoundError:
            if required:
                raise Refused("it has no signature, which is required") from None
            return
        except OSError:
            raise Refused("its signature cannot be read") from None
        try:
            with open(signers, "rb") as f:
                keys = f.read()
        except OSError:
            raise Refused("the trusted keys %s cannot be read" % signers) from None
        known = tuple(hashlib.sha256(b).digest() for b in (data, signature, keys))
        if known in self._good:
            return
        good = _by_library(data, signature, keys)
        if good is None:
            found = (_keygen(["find-principals", "-s", sig, "-f", signers], b"") or b"").decode("utf-8", "replace").splitlines()
            name = next((n.strip() for n in (found[0].split(",") if found else []) if n.strip() and not n.strip().startswith("!")), None)
            if name is None:
                raise Refused(NOT_TRUSTED)
            good = _keygen(["verify", "-s", sig, "-f", signers, "-I", name, "-n", NAMESPACE], data) is not None
        if not good:
            raise Refused(NOT_FITTING)
        self._good.add(known)
