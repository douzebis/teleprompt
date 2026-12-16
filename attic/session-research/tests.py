#!/usr/bin/env python3

# SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
#
# SPDX-License-Identifier: MIT

"""The session contract (spec 0001 S4, items 1-8 and extras), as checks.

Each test opens a fresh session, returns None on pass, or a short reason.
"""
import os
import subprocess
import sys
import time
from collections import Counter, defaultdict

from harness import Session, Session2, Hang, CANDIDATES


def expect(cond, why):
    if not cond:
        raise AssertionError(why)


def alive(s):
    r = s.run("echo ALIVE$((40+2))", limit=5)
    expect(b"ALIVE42" in s.out, "session not answering after the case")
    return r


# 1. top level ---------------------------------------------------------------
def t1_declare(s):
    s.run("declare x=1")
    s.run("echo X=$x")
    expect(b"X=1" in s.out, "declare not visible in next command")


def t1_local(s):
    st = s.run("local y=2")[1]
    expect(st != 0, "local at top level did not fail")
    alive(s)


def t1_return(s):
    s.run("return 3")
    alive(s)


def t1_break(s):
    s.run("break")
    alive(s)


def t1_continue(s):
    s.run("continue")
    alive(s)


# 2. stdin is the terminal --------------------------------------------------
def t2_read(s):
    seq = s.send('read line; echo "GOT:$line"')
    s.keys(b"hello\r")
    s.wait_report(seq)
    expect(b"GOT:hello" in s.out, "read did not get the typed line")
    alive(s)


def t2_cat(s):
    seq = s.send("cat")
    s.keys(b"abc\r\x04")
    st = s.wait_report(seq)[1]
    expect(st == 0 and s.out.count(b"abc") >= 2, "cat did not echo typed input")
    alive(s)


def t2_not_pipe(s):
    # A command reading stdin to EOF must not swallow the next commands.
    seq = s.send("wc -c")
    s.keys(b"\x04")
    s.wait_report(seq)
    alive(s)


# 3. $? and $_ ---------------------------------------------------------------
def t3_status(s):
    s.run("false")
    s.out = b""
    s.run("echo S=$?")
    expect(b"S=1" in s.out, "$? not carried over: %r" % s.out[-60:])


def t3_lastarg(s):
    s.run("echo foo bar")
    s.out = b""
    s.run("echo L=$_")
    expect(b"L=bar" in s.out, "$_ not carried over: %r" % s.out[-60:])


# 4. aliases -----------------------------------------------------------------
def t4_alias(s):
    s.run("alias ll='echo ALIAS''OK'")
    s.run("ll")
    expect(b"ALIASOK" in s.out, "alias not expanded in next command")


# 5. history expansion off ----------------------------------------------------
def t5_bang(s):
    s.run("echo Hello!")
    s.run("echo ok; echo !!; echo !$")
    expect(b"Hello!" in s.out and b"!!" in s.out, "history expansion active")


# 6. incomplete command --------------------------------------------------------
def t6_incomplete(s):
    st = s.run("for i in 1 2; do", limit=3)[1]
    expect(st != 0, "incomplete command did not fail")
    alive(s)


def t6_open_quote(s):
    st = s.run('echo "abc', limit=3)[1]
    expect(st != 0, "open quote did not fail")
    alive(s)


# 7. Ctrl-C, Ctrl-Z -------------------------------------------------------------
PRESSES = Counter()


def _press_until_report(s, key, seq, label):
    """As a presenter would: press, wait 0.5 s, press again (max 5)."""
    for n in range(1, 6):
        s.keys(key)
        try:
            r = s.wait_report(seq, limit=0.5)
            PRESSES[(label, n)] += 1
            return r
        except Hang:
            continue
    raise Hang()


def _interrupt(s, cmd, label):
    seq = s.send("echo RU''NNING; " + cmd)
    s.wait_output(b"RUNNING")
    st = _press_until_report(s, b"\x03", seq, label)[1]
    expect(st != 0, "interrupted command reported success")
    alive(s)
    return st


def t7_int_sleep(s):
    _interrupt(s, "sleep 100", "int_sleep")


def t7_int_busy(s):
    _interrupt(s, "while :; do :; done", "int_busy")


def t7_int_loop_sleep(s):
    _interrupt(s, "while :; do sleep 0.01; done", "int_loop_sleep")


def t7_int_immediate(s):
    # Ctrl-C at an arbitrary moment: right after sending, no sync.
    seq = s.send("sleep 100")
    _press_until_report(s, b"\x03", seq, "int_immediate")
    alive(s)


def t7_int_immediate_nofork(s):
    seq = s.send("while :; do :; done")
    s.keys(b"\x03")
    s.wait_report(seq, limit=5)
    alive(s)


def t7_stop_fg(s):
    seq = s.send("echo RU''NNING; sleep 100")
    s.wait_output(b"RUNNING")
    st = _press_until_report(s, b"\x1a", seq, "stop")[1]
    expect(st == 148, "Ctrl-Z: status %d, not 148" % st)
    alive(s)
    s.out = b""
    seq = s.send("fg")
    s.wait_output(b"sleep 100", limit=5)  # Bash echoes the resumed job
    st = _press_until_report(s, b"\x03", seq, "fg_int")[1]
    expect(st == 130, "fg then Ctrl-C: status %d" % st)
    alive(s)


def t7_ctrl_c_idle(s):
    # A Ctrl-C landing while Bash is idle between commands (the race at the
    # end of a command) must not desynchronize the protocol.
    s.run("true")
    s.keys(b"\x03")
    time.sleep(0.05)  # let it land; correctness doesn't depend on it
    s.out = b""
    r = s.run("echo AFTER")
    expect(b"AFTER" in s.out and r[1] == 0, "protocol desynchronized")
    alive(s)


# 8. exit -----------------------------------------------------------------
def t8_exit(s):
    s.send("exit 3")
    s.wait_until(lambda: s.exit_status is not None, 5)
    expect(s.exit_status == 3, "exit status %r" % s.exit_status)


# extras -----------------------------------------------------------------
def x_heredoc(s):
    s.run("cat <<'EOF'\nline one\n$HOME stays\nEOF")
    expect(b"$HOME stays" in s.out, "heredoc not run literally")


def x_cd(s):
    r = s.run("cd /tmp")
    expect(r[2] == "/tmp", "PWD reported %r" % r[2])


def x_background(s):
    s.run("(sleep 0.2; echo B''G) &")
    s.wait_output(b"BG", 5)
    alive(s)


def x_exec_fd(s):
    s.run("exec 3>/dev/null; exec 4>/dev/null; echo hi >&3")
    alive(s)


def x_exit_trap(s):
    s.run("trap 'echo TRAP''RAN' EXIT")
    alive(s)
    s.send("exit 0")
    s.wait_until(lambda: s.exit_status is not None, 5)
    s.pump(0.2)
    expect(b"TRAPRAN" in s.out, "deck's EXIT trap did not run")


def x_set_e(s):
    s.run("set -e")
    s.send("false")
    try:
        s.wait_report(s.seq, limit=3)
        alive(s)
        return "survives"
    except (EOFError, Hang):
        return "session ends"


def x_unicode(s):
    s.run("echo 'héllo — 日本 ✓'")
    expect("héllo — 日本 ✓".encode() in s.out, "unicode mangled")


TESTS = [
    t1_declare, t1_local, t1_return, t1_break, t1_continue,
    t2_read, t2_cat, t2_not_pipe,
    t3_status, t3_lastarg,
    t4_alias, t5_bang, t6_incomplete, t6_open_quote,
    t7_int_sleep, t7_int_busy, t7_int_loop_sleep, t7_int_immediate, t7_int_immediate_nofork,
    t7_stop_fg, t7_ctrl_c_idle,
    t8_exit,
    x_heredoc, x_cd, x_background, x_exec_fd, x_exit_trap, x_unicode,
]
INFO = [x_set_e]


def run_one(cand, test):
    s = None
    try:
        s = (Session2 if cand == 'C2' else Session)(cand)
        res = test(s)
        return ("PASS", res)
    except AssertionError as e:
        return ("FAIL", str(e))
    except Hang:
        return ("FAIL", "hang")
    except EOFError as e:
        return ("FAIL", "session ended (%s)" % (s.exit_status if s else "?"))
    except Exception as e:  # noqa: BLE001 (research code)
        return ("FAIL", "%s: %s" % (type(e).__name__, e))
    finally:
        if s:
            subprocess.run(["pkill", "-KILL", "-s", str(s.pid)], check=False)
            s.close()


def main():
    cands = sys.argv[1].split(",") if len(sys.argv) > 1 else list(CANDIDATES)
    reps = int(sys.argv[2]) if len(sys.argv) > 2 else 20
    only = sys.argv[3].split(",") if len(sys.argv) > 3 else None
    for cand in cands:
        print("== candidate", cand, flush=True)
        for test in TESTS + INFO:
            if only and test.__name__ not in only:
                continue
            outcomes = Counter()
            reasons = Counter()
            for _ in range(reps):
                verdict, why = run_one(cand, test)
                if test in INFO:
                    verdict = why if verdict == "PASS" else verdict + ":" + why
                outcomes[verdict] += 1
                if why and test not in INFO:
                    reasons[why] += 1
            line = "  %-18s %s" % (test.__name__, dict(outcomes))
            if reasons:
                line += "  " + "; ".join("%s x%d" % kv for kv in reasons.most_common(2))
            print(line, flush=True)
        if PRESSES:
            print("  presses needed:", dict(sorted(PRESSES.items())), flush=True)
            PRESSES.clear()


if __name__ == "__main__":
    main()
