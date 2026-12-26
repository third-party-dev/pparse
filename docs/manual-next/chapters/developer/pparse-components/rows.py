"""How many rows of each kind a saved parse has."""
import collections
import json
import sys

for kind, n in collections.Counter(row[0] for row in json.load(sys.stdin)).items():
    print(n, kind)
