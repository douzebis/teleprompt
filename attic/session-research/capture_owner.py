# SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
#
# SPDX-License-Identifier: MIT

"""Trace driver C under strace until a Ctrl-C hang leaves the terminal with
a given owner ("bash" or "child"); keep that trace as traces/owner-OWNER.

Usage: [TP_BASH=bash-5.1] python3 capture_owner.py OWNER MAX_TRIALS"""
import fcntl
import os
import struct
import subprocess
import sys
import termios

import capture
import harness

WANT, MAX = sys.argv[1], int(sys.argv[2])
OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "traces",
                   "owner-" + WANT)
ORIG = list(harness.CANDIDATES["C"]["argv"])
harness.CANDIDATES["C"]["argv"] = [
    "strace", "-f", "-tt", "-o", OUT + ".cur",
    "--seccomp-bpf", "-e", "trace=ioctl,setpgid,clone,clone3,wait4,execve",
] + ORIG


def fg_pgrp(s):
    raw = fcntl.ioctl(s.master, termios.TIOCGPGRP, b"\0" * 4)
    return struct.unpack("i", raw)[0]


def session_pids(s):
    """Bash's pid: strace's direct child, the session leader."""
    out = subprocess.run(["ps", "-o", "pid=", "--ppid", str(s.pid)],
                         capture_output=True, text=True).stdout.split()
    return [int(p) for p in out]


for i in range(MAX):
    s = capture.Traced("C")
    try:
        seq = s.send("echo RU''NNING; sleep 100")
        s.wait_output(b"RUNNING")
        s.keys(b"\x03")
        try:
            s.wait_report(seq, limit=2)
            continue
        except capture.Hang:
            pass
        bash_pids = session_pids(s)
        owner = "bash" if fg_pgrp(s) in bash_pids else "child"
        print("trial %d: hang, terminal owner %s" % (i, owner), flush=True)
        if owner == WANT:
            os.replace(OUT + ".cur", OUT)
            with open(OUT + ".harness", "w") as f:
                f.writelines("%s %s\n" % e for e in s.events)
            print("kept", OUT)
            break
    finally:
        subprocess.run(["pkill", "-KILL", "-s", str(s.pid)])
        s.close()
print("done: %d trials" % (i + 1))
