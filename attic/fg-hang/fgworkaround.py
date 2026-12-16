# SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
#
# SPDX-License-Identifier: MIT

"""teleprompt's workaround for the Ctrl-Z then fg bug (RUNLOG.md), checked
in the bug state itself, in the driver (candidate C2).

Each trial: `echo RUNNING; sleep 100`; as soon as RUNNING shows, wait a
random 0-400 us (Fable's trick: the key then lands in the fork window more
often), then Ctrl-Z until the step reports. On 148 (stopped), ask
`__tp_stopped_jobs` (stopped-jobs.bash) and check its answer by acting on it:
  "1 1": Bash has a current job; `fg` must resume job 1;
  "0 1": the bug state; `fg` must fail (`current: no such job`), and
         `fg %1`, the advice teleprompt gives, must resume job 1.
Resumed means Bash echoes the job's command; then Ctrl-C until the step
reports 130. Any other answer or outcome is a failure: recorded in
workaround-N.txt, and the run stops.

Usage: TP_BASH=... python3 fgworkaround.py TRIALS [BUG_STATES]
Stops after TRIALS trials or BUG_STATES bug states seen (default 3)."""

import os
import random
import re
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from harness import Hang, Session2

PRESSES = 5
FUNCTION = os.path.join(HERE, "stopped-jobs.bash")


class Failure(Exception):
    pass


def press_until_report(s, key, seq):
    for n in range(1, PRESSES + 1):
        s.keys(key)
        try:
            return n, s.wait_report(seq, limit=0.5)
        except Hang:
            continue
    raise Failure(f"{PRESSES} presses of {key!r}, no report")


def step(s, text, log, limit=5):
    """Runs a step; returns (status, output); logs both."""
    s.out = b""
    r = s.wait_report(s.send(text), limit=limit)
    log.append((text, r[1], s.out))
    return r[1], s.out


def resume(s, text, log):
    """`fg` or `fg %1` must echo the job, then a Ctrl-C must end it (130)."""
    s.out = b""
    seq = s.send(text)
    try:
        s.wait_output(b"sleep 100", limit=5)
    except Hang:
        log.append((text, None, s.out))
        raise Failure(f"{text}: job not resumed") from None
    n, r = press_until_report(s, b"\x03", seq)
    log.append((text, r[1], s.out, f"{n} Ctrl-C"))
    if r[1] != 130:
        raise Failure(f"{text}: status {r[1]} after Ctrl-C, expected 130")


def trial(s, log):
    """Returns "no-stop", "normal" or "bug"; raises Failure."""
    status, _ = step(s, f"source {FUNCTION}", log)
    if status != 0:
        raise Failure("source failed")
    seq = s.send("echo RU''NNING; sleep 100")
    s.wait_output(b"RUNNING")
    end = time.perf_counter() + random.uniform(0, 400e-6)
    while time.perf_counter() < end:
        pass
    n, r = press_until_report(s, b"\x1a", seq)
    log.append(("stop", r[1], f"{n} Ctrl-Z"))
    if r[1] != 148:
        return "no-stop"
    _, out = step(s, "printf '<%s>\\n' \"$(__tp_stopped_jobs)\"", log)
    m = re.search(rb"<([0-9 ]*)>", out)
    answer = m.group(1).decode() if m else None
    if answer == "1 1":
        resume(s, "fg", log)
        return "normal"
    if answer == "0 1":
        status, out = step(s, "fg", log)
        if status != 1 or b"current: no such job" not in out:
            raise Failure(f"bug state, but fg gave {status} {out!r}")
        resume(s, "fg %1", log)
        return "bug"
    raise Failure(f"__tp_stopped_jobs answered {answer!r}")


def main():
    trials = int(sys.argv[1])
    wanted = int(sys.argv[2]) if len(sys.argv) > 2 else 3
    counts = {"no-stop": 0, "normal": 0, "bug": 0}
    start = time.time()
    for i in range(trials):
        if i and i % 250 == 0:
            print(f"progress: {i} trials, {time.time() - start:.0f} s, {counts}", flush=True)
        s = Session2("C2")
        log = []
        try:
            kind = trial(s, log)
            counts[kind] += 1
            if kind == "bug":
                print(f"trial {i}: bug state, workaround held: {log!r}", flush=True)
                if counts["bug"] >= wanted:
                    break
        except (Failure, Hang, EOFError) as e:
            path = os.path.join(HERE, f"workaround-{i}.txt")
            with open(path, "w") as f:
                f.write(f"trial {i}: {type(e).__name__}: {e}\n")
                f.write(f"steps: {log!r}\n")
                f.write(f"reports left: {s.reports!r}\n")
                f.write(f"output (last 600 bytes): {s.out[-600:]!r}\n")
            print(f"trial {i}: FAILURE {e}, see {path}", flush=True)
            break
        finally:
            # check=False: pkill exits 1 when the session already ended.
            subprocess.run(["pkill", "-KILL", "-s", str(s.pid)], check=False)
            s.close()
    print(f"done: {i + 1} trials, {time.time() - start:.0f} s, {counts}", flush=True)


if __name__ == "__main__":
    main()
