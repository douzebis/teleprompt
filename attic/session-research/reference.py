# SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
#
# SPDX-License-Identifier: MIT

"""Reference: a plain interactive Bash on a pty, commands *typed* into it
(no driver at all). Measures how often a Ctrl-C sent right after the
command's first output is lost by Bash itself."""
import os, pty, select, time, sys, signal, subprocess
MARK = b"RUNNING\r\n"; DELAY = float(os.environ.get("DELAY", "0"))
def once(cmd):
    pid, fd = pty.fork()
    if pid == 0:
        os.execvp("bash", ["bash", "--noprofile", "--norc", "--noediting", "-i"])
    out = b""
    def until(n, t):
        nonlocal out
        end = time.monotonic() + t
        while n not in out and time.monotonic() < end:
            r, _, _ = select.select([fd], [], [], 0.05)
            if r:
                try: out += os.read(fd, 65536)
                except OSError: return False
        return n in out
    os.write(fd, b"PS1='P> '\r"); until(b"P> ", 5); out = b""
    os.write(fd, cmd.encode() + b"\r")
    until(MARK, 5)
    time.sleep(DELAY * __import__("random").random()); os.write(fd, b"\x03")
    ok = until(b"P> ", 2)
    subprocess.run(["pkill", "-KILL", "-s", str(pid)]); os.waitpid(pid, 0); os.close(fd)
    return ok
n = int(sys.argv[1]); c = sys.argv[2]; MARK = sys.argv[3].encode() if len(sys.argv) > 3 else b"RUNNING\r\n"
lost = sum(not once(c) for _ in range(n))
print(f"{c!r}: first Ctrl-C lost {lost}/{n}")
