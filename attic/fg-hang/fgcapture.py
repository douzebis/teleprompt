# SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
#
# SPDX-License-Identifier: MIT

"""Ctrl-Z then fg, in teleprompt's driver (candidate C2), until a permanent
hang: five presses of the key, 0.5 s apart, with no report from Bash.

Each trial:
  1. `echo RUNNING; sleep 100`; as soon as RUNNING shows, Ctrl-Z until the
     step reports (expected status 148, stopped);
  2. `fg`; as soon as Bash echoes the job, Ctrl-C until the step reports
     (expected 130).
A first press lost to Bash's fork race (spec S4 item 7) is retried, as a
presenter would; that is not what this hunts.

A step that times out (`running`: no RUNNING; `stop` or `fg_int`: five
presses without a report; `fg_echo`: `fg` sent, the job not echoed within
5 s) is a hang. On a hang, the script records the phase, the process states and
the session's output in hang-N.txt, then replaces itself with gdb attached
to Bash (allowed: under ptrace_scope 1 only an ancestor may attach, and
after exec gdb is Bash's parent), which writes Bash's backtrace to
hang-N.gdb.txt and detaches.

Usage: TP_BASH=... python3 fgcapture.py TRIALS"""

import fcntl
import os
import shutil
import struct
import subprocess
import sys
import termios
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from harness import Hang, Session2

PRESSES = 5

# The debugger to attach on a hang: GDB, else gdb on PATH; checked at start,
# so that a missing one fails at once, not at the one hang that matters.
GDB = shutil.which(os.environ.get("GDB", "gdb"))


def fg_pgrp(s):
    raw = fcntl.ioctl(s.master, termios.TIOCGPGRP, b"\0" * 4)
    return struct.unpack("i", raw)[0]


def press_until_report(s, key, seq):
    """Returns (presses, report), or (PRESSES, None) on a permanent hang."""
    for n in range(1, PRESSES + 1):
        s.keys(key)
        try:
            return n, s.wait_report(seq, limit=0.5)
        except Hang:
            continue
    return PRESSES, None


def proc_status(pid):
    keep = ("State", "SigPnd", "ShdPnd", "SigBlk", "SigIgn", "SigCgt")
    try:
        with open(f"/proc/{pid}/status") as f:
            return " ".join(
                line.split()[0] + line.split()[1] for line in f if line.startswith(keep)
            )
    except OSError as e:
        return str(e)


def dump(s, path, phase, presses, steps, jobs):
    # check=False: ps exits 1 with no output if the session has vanished;
    # the dump then records an empty tree instead of failing mid-capture.
    tree = subprocess.run(
        [
            "ps",
            "-o",
            "pid=,ppid=,pgid=,sid=,tpgid=,stat=,wchan:24=,args=",
            "-s",
            str(s.pid),
        ],
        capture_output=True,
        text=True,
        check=False,
    ).stdout
    with open(path, "w") as f:
        f.write(f"phase {phase}, {presses} presses, no report\n")
        f.write(f"bash pid {s.pid}, terminal foreground group {fg_pgrp(s)}\n")
        f.write(f"reports so far: {s.reports!r}\n")
        f.write(f"steps (name, presses, report): {steps!r}\n")
        f.write(f"jobs -l, asked after the hang: {jobs!r}\n")
        f.write("process tree (pid ppid pgid sid tpgid stat wchan args):\n")
        f.write(tree)
        for line in tree.splitlines():
            pid = int(line.split()[0])
            f.write(f"  {pid}: {proc_status(pid)}\n")
        f.write(f"session output (last 600 bytes): {s.out[-600:]!r}\n")


def ask_jobs(s, steps):
    """After an fg_echo hang Bash is idle, reading its input: ask it what
    jobs it knows. Records the fg step's own report first, if it came."""
    try:
        steps.append(("fg", 0, s.wait_report(s.seq, limit=1)))
    except Hang:
        steps.append(("fg", 0, None))
    s.out = b""
    try:
        r = s.wait_report(s.send("jobs -l"), limit=2)
    except Hang:
        return f"no report; output {s.out!r}"
    return f"status {r[1]}; output {s.out!r}"


def attach_gdb(s, path):
    """Replace this process with gdb on Bash; keep the session's fds open
    across the exec, so the terminal isn't hung up before gdb attaches."""
    for fd in (s.master, s.cmd_w, s.rep_r):
        if fd is not None:
            os.set_inheritable(fd, True)
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o644)
    os.dup2(fd, 1)
    os.dup2(fd, 2)
    os.execv(
        GDB,
        [
            "gdb",
            "-batch",
            "-p",
            str(s.pid),
            "-ex",
            "bt",
            "-ex",
            "info signals SIGINT",
            "-ex",
            "info signals SIGTSTP",
            "-ex",
            "info signals SIGCHLD",
        ],
    )


def main():
    trials = int(sys.argv[1])
    if GDB is None:
        sys.exit("gdb not found: set GDB to its path")
    stats = {"stop": {}, "fg_int": {}}
    start = time.time()
    for i in range(trials):
        if i and i % 250 == 0:
            print(f"progress: {i} trials, {time.time() - start:.0f} s", flush=True)
        s = Session2("C2")
        keep = False
        phase, n, r = "running", 0, None
        steps = []
        try:
            # Any timeout, whatever the step, is captured under its name.
            try:
                seq = s.send("echo RU''NNING; sleep 100")
                s.wait_output(b"RUNNING")
                phase = "stop"
                n, r = press_until_report(s, b"\x1a", seq)
                steps.append(("stop", n, r))
                if r is not None:
                    stats["stop"][n] = stats["stop"].get(n, 0) + 1
                    s.out = b""
                    seq = s.send("fg")
                    phase, n, r = "fg_echo", 0, None
                    s.wait_output(b"sleep 100", limit=5)
                    phase = "fg_int"
                    n, r = press_until_report(s, b"\x03", seq)
                    steps.append(("fg_int", n, r))
                    if r is not None:
                        stats["fg_int"][n] = stats["fg_int"].get(n, 0) + 1
            except Hang:
                r = None
            if r is None:
                path = os.path.join(HERE, f"hang-{i}.txt")
                jobs = ask_jobs(s, steps) if phase == "fg_echo" else None
                dump(s, path, phase, n, steps, jobs)
                print(f"trial {i}: HANG in {phase}, see {path}", flush=True)
                keep = True
                attach_gdb(s, os.path.join(HERE, f"hang-{i}.gdb.txt"))
        finally:
            if not keep:
                # check=False: pkill exits 1 when the session already ended.
                subprocess.run(["pkill", "-KILL", "-s", str(s.pid)], check=False)
                s.close()
    print(
        f"no permanent hang in {trials} trials ({time.time() - start:.0f} s); "
        f"presses needed: {stats!r}",
        flush=True,
    )


if __name__ == "__main__":
    main()
