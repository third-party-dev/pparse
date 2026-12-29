#!/usr/bin/env python3
"""Takes the picture of menuconfig for the manual: pparse-menuconfig.py [--text]

Runs the real program in a terminal of 80 by 24 characters, with a .config of its own, goes to the menu of the parsers, and writes what is on
the screen into pparse-menuconfig.svg beside this file, or prints it with --text. Take it again when the menu has changed. Linux or macOS;
standard library only.
"""
import fcntl
import os
import pty
import re
import select
import struct
import subprocess
import sys
import tempfile
import termios
import time
from pathlib import Path
from xml.sax.saxutils import escape

HERE = Path(__file__).resolve().parent
PROGRAM = HERE.parents[2] / "buildconfig/buildconfig.py"
ROWS, COLUMNS = 24, 80
FG, BG = "#1b1b1b", "#ffffff"
COLORS = ["#1b1b1b", "#b3261e", "#2e7d32", "#dcc25a", "#1f4fa3", "#7b3fa0", "#0f7480", "#f1f1f1",
          "#5f5f5f", "#d93025", "#3c9a40", "#b58900", "#3367d6", "#9c4dcc", "#1795a5", "#ffffff"]
SEQUENCE = re.compile(r"\x1b(?:\[([?>]?)([\d;]*)([@-~])|[()][A-Z0-9]|[=>78M]|\][^\x07]*\x07)")


class Screen:
    """As much of a terminal as curses uses here. What it doesn't know is an error, and not a wrong picture."""

    def __init__(self):
        self.cells = [[(" ", (None, None, False))] * COLUMNS for _ in range(ROWS)]
        self.y = self.x = 0
        self.look = (None, None, False)
        self.last, self.rest = " ", ""

    def feed(self, text):
        text, i = self.rest + text, 0
        while i < len(text):
            c = text[i]
            if c == "\x1b":
                m = SEQUENCE.match(text, i)
                if not m:
                    if len(text) - i > 40:
                        raise ValueError("unknown: %r" % text[i:i + 40])
                    break
                if m[3] and not m[1]:
                    self.command(m[3], [int(n or 0) for n in m[2].split(";")])
                i = m.end()
                continue
            i += 1
            if c == "\r":
                self.x = 0
            elif c == "\n":
                self.y = min(self.y + 1, ROWS - 1)
            elif c == "\b":
                self.x = max(self.x - 1, 0)
            elif c >= " ":
                self.put(c)
        self.rest = text[i:]

    def put(self, c):
        if self.x == COLUMNS:
            self.x, self.y = 0, min(self.y + 1, ROWS - 1)
        self.cells[self.y][self.x] = (c, self.look)
        self.x, self.last = self.x + 1, c

    def blank(self, y, start, end):
        for x in range(start, min(end, COLUMNS)):
            self.cells[y][x] = (" ", self.look)

    def command(self, name, n):
        one = n[0] or 1
        if name == "H":
            self.y, self.x = one - 1, (n[1] if len(n) > 1 and n[1] else 1) - 1
        elif name == "d":
            self.y = one - 1
        elif name == "G":
            self.x = one - 1
        elif name in "ABCD":
            self.y += {"A": -one, "B": one}.get(name, 0)
            self.x += {"D": -one, "C": one}.get(name, 0)
        elif name == "K":
            self.blank(self.y, 0 if n[0] else self.x, self.x + 1 if n[0] == 1 else COLUMNS)
        elif name == "J":
            if n[0] != 2:
                self.blank(self.y, self.x, COLUMNS)
            for y in range(0 if n[0] == 2 else self.y + 1, ROWS):
                self.blank(y, 0, COLUMNS)
        elif name == "X":
            self.blank(self.y, self.x, self.x + one)
        elif name == "b":
            for _ in range(one):
                self.put(self.last)
        elif name == "m":
            self.paint(n)
        elif name == "r":  # the part that scrolls: only the whole screen
            if n not in ([0], [1, ROWS]):
                raise ValueError("a part of the screen scrolls")
        elif name not in "tlhn":  # the size of the window, modes and questions
            raise ValueError("unknown: %s %r" % (name, n))

    def paint(self, n):
        fg, bg, bold = self.look
        while n:
            k = n.pop(0)
            if k == 0:
                fg, bg, bold = None, None, False
            elif k in (1, 22):
                bold = k == 1
            elif k in (39, 49):
                fg, bg = (None, bg) if k == 39 else (fg, None)
            elif k in (38, 48) and n[0] == 5:
                color, n = n[1], n[2:]
                if color > 15:
                    raise ValueError("color %d" % color)
                fg, bg = (color, bg) if k == 38 else (fg, color)
            elif 30 <= k % 60 < 38 and k < 98:
                fg = k % 60 - 30 + 8 * (k > 60)
            elif 40 <= k % 60 < 48 and k < 108:
                bg = k % 60 - 40 + 8 * (k > 60)
            else:
                raise ValueError("look %d" % k)
        self.look = (fg, bg, bold)

    def lines(self):
        return ["".join(c for c, _ in row).rstrip() for row in self.cells]


def take(*menus):
    """The screen after these menus were opened, one after the other."""
    with tempfile.TemporaryDirectory() as folder:
        config = Path(folder) / ".config"
        # The first run puts kconfiglib in place, and says so.
        subprocess.run([sys.executable, str(PROGRAM), "--config", str(config), "defconfig", "default"], check=True, stdout=subprocess.DEVNULL)
        pid, fd = pty.fork()
        if pid == 0:
            os.environ.update(TERM="xterm-256color", LC_ALL="C.UTF-8", LINES=str(ROWS), COLUMNS=str(COLUMNS))
            os.environ.pop("MENUCONFIG_STYLE", None)
            os.execv(sys.executable, [sys.executable, str(PROGRAM), "--config", str(config), "menuconfig"])
        fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, COLUMNS, 0, 0))
        screen = Screen()

        def settle(done):
            end = time.monotonic() + 20
            while time.monotonic() < end:
                if select.select([fd], [], [], 0.4)[0]:
                    screen.feed(os.read(fd, 65536).decode("utf-8"))
                elif done():
                    return
            sys.exit("the menu didn't come:\n" + "\n".join(screen.lines()))

        try:
            settle(lambda: "(Top)" in screen.lines()[0])
            for menu in menus:
                rows = [i for i, line in enumerate(screen.lines()) if line.strip().startswith(menu)]
                if not rows:
                    sys.exit("no menu %r:\n%s" % (menu, "\n".join(screen.lines())))
                os.write(fd, b"j" * (rows[0] - 2) + b"\n")  # under the path and the title
                settle(lambda: menu in screen.lines()[0])
        finally:
            os.close(fd)  # it ends without its terminal, and without saving
            os.waitpid(pid, 0)
        return screen


def svg(screen):
    w, h, pad = 9.0, 20, 14
    width, height = COLUMNS * w + 2 * pad, ROWS * h + 2 * pad
    out = ['<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 %d %d" role="img" font-family="\'JetBrains Mono NL\',\'JetBrains Mono\',\'DejaVu Sans Mono\',Menlo,Consolas,monospace" font-size="14.5">' % (width, height),
           "<title>menuconfig of pparse, the menu of the parsers</title>",
           '<rect x="1" y="1" width="%d" height="%d" rx="6" fill="%s" stroke="#5f5f5f" stroke-width="1.5"/>' % (width - 2, height - 2, BG)]
    for y, row in enumerate(screen.cells):
        x = 0
        while x < COLUMNS:
            look, end = row[x][1], x
            while end < COLUMNS and row[end][1] == look:
                end += 1
            fg, bg, bold = look
            text = "".join(c for c, _ in row[x:end])
            if bg is not None:
                out.append('<rect x="%g" y="%d" width="%g" height="%d" fill="%s"/>' % (pad + x * w, pad + y * h, (end - x) * w, h, COLORS[bg]))
            for m in re.finditer(r"\S+(?: \S+)*", text):  # each at its place, whatever font there is
                out.append('<text x="%g" y="%g" textLength="%g" lengthAdjust="spacingAndGlyphs" fill="%s"%s xml:space="preserve">%s</text>' % (
                    pad + (x + m.start()) * w, pad + y * h + 15, len(m[0]) * w, FG if fg is None else COLORS[fg], ' font-weight="bold"' if bold else "", escape(m[0])))
            x = end
    return "\n".join(out + ["</svg>", ""])


if __name__ == "__main__":
    shot = take("Plugins and bundles", "Parsers")
    if sys.argv[1:] == ["--text"]:
        print("\n".join(shot.lines()))
    else:
        (HERE / "pparse-menuconfig.svg").write_text(svg(shot), encoding="utf-8")
