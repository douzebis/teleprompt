# SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
#
# SPDX-License-Identifier: MIT

"""Independent check: plain interactive Bash, commands typed on its terminal.
Type `echo RUNNING; sleep 100`, press Ctrl-C as soon as RUNNING shows, then
type `echo NEXT`. A healthy shell prints NEXT at once; a hung one waits for
`sleep 100`. Counts hangs; on a hang, records who owns the terminal."""
import fcntl
import os
import select
import subprocess
import sys
import termios
import time


def once(bash):
    m, sl = os.openpty()
    pid = os.fork()
    if pid == 0:
        os.setsid()
        fcntl.ioctl(sl, termios.TIOCSCTTY, 0)
        for fd in (0, 1, 2):
            os.dup2(sl, fd)
        os.execvp(bash, [bash, "--noprofile", "--norc", "--noediting", "-i"])
    out = b""

    def until(needle, t):
        nonlocal out
        end = time.monotonic() + t
        while needle not in out and time.monotonic() < end:
            r, _, _ = select.select([m], [], [], 0.05)
            if r:
                out += os.read(m, 65536)
        return needle in out

    os.write(m, b"PS1='P> '\r")
    until(b"P> ", 5)
    out = b""
    os.write(m, b"echo RU''NNING; sleep 100\r")
    until(b"RUNNING", 5)
    os.write(m, b"\x03")
    until(b"P> ", 2)
    out = b""
    # The next command runs *before* Bash adopts a leftover child (the
    # adoption follows the command, execute_cmd.c:958), so NEXT alone
    # proves nothing: a second command must run too.
    os.write(m, b"echo NE''XT\r")
    ok = until(b"NEXT", 3)
    if ok:
        os.write(m, b"echo AF''TER\r")
        ok = until(b"AFTER", 3)
    owner = None
    if not ok:
        # From outside the session, the slave isn't our terminal; on Linux
        # the master reports the slave's foreground process group.
        fg = os.tcgetpgrp(m)
        owner = "bash" if fg == pid else "sleep"
    subprocess.run(["pkill", "-KILL", "-s", str(pid)])
    os.waitpid(pid, 0)
    os.close(m)
    os.close(sl)
    return ok, owner


n, bash = int(sys.argv[1]), sys.argv[2]
hangs = {"bash": 0, "sleep": 0}
for _ in range(n):
    ok, owner = once(bash)
    if not ok:
        hangs[owner] += 1
print(f"{bash}: {sum(hangs.values())}/{n} hung after one Ctrl-C; "
      f"terminal owned by {hangs}", flush=True)
