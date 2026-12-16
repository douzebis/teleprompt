# SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
#
# SPDX-License-Identifier: MIT

import os, select, time, sys, subprocess, fcntl, termios
def once(rc, env, prefix):
    m, sl = os.openpty(); pr, pw = os.pipe(); rr, rw = os.pipe()
    pid = os.fork()
    if pid == 0:
        os.setsid(); fcntl.ioctl(sl, termios.TIOCSCTTY, 0)
        os.dup2(pr, 0); os.dup2(sl, 1); os.dup2(sl, 2); os.dup2(rw, 201)
        argv = ["bash", "--noprofile", "--noediting"] + (["--rcfile", rc] if rc else ["--norc"]) + ["-i"]
        os.execvpe("bash", argv, dict(os.environ, **env))
    os.close(sl); os.close(pr); os.close(rw)
    out = b""
    def until(n, t):
        nonlocal out
        end = time.monotonic() + t
        while n not in out and time.monotonic() < end:
            r, _, _ = select.select([m, rr], [], [], 0.05)
            for f in r:
                d = os.read(f, 65536)
                if f == m: out += d
        return n in out
    os.write(pw, b"echo REA''DY\n"); until(b"READY", 5); out = b""
    os.write(pw, prefix + b"echo RU''NNING; sleep 100; echo DO''NE\n"); until(b"RUNNING", 5); os.write(m, b"\x03")
    os.write(pw, b"echo NE''XT\n")
    ok = until(b"NEXT", 2)
    subprocess.run(["pkill", "-KILL", "-s", str(pid)]); os.waitpid(pid, 0); os.close(m); os.close(pw); os.close(rr)
    return ok
n = int(sys.argv[1])
cfgs = {
 "norc":               (None, {}, b""),
 "norc+env":           (None, {"LC_ALL": "C", "TERM": "xterm"}, b""),
 "rc_c":               ("rc_c.bash", {}, b""),
 "norc+seqprefix":     (None, {}, b"__tp_seq=1; "),
 "rc_c+env+seqprefix": ("rc_c.bash", {"LC_ALL": "C", "TERM": "xterm"}, b"__tp_seq=1; "),
}
for k, c in cfgs.items():
    lost = sum(not once(*c) for _ in range(n))
    print(f"{k:22s} lost {lost}/{n}", flush=True)
