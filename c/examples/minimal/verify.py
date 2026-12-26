"""Checks check's output with the Python message codec (the output must be canonical)."""
import os
import sys

here = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(here, "..", "..", "..", "python"))
from thirdparty.pparse import cbor, msg  # noqa: E402

lines = dict(line.split() for line in open(sys.argv[1]))
manifest_bytes = bytes.fromhex(lines["manifest"])
m = msg.decode_manifest(manifest_bytes)
assert msg.encode_manifest(m) == manifest_bytes, "manifest is not canonical"
assert m.id == "minimal_c" and m.identification.extensions == [".minimal"]
out_bytes = bytes.fromhex(lines["output"])
o = msg.decode_output(out_bytes)
assert msg.encode_output(o) == out_bytes, "output is not canonical"
assert isinstance(o.status, msg.Done) and o.status.consumed == 0
print("minimal_c: manifest and output decode and re-encode byte-identically")
