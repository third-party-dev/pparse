"""The sample of the chapter: a ZIP archive between other bytes, all of it combined with 5a. Standard library only."""

import io
import os
import sys
import zipfile

os.chdir(sys.argv[1] if len(sys.argv) > 1 else ".")
out = io.BytesIO()
with zipfile.ZipFile(out, "w") as z:
    z.writestr(zipfile.ZipInfo("labels.json"), '["cat", "dog"]')
with open("flash.bin", "wb") as f:
    f.write(bytes(b ^ 0x5A for b in b"\xff" * 1000 + out.getvalue() + b"\xff" * 500))
