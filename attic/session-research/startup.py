# SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
#
# SPDX-License-Identifier: MIT

"""Start sessions until one fails to report ready; diagnose it alive."""
import subprocess, sys, time
import harness
from harness import Session, Hang
from capture import proc_lines
import capture
orig = Session.wait_report
class Probe(Session):
    def wait_report(self, seq, limit=10.0):
        return orig(self, seq, 3.0 if seq == 0 else limit)
n = int(sys.argv[1])
for i in range(n):
    t0 = time.time()
    try:
        s = Probe("C")
    except Hang:
        # The object is half-built; find the newest bash session of ours.
        print("trial %d: STARTUP HANG after %.1fs" % (i, time.time() - t0))
        out = subprocess.run("ps -o pid,ppid,pgid,sid,tpgid,stat,wchan:22,args -u $(id -u) | grep -E 'rc_c.bash|PID' | grep -v grep", shell=True, capture_output=True, text=True).stdout
        print(out)
        for line in out.splitlines()[1:]:
            pid = int(line.split()[0]); print("  pid", pid, proc_lines(pid))
        break
    subprocess.run(["pkill", "-KILL", "-s", str(s.pid)]); s.close()
else:
    print("no startup hang in", n)
