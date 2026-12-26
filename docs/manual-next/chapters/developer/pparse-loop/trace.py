"""One line for each step of a recording that pparse made with --record."""
import sys

from thirdparty.pparse import cbor, msg, sdk


def steps(path):
    with open(path, "rb") as f:
        while (frame := sdk.read_frame(f)) is not None:
            r = cbor.Reader(frame)
            r.array()
            if r.text() == "step":
                yield msg.decode_input(r.bytes_()), msg.decode_output(r.bytes_())


def words(things):
    names = [type(x).__name__ for x in things]
    names = [n.removesuffix("Op").removesuffix("Req").removesuffix("Reply").lower() for n in names]
    return ", ".join("%d %s" % (names.count(n), n) for n in dict.fromkeys(names)) or "-"


for number, (given, said) in enumerate(steps(sys.argv[1]), 1):
    came = given.windows + [r.result for r in given.replies]
    print("%2d  gets %-10s writes %-7s asks for %-9s %s" % (
        number, words(came), words(said.ops), words(said.requests), words([said.status])[2:]))
