# SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
#
# SPDX-License-Identifier: MIT

import sys, os, subprocess
from harness import Session, Hang
def trial(cand, line):
    s = Session(cand)
    try:
        s.seq += 1
        os.write(s.cmd_w, (line % s.seq).encode() + b"\n")
        s.wait_output(b"RUNNING")
        s.keys(b"\x03")
        s.wait_report(s.seq, limit=2)
        return True
    except Hang:
        return False
    finally:
        subprocess.run(["pkill","-KILL","-s",str(s.pid)]); s.close()
V = {
 "raw":            "__tp_seq=%d; echo RUNNING; sleep 100",
 "raw+tty":        "__tp_seq=%d; { echo RUNNING; sleep 100; } </dev/tty",
 "eval":           "__tp_seq=%d; eval 'echo RUNNING; sleep 100'",
 "eval+tty":       "__tp_seq=%d; eval 'echo RUNNING; sleep 100' </dev/tty",
 "full(C)":        "__tp_seq=%d; __tp_restore \"$__tp_ul\"; eval -- 'echo RUNNING; sleep 100' </dev/tty",
}
n = int(sys.argv[1])
for k, line in V.items():
    lost = sum(not trial("C", line) for _ in range(n))
    print(f"{k:10s} lost {lost}/{n}", flush=True)
