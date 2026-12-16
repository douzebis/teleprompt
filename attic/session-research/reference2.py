# SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
#
# SPDX-License-Identifier: MIT

"""Plain interactive Bash, no rc, prompt 'P> ': commands either typed on the
pty (stdin = tty) or written to a pipe (stdin = pipe). Same timing."""
import os, select, time, sys, subprocess, fcntl, termios
def once(mode, cmd, bash):
    m, sl = os.openpty(); pr, pw = os.pipe()
    pid = os.fork()
    if pid == 0:
        os.setsid(); fcntl.ioctl(sl, termios.TIOCSCTTY, 0)
        os.dup2(pr if mode == "pipe" else sl, 0); os.dup2(sl, 1); os.dup2(sl, 2)
        os.execvp(bash, [bash, "--noprofile", "--norc", "--noediting", "-i"])
    os.close(sl); os.close(pr)
    out = b""
    def until(n, t):
        nonlocal out
        end = time.monotonic() + t
        while n not in out and time.monotonic() < end:
            r, _, _ = select.select([m], [], [], 0.05)
            if r: out += os.read(m, 65536)
        return n in out
    w = (lambda b: os.write(pw, b + b"\n")) if mode == "pipe" else (lambda b: os.write(m, b + b"\r"))
    w(b"PS1='P> '"); until(b"P> ", 5); out = b""
    w(cmd.encode()); until(b"RUNNING", 5); os.write(m, b"\x03")
    ok = until(b"P> ", 2)
    subprocess.run(["pkill", "-KILL", "-s", str(pid)]); os.waitpid(pid, 0); os.close(m); os.close(pw)
    return ok
n, bash = int(sys.argv[1]), sys.argv[2]
for mode in ("tty", "pipe"):
    lost = sum(not once(mode, "echo RU''NNING; sleep 100", bash) for _ in range(n))
    print(f"{bash} stdin={mode}: first Ctrl-C lost {lost}/{n}", flush=True)
