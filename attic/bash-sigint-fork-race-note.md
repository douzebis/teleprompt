<!--
SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)

SPDX-License-Identifier: MIT
-->

# Note for Fable: a Ctrl-C race in Bash job control, to confirm and file upstream

From Frederic Ruget's teleprompt project (2026-12-15). teleprompt runs a
demo's commands in an interactive Bash inside a pseudo-terminal; its
tests found this. Reproduced with a plain interactive Bash, no teleprompt
involved.

**Your task:** confirm the analysis and the measurements below
independently, finish the fix (part 3 is a design, not yet code), then
file upstream. Bash has no pull requests: GNU Bash takes bug reports and
patches by email to bug-bash@gnu.org (the `bashbug` script formats
them), the maintainer applies patches himself, and the development
branch is `devel` at https://git.savannah.gnu.org/git/bash.git. So
"issue + PR" here means one email with the report and the patch inline.
Check the bug-bash archive first for an existing report: none was found
on 2026-12-15 (the closest is a different SIGINT race discussed in
2011: https://lists.gnu.org/archive/html/bug-bash/2011-02/msg00319.html).

## Files on this machine

Everything below is in this note's directory,
`/tmp/nix-shell-87726-2621136530/claude-1000/-home-experiment-code-teleprompt/5508ad07-2ce6-4885-91d1-16777cde1cb8/scratchpad/`
(readable by the user `experiment` only). Read and copy; don't modify:
it is the evidence. Work in a directory of your own.

| path (relative to that directory) | what |
|---|---|
| `bash-sigint-fork-race.diff` | parts 1 and 2 of the fix, against `devel` 2fa8a80 |
| `bash-devel/` | Bash `devel` 2fa8a80 (git clone), built: `bash-devel/bash` |
| `bash-patched/` | the same with the diff applied, built: `bash-patched/bash` |
| `session-research/verify_hang.py` | the plain-shell reproduction below: `python3 verify_hang.py 100 BASH` |
| `session-research/harness.py`, `rc_c.bash` | teleprompt's driver setup (shell reads commands from a pipe) |
| `session-research/hangstats.py` | collects N hangs in that setup and tries a second Ctrl-C on each: `TP_BASH=BASH python3 hangstats.py int_sleep N MAX_TRIALS` |
| `session-research/capture_owner.py` | the same under strace, keeps the first hang where the shell owns the terminal: `python3 capture_owner.py bash MAX_TRIALS` |
| `session-research/traces/owner-bash`, `.harness` | the stuck-run trace excerpted below, with the harness's timestamps |
| `session-research/bashsrc/bash-5.3/` | the 5.3 release source the analysis first cited |

Bash 5.3.9 is the system's `bash`; Bash 5.1.0 is
`/nix/store/2q9dpzmdq1xf3fjq2g5y76x9hdy5say9-bash-5.1/bin/bash-5.1`.
The logs of the runs quoted here are `/tmp/teleprompt-verify-*.log`.

## Summary

In an interactive shell with job control, a keyboard interrupt (Ctrl-C)
that arrives within roughly 10–20 µs after the shell forks a foreground
command is lost: the command keeps running. Since Bash 5.3, in about half
of those cases the terminal is also left in the shell's process group, so
every further Ctrl-C goes to the shell, which ignores it while it waits
for the command: the shell is stuck until the command ends.

- Affected: 5.3 (release, plus patches 001–009) and `devel` at 2fa8a80
  (2026-12-11), both losing the interrupt and both able to get stuck.
- 5.1: loses the interrupt too, but a second Ctrl-C always recovers
  (its `stop_pipeline` still gives the terminal to the job; see cause,
  step 4).
- Not tested: 5.2. The terminal handover was disabled on 2023-09-08,
  after 5.2's release, so 5.2 probably behaves like 5.1.

## Reproduction

Linux, Python 3. The script starts `bash --noprofile --norc --noediting
-i` on a pseudo-terminal, types `echo RUNNING; sleep 100`, sends Ctrl-C as
soon as `RUNNING` appears, then types two commands. A healthy shell runs
both at once. Two are needed: the first runs even in the bad state,
because the shell adopts the leftover child only *after* that command
(cause, step 3).

```python
import fcntl, os, select, subprocess, sys, termios, time

def once(bash):
    m, sl = os.openpty()
    pid = os.fork()
    if pid == 0:
        os.setsid(); fcntl.ioctl(sl, termios.TIOCSCTTY, 0)
        for fd in (0, 1, 2): os.dup2(sl, fd)
        os.execvp(bash, [bash, "--noprofile", "--norc", "--noediting", "-i"])
    out = b""
    def until(needle, t):
        nonlocal out
        end = time.monotonic() + t
        while needle not in out and time.monotonic() < end:
            if select.select([m], [], [], 0.05)[0]: out += os.read(m, 65536)
        return needle in out
    os.write(m, b"PS1='P> '\r"); until(b"P> ", 5); out = b""
    os.write(m, b"echo RU''NNING; sleep 100\r"); until(b"RUNNING", 5)
    os.write(m, b"\x03"); until(b"P> ", 2); out = b""
    os.write(m, b"echo NE''XT\r"); ok = until(b"NEXT", 3)
    if ok:
        os.write(m, b"echo AF''TER\r"); ok = until(b"AFTER", 3)
    owner = None if ok else ("shell" if os.tcgetpgrp(m) == pid else "command")
    subprocess.run(["pkill", "-KILL", "-s", str(pid)]); os.waitpid(pid, 0)
    os.close(m); os.close(sl)
    return ok, owner

n, bash = int(sys.argv[1]), sys.argv[2]
hangs = {"shell": 0, "command": 0}
for _ in range(n):
    ok, owner = once(bash)
    if not ok: hangs[owner] += 1
print(f"{bash}: {sum(hangs.values())}/{n} hung after one Ctrl-C; terminal owner {hangs}")
```

Measured on Linux 6.18, x86-64 (`python3 repro.py 100 BASH`):

| Bash | hung after one Ctrl-C | terminal owned by the shell (stuck) |
|---|---|---|
| 5.3 (5.3.9) | 42 / 100 | 1 |
| 5.1.0 | 26 / 100 | 0 |
| devel 2fa8a80 | 29 / 100 | 0 |

The share of stuck cases depends on scheduling: when the shell reads its
commands from a pipe instead of the terminal (as teleprompt's driver
does), 5 of 10 hangs on 5.3 left the terminal with the shell.

The window is only microseconds wide; the test hits it by pressing Ctrl-C
immediately after the command starts. A person rarely does, but each fork
reopens it (a loop forking many short commands), and on 5.3 the stuck
case loses Ctrl-C for the whole of a long command.

## Cause

Line numbers are `devel` 2fa8a80 unless noted.

1. `make_child` forks. The child is still in the shell's process group,
   with the shell's signal handlers, until it calls `setpgid` and then
   `tcsetpgrp` (in `make_child`), and later `restore_original_signals`
   (execute_cmd.c, `execute_disk_command`, child branch) before `execve`.
   `making_children` has set `already_making_children = 1` (jobs.c:435).
2. A Ctrl-C now reaches the terminal's foreground group, still the
   shell's. In the parent, the `QUIT` at `parent_return` (execute_cmd.c:6217)
   calls `throw_to_top_level`, which gives the terminal back to the shell
   (`give_terminal_to (shell_pgrp, 0)`, sig.c:444) and jumps to the top
   level **before `stop_pipeline` has registered the job**.
   `already_making_children` stays set. If the child received the signal
   too (it was still in the shell's group), the inherited handler only set
   its own `interrupt_state`, and `execve` discards that: the command never
   sees the interrupt.
3. The next simple command (in an interactive shell, the first command of
   `PROMPT_COMMAND`, or the next line typed) reaches the block at
   execute_cmd.c:998 (`if (already_making_children && pipe_out ==
   NO_PIPE)`) *after it has executed*, calls `stop_pipeline` and
   `wait_for (last_made_pid)`: the shell adopts the leftover child as a
   foreground job and waits for it.
4. Who owns the terminal is decided by a race between the child's
   `tcsetpgrp` (for itself) and the parent's `give_terminal_to` (for the
   shell), about 10 µs apart on two CPUs: the last one wins.
   - If the child wins, a second Ctrl-C reaches it, and the shell recovers.
   - If the shell wins: up to 5.2, `stop_pipeline` in step 3 gives the
     terminal to the job (5.1 jobs.c:723), so a second Ctrl-C recovers. In
     5.3 and `devel` that call is disabled (jobs.c:733, `#if 0` under "09/08/2023 -
     rely on child processes to set the terminal pgrp"), so the terminal
     stays the shell's, and every further Ctrl-C goes to a shell that
     ignores it while waiting: stuck until the command exits.

A trace of a stuck run on 5.3 (strace -f, seccomp filter; 341808 is the
shell, 341817 the child):

```
341808 .265679 clone(...) = 341817
341808 .266055 setpgid(341817, 341817) = 0
341817 .266086 --- SIGINT ---              child still in the shell's group
341808 .266106 --- SIGINT ---
341817 .266153 setpgid(341817, 341817) = 0
341817 .266178 ioctl(255, TIOCSPGRP, [341817] <unfinished ...>
341808 .266189 ioctl(255, TIOCSPGRP, [341808] <unfinished ...>
341817 .266196 <... ioctl resumed>) = 0
341808 .266202 <... ioctl resumed>) = 0   the shell's lands last
341808 .266414 wait4(-1 <unfinished ...>  adopted the child, waits
341817 .266420 execve(".../sleep", ["sleep", "100"], ...) = 0
```

## The three windows

The child's order is fork, `setpgid`, `tcsetpgrp`,
`restore_original_signals`, `execve`. A Ctrl-C goes to the group owning
the terminal at that instant:

| window | Ctrl-C arrives | received by | today |
|---|---|---|---|
| A | after fork, before the child's `setpgid` | shell **and** child | lost (child's copy dropped at exec), possibly stuck |
| B | after `setpgid`, before `tcsetpgrp` | shell only | lost, possibly stuck |
| D | after `tcsetpgrp`, before `restore_original_signals` | child only | lost (dropped at exec) |

## Fix

**Part 1, tested: don't throw to the top level before the job exists.**
At `parent_return` in `execute_disk_command`, skip `QUIT` while a
foreground job is being made. The interrupt stays pending and is handled
once the job is registered and waited for. The parent no longer takes
the terminal back from the child, and no child is left for a later
command to adopt, so the stuck state can't arise.

**Part 2, tested: the child delivers an interrupt it caught itself.**
After `restore_original_signals`, a foreground child whose inherited
handler set `interrupt_state` re-raises SIGINT on itself. If the shell
was started with SIGINT ignored, the original disposition ignores it
again, as it should. This covers window D.

```diff
--- a/execute_cmd.c
+++ b/execute_cmd.c
@@ -6100,6 +6100,18 @@ execute_disk_command (WORD_LIST *words, REDIRECT *redirects, char *command_line,
       restore_original_signals ();
       subshell_environment &= ~SUBSHELL_IGNTRAP;
 
+      /* A keyboard interrupt that arrived between the fork and here, while
+	 this child was still in the shell's process group, was caught by
+	 the handler inherited from the shell, which only sets
+	 interrupt_state; exec would then discard it.  Deliver it now that
+	 SIGINT has its original disposition, so the command receives the
+	 interrupt the user typed. */
+      if (async == 0 && interrupt_state)
+	{
+	  interrupt_state = 0;
+	  kill (getpid (), SIGINT);
+	}
+
 #if defined (JOB_CONTROL)
       FREE (p);
 #endif
@@ -6214,7 +6226,15 @@ execute_disk_command (WORD_LIST *words, REDIRECT *redirects, char *command_line,
   else
     {
 parent_return:
-      QUIT;
+      /* Don't act on an interrupt between forking a foreground child and
+	 registering it as a job (stop_pipeline).  Throwing to the top level
+	 here leaves the child unregistered with already_making_children
+	 set, takes the terminal back from it, and the next simple command
+	 then adopts the child and waits for it, with the terminal possibly
+	 the shell's: further interrupts go to the shell, not the child.
+	 The interrupt stays pending and is acted on once the job exists. */
+      if (async || already_making_children == 0)
+	QUIT;
 
       /* Make sure that the pipes are closed in the parent. */
       close_pipes (pipe_in, pipe_out);
```

Results on `devel` 2fa8a80, same reproduction, 100 runs each:

| build | hung after one Ctrl-C | stuck (terminal the shell's) |
|---|---|---|
| devel | 29 | 0 |
| devel + part 1 | 27 | 0 |
| devel + parts 1 and 2 | 13 | 0 |

The plain-shell reproduction rarely hits the stuck case, so it can't show
part 1's effect. teleprompt's driver setup (the shell reads its commands
from a pipe, `-i`, `PROMPT_COMMAND`) hits it more often. Collecting 12
hangs each, then pressing Ctrl-C a second time:

| build | trials for 12 hangs | stuck after a second Ctrl-C |
|---|---|---|
| devel | 49 | 1 |
| devel + parts 1 and 2 | 144 | 0 |

That is consistent with part 1 removing the stuck state, but the sample
is small (on 5.3, the same setup gave 5 stuck in 10 hangs; devel gave 1
in 12 here). A larger run is part of the confirmation below.

**Part 3, design only: window B, and exactly-once delivery.** The
remaining hangs are window B, where only the shell received the
interrupt. Only the parent can pass it on, but if it always forwarded,
the command would get it twice in window A. Deterministically:

- the parent blocks SIGINT across `make_child`;
- the child keeps it blocked through `setpgid`. A SIGINT pending at that
  point arrived while the child was still in the shell's group (window
  A), so the parent has it too: the child discards its copy (for
  example by consuming it with `sigtimedwait`), then calls `tcsetpgrp`
  and `restore_original_signals`, and unblocks, so that a SIGINT from
  window D is delivered with its default action (this replaces part 2);
- the parent, once the child is registered, acts on any SIGINT it
  received while making the job (A or B) by forwarding it to the job's
  process group (`killpg`) instead of throwing to the top level. It does
  the same in `wait_for` for any SIGINT that arrives before the child's
  `tcsetpgrp` takes effect. The command's death by SIGINT then aborts the
  command list through the usual path.

The other fork sites (`execute_pipeline`, subshells, coprocesses,
command substitution: `make_child` callers in execute_cmd.c at lines 722,
2568, 4356, 4699, 6091) need the same review.

## What to confirm before filing

1. The reproduction, on `devel`, 5.3 and 5.2 (not tested so far).
2. The cause, with your own trace.
3. Part 1's effect on the stuck state, measured with a reproduction
   where the shell wins the race often (commands read from a pipe), with
   a second Ctrl-C after the first.
4. Bash's test suite (`make tests`) with the patch.
5. Part 3, implemented and tested, or the report filed with parts 1 and
   2 and part 3 described as the remaining window.
