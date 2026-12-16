<!--
SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)

SPDX-License-Identifier: MIT
-->

# Attic

Research kept for memory: the experiments behind spec 0001's decisions,
with their scripts, logs and captures. Not part of the build, not
maintained; the scripts ran from `../teleprompt-research/` (outside the
repository, where they were written, 2026-12-15 and 16), and their paths
still say so.

- `editor-research/`: the line editor's fitness for teleprompt (spec
  0001 D2): rustyline (`rl/`) and reedline (`rd/`) driven in a terminal
  read back with pyte (`harness.py`, `functional.py`, `residue.py`,
  `tall.py`).
- `session-research/`: how Bash is driven (spec 0001 S4): the harness and
  its candidates (`harness.py`, `rc_*.bash`), the contract's tests
  (`tests.py`, logs `tp-session-*.log` for Bash 5.1 and 5.3), and the
  Ctrl-C hang at the fork: captures, strace traces (`traces/`), and
  `verify_hang.py` (logs `teleprompt-verify-*.log`).
- `bash-sigint-fork-race-note.md`, `bash-sigint-fork-race.diff`: the
  Ctrl-C bug's analysis and fix (parts 1 and 2), as sent to Fable for the
  upstream report.
- `fg-hang/`: the Ctrl-Z then `fg` bug (spec 0001 S4 item 7): `RUNLOG.md`
  first (every run, the analysis from Bash's source, the conclusion), the
  capture (`fgcapture.py`, `hang-*.txt`, `hang-*.gdb.txt`), teleprompt's
  workaround (`stopped-jobs.bash`, its tests `stopped-jobs-test.sh`, its
  check in the bug state `fgworkaround.py`), and the session's survival of
  a Ctrl-C at the fork (`intexit.py`). `harness.py` and `rc_*.bash` are
  copies of `session-research/`'s.

Left out, as rebuildable: Bash's sources and builds (5.3 from its release
tarball; devel at commit 2fa8a80, built as is and with
`bash-sigint-fork-race.diff`), the Rust build outputs, and lint caches.
