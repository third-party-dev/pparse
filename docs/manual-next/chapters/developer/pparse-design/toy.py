import json
import sys


def parse(path):
    with open(path, "rb") as f:
        size = int.from_bytes(f.read(8), "little")
        header = json.loads(f.read(size))
    return {name: t["shape"] for name, t in header.items()}


print(parse(sys.argv[1]))
