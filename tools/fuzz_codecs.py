"""Damages streams at random and decodes them, for every codec, with the debug build, whose arithmetic is checked.

    python3 tools/fuzz_codecs.py [--seconds 20] [--seed N] [--release] [CODEC ...]

A codec may end with any error but an internal one, and has to give the same in small steps as in large ones. What went wrong is
printed with the seed of the case; ``--seed N --seconds 0`` runs that case alone.
"""

import argparse
import os
import random
import signal
import sys
import time
from concurrent.futures import ProcessPoolExecutor

# With another package in PYTHONPATH, its codecs.
sys.path.append(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "python"))
from tests import test_codecs as t  # noqa: E402

LIMIT = 1 << 22  # of output that is read
SLOW = 10  # seconds for a case


def too_slow(*_):
    raise TimeoutError("not done after %d seconds" % SLOW)


def damaged(rng, data, other):
    b = bytearray(data)
    for _ in range(rng.choice((1, 1, 2, 5))):
        at, n = rng.randrange(len(b) + 1), rng.randrange(1, 40)
        kind = rng.randrange(7)
        if kind == 0:
            b[at : at + 1] = bytes([rng.randrange(256)])
        elif kind == 1:
            b[at : at + 1] = bytes([rng.choice((0, 1, 0x7F, 0x80, 0xFF))])
        elif kind == 2 and at < len(b):
            b[at] ^= 1 << rng.randrange(8)
        elif kind == 3:
            del b[at : at + n]
        elif kind == 4:
            b[at:at] = rng.randbytes(n)
        elif kind == 5:
            b[at : at + n] = rng.choice((b"\0", b"\xff")) * n
        else:
            i = rng.randrange(len(other) + 1)
            b[at:] = other[i:]
    return bytes(b) or b"\0"


def result(name, params, data, config):
    driver, (sid,) = t.opened(name, params, [data], config)
    out, at = [], 0
    while at < LIMIT:
        b = driver.read_range(t.Span(sid, at, 1 << 18))
        hole = None if b else next((h for h in driver.store.source(sid).holes if h.offset <= at < h.offset + h.length), None)
        if not b and hole is None:
            end = driver.derived_finish(sid)
            return out, end.length, end.error
        if b:
            out.append((at, b))
        at = at + len(b) if b else hole.offset + hole.length
    return out, None, None


def one(name, seed):
    rng = random.Random("%s %d" % (name, seed))
    cases = [(p, d) for p, l in t.CODECS[name] for label, d, _ in l if label != "long" and len(d) < 60000]
    (params, data), (_, other) = rng.choice(cases), rng.choice(cases)
    if rng.random() < 0.1:
        params = rng.choice(cases)[0]
    data = damaged(rng, data, other)
    small = t.Config(budget=t.msg.Budget(1, 1 << 20, 5000))
    signal.signal(signal.SIGALRM, too_slow)
    signal.alarm(SLOW)
    try:
        a, b = result(name, params, data, t.Config()), result(name, params, data, small)
    except Exception as e:
        return "%s: %s" % (type(e).__name__, e)
    finally:
        signal.alarm(0)
    joined = lambda r: b"".join(x for _, x in r[0])
    if any(r[2] and r[2][0] == "internal" for r in (a, b)):
        return "%s / %s" % (a[2], b[2])
    if None in (a[1], b[1]):
        return None if joined(a)[: LIMIT // 2] == joined(b)[: LIMIT // 2] else "the output differs"
    return None if (joined(a), a[1:]) == (joined(b), b[1:]) else "in small steps it is another result: %s / %s" % (a[1:], b[1:])


def work(args):
    name, first, step, seconds = args
    end, n, bad, worst = time.time() + seconds, 0, [], (0, 0)
    while True:
        seed, began = first + n * step, time.time()
        if wrong := one(name, seed):  # a step that never returns is not interrupted: look which process runs
            bad.append((seed, wrong))
        n, worst = n + 1, max(worst, (time.time() - began, seed))
        if time.time() >= end or len(bad) >= 5:
            return name, n, bad, worst


def main():
    p = argparse.ArgumentParser()
    p.add_argument("codecs", nargs="*")
    p.add_argument("--seconds", type=float, default=20)
    p.add_argument("--seed", type=int, default=0)
    p.add_argument("--release", action="store_true")
    p.add_argument("--jobs", type=int, default=os.cpu_count() // 2 or 1)
    args = p.parse_args()
    names = args.codecs or sorted(t.CODECS)
    each = 1 if args.seconds == 0 else max(1, args.jobs // len(names))
    if not args.release:
        t.Asks.build = "debug"
    totals, bad = {}, False
    with ProcessPoolExecutor(args.jobs) as pool:
        for name, n, wrong, worst in pool.map(work, [(n, args.seed + i, each, args.seconds) for n in names for i in range(each)]):
            count, slow = totals.get(name, (0, (0, 0)))
            totals[name] = count + n, max(slow, worst)
            for seed, what in wrong:
                bad = True
                print("%s seed %d: %s" % (name, seed, what))
    for name, (n, (slowest, seed)) in totals.items():
        print("%-10s %6d cases, the slowest %.1f s (seed %d)" % (name, n, slowest, seed))
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
