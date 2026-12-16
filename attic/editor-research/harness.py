# SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
#
# SPDX-License-Identifier: MIT

"""Drive an editor probe through a pty, emulate the screen with pyte,
and check for residue: after navigating to command k, the screen must be
identical to a fresh start at command k (same width)."""
import fcntl, os, pty, select, signal, struct, sys, termios, time
import pyte

KEYS = {
    "up": "\x1b[A", "down": "\x1b[B", "cp": "\x10", "cn": "\x0e",
    "pgup": "\x1b[5~", "pgdn": "\x1b[6~", "f1": "\x1bOP", "f2": "\x1bOQ",
    "f3": "\x1bOR", "f5": "\x1b[15~", "cc": "\x03", "cd": "\x04",
    "cs": "\x13", "enter": "\r", "cxh": "\x18h", "cxd": "\x18d", "cxk": "\x18k",
    "cxenter": "\x18\r", "undo": "\x1f", "tab": "\t", "ca": "\x01", "ce": "\x05",
    "cz": "\x1a", "cy": "\x19", "cxcu": "\x18\x15",
}


class Term:
    def __init__(self, argv, cols, rows, cwd=None):
        self.cols, self.rows = cols, rows
        self.screen = pyte.Screen(cols, rows)
        self.stream = pyte.ByteStream(self.screen)
        pid, fd = pty.fork()
        if pid == 0:
            if cwd:
                os.chdir(cwd)
            os.environ["TERM"] = "xterm-256color"
            os.execvp(argv[0], argv)
        self.pid, self.fd = pid, fd
        self.setsize(cols, rows)
        self.raw = b""
        self.settle(0.6)

    def setsize(self, cols, rows):
        fcntl.ioctl(self.fd, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))

    def resize(self, cols, rows):
        self.cols, self.rows = cols, rows
        self.screen.resize(rows, cols)
        self.setsize(cols, rows)
        os.kill(self.pid, signal.SIGWINCH)
        self.settle()

    def settle(self, quiet=0.15, limit=3.0):
        end = time.time() + limit
        while time.time() < end:
            r, _, _ = select.select([self.fd], [], [], quiet)
            if not r:
                return
            try:
                data = os.read(self.fd, 65536)
            except OSError:
                return
            if not data:
                return
            self.raw += data
            self.stream.feed(data)

    def send(self, key):
        os.write(self.fd, KEYS.get(key, key).encode())
        self.settle()

    def lines(self):
        return [l.rstrip() for l in self.screen.display]

    def text(self):
        return "\n".join(self.lines()).rstrip()

    def close(self):
        try:
            os.kill(self.pid, signal.SIGKILL)
            os.waitpid(self.pid, 0)
        except Exception:
            pass
        os.close(self.fd)


def fresh(argv, k, cols, rows):
    t = Term(argv + [str(k)], cols, rows)
    s = (t.text(), (t.screen.cursor.x, t.screen.cursor.y))
    t.close()
    return s
