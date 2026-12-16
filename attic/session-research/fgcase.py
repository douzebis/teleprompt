# SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
#
# SPDX-License-Identifier: MIT

"""Stop a job, `fg` it, single Ctrl-C right after Bash prints the job.
On a hang: who owns the pty, the process tree, and a second press."""
import fcntl, struct, subprocess, sys, termios
from harness import Session2, Hang
from capture import proc_lines
def fg(s): return struct.unpack("i", fcntl.ioctl(s.master, termios.TIOCGPGRP, b"\0"*4))[0]
n, maxh = int(sys.argv[1]), int(sys.argv[2]); hangs = recovered = lost1 = 0
for i in range(n):
    s = Session2("C2")
    try:
        seq = s.send("echo RU''NNING; sleep 100"); s.wait_output(b"RUNNING")
        for _ in range(5):              # stop it (a lost Ctrl-Z is not under test here)
            s.keys(b"\x1a")
            try: s.wait_report(seq, limit=0.5); break
            except Hang: pass
        s.out = b""
        seq = s.send("fg"); s.wait_output(b"sleep 100")
        s.keys(b"\x03")
        try:
            s.wait_report(seq, limit=2); continue
        except Hang:
            pass
        owner = "bash" if fg(s) == s.pid else "job"
        tree = subprocess.run(["ps","-o","pid=,pgid=,stat=,wchan:16=,args=","-s",str(s.pid)],capture_output=True,text=True).stdout.strip().replace("\n"," / ")
        s.keys(b"\x03")
        try:
            s.wait_report(seq, limit=2); rec = "recovered on 2nd press"; recovered += 1
        except Hang:
            rec = "STILL HUNG"
        hangs += 1
        print("trial %d: owner=%s; %s; %s" % (i, owner, tree, rec), flush=True)
        if hangs >= maxh: break
    finally:
        subprocess.run(["pkill","-KILL","-s",str(s.pid)]); s.close()
print("fg+Ctrl-C: %d single-press hangs in %d trials (%d recovered on 2nd press)" % (hangs, i + 1, recovered))
