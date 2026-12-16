# SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
#
# SPDX-License-Identifier: MIT

import os, sys, subprocess, harness
from harness import Session, Hang
# Wrap candidate C's bash in strace.
spec = harness.CANDIDATES["C"]
log = sys.argv[1]
spec["argv"] = ["strace", "-f", "-tt", "-o", log, "-e", "trace=execve,setpgid,ioctl,rt_sigaction,kill,wait4,clone,fork,vfork,clone3", "-e", "signal=SIGINT,SIGCHLD"] + spec["argv"]
for i in range(30):
    s = Session("C")
    s.seq += 1
    os.write(s.cmd_w, ("__tp_seq=%d; echo RUNNING; sleep 100\n" % s.seq).encode())
    s.wait_output(b"RUNNING")
    s.keys(b"\x03")
    try:
        s.wait_report(s.seq, limit=2); lost = False
    except Hang:
        lost = True
    subprocess.run(["pkill","-KILL","-s",str(s.pid)]); s.close()
    if lost:
        print("lost at trial", i); break
    os.unlink(log)
