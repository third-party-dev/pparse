"""Cuts a file after every byte, and parses what is left."""
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

data = open(sys.argv[1], "rb").read()


def look(length):
    name = "cut%d.%s" % (length, sys.argv[1].rpartition(".")[2])
    open(name, "wb").write(data[:length])
    r = subprocess.run(["pparse", "parse", name], capture_output=True, text=True)
    lines = r.stdout.splitlines()
    notes = sum(line.lstrip().startswith("!") for line in lines)
    warned = notes > 0 or "[truncated]" in r.stdout
    return len(lines) - notes, warned, r.returncode in (0, 1, 3)  # fine, failed, waiting


with ThreadPoolExecutor(8) as pool:
    results = list(pool.map(look, range(len(data) + 1)))
pairs = zip(results, results[1:])
print(len(results), "lengths from 0 to", len(data))
print(sum(not fine for _, _, fine in results), "crashes")
print(sum(b[0] < a[0] for a, b in pairs), "times fewer nodes than one byte earlier")
print(sum(not warned for _, warned, _ in results), "lengths without a word that something is missing")
