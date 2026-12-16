<!--
SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)

SPDX-License-Identifier: MIT
-->

# Ctrl-Z then fg: the permanent hang (spec 0001 S4, "Still open")

The question: in teleprompt's driver (interactive Bash reading steps from a
pipe, harness candidate C2), `echo RUNNING; sleep 100`, Ctrl-Z until the
step reports, `fg`, Ctrl-C until it reports. The earlier research saw one
run, in 1,000 on Bash 5.3, where five presses 0.5 s apart never got a
report (`/tmp/tp-stopfg-1000-5.3.log`, 2026-12-15 20:40), phase unknown.

Files here: `harness.py` (a copy of `../session-research/harness.py`, so its
rc files are written here, not in the evidence directory), `fgcapture.py`
(the capture), `hang-N.txt` and `hang-N.gdb.txt` (one pair per captured
hang), `run-*.log` (each run's output).

## Runs

| # | when | Bash | command | trials | result |
|---|---|---|---|---|---|
| 0 | 2026-12-15 ~23:06 (not recorded; before 0b) | 5.3.9 | `python3 fgcapture.py 20` | 20 | smoke test: no hang, 7 s; first press lost: stop 10/20, fg_int 2/20 |
| 0b | 2026-12-15 23:08:52 (file times) | 5.3.9 | self-test of the capture (fake hang: `sleep 100`, no key) | 1 | dump and gdb backtrace both written (`selftest.txt`, `selftest.gdb.txt`) |
| 1 | 2026-12-15 23:09 | 5.3.9 | `GDB=... python3 fgcapture.py 5000` | 5000 | **aborted at an unknown trial, ~29 min (~5,000 × 0.35 s at most)**: after Ctrl-Z was reported, `fg` was sent and Bash didn't echo the job within 5 s. That wait was outside the captured phases, so the script raised and its cleanup killed the session: **evidence lost**. The agent's test has the same 5 s wait and counts it as a hang, so its 1 in 1,000 may be this. Fixed: any timeout is captured (phase `fg_echo` here), progress every 250 trials. |
| 2 | 2026-12-15 23:43:00 (process start) | 5.3.9 | `GDB=... python3 fgcapture.py 5000` | 5000 | **hang at trial 1,585, phase `fg_echo`** (`hang-1585.txt`, `.gdb.txt`; stopped there by design). Not a hung Bash: `fg` ran and failed, `bash: fg: current: no such job`, step status 1; Bash idle in `reader_loop` → `read`, owning the terminal. The job's process 771414 is stopped (`T`, `do_signal_stop`) in its own group and is still a copy of Bash (never reached `exec sleep`): SIGTSTP no longer ignored, Bash's other handlers still installed. The Ctrl-Z stopped the child between fork and exec. Unknown: the stop step's status, and whether Bash's job table lists the job. Added for run 3: each step's report, and `jobs -l` asked of the idle Bash. |
| 3 | (process start in run-3.log) | 5.3.9 | `GDB=... python3 fgcapture.py 5000` | 5000 | **hang at trial 388, `fg_echo`** (`hang-388.txt`, `.gdb.txt`): **prediction confirmed.** Stop step: 148 on the first Ctrl-Z. `fg`: status 1, `current: no such job`. `jobs -l`: `[1]  795172 Stopped  sleep 100`, no `+`. Same process state as run 2. |
| w1 | 2026-12-16 15:39:50 | 5.3.9 | `python3 fgworkaround.py 8000 3` (random 0-400 µs before Ctrl-Z) | 1159 | **workaround held in all 3 bug states** (trials 555, 1077, 1158; `run-w1.log`): `__tp_stopped_jobs` answered `0 1`, `fg` gave `current: no such job` (status 1), `fg %1` echoed `sleep 100`; Ctrl-C then ended it (130) but needed 2 presses every time: the resumed child is still a copy of Bash with its handlers (first bug of item 7). 1,156 normal states: `1 1`, plain `fg` resumed. 305 s; rate 1 in ~390. |
| i1 | 2026-12-16 17:15:22 | 5.3.9 | `python3 intexit.py 5000` (Ctrl-C a random 0-400 µs after RUNNING, then `echo ALIVE`) | 5000 | **the session never exited** (Fable saw an interactive Bash reading the terminal exit 130; the driver's reads a pipe). Presses: 1 in 2,320, 2 in 2,120; **560 stuck** (no report after five; terminal owned by Bash: item 7's first bug), each recovered by what D10 does (SIGINT to the step's groups): step reported, session alive. 2,865 s (`run-i1.log`). |

## Analysis after run 2 (Bash 5.3 source, `../session-research/bashsrc/bash-5.3/`)

Hypothesis, every step read in the source:

1. `make_child`, child side: `default_tty_job_signals ()` (SIGTSTP back to
   default) at `jobs.c:2380`, before `setpgid (mypid, pipeline_pgrp)` at
   `jobs.c:2390`: for a moment the child is in the shell's process group
   and can be stopped by SIGTSTP.
2. A Ctrl-Z then goes to the shell's group: the shell ignores SIGTSTP, the
   child stops, still a copy of Bash (no `exec` yet). The parent's own
   `setpgid (pid, pipeline_pgrp)` moves it, stopped, to its own group.
3. `waitchld` sees the stop; `find_process` → `find_pipeline` finds the
   child in `the_pipeline` (being built) with `job = NO_JOB`; the status
   is recorded on the process, then `if (job == NO_JOB) continue;`
   (`jobs.c:4227`) skips `set_job_status_and_cleanup` and the
   `set_current_job (last_stopped_job)` that follows (`jobs.c:4237-4243`).
4. `stop_pipeline` creates the job already stopped: `newjob->state =
   any_running ? JRUNNING : (any_stopped ? JSTOPPED : JDEAD)`
   (`jobs.c:676`). Its foreground branch (`jobs.c:712-`) doesn't call
   `reset_current`; only the async branch does (`jobs.c:710`).
5. `wait_for`: nothing running, so it returns `128 + WSTOPSIG` = 148
   (`jobs.c:3220`); it never sets the current job.
6. A stopped job that isn't current: `fg` (current job) fails with
   `fg: current: no such job`.

Predicted for run 3: the stop step reports 148; `jobs -l` lists the job
Stopped without the `+` (current) mark.

## Conclusion (2026-12-16)

A Bash bug, from the fork window: a Ctrl-Z between the child's
`default_tty_job_signals` and its `setpgid` stops it before the parent has a
job for it; the job is created stopped and never made current. Sent to Fable
for the upstream report (a second report, Fable proposes), with a fix sketch
(stop_pipeline: make an already-stopped new job current), untested.

teleprompt's workaround (spec S4 item 7, the driver's report, S5's stopped
message): after a step stopped (148), the driver reports whether Bash has a
live current job and which jobs are stopped (`stopped-jobs.bash`, tested by
`stopped-jobs-test.sh` on 5.1.16 and 5.3.9: 4 cases pass); teleprompt names
the job and, in the bug state, gives `fg %N`.

Done 2026-12-16: the workaround observed in the bug state (run w1). Fable
tested the fix on devel 2fa8a80 (`/home/experiment/code/bash-sigint-race-fable/RUNLOG.md`,
"Ctrl-Z at the fork, then fg"): unpatched, 2 of 4,800 plain runs and 200
of 200 forced-order runs hit `current: no such job`; with
`if (newjob->state == JSTOPPED) set_current_job (i);` in stop_pipeline's
foreground branch, 0 of 4,800, and `fg` resumed the job in 200 of 200
forced runs; `make tests` unchanged. Fable's refinement (not verified in
the kernel): a Ctrl-Z reaching the child while still in the shell's
orphaned group seems discarded; the bug needs the SIGTSTP pending when the
child leaves it.

Was pending before that: Both need capture runs, on hold while
another agent runs timing-sensitive measurements on this machine (Fable,
2026-12-16 ~00:30); Fable suggests a random busy-wait of up to a few hundred
µs before the key to raise the hit rate.
