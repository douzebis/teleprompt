# SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
#
# SPDX-License-Identifier: MIT

"""Can a Ctrl-C at the fork end teleprompt's session? (Fable, 2026-12-16: on
5.3.9 and devel, an interactive Bash reading the terminal can exit 130, its
next read failing with EIO.) The driver's Bash reads steps from a pipe; this
checks that it survives.

Each trial: `echo RUNNING; sleep 100`; a random 0-400 us after RUNNING,
Ctrl-C until the step reports (after five, the emergency stop: see
emergency_stop); then `echo ALIVE` must report 0. A session that ends, or
any other failure, is recorded in intexit-N.txt and stops the run.

Usage: TP_BASH=... python3 intexit.py TRIALS"""

import fcntl
import os
import random
import signal
import struct
import subprocess
import sys
import termios
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from harness import Hang, Session2

PRESSES = 5


def emergency_stop(s):
    """Item 7's first bug: Bash kept the terminal, the Ctrl-C went to it.
    Does what D10's emergency stop does (its foreground check, then SIGINT
    to the step's process groups), and returns the step's report."""
    raw = fcntl.ioctl(s.master, termios.TIOCGPGRP, b"\0" * 4)
    fg = struct.unpack("i", raw)[0]
    if fg != s.pid:
        raise Hang(f"no report, terminal foreground group {fg}, not Bash's")
    out = subprocess.run(
        ["ps", "-o", "pgid=", "-s", str(s.pid)],
        capture_output=True,
        text=True,
        check=True,
    ).stdout
    for pgid in {int(x) for x in out.split()} - {s.pid}:
        os.killpg(pgid, signal.SIGINT)
    return s.wait_report(s.seq, limit=2)


def main():
    trials = int(sys.argv[1])
    presses = {}
    start = time.time()
    for i in range(trials):
        if i and i % 500 == 0:
            print(f"progress: {i} trials, {time.time() - start:.0f} s, {presses}", flush=True)
        s = Session2("C2")
        log = []
        try:
            seq = s.send("echo RU''NNING; sleep 100")
            s.wait_output(b"RUNNING")
            end = time.perf_counter() + random.uniform(0, 400e-6)
            while time.perf_counter() < end:
                pass
            for n in range(1, PRESSES + 1):
                s.keys(b"\x03")
                try:
                    r = s.wait_report(seq, limit=0.5)
                    break
                except Hang:
                    continue
            else:
                r, n = emergency_stop(s), "stuck"
            log.append(("int", r, n))
            presses[n] = presses.get(n, 0) + 1
            r = s.wait_report(s.send("echo ALIVE"), limit=5)
            log.append(("alive", r))
            if r[1] != 0:
                raise Hang(f"echo ALIVE: status {r[1]}")
        except (Hang, EOFError) as e:
            path = os.path.join(HERE, f"intexit-{i}.txt")
            with open(path, "w") as f:
                f.write(f"trial {i}: {type(e).__name__}: {e}\n")
                f.write(f"steps: {log!r}\nexit status: {s.exit_status!r}\n")
                f.write(f"output (last 600 bytes): {s.out[-600:]!r}\n")
            print(f"trial {i}: FAILURE {e}, see {path}", flush=True)
            break
        finally:
            # check=False: pkill exits 1 when the session already ended.
            subprocess.run(["pkill", "-KILL", "-s", str(s.pid)], check=False)
            s.close()
    print(f"done: {i + 1} trials, {time.time() - start:.0f} s, presses: {presses}", flush=True)


if __name__ == "__main__":
    main()
