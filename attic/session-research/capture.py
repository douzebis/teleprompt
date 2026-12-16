#!/usr/bin/env python3

# SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
#
# SPDX-License-Identifier: MIT

"""Run one contract case until it hangs, then keep the session alive and
dump what every process is doing. Single key press, no retries.

usage: capture.py CASE MAXTRIALS [--strace OUTPREFIX]
CASE: int_sleep | int_immediate | stop | exit
Env: TP_BASH selects the Bash.
"""
import fcntl
import os
import struct
import subprocess
import sys
import termios
import time

import harness
from harness import Session, Hang

CASE = sys.argv[1] if len(sys.argv) > 2 else None
MAX = int(sys.argv[2]) if len(sys.argv) > 2 else 0
STRACE = sys.argv[4] if len(sys.argv) > 4 and sys.argv[3] == "--strace" else None
ORIG_ARGV = list(harness.CANDIDATES["C"]["argv"])


def now():
    return "%.6f" % time.time()


class Traced(Session):
    """Session that timestamps every harness-side event (wall clock, to
    line up with strace -tt)."""

    def __init__(self, *a, **k):
        self.events = []
        super().__init__(*a, **k)

    def ev(self, what):
        self.events.append((now(), what))

    def pump(self, timeout):
        before_out, before_rep = len(self.out), len(self.reports)
        super().pump(timeout)
        if len(self.out) != before_out:
            self.ev("pty-out %r" % self.out[before_out:])
        if len(self.reports) != before_rep:
            self.ev("report %r" % (self.reports[before_rep:],))
        if self.exit_status is not None and not any("exit" in e[1] for e in self.events):
            self.ev("waitpid: exit %r" % self.exit_status)

    def keys(self, data):
        self.ev("key-write %r" % data)
        super().keys(data)

    def send(self, text):
        seq = super().send(text)
        self.ev("cmd-sent seq=%d %r" % (seq, text))
        return seq


def proc_lines(pid, keys=("State", "SigPnd", "ShdPnd", "SigBlk", "SigIgn", "SigCgt")):
    out = {}
    try:
        with open("/proc/%d/status" % pid) as f:
            for line in f:
                k = line.split(":")[0]
                if k in keys:
                    out[k] = line.split(":", 1)[1].strip()
    except OSError as e:
        out["err"] = str(e)
    for name in ("wchan", "stack"):
        try:
            with open("/proc/%d/%s" % (pid, name)) as f:
                out[name] = f.read().strip().replace("\n", " | ")
        except OSError as e:
            out[name] = "(%s)" % e.strerror
    return out


def diagnose(s):
    print("---- HUNG at", now())
    fg = struct.unpack("i", fcntl.ioctl(s.master, termios.TIOCGPGRP, b"\0" * 4))[0]
    print("pty foreground pgrp (TIOCGPGRP on master):", fg)
    attrs = termios.tcgetattr(s.master)
    print("pty lflag ISIG=%d ICANON=%d ECHO=%d" % (
        bool(attrs[3] & termios.ISIG), bool(attrs[3] & termios.ICANON), bool(attrs[3] & termios.ECHO)))
    ps = subprocess.run(["ps", "-o", "pid,ppid,pgid,sid,tpgid,stat,wchan:22,args", "-s", str(s.pid)],
                        capture_output=True, text=True).stdout
    print(ps, end="")
    for line in ps.splitlines()[1:]:
        pid = int(line.split()[0])
        print("  pid %d:" % pid, proc_lines(pid))
    print("harness timeline:")
    for t, e in s.events:
        print("  ", t, e)


def startup_hang_report():
    print("STARTUP HANG at", now())
    out = subprocess.run("ps -o pid,ppid,pgid,sid,tpgid,stat,wchan:22,args -u $(id -u) | grep -E 'rc_c.bash|PID' | grep -v grep",
                         shell=True, capture_output=True, text=True).stdout
    print(out, end="")
    for line in out.splitlines()[1:]:
        pid = int(line.split()[0])
        print("  pid %d:" % pid, proc_lines(pid))
        try:
            print("    fds:", {fd: os.readlink("/proc/%d/fd/%s" % (pid, fd)) for fd in os.listdir("/proc/%d/fd" % pid)})
        except OSError as e:
            print("    fds:", e)


def trial():
    try:
        s = Traced("C")
    except Hang:
        startup_hang_report()
        sys.exit(0)
    try:
        if CASE in ("int_sleep", "stop"):
            seq = s.send("echo RU''NNING; sleep 100")
            s.wait_output(b"RUNNING")
            s.keys(b"\x03" if CASE == "int_sleep" else b"\x1a")
            s.wait_report(seq, limit=2)
        elif CASE == "int_immediate":
            seq = s.send("sleep 100")
            s.keys(b"\x03")
            s.wait_report(seq, limit=2)
        elif CASE == "exit":
            s.send("exit 3")
            s.wait_until(lambda: s.exit_status is not None, 2)
        return s, False
    except Hang:
        return s, True


def main():
    if STRACE:
        harness.CANDIDATES["C"]["argv"] = [
            "strace", "-f", "-tt", "-o", STRACE + ".cur",
            "-e", "trace=process,signal,ioctl,read,write,setpgid,wait4"] + ORIG_ARGV
    for i in range(MAX):
        s, hung = trial()
        if hung:
            print("trial %d: HANG" % i)
            diagnose(s)
            # Is it still hung later? Does a second press recover it?
            s.pump(1.0)
            print("after 1 s more: reports=%r exit=%r" % (s.reports, s.exit_status))
            if STRACE:
                os.rename(STRACE + ".cur", STRACE + ".hang")
                with open(STRACE + ".hang.harness", "w") as f:
                    f.writelines("%s %s\n" % e for e in s.events)
            subprocess.run(["pkill", "-KILL", "-s", str(s.pid)])
            s.close()
            return
        if STRACE:
            os.replace(STRACE + ".cur", STRACE + ".pass")
            with open(STRACE + ".pass.harness", "w") as f:
                f.writelines("%s %s\n" % e for e in s.events)
        subprocess.run(["pkill", "-KILL", "-s", str(s.pid)])
        s.close()
    print("no hang in %d trials" % MAX)


if __name__ == "__main__":
    main()
