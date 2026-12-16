# SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
#
# SPDX-License-Identifier: MIT

import sys, subprocess
from harness import Session, Hang
cand, case = sys.argv[1], sys.argv[2]
s = Session(cand)
try:
    if case == "int":
        seq = s.send("echo RU''NNING; sleep 100")
        s.wait_output(b"RUNNING")
        s.keys(b"\x03")
        print("report", s.wait_report(seq, limit=3))
    elif case == "stop":
        seq = s.send("echo RU''NNING; sleep 100")
        s.wait_output(b"RUNNING")
        s.keys(b"\x1a")
        print("report", s.wait_report(seq, limit=3))
        seq = s.send("fg")
        s.pump(1)
        print("out after fg:", s.out)
        s.keys(b"\x03")
        print("report", s.wait_report(seq, limit=3))
    elif case == "monitor":
        s.run("echo M=$- ; ps -o pid,pgid,sid,tpgid,stat,comm -t $(tty)")
except Hang:
    print("HANG")
s.pump(0.3)
print("OUT:", s.out)
print("reports", s.reports, "exit", s.exit_status)
subprocess.run(["ps","-o","pid,pgid,sid,tpgid,stat,wchan:20,comm","-s",str(s.pid)])
subprocess.run(["pkill","-KILL","-s",str(s.pid)])
