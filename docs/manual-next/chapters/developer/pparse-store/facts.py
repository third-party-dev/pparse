"""Counts the nodes of a saved parse, and their different values."""
import collections
import json
import sys

nodes = [row[1] for row in json.load(sys.stdin) if row[0] == "node"]
values = [json.dumps(node[8]) for node in nodes]
print(len(nodes), "nodes")
print(len(set(values)), "different values")
for value, times in collections.Counter(values).most_common(5):
    print("%6d times %s" % (times, value))
