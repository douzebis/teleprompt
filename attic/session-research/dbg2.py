# SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
#
# SPDX-License-Identifier: MIT

import subprocess, fcntl, struct, termios
from harness import Session2, Hang
for i in range(300):
    s = Session2("C2")
    raw = []
    orig = s.pump
    try:
        seq = s.send("while :; do :; done")
        s.keys(b"\x03")
        s.wait_report(seq, limit=2)
    except Hang:
        fg = struct.unpack("i", fcntl.ioctl(s.master, termios.TIOCGPGRP, b"\0"*4))[0]
        print("trial", i, "HANG; out=%r reports_left=%r rep_buf=%r fg=%d bash=%d" % (s.out, s.reports, s.rep_buf, fg, s.pid))
        subprocess.run(["ps","-o","pid,pgid,stat,wchan:20,pcpu,args","-s",str(s.pid)])
        print(open("/proc/%d/status" % s.pid).read().split("SigQ")[1][:200])
        subprocess.run(["pkill","-KILL","-s",str(s.pid)]); s.close()
        break
    subprocess.run(["pkill","-KILL","-s",str(s.pid)]); s.close()
