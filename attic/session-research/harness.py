#!/usr/bin/env python3

# SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
#
# SPDX-License-Identifier: MIT

"""Throwaway research harness: drive Bash in a pseudo-terminal the way
teleprompt would, and test candidate drivers against spec 0001 S4's
session contract.

Architecture reproduced: Bash is the session leader of a pty (setsid +
TIOCSCTTY), job control on; a private pipe pair on fds 200 (commands in)
and 201 (reports out), NUL-framed; the harness writes keystrokes to the
pty master as the relay would. Liveness by waitpid.
"""
import fcntl
import os
import select
import signal
import sys
import termios
import time

BASH = os.environ.get("TP_BASH", "bash")
HERE = os.path.dirname(os.path.abspath(__file__))
CMD_FD, REP_FD = 200, 201


def ansi_c_quote(text: str) -> str:
    """Encode any text as a Bash $'...' word: one line, no special chars."""
    out = []
    for b in text.encode():
        c = chr(b)
        if c.isascii() and (c.isalnum() or c in " _-./,:=+"):
            out.append(c)
        else:
            out.append("\\x%02x" % b)
    return "$'" + "".join(out) + "'"


# --------------------------------------------------------------------------
# Candidate drivers. Each defines: argv, how the command pipe is wired
# (fd 200, or Bash's stdin), and how a command is framed on the pipe.
# Every candidate reports "seq\0status\0pwd\0" on fd 201.

RESTORE = r'''
__tp_restore() { return "$__tp_st"; }
'''

DRIVER_A = r'''
set -m
set +H
shopt -s expand_aliases
__tp_st=0 __tp_ul= __tp_seq=0
__tp_restore() { return "$__tp_st"; }
printf '%s\0%s\0%s\0' "$__tp_seq" "$__tp_st" "$PWD" >&201
while IFS= read -r -d '' -u 200 __tp_seq && IFS= read -r -d '' -u 200 __tp_c; do
  __tp_restore "$__tp_ul"
  eval -- "$__tp_c"
  __tp_st=$? __tp_ul=$_
  printf '%s\0%s\0%s\0' "$__tp_seq" "$__tp_st" "$PWD" >&201
done
'''

# B: interactive Bash on the pty; PROMPT_COMMAND loops on read + eval.
RC_B = r'''
set +H
set +o history
PS1= PS2= PS0=
__tp_seq=0
__tp_restore() { return "$__tp_st"; }
PROMPT_COMMAND='__tp_st=$? __tp_ul=$_
while :; do
  printf "%s\0%s\0%s\0" "$__tp_seq" "$__tp_st" "$PWD" >&201
  IFS= read -r -d "" -u 200 __tp_seq && IFS= read -r -d "" -u 200 __tp_c || exit 99
  __tp_restore "$__tp_ul"
  eval -- "$__tp_c"
  __tp_st=$? __tp_ul=$_
done'
'''

# C: interactive Bash whose *input* is the command pipe (stdin); stdout and
# stderr are the pty (controlling terminal). Each command arrives as ONE
# line: `__tp_seq=N; __tp_restore "$__tp_ul"; eval -- $'...' </dev/tty`.
# PROMPT_COMMAND reports after every top-level line, including after an
# interrupt (Bash's own SIGINT handling returns to the top level).
RC_C = r'''
set +H
set +o history
PS1= PS2= PS0=
__tp_seq=0 __tp_st=0 __tp_ul=
__tp_restore() { return "$__tp_st"; }
PROMPT_COMMAND='__tp_st=$? __tp_ul=$_; printf "%s\0%s\0%s\0" "$__tp_seq" "$__tp_st" "$PWD" >&201'
'''


def write_rc(name, text):
    path = os.path.join(HERE, name)
    with open(path, "w") as f:
        f.write(text)
    return path


CANDIDATES = {
    "A": dict(
        argv=[BASH, "--noprofile", "--norc", "-c", DRIVER_A, "teleprompt"],
        stdin="pty",
        frame="nul",
    ),
    "B": dict(
        argv=[BASH, "--noprofile", "--noediting", "--rcfile",
              write_rc("rc_b.bash", RC_B), "-i"],
        stdin="pty",
        frame="nul",
    ),
    "C": dict(
        argv=[BASH, "--noprofile", "--noediting", "--rcfile",
              write_rc("rc_c.bash", RC_C), "-i"],
        stdin="pipe",
        frame="line",
    ),
}


class Hang(Exception):
    pass


class Session:
    def __init__(self, cand):
        self.cand = cand
        spec = CANDIDATES[cand]
        self.frame = spec["frame"]
        self.master, slave = os.openpty()
        # A sane cooked terminal, as a real one would be.
        attrs = termios.tcgetattr(slave)
        attrs[3] |= termios.ICANON | termios.ECHO | termios.ISIG
        termios.tcsetattr(slave, termios.TCSANOW, attrs)
        fcntl.ioctl(slave, termios.TIOCSWINSZ, b"\x18\x00\x50\x00\x00\x00\x00\x00")
        cmd_r, self.cmd_w = os.pipe()
        self.rep_r, rep_w = os.pipe()
        pid = os.fork()
        if pid == 0:
            try:
                os.setsid()
                fcntl.ioctl(slave, termios.TIOCSCTTY, 0)
                if spec["stdin"] == "pipe":
                    os.dup2(cmd_r, 0)
                else:
                    os.dup2(slave, 0)
                    os.dup2(cmd_r, CMD_FD)
                os.dup2(slave, 1)
                os.dup2(slave, 2)
                os.dup2(rep_w, REP_FD)
                for fd in (CMD_FD, REP_FD, 0, 1, 2):
                    try:
                        os.set_inheritable(fd, True)
                    except OSError:
                        pass
                for fd in (slave, cmd_r, rep_w, self.master, self.cmd_w, self.rep_r):
                    if fd > 2 and fd not in (CMD_FD, REP_FD):
                        try:
                            os.close(fd)
                        except OSError:
                            pass
                for s in (signal.SIGINT, signal.SIGTSTP, signal.SIGQUIT,
                          signal.SIGTTIN, signal.SIGTTOU, signal.SIGPIPE):
                    signal.signal(s, signal.SIG_DFL)
                env = dict(os.environ, TERM="xterm", LC_ALL="C")
                env.pop("PROMPT_COMMAND", None)
                os.execvpe(spec["argv"][0], spec["argv"], env)
            finally:
                os._exit(127)
        os.close(slave)
        os.close(cmd_r)
        os.close(rep_w)
        self.pid = pid
        self.out = b""
        self.rep_buf = b""
        self.reports = []  # (seq, status, pwd)
        self.exit_status = None
        self.seq = 0
        self.ready = self.wait_report(0)

    # -- I/O pump ---------------------------------------------------------
    def pump(self, timeout):
        fds = [self.master, self.rep_r]
        r, _, _ = select.select([f for f in fds if f is not None], [], [], timeout)
        for fd in r:
            try:
                data = os.read(fd, 65536)
            except OSError:
                data = b""
            if fd == self.master:
                if not data:
                    self.master_eof = True
                self.out += data
            else:
                if not data:
                    # Close it: leaking one fd per ended session let
                    # os.pipe() return fd 201 itself after ~200 sessions,
                    # and a dup2(201, 201) no-op kept Python's close-on-exec.
                    os.close(self.rep_r)
                    self.rep_r = None
                self.rep_buf += data
                while self.rep_buf.count(b"\0") >= 3:
                    a, b, c, self.rep_buf = self.rep_buf.split(b"\0", 3)
                    self.reports.append((int(a), int(b), c.decode()))
        if self.exit_status is None:
            pid, st = os.waitpid(self.pid, os.WNOHANG)
            if pid:
                self.exit_status = os.waitstatus_to_exitcode(st)

    def wait_until(self, pred, limit=10.0):
        end = time.monotonic() + limit
        while not pred():
            left = end - time.monotonic()
            if left <= 0:
                raise Hang()
            self.pump(min(left, 0.05))

    def wait_report(self, seq, limit=10.0):
        """The report for command `seq`; stale reports (lower seq) skipped."""
        def found():
            return any(r[0] == seq for r in self.reports) or self.exit_status is not None
        self.wait_until(found, limit)
        for r in self.reports:
            if r[0] == seq:
                self.reports = [x for x in self.reports if x[0] > seq]
                return r
        raise EOFError("session ended")

    def wait_output(self, needle: bytes, limit=10.0):
        self.wait_until(lambda: needle in self.out or self.exit_status is not None, limit)
        if needle not in self.out:
            raise EOFError("session ended before output")

    # -- commands -----------------------------------------------------------
    def send(self, text):
        self.seq += 1
        if self.frame == "nul":
            payload = b"%d\0" % self.seq + text.encode() + b"\0"
        else:
            payload = ("__tp_seq=%d; __tp_restore \"$__tp_ul\"; eval -- %s </dev/tty\n"
                       % (self.seq, ansi_c_quote(text))).encode()
        os.write(self.cmd_w, payload)
        return self.seq

    def run(self, text, limit=10.0):
        seq = self.send(text)
        return self.wait_report(seq, limit)

    def keys(self, data: bytes):
        os.write(self.master, data)

    def close(self):
        try:
            os.close(self.cmd_w)
        except OSError:
            pass
        try:
            os.killpg(self.pid, signal.SIGKILL)
        except OSError:
            pass
        try:
            os.kill(self.pid, signal.SIGKILL)
        except OSError:
            pass
        try:
            os.waitpid(self.pid, 0)
        except ChildProcessError:
            pass
        for fd in (self.master, self.rep_r):
            if fd is not None:
                try:
                    os.close(fd)
                except OSError:
                    pass


# --------------------------------------------------------------------------
# C2: candidate C plus a deterministic answer to "was my line discarded?".
# An interrupt can reach Bash after it has read a command line but before
# the line's first statement ran; Bash then discards the line
# (throw_to_top_level -> reset_parser) and PROMPT_COMMAND reports the
# previous seq. After a report older than the pending command, send a sync
# line with a fresh seq S. Bash reads its input in order, so:
#   report N then report S  -> N ran (the interrupt hit Bash before reading N)
#   report S without N      -> N was discarded and will never run.
CANDIDATES["C2"] = dict(CANDIDATES["C"])
SYNC_BASE = 1_000_000


class Session2(Session):
    """Also re-delivers a Ctrl-C that Bash consumed before command N began:
    the stale report is the event that proves it was consumed early."""
    sync_next = SYNC_BASE
    intr_pending = False
    redelivered = 0

    def keys(self, data):
        if b"\x03" in data:
            self.intr_pending = True
        super().keys(data)

    def wait_report(self, seq, limit=10.0):
        if seq >= SYNC_BASE or seq == 0:
            return super().wait_report(seq, limit)
        end = time.monotonic() + limit
        syncs = []
        while True:
            def found():
                return (self.exit_status is not None or
                        any(r[0] == seq or r[0] in syncs or r[0] < seq for r in self.reports))
            self.wait_until(found, max(0.0, end - time.monotonic()))
            if self.exit_status is not None and not self.reports:
                raise EOFError("session ended")
            r = self.reports.pop(0)
            if r[0] == seq:
                self.intr_pending = False
                # Drop the reports of syncs that were still in flight.
                for s in syncs:
                    super().wait_report(s, max(0.1, end - time.monotonic()))
                return r
            if r[0] in syncs:
                if r[0] == syncs[-1]:
                    self.intr_pending = False
                    return (seq, r[1], r[2], "discarded")
                continue
            # A stale report (< seq): ask Bash where it stands, and give the
            # consumed Ctrl-C to the command it was meant for.
            if self.intr_pending:
                self.redelivered += 1
                os.write(self.master, b"\x03")
            s = Session2.sync_next
            Session2.sync_next += 1
            syncs.append(s)
            os.write(self.cmd_w, ('__tp_seq=%d; __tp_restore "$__tp_ul"\n' % s).encode())
