"""firmware.bin of the chapter: a tiny model and the beginning of an archive between erased memory. Standard library only."""

import io
import json
import sys
import zipfile

header = json.dumps({"w": {"dtype": "F32", "shape": [2, 4], "data_offsets": [0, 32]}}).encode()
header += b" " * (90 - len(header))
model = len(header).to_bytes(8, "little") + header + bytes(32)
out = io.BytesIO()
with zipfile.ZipFile(out, "w") as z:
    z.writestr(zipfile.ZipInfo("a.md"), b"find me please\n")
archive = out.getvalue()
with open((sys.argv[1] if len(sys.argv) > 1 else ".") + "/firmware.bin", "wb") as f:
    f.write(b"\xff" * 5000 + model + b"\xff" * 3000 + archive[:81])
