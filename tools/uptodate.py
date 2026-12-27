#!/usr/bin/env python3
"""tools/uptodate.py PROGRAM FOLDER...: whether a program was built after the last change of what it is made from.

Prints the newest file that is younger than the program, with exit code 1; nothing and 0 if there is none. The tests of pparse-full and
yannt-full ask this, since they test a program that no other recipe builds again.
"""

import os
import sys

#: What does not go into a program.
OTHER = {"target", "tests", "fuzz", "benches", "examples", "docs", "outputs", "__pycache__", ".git"}
SOURCES = (".rs", ".toml", ".lock", ".sh", ".py", ".config", ".pparse-bundle", "Kconfig")


def younger(program, *folders):
    """The newest source that was changed after the program was built, or None."""
    newest, at = None, os.stat(program).st_mtime_ns
    for folder in folders:
        for d, inside, names in os.walk(folder):
            inside[:] = [i for i in inside if i not in OTHER]
            for n in names:
                if n.endswith(SOURCES) and not n.startswith("test_"):
                    p = os.path.join(d, n)
                    t = os.stat(p).st_mtime_ns
                    if t > at:
                        newest, at = p, t
    return newest


def out_of_date(program, how, *folders):
    """What a test says when it is skipped, or None."""
    p = younger(program, *folders)
    return p and "%s is out of date: %s was changed after it was built; %s" % (os.path.basename(program), os.path.relpath(p, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..")), how)


if __name__ == "__main__":
    found = younger(*sys.argv[1:])
    if found:
        sys.exit(print(found) or 1)
