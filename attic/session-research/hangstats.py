# SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
#
# SPDX-License-Identifier: MIT

"""Collect N hangs of a case (single press); for each: who owns the pty,
then a second press of the same key: does the session recover?"""
import fcntl, os, struct, subprocess, sys, termios
import harness
from capture import Traced, Hang
CASE, N, MAXT = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
key = b"\x1a" if CASE == "stop" else b"\x03"
def fg(s): return struct.unpack("i", fcntl.ioctl(s.master, termios.TIOCGPGRP, b"\0"*4))[0]
hangs = 0
for i in range(MAXT):
    s = Traced("C")
    try:
        if CASE == "int_immediate":
            seq = s.send("sleep 100")
        else:
            seq = s.send("echo RU''NNING; sleep 100"); s.wait_output(b"RUNNING")
        s.keys(key)
        try:
            s.wait_report(seq, limit=2); continue
        except Hang:
            pass
        hangs += 1
        owner = "bash" if fg(s) == s.pid else "child"
        kids = subprocess.run(["ps","-o","pid=,pgid=,stat=,args=","--ppid",str(s.pid)],capture_output=True,text=True).stdout.strip()
        s.keys(key)
        try:
            r = s.wait_report(seq, limit=2); rec = "recovered, report %r" % (r[:2],)
        except Hang:
            rec = "STILL HUNG (fg now %s)" % ("bash" if fg(s) == s.pid else "child")
        print("trial %d: pty owner=%s; children: %s; 2nd press -> %s" % (i, owner, kids.replace("\n"," / "), rec), flush=True)
        if hangs >= N: break
    finally:
        subprocess.run(["pkill","-KILL","-s",str(s.pid)]); s.close()
print("hangs %d in %d trials" % (hangs, i + 1))
