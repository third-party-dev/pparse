"""The size of some files, and how much pparse reads to parse them."""
import os
import subprocess
import sys

print("%16s %12s" % ("in the file", "read"))
for path in sys.argv[1:]:
    r = subprocess.run(["pparse", "parse", path, "--stats"], stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
    read = int(r.stderr.split("bytes_read=")[1].split()[0])
    print("{:16,} {:12,}  {}".format(os.stat(path).st_size, read, path))
