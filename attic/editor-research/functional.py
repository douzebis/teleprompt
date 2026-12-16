# SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
#
# SPDX-License-Identifier: MIT

"""Functional checks of an editor probe (rl or rd), through a pty + pyte."""
import os, sys, tempfile
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from harness import Term, fresh

BIN = [os.path.abspath(sys.argv[1])]
RESULTS = []


def check(name, ok, evidence=""):
    RESULTS.append((name, ok))
    print(f"{'PASS' if ok else 'FAIL'}  {name}" + (f"\n      {evidence}" if not ok and evidence else ""))


def prompt_row(t):
    for i, l in enumerate(t.lines()):
        if l.startswith("[demo ("):
            last = i
    return last


def cur(t):
    return (t.screen.cursor.x, t.screen.cursor.y)


def first(t):
    return t.lines()[prompt_row(t)]


C, R = 40, 24
fr = {k: fresh(BIN, k, C, R) for k in range(16)}

# cursor at end after navigation
t = Term(BIN, C, R)
t.send("cn")
check("cursor at end after navigating", cur(t) == fr[1][1], f"got {cur(t)} fresh {fr[1][1]}")
# Up/Down inside multi-line
t.send("cn")  # idx 2, 3 lines
y0 = cur(t)[1]
t.send("up")
a = (first(t).startswith("[demo ( 3/16)"), cur(t)[1])
t.send("up")
b = (first(t).startswith("[demo ( 3/16)"), cur(t)[1])
t.send("up")
c = first(t).startswith("[demo ( 2/16)")
check("Up moves inside a multi-line command, leaves it from the first line",
      a == (True, y0 - 1) and b == (True, y0 - 2) and c, f"{a} {b} {c} y0={y0}\n{t.text()}")
t.send("down")  # back to idx 2, cursor should be on last line (end)
d = first(t).startswith("[demo ( 3/16)") and cur(t) == fr[2][1]
t.send("down")
e = first(t).startswith("[demo ( 4/16)")
check("Down enters a multi-line command at its end, leaves from the last line", d and e,
      f"{d} {e} cur={cur(t)}\n{t.text()}")
t.close()

# edits kept, Ctrl-C restore, reminder
t = Term(BIN, C, R)
t.send("X"); t.send("cn"); t.send("cp")
check("edits kept across navigation", "echo helloX" in t.text(), t.text())
t.send("cc")
ok1 = "echo helloX" not in t.text() and "echo hello" in t.text()
t.send("cc")
check("Ctrl-C restores, then reminds", ok1 and "Ctrl-D quits" in t.text(), t.text())
t.close()

# undo guard and kill ring after navigation
t = Term(BIN, C, R)
t.send("cn"); t.send("undo")
check("undo does not undo the navigation", t.text() == fr[1][0], t.text())
t.send("cp"); t.send("ce"); t.send("cy")
check("navigation leaves the kill ring alone (Ctrl-Y yanks nothing)", t.text() == fr[0][0], t.text())
t.close()

# Ctrl-D mid-line vs end
t = Term(BIN, C, R)
t.send("ca"); t.send("cd")
ok = "cho hello" in t.text() and "QUIT" not in t.text()
t.send("ce"); t.send("cd")
check("Ctrl-D deletes mid-line, quits at the end", ok and "QUIT" in t.text(), t.text())
t.close()

# F2 / F3 / chords
for dup, dele in (("f2", "f3"), ("cxd", "cxk")):
    t = Term(BIN, C, R)
    t.send(dup)
    a = first(t).startswith("[demo ( 2/17)]$ echo hello")
    t.send(dele)
    b = t.text() == fr[1][0]
    check(f"duplicate ({dup}) then delete ({dele})", a and b, t.text())
    t.close()

for key in ("f1", "cxh"):
    t = Term(BIN, C, R)
    t.send(key)
    ls = t.lines()
    check(f"help ({key}) printed above the prompt", "HELP" in t.text() and first(t).endswith("echo hello")
          and ls.index(next(l for l in ls if "HELP" in l)) < prompt_row(t), t.text())
    t.close()

# Ctrl-X Enter inserts a newline; built-in Ctrl-X Ctrl-U still undoes
t = Term(BIN, C, R)
t.send("cxenter"); t.send("Y")
ok = t.lines()[0].endswith("echo hello") and t.lines()[1].startswith("Y")
check("Ctrl-X Enter inserts a line break", ok, t.text())
t.close()

# external printer while reading, cursor mid multi-line
t = Term(BIN, C, R)
t.send("cn"); t.send("cn"); t.send("up")
before = cur(t)
t.send("f5")
import time; time.sleep(0.3); t.settle()
ls = t.lines()
pr = prompt_row(t)
ok = any("BACKGROUND JOB OUTPUT" in l for l in ls[:pr]) and ls[pr].startswith("[demo ( 3/16)]$ for i") \
    and ls[pr + 1].strip() == 'echo "line $i"' and ls[pr + 2] == "done" and cur(t)[1] == pr + 1
check("external printer: output above, command and cursor intact", ok, f"before={before} after={cur(t)}\n{t.text()}")
t.close()

# Tab completion
d = tempfile.mkdtemp()
open(os.path.join(d, "alpha_file.txt"), "w").close()
t = Term(BIN, C, R, cwd=d)
t.send("cu" if False else "\x15")  # Ctrl-U clears the line
t.send("ls alp"); t.send("tab")
check("Tab completes file names", "ls alpha_file.txt" in t.text(), t.text())
t.close()

# Enter: redrawn bold as run, then the next command
t = Term(BIN, C, R)
t.raw = b""
t.send("enter")
bold = b"\x1b[1;37m" in t.raw or b"\x1b[1m" in t.raw
check("Enter redraws the command bold as run, shows the next", bold and "RAN<echo hello>" in t.text()
      and "( 2/16)" in t.text(), repr(t.raw[-300:]))
t.close()

# resize mid-read, 80 -> 40 and 40 -> 80, on the wrapping command
for a, b in ((80, 40), (40, 80)):
    t = Term(BIN + ["1"], a, R)
    t.resize(b, R)
    got = t.text()
    want = fresh(BIN, 1, b, R)[0]
    check(f"resize {a}->{b} columns redraws without residue (pyte: no reflow)", got == want,
          f"\n--- got\n{got}\n--- fresh\n{want}")
    t.close()

# Ctrl-Z under a job-control shell, then fg
t = Term(["bash", "--norc", "--noprofile", "-i"], C, R)
t.send("PS1='$ '\r"); t.send("clear\r")
t.send(BIN[0] + " 2\r")
import time; time.sleep(0.5); t.settle()
t.send("cz")
stopped = "Stopped" in t.text()
t.send("fg\r")
time.sleep(0.5); t.settle()
ls = t.lines()
ok = stopped and ls[prompt_row(t)].startswith("[demo ( 3/16)]$ for i")
t.send("up"); t.send("up"); t.send("up")
ok2 = first(t).startswith("[demo ( 2/16)]")
check("Ctrl-Z suspends, fg redraws at the same command and keys work", ok and ok2, t.text())
t.close()

print(f"\n{sum(ok for _, ok in RESULTS)}/{len(RESULTS)} passed")
