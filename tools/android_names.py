#!/usr/bin/env python3
"""Make rust/pparse-android/src/attributes.txt, the names of Android's own attributes by the numbers that they have in resource files.

    python3 tools/android_names.py [--check] [framework-res.apk]

They are those that the framework declares public, as `aapt2 dump resources` prints them. A line is a name, whose number is one more than that of the line before, or @ and
the number of the next one."""

import argparse
import os
import re
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "rust", "pparse-android", "src", "attributes.txt")
FRAMEWORK = "/usr/share/android-framework-res/framework-res.apk"  # Debian's android-framework-res


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--check", action="store_true", help="only say whether the file is up to date")
    ap.add_argument("framework", nargs="?", default=FRAMEWORK)
    args = ap.parse_args()
    said = subprocess.run(["aapt2", "dump", "resources", args.framework], capture_output=True, text=True, check=True).stdout
    names = {int(i, 16): n for i, n in re.findall(r"^    resource (0x01[0-9a-f]{6}) attr/(\w+) PUBLIC$", said, re.M)}
    lines, last = [], None
    for i, name in sorted(names.items()):
        if last is None or i != last + 1:
            lines.append("@%08x" % i)
        lines.append(name)
        last = i
    text = "\n".join(lines) + "\n"
    if args.check:
        with open(OUT) as f:
            good = f.read() == text
        print("%d names, %s" % (len(names), "up to date" if good else "the file has others"))
        return 0 if good else 1
    with open(OUT, "w") as f:
        f.write(text)
    print("%d names" % len(names))
    return 0


if __name__ == "__main__":
    sys.exit(main())
