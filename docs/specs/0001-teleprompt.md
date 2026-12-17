<!--
SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)

SPDX-License-Identifier: MIT
-->

# 0001 — teleprompt: a scripted demo shell

Status: implemented
Implemented in: 2026-12-17
App: teleprompt
Refs: the prototype, a Bash script of about 1,000 lines with a Python
        readline coprocess, read-only at
        `../oss-prototools/bin/teleprompt`, and its specs in
        `../oss-prototools/docs/specs/`: 0344 (the built-in header), 0345
        (suspend and resume), 0395 (the deck reads more easily), 0399 (exit
        hooks; the tap stops when teleprompt quits). Decks that use it:
        `../oss-prototools/grehack2026/grehack2026.sh` (with its `.init`
        and `.splash`) and `../oss-prototools/grpconf2026/`.

## Background

A live terminal demo goes wrong in familiar ways: a typo in front of an
audience, a forgotten step, a command too long to type, a speaker who
looks at the keyboard instead of the room. Recorded demos avoid that and
lose what makes a demo convincing: the commands really run.

teleprompt is a third way. The presenter writes the demo as a script of
shell commands. teleprompt shows them one at a time at a real prompt,
already typed: Enter runs the command for real, in a persistent Bash
session (so `cd`, variables and functions carry over), then the next one
appears. The presenter can step back and forth, edit a command on the
fly (a question from the audience), duplicate or delete one, and save
the edited script.

The prototype was written for prototools' talks, where it got more
questions than the tools it demonstrated: people want it. It is a Bash
script that borrows line editing from a Python coprocess loading
libreadline through ctypes, and it carries the talks' own helpers
(SVG banners through chafa, Neovim viewers). This spec makes it a
standalone program: generic, in Rust, published on crates.io and in
nixpkgs, with a README and a demo that make it easy to adopt.

## Goals

- **G1.** A single Rust binary, `teleprompt`, with the prototype's
  behavior and keys, its script format extended (S2): a deck written for
  the prototype runs unchanged, but for the talks' own helpers (N1).
- **G2.** Commands run in one persistent Bash session, in a terminal of
  their own relayed faithfully to the real one: full-screen programs (an
  editor, `less`, `htop`), job control, Ctrl-C, Ctrl-Z, colors, terminal
  graphics all work as in a normal shell.
- **G3.** Any Bash command can be a step, here-documents and multi-line
  constructs included, in a script that stays a valid Bash file.
- **G4.** **Safe on stage:** no single key slip ends the demo or loses
  an edit; an interrupted session leaves its edits recoverable.
- **G5.** **Robust by construction:** no behavior depends on timing,
  guessing or heuristics that work "almost always". Where a terminal or
  a platform can't provide something reliably, teleprompt does without
  it and says so (S9), rather than guessing.
- **G6.** A generic splash: text, ANSI art, an image, or a command (S8).
- **G7.** Best with capable terminals (kitty first), and correct on every
  other: plain xterm, the Linux console, tmux, a recording, `TERM=dumb`,
  `NO_COLOR`; without a terminal, a clear message (S9).
- **G8.** A deck can be checked and rehearsed unattended (S10), so that a
  talk is known to work before the presenter is on stage.
- **G9.** Published: crates.io, nixpkgs, a GitHub repository with CI on
  Linux (x86-64, arm64) and macOS.
- **G10.** Adoption material: a README that sells it in one screen, an
  animated demo, a sample deck to copy (S13).

## Non-goals

- **N1. The talks' helpers.** `header` (an SVG banner through chafa, with
  a font-width table), `picture`, `view`, `view_textproto`, `view_proto`,
  `blue`, `red`: they belong in a deck's `.init`. The README shows how
  a deck defines such helpers; `demo/` may carry a few as examples.
- **N2. Shells other than Bash.** zsh and fish would need their own
  meaning of an init file and of running a command in the session.
  Later, behind an option, if asked.
- **N3. Windows.** Bash and a Unix terminal are assumed (Linux, macOS,
  WSL).
- **N4. Slides, timers, speaker notes, recording.** teleprompt runs
  commands; tools such as presenterm show slides, asciinema records.
  It works well beside them (a recording of a teleprompt session looks
  right).
- **N5. Typing animation** (commands appearing character by character,
  as some demo tools fake). Possible later; not the point.
- **N6. Guessing where a multi-line command ends** by parsing Bash
  (open quotes, here-documents, `if … fi`). Only Bash parses Bash
  exactly; a parser of our own would be right almost always, which G5
  rules out. Multi-line commands are marked explicitly (S2).
- **N7. Completion beyond file names** (command names, Bash's
  programmable completion). Later, if asked.
- **N8. Expected failures in a rehearsal** (marking a step that is meant
  to fail, so that `--rehearse` doesn't count it). Later, if asked; the
  rehearsal's report lists failures by number, for the presenter to
  read.

## Specification

### S1. The command line

    teleprompt [OPTIONS] SCRIPT
    teleprompt --check SCRIPT
    teleprompt --rehearse [--timeout SECS] SCRIPT
    teleprompt --doctor

- `--init FILE` / `--no-init`: a Bash file sourced into the session
  before the first command; default, the sibling `STEM.init` (S2).
- `--strict-init`: the init file failing is fatal (S11).
- `--splash FILE` / `--splash-cmd COMMAND` / `--no-splash`: S8; default,
  the sibling `STEM.splash*`.
- `--start N`: start at command N (1-based), without running the
  commands before it (S3).
- `--prompt TEMPLATE`: the prompt (S6).
- `--graphics kitty|iterm|sixel|blocks|none`: overrides the terminal
  probe (S9); also `TELEPROMPT_GRAPHICS`.
- `--color auto|always|never` (D11): `auto`, the default, colors unless
  `NO_COLOR` is set to anything but empty or `TERM` is `dumb`.
- `--check`, `--rehearse`, `--timeout`: S10. `--doctor`: S9.
- `--help`, `--version`; completions and a man page generated from the
  parser (clap, clap_complete, clap_mangen), printed or written when
  `TELEPROMPT_COMPLETE=bash|zsh|fish` or `TELEPROMPT_GEN_MAN=DIR` is set,
  as the staged nixpkgs recipe calls them.
- `TELEPROMPT_BASH`: the Bash to run, else `bash` on `PATH` (S4).
- **Exit codes:** 0 when the presenter quits, or `--check` and
  `--rehearse` find nothing wrong; 1 when teleprompt can't start (S11),
  or `--check` or `--rehearse` find a problem; 2 for a usage error.

### S2. The script

**A deck is a valid Bash file:** an editor highlights it, `bash -n`
checks it, and `source talk.init; source talk.sh` runs it straight
through. teleprompt splits it into commands (its steps) as follows.

- **One command per line.**
- **A line ending in `\`** continues on the next, as in Bash: the
  command spans those lines. Bash's rule, exactly: an odd number of
  backslashes ends the line (`\\` is a literal backslash), outside single
  quotes and `$'…'` and outside a comment (`echo 'a\`, `# note \` don't
  continue), and nothing after them (`\ ` escapes a space: the newline
  ends the command, so `--check` warns about a `\` followed by spaces).
  The lexer that decides it is tested against Bash itself, on generated
  lines. A `\` on the file's last line ends the command there.
- **A block:** the lines between a line `#{` and a line `#}` (each alone
  on its line, spaces and tabs around allowed) are one command, whatever they
  hold: here-documents, functions, loops, `if`, quoted strings over
  several lines. Both markers are Bash comments, so the file stays valid
  Bash.

      #{
      cat > config.yaml <<'EOF'
      name: demo
      # a comment inside the document, not a step
      EOF
      #}

- **Fences can be lengthened**, as in Markdown: a block opened by `#`
  and n braces (`#{{`) closes only on `#` and n closing braces (`#}}`).
  A block whose content holds a line `#}` uses a longer fence; teleprompt
  chooses the shortest safe fence when it saves (below).
- **Blank lines and comment-only lines are commands:** shown, and Enter
  moves past them without sending anything to Bash (so `$?` is kept). A
  `# --- Part 2 ---` line is a way to pause and talk. A comment over
  several lines is a block of comment lines: one command, passed with one
  Enter (a backslash at the end of a comment doesn't continue it, as in
  Bash).
- **A first line starting with `#!`** is not a command; it is kept when
  saving.
- **What runs is the command's text, exactly:** continuation lines and
  blocks are sent to Bash as written (Bash joins `\` and newline itself),
  never rewritten.
- **Errors, with the line number, and teleprompt doesn't start (exit
  1):** a block not closed, a closing fence with no block open, a file
  not in UTF-8, a NUL byte (no Bash string can hold one, so no step can
  carry it, S4), Windows line endings (CRLF; the message names
  `dos2unix`), a UTF-8 byte-order mark (Bash would read it as part of the
  first command; the message says how to remove it). A file that is a valid Bash script but trips one of these
  is never half-loaded.
- **Siblings,** by the script's stem (`talk.sh` → `talk`): `talk.init`
  (sourced, S1), `talk.splash` or `talk.splash.EXT` (S8). Explicit
  options override; `--no-*` disables.
- **Commands are shown with syntax coloring** (D11): comments,
  strings, expansions, keywords, command names, operators, and the
  backslashes that continue a line, drawn dim. The coloring comes from
  the lexer that decides continuations, which knows quotes, escapes,
  `$'…'` and here-document bodies; it is display only: a wrong color
  never changes what runs.
- **Saving** (S7) writes the commands back: a one-line command as a
  line; a command whose lines all end in `\` but its last, as those
  lines; any other multi-line command as a block with the shortest safe
  fence. A one-line command that would read back otherwise is saved as
  a block too: one ending in a continuing `\`, one that is a fence
  (`#{`, `#}}`), a first command starting with `#!`. Loading what was
  saved gives back the same commands (a
  property tested on generated scripts, S12).

### S3. The keys

At the prompt, the current command is in the line editor, cursor at its
end. The function keys have Ctrl-X chord equivalents, because laptops
often need Fn for them and some terminals and tmux send them oddly; Alt
is not used, because macOS terminals don't send it by default.

| key | action |
|---|---|
| Enter | run the command as edited |
| Up, Down | in a multi-line command, move between its lines; from its first (last) line, the previous (next) command |
| Ctrl-P, Ctrl-N | the previous, next command, always |
| PgUp, PgDn | 10 commands back, forward |
| Ctrl-R | search the script's commands, going back from the current one: the match shows as you type; Ctrl-R again, the next one back (cycling); case-insensitive unless the search has a capital; Enter goes to the match; Esc, Ctrl-G or Ctrl-C cancel |
| Ctrl-X g | go to command N (asks for N, showing the command as N is typed) |
| F1, Ctrl-X h | the keys, printed above the prompt |
| F2, Ctrl-X d | duplicate the current command, move to the copy |
| F3, Ctrl-X k | delete the current command |
| Ctrl-X u | undo the last delete or duplicate |
| Ctrl-X Enter | insert a line break (the command becomes multi-line) |
| Ctrl-C | restore the current command to its saved text; if unchanged, a reminder of how to quit |
| Ctrl-D | at the end of the line, or on an empty one: quit (S7); elsewhere, delete the character under the cursor |
| Ctrl-S | save the script (S7) |
| Ctrl-X r | reload the script from disk (asks first if there are unsaved changes) |
| Tab | file name completion |
| Ctrl-Z | suspend teleprompt; `fg` resumes at the same command (S7) |

- Every other key edits the line as readline would (Emacs bindings:
  Ctrl-A, Ctrl-E, Ctrl-W, Ctrl-K, Ctrl-U, Ctrl-Y, Ctrl-_ to undo, ...).
- **Edits are kept** when moving between commands, until saved or
  restored (Ctrl-C).
- **After the last command runs, teleprompt stays:** an empty prompt
  marked `(end)` takes any command typed (run, not added to the script);
  Ctrl-P goes back into the script; Ctrl-D quits. Quitting is always the
  presenter's decision, never a side effect.
- `--start N` shows command N first; the commands before it don't run
  (their `cd`, variables are not there); the init file runs as usual.

### S4. The session

- **One Bash session for the whole demo:** state carries over (`cd`,
  variables, functions, aliases, the init file's definitions; `set -e`
  too, with the consequence of item 9 below).
- **Which Bash:** `TELEPROMPT_BASH`, else `bash` on `PATH`; teleprompt
  ships none, so it checks the one it finds, at every start:
  - the session's first message on the channel is a handshake carrying
    `BASH_VERSINFO`; the version is Bash's own report, never parsed
    from `--version` or guessed from a path;
  - older than 5.1 (D8): exit 1 (S11);
  - not Bash at all (`dash`, `zsh`, a typo): the program exits, or
    sends no handshake within 5 seconds (the only timeout, on a path
    that is already a failure); exit 1, naming it ("`/bin/dash` is not
    Bash 5.1 or later");
  - newer than the newest Bash the tests ran against: it runs, with no
    warning on stage; `--doctor` and `--check` say it is untested;
  - `--version` and `--doctor` show the Bash found, its path and
    version. `--version` prints teleprompt's version first, then asks
    Bash with a plain `bash -c` printing `BASH_VERSINFO` (5 seconds at
    most), and adds `bash 5.3.9 (/usr/bin/bash)`, or that none was
    found, or that it is too old; it always exits 0, so a package's
    version check never depends on Bash. `--doctor` starts the session
    itself and reports its handshake.
- **Bash runs in a pseudo-terminal** that teleprompt creates, as the
  leader of its own session, with job control on; its standard input,
  output and error are the pseudo-terminal.
- **The session contract.** Each command, as the presenter sees it run,
  behaves as if typed at an interactive Bash prompt:
  1. it runs at the top level (not inside a function): `declare`,
     `local`, `return`, `break` behave or fail as typed at a prompt, and
     the session survives them;
  2. its standard input is the terminal, never a channel of teleprompt's;
  3. it sees `$?` of the previous command. Not `$_`: Bash sets `$_` to
     the last argument of the driver's own `eval` when the step returns,
     and no deterministic way exists to keep the step's value (it would
     take appending code to the step's text, which breaks a step ending
     in a here-document and shows in error messages). `$_` works within
     a step (`mkdir d && cd $_`); the README says so;
  4. aliases defined by one command work in the next;
  5. history expansion is off (`!` is literal: `echo Hello!` works);
  6. a command that is incomplete Bash (`for i in 1 2; do`) is a syntax
     error, reported; never a wait for more input;
  7. Ctrl-C interrupts it, whether an external program or a loop running
     in Bash itself, and the session survives; Ctrl-Z stops it as a job
     (S5), and Bash prints its job messages (`[1]+ Stopped`) as in a
     shell. **One exception is Bash's own:** a Ctrl-C typed in the
     microseconds after Bash forks a command can be lost, in any
     terminal; since Bash 5.3 Bash can then be left owning the terminal,
     stuck until the command ends. A second Ctrl-C recovers in the other
     cases; the emergency stop (S5, D10) covers this one. **A second,
     from the same window:** a Ctrl-Z typed then can stop the new
     process before Bash has recorded it as a job; Bash then creates the
     job already stopped and never makes it the current job, so `fg`
     alone fails (`fg: current: no such job`) while `fg %N` works. S5's
     stopped message detects this and names the job. (A Ctrl-Z slightly
     earlier is simply lost, the child still ignoring SIGTSTP; a second
     press works.) Reports with the analysis are being prepared for
     upstream (`attic/fg-hang/`). An interactive Bash
     reading the terminal can also exit (status 130) after such a
     Ctrl-C, its next read failing; the session's Bash reads a pipe and
     survived it: 5,000 Ctrl-Cs aimed at the window on 5.3.9
     (`intexit.py`, 2026-12-16), 560 of them leaving Bash stuck owning
     the terminal, each recovered by the emergency stop's signals, the
     session alive after every one;
  8. `exit` and `exec` end the session as in a shell (S7);
  9. `set -e` makes the session end at the next failing command, as in
     an interactive Bash; S7's restart offer then applies. The README
     says so.
- **How Bash is driven** (checked against items 1–9, each case automated
  and repeated, on Bash 5.1 and 5.3, 2026-12-15):
  - `bash --noprofile --noediting --rcfile RC -i`: an interactive Bash,
    so that Bash handles Ctrl-C and job control itself (item 7). Its
    standard input is a private pipe, from which it reads the steps as
    its own input lines; its standard output and error are the
    pseudo-terminal. An interactive Bash takes its job-control terminal
    from its standard error, not its input (bash `jobs.c`), so job
    control works with a pipe as input.
  - `RC`, embedded in teleprompt: history off (`set +H`, `set +o
    history`), empty prompts (`PS1`, `PS2`, `PS0`), and a
    `PROMPT_COMMAND` that reports, after every step, the step's number,
    its status and `$PWD`, NUL-terminated (no Bash string contains NUL)
    on a second private pipe, on a high file descriptor, out of the way
    of a deck's `exec 3>…`. After a step that ended
    stopped (128 + a stop signal's number, which Bash names with `kill
    -l`: SIGTSTP gives 148 on Linux, 146 on macOS), the report adds the
    session's stopped jobs:
    whether Bash has a live current job, and the numbers of the stopped
    jobs. Bash prints job numbers only as the `[N]` heading a `jobs`
    line, so they are read there, and each is verified: `jobs -p %N`
    must give a pid that `jobs -s -p` lists as stopped, so a step whose
    text contains a line like `[9]` can't fake one. A job counts as
    current only while it lives (a terminated job stays in Bash's table
    until Bash reports it). The function is in
    `attic/fg-hang/stopped-jobs.bash`, tested on 5.1 and
    5.3 (no jobs, a running one, a stopped one with a fake `[9]` line,
    jobs just killed), and in the bug state itself on 5.3.9
    (`fgworkaround.py`, 2026-12-16: 1,159 trials, 3 bug states; each
    time it answered "no current job, job 1 stopped", `fg` failed and
    `fg %1` resumed the job; 1,156 normal states, plain `fg` resumed
    each). In the bug state the resumed job's first Ctrl-C was lost
    every time (the job is still a copy of Bash with its handlers,
    item 7's first bug); the second ended it.
  - **A step is one input line:** `__tp_begin N I` (its number and
    index, a "began" message, the previous status restored for item 3),
    then the step's text as a `$'…'` string with every special byte
    escaped (`\xHH`), run as `eval -- … </dev/tty`. Whatever the step holds (newlines,
    quotes, a here-document), the line has none of Bash's special
    characters, so Bash reads exactly one line; `eval` runs the text at
    the top level (item 1); `</dev/tty` gives the step the terminal as
    standard input, not the pipe (item 2).
  - **A Ctrl-C never reaches Bash while it reads a line.** A SIGINT that
    does cuts the line: Bash drops the bytes read so far and runs the
    rest as a command line (seen on 5.1, 2026-12-16: the step's text ran
    without its number, `tests/session.rs`). A cut could run a fragment
    of a step, or leave a quote open that swallows the next lines. Two
    rules close it:
    - **keys are held until the step began:** `__tp_begin`, the line's
      first statement, reports "began", and Bash reads a whole line
      before running any of it; teleprompt writes the keys typed until
      then (all of them, in order) right after. A Ctrl-C typed with Enter
      then interrupts the step (130), never its line;
    - **between steps Bash ignores SIGINT:** the report sets `trap ''
      INT`, and `__tp_begin` gives back the deck's own SIGINT trap, or
      Bash's default. On Linux a key becomes a signal asynchronously, so a
      Ctrl-C meant for a step that just ended can arrive while Bash reads
      the next line; it is then ignored.

    Checked by `a_ctrl_c_typed_with_enter_never_cuts_the_line`: 200
    steps each sent with a Ctrl-C right after, every step reporting
    either interrupted (130) or completed (0), none discarded, no
    fragment run, on 5.1, 5.2 and 5.3. A completed step's output can be
    missing: the terminal flushes its output queue when a Ctrl-C becomes
    SIGINT (POSIX, unless `NOFLSH`), as any terminal does; the relay
    keeps that, as it keeps every terminal setting (seen once on a CI
    runner).
  - **A step thrown away before it started**, should one still be: its
    report would carry the previous step's number. On such a stale
    report teleprompt sends a sync line with a fresh number; Bash reads
    its input in order, so if the sync's report arrives without the
    step's, the step never ran. teleprompt then shows it as interrupted
    before it started (`[interrupted]`) and moves on, as after any
    interrupted step; it is not run again and no key is re-sent. A
    sync's report arriving after its step reported is dropped.
  - **Rejected:** a non-interactive Bash looping on `read` and `eval`
    (a Ctrl-C kills the session, `break` ends it); an interactive Bash
    whose `PROMPT_COMMAND` runs a loop that reads and runs the steps
    (`break` breaks the loop, and the session hangs).
  - **Ctrl-Z then `fg`,** the hang the first research left open (once
    in 1,000 runs on 5.3): not a hang but item 7's second Bash bug, `fg`
    failing on a job that isn't current. Captured twice and explained
    from Bash's source, 2026-12-16 (`attic/fg-hang/`).
- **Liveness:** the session is known to have ended when `waitpid`
  reports Bash's exit, never by an end of file on a pipe (a background
  job may hold the pipe open).
- **The environment of the session**, exported: `TELEPROMPT=1`,
  `TELEPROMPT_SCRIPT` (the script's absolute path), `TELEPROMPT_COUNT`
  (the number of commands) and `TELEPROMPT_INDEX` (the command's number,
  1-based, set by each step; 0 while the init file runs), so that an
  init file and the commands can adapt.
- **Exit hooks:** the session offers `teleprompt_at_exit COMMAND`. The
  string is sent to teleprompt when registered (so write
  `teleprompt_at_exit "kill $pid"`: expanded then, self-contained).
  When teleprompt quits, the hooks run in order in the session, each
  with its failure ignored; if the session has already ended, they run
  in a new `bash --noprofile --norc` in the last working directory. A
  deck uses them to stop what it started (a server, a capture).

### S5. Running a command

- Before it runs, the command is **redrawn as run**: the prompt, then
  the command in its syntax colors (D11), bold, all its lines, so that a
  recording shows exactly what ran.
- **While it runs, teleprompt relays** between the real terminal and the
  pseudo-terminal, byte for byte, both ways. It never interprets the
  output (it is not a terminal emulator), so escape sequences, the
  alternate screen, mouse, graphics protocols and terminal queries (and
  their answers) pass through, and a recording sees exactly what the
  command wrote. The real terminal is in raw mode; the pseudo-terminal's
  own line discipline handles input, as a real terminal's would.
- **Signals are the kernel's:** Ctrl-C and Ctrl-Z are bytes, relayed;
  the pseudo-terminal turns them into SIGINT and SIGTSTP for its
  foreground job. teleprompt itself never receives them while a command
  runs.
- **The terminal mirrored:** at start, the pseudo-terminal gets the real
  terminal's settings (as they were before teleprompt made it raw) and
  size, in cells and in pixels; the size again on every SIGWINCH, at the
  prompt as during a command.
- **The handover:** keys read before the session reports the command's
  end belong to the command; keys read after belong to the line editor.
  The report is the only switch. Keys the command left unread (typed
  during a `sleep`, say) go to the line editor too, as typed at the
  prompt: teleprompt reads them back from the pseudo-terminal's input
  queue, as readline takes over a terminal, so `hello` typed during
  `sleep 5` lands at the end of the next command, already echoed and
  line-edited by the terminal, as in Bash; an Enter among them runs that
  line. They are applied as text: the line editor takes keys only from
  the terminal, so keys that aren't text (arrows, function keys, Tab,
  Ctrl combinations) can't be replayed into it and are dropped; the
  terminal's line editing has already turned most typing into text. They never reach a later step's commands, which Bash itself
  wouldn't allow: its prompt reads the terminal after every command line,
  whereas the session's Bash reads its steps from a pipe. Within a step,
  keys go to whichever of its commands reads the terminal next, as in
  Bash. The other way, keys the line editor has already read past the Enter
  (typed in the same instant, or pasted with it) stay with the editor
  for its next read: never lost, but not the command's.
- **After it:**
  - **the partial line:** teleprompt writes as many spaces as the
    terminal is wide, then a carriage return and an erase to the end of
    the line (zsh's method, without its mark): output ending at column 1
    leaves the cursor there, on the same line; output ending mid-line
    gets a fresh line. Deterministic, no query, on any terminal that
    wraps lines; with `TERM=dumb`, a newline if the last byte relayed
    wasn't one;
  - **modes left behind:** teleprompt shows the cursor, resets the text
    attributes, and turns off mouse tracking, application keypad mode,
    bracketed paste and the kitty keyboard protocol, so that a command
    that crashed (or forgot) doesn't break the prompt. Not the alternate
    screen: leaving it when a program already did makes many terminals
    move the cursor to a saved position;
  - `[exit N]` in red if it failed; if it was stopped (Ctrl-Z), the job
    is left in the session, and the line names it, from S4's report of
    the stopped jobs: `[stopped: job 2, fg resumes it]`. When Bash has
    stopped jobs but no current job (S4 item 7, Bash's fork-window
    bug), `fg` alone would fail, so the line says so and gives the
    command that works: `[stopped: job 2; Bash lost track of it, use
    fg %2]`. With several stopped jobs, the newest (highest number) is
    named; `jobs` lists them all;
  - then the next command.
- **Output between commands:** what the session writes while the prompt
  is up (a background job) is printed above the prompt through the line
  editor (D2), never over it.
- **The emergency stop** (D10). Bash can lose a Ctrl-C typed in the
  microseconds after it starts a command; since Bash 5.3 it can then be
  left owning the terminal while it waits for that command, so that every
  further Ctrl-C goes to Bash, which ignores it: the step is stuck until
  the command ends (a Bash bug, present in 5.3 and in Bash's development
  branch as of 2026-12-11; a report with a fix is being prepared for
  upstream). teleprompt gives the presenter a
  way out that doesn't depend on Bash:
  - **The trigger:** a third Ctrl-C within 2 seconds while a step runs
    (the pseudo-terminal's interrupt character, counted while its
    signals are on),
    **and**, when the third arrives, the terminal's foreground process
    group is Bash's own (read with `tcgetpgrp` on the pseudo-terminal).
    That is the stuck state. A program that handles Ctrl-C itself (an
    editor, a REPL) owns the terminal, so pressing Ctrl-C repeatedly in it
    never fires the trigger. A loop running in Bash itself also leaves the
    terminal with Bash, but Bash interrupts its own loop at the first
    Ctrl-C, so three are never needed. The three Ctrl-Cs are relayed to
    the session as usual; the trigger only watches them.
  - **The scope:** the process groups of the session created during the
    current step. When a step starts, teleprompt records the process
    groups in Bash's session; the step's groups are those present when
    the trigger fires and absent from that record. Groups that existed
    before the step (servers the init file or earlier steps started) are
    never touched. If a process ID was reused, the error is on the safe
    side: a group that looks old is spared. Bash's own group is never in
    the scope.
  - **The action:** teleprompt prints, above the command's output, one
    line naming the groups (leader's pid and command line) and asks
    "Stop them? (Y/n)": Enter or `y` is yes, `n` or Escape is no, other
    keys are ignored, and nothing is relayed meanwhile. On yes, it sends SIGINT to each group, then
    SIGKILL after 1 second to those still alive, re-reading the step's
    groups before each signal (a group created meanwhile is included).
    Bash, no longer waiting, reports the step's status as usual. On no,
    or if the step's set is empty, nothing is sent, and the line says so.
  - **Platforms:** the session's processes are listed through `/proc` on
    Linux and `proc_listallpids` on macOS; a process's session and group
    are read with `getsid` and `getpgid`.

### S6. The prompt and the display

- **Default prompt:** `[talk:~/dir (3/42)]$ ` in gray: the script's
  name (its stem, `talk` for `talk.sh`), the working directory as Bash
  has it (`~` for the home), the command's number and the count; `(end)`
  after the last (S3).
- `--prompt TEMPLATE`, with `{name}`, `{cwd}`, `{index}`, `{count}`, `{status}`
  (the last command's) and the colors `{gray}`, `{reset}`, ...: for
  decks that want `$ ` alone, or their own label.
- **Messages** (saved, a warning, the F1 help) are printed above the
  prompt, dimmed, never over it.
- **Display correctness:** a command longer than the terminal, or on
  several lines, is drawn and erased exactly; a read that ends without
  running its command (a search, a save, a question) is erased too, its
  rows counted as the line editor lays them out: moving between commands
  leaves no residue, whatever the width and the number of lines.
  Resizing at the prompt redraws at the new width. Wide characters (CJK,
  emoji) count as two columns. Tabs (a `<<-` here-document) are shown as
  spaces to the next multiple of 8 and kept as tabs.
- **A command taller than the terminal** (a long here-document) is shown,
  run and left without residue like any other; its first lines scroll
  off the top, as a long `cat` would. A terminal can't scroll back, so
  **the lines off screen can't be edited:** the cursor never enters
  them; a key that would move it there (Up, Left, Backspace, Home,
  Ctrl-A, a word back, a jump to the start of the command) is refused,
  with a dimmed note ("lines above are off screen") after the command's
  last line: above the prompt, where other messages go, it would be off
  screen too. The command's last row is at the bottom of the screen (a
  read starts with the cursor at the end); the rows above the screen's
  height are the ones off it. Which lines are off screen is computed with the editor's
  own width rules (wide characters, tabs, wrapping), and tested at
  several sizes. `--check` notes commands over 20 lines.

### S7. Saving, quitting, suspending, signals

- **Unsaved changes** means: the commands differ from the file as last
  loaded or saved (compared by content, so an edit undone by hand isn't
  a change).
- **Ctrl-S saves:** written to a temporary file in the same directory,
  flushed to disk, then renamed over the script; the file's permissions
  kept; a symbolic link is followed (the target is replaced, the link
  kept). If the file changed on disk since it was loaded or saved,
  teleprompt asks: overwrite, write a copy (`talk.edited.sh`), or
  cancel. A failure is shown, the session goes on.
- **Quitting** (Ctrl-D, S3): with unsaved changes, "Save changes to
  talk.sh? (y)es, (n)o, (c)ancel"; without, "Quit? (y/N)". Esc or Ctrl-C
  cancels. A save that fails cancels the quit.
- **On quit:** the exit hooks run (S4), Bash is asked to end, the
  pseudo-terminal is closed (which hangs up what the session still
  runs, stopped jobs included), the terminal is restored as found. If
  Bash hasn't ended 3 seconds after the hang-up, SIGTERM, then SIGKILL
  after 2 more.
- **A closed terminal (SIGHUP) or a kill (SIGTERM):** the same, without
  asking and without writing to the terminal; unsaved changes, the line
  being edited included, are written to `talk.sh.unsaved` beside the
  script. A thread of its own waits for these signals (blocked in every
  other thread) and ends from there, whatever teleprompt was doing; the
  exit hooks then run each in a new `bash --noprofile --norc` in the last
  working directory, their output discarded (they are self-contained,
  S4); exit status 128 + the signal's number. An end of file at the
  prompt (the terminal gone) is taken as SIGHUP.
- **At start,** if `talk.sh.unsaved` exists, a message says so (with its
  date), and that it can be compared and deleted; it is never loaded or
  merged silently.
- **The session ended by a command** (`exit`, `exec`, a crash of Bash):
  the exit hooks run (S4), then teleprompt says so and asks: restart
  the session (a new Bash, the init file again) at the next command, or
  quit (with the unsaved-changes question).
- **Ctrl-Z at the prompt** suspends teleprompt alone: Bash, in its own
  session, is untouched. After `fg`, the prompt is redrawn on a fresh
  line at the same command (prototype spec 0345).
- **Ctrl-Z while a command runs** stops that command (S5); `fg`, run
  later as a command, resumes it.
- **A panic** restores the terminal, writes unsaved changes to
  `talk.sh.unsaved`, closes the pseudo-terminal (the exit hooks don't
  run, and the message says so), then prints the message.

### S8. The splash

Shown once, after the screen is cleared and before the first prompt; then
a one-line reminder of F1, dimmed. Without a splash, the screen isn't
cleared, and the reminder is still printed. `--no-splash` suppresses both.

- **The source:** `--splash FILE` or `--splash-cmd COMMAND`, else the
  first sibling found among `STEM.splash`, `STEM.splash.txt`,
  `STEM.splash.ans`, `STEM.splash.png`, `STEM.splash.jpg`,
  `STEM.splash.gif`, `STEM.splash.svg`, in that order; else none.
- **By kind:**
  - **text** (`.splash`, `.txt`): printed as is;
  - **ANSI art** (`.ans`): printed as is, its escapes kept; stripped of
    them when colors are off (S9);
  - **an image** (PNG, JPEG, GIF, its first frame; SVG, rasterized when
    the `svg` feature is built, D3): shown at the terminal's width, at
    most half its height, centered, with the best protocol available
    (S9).
- **A command, for anything else** (`--splash-cmd 'figlet -c "My talk"'`):
  run in the session after the init file, before the first prompt, so
  that a deck can make its title with any tool, its own functions
  included. This is what makes the splash generic: teleprompt draws
  files; a command draws anything.
- The splash never stops the demo: a file that can't be read or shown
  is a one-line warning, and the demo starts.

### S9. Terminals: the best, then less

teleprompt asks the terminal what it can do, once, at start. Every
question is followed by a request for the device attributes (DA1),
which every terminal since the VT100 answers: an answer to the question
that arrives before the DA1 answer means yes; the DA1 answer alone means
no. Nothing is decided by a short timeout.

| capability | how it is detected | what uses it |
|---|---|---|
| a terminal at all | stdin and stdout are TTYs | everything; without one, exit 1 with a message (but `--check`, `--rehearse`, `--doctor`, `--help`) |
| colors | not `NO_COLOR`, not `TERM=dumb` | the prompt, the redraw, `[exit N]`, `.ans` |
| truecolor | `COLORTERM=truecolor` or `24bit` | half-block images, else the 256-color palette (the prompt and the syntax keep the 16 standard colors, D11) |
| kitty graphics | the protocol's query answered before DA1 | images, sharpest |
| iTerm2 images | `TERM_PROGRAM` is iTerm.app or WezTerm | images |
| sixel | DA1's answer lists sixel (4) | images |
| cell size in pixels | `CSI 16 t` answered before DA1, else `TIOCGWINSZ`'s pixels | sixel and half-block sizing (kitty and iTerm2 images are placed in cells) |
| none of these | | images as Unicode half-blocks, in colors |
| no colors | | images skipped, with their file name in brackets |

- **No probe at all** with `TERM=dumb`, or `--graphics`, or
  `TELEPROMPT_GRAPHICS`.
- **A terminal that answers nothing,** not even DA1: after 1 second,
  teleprompt goes on with no graphics and says so in one line (`--doctor`
  and `--graphics` are named). Bytes read during the probe that are not
  an answer are kept as typed keys.
- **tmux and screen** (`TMUX`, `TERM`): half-blocks, because images
  passed through tmux are not managed by it (they survive a scroll or a
  window switch wrongly); `--graphics` overrides, at the presenter's
  risk.
- `teleprompt --doctor` prints what was detected and why, shows a test
  image and the colors, for a presenter checking the venue's machine.

### S10. Checking and rehearsing a deck

- **`teleprompt --check SCRIPT`:** loads the script (S2's errors), then
  asks Bash itself (`bash -n`, `LC_ALL=C`) about each command: syntax
  errors, here-documents ended by the end of the command (a forgotten
  block, S2). Also: siblings found, the init file's syntax, commands
  over 20 lines, a `talk.sh.unsaved` lying around. Each finding with its
  command number and line. The findings that would break the talk are
  problems: syntax errors, a here-document ended by the end of its
  command, the init file's syntax errors, a `\` followed by spaces at a
  line's end (S2); exit 1 if there is one. The others are notes (the
  siblings found, commands over 20 lines, a `talk.sh.unsaved`, a Bash
  newer than tested), exit 0. No terminal needed.
- **At normal start,** the same check runs; if it finds problems, one
  dimmed line under the splash says how many and names `--check`. Never
  blocking: a deck may show a syntax error on purpose.
- **`teleprompt --rehearse SCRIPT`:** runs every command in order, in a
  session as S4 (the init file, the exit hooks), with no pauses and no
  keys: each command shown as run, its output relayed to standard
  output. A command still running after `--timeout` seconds (default 60)
  is sent Ctrl-C through the pseudo-terminal, as a presenter would,
  then the session is restarted if it doesn't come back. At the end, a
  summary: the commands that failed or timed out, by number. Exit 0 if
  none did, 1 otherwise. No terminal needed: usable in CI, to keep a
  talk working as the tools it shows evolve.

### S11. Errors and edge cases

- The script empty (no command): a message, exit 0.
- `--start` past the end: a usage error.
- Bash not found, or older than 5.1: exit 1, saying which Bash was found
  and that `TELEPROMPT_BASH` names another.
- The init file failing: its error shown, the demo starts; with
  `--strict-init`, exit 1.
- The script not writable: shown at start as a dimmed warning; Ctrl-S
  then offers the copy (S7).

### S12. The repository and its releases

- **License and headers:** MIT, `Copyright (c) 2026 Frederic Ruget`;
  every file has its SPDX header or `.license` sidecar, written with
  `reuse annotate` (`instructions.md`); `reuse lint` in CI.
- **No code or text from the prototype is copied:** it is read to learn
  the behavior, and the program is written anew.
- **Rust:** the declared `rust-version` is raised as the dependencies
  need (D2, D3); CI checks it with plain cargo.
- **CI** (`.github/workflows/nix.yaml`): `nix-build -A ci` (rustfmt,
  clippy with warnings denied, the tests against Bash 5.1, 5.2 and 5.3
  in one derivation, REUSE, nixfmt, the package) on
  Linux x86-64, Linux arm64 and macOS.
- **Tests:**
  - **unit:** the script parser (continuations, blocks, fences, the
    errors of S2, siblings); save then load gives back the same
    commands, on generated scripts (property test); the comment lexer;
    the prompt template; the capability decisions from given answers;
    the image encoders, by the escape sequences they write;
  - **the session contract** (S4, items 1–9), each case, against the
    Bash found and against each minor version supported: 5.1, 5.2 and
    5.3, pinned in the dev shell as `bash-5.1`, `bash-5.2`, `bash-5.3`
    (`TELEPROMPT_BASH=bash-5.2 cargo test`);
  - **end-to-end, through a pseudo-terminal** (`expectrl` or
    `portable-pty`): a script run step by step; a `cd` that carries
    over; a block with a here-document; Up and Down inside a multi-line
    command and across commands; edits kept; Ctrl-R; F2, F3, Ctrl-X u;
    Ctrl-S's file, and a file changed on disk meanwhile; Ctrl-C
    restoring; Ctrl-D's questions, each answer; `(end)` and a command
    typed there; a full-screen command; Ctrl-C to an external command
    and to a loop in Bash, the session alive after both; Ctrl-Z to a
    command, then `fg`; Ctrl-Z at the prompt, then `fg`; keys typed
    ahead while a command ends; a background job writing while the
    prompt is up; a command that leaves mouse tracking on; a terminal
    query answered through the relay; output without a final newline;
    `exit` in a deck, then restart; the emergency stop (the stuck state
    produced deterministically by a test that gives the terminal to
    Bash while a child runs; three Ctrl-Cs in a program that handles
    them, which must not fire it; a server started before the step,
    which must survive it); SIGHUP with unsaved changes (the
    `.unsaved` file); the exit hooks, the session alive and ended;
    `TERM=dumb`; a resize; a terminal that answers nothing;
  - **`--check` and `--rehearse`** on sample decks, good and broken;
  - a test that no file in the repository mentions the prototype's
    other copyright holders.
- **crates.io:** the name is reserved at `0.0.0` (D4). Releases are
  published by `.github/workflows/publish.yaml` on a `v*` tag, through
  trusted publishing, after the maintainer's approval in the `crates-io`
  environment.
- **nixpkgs:** `nixpkgs/pkgs/by-name/te/teleprompt/package.nix` is staged
  in this repository, on the template of the prototools packages already
  in nixpkgs and their reviewers' conventions (`nixpkgs/README.md`):
  `rustPlatform.buildRustPackage (finalAttrs: …)`, `src` from the GitHub
  tag, `meta.changelog` through `src.rev`, completions and man page from
  the binary, `versionCheckHook`, `nix-update-script`. CI checks it with
  nixfmt, and `nixpkgs-staging` builds it from the local tree (spec
  0002 S5, S7). It is submitted after the first release. Its tests that
  need a pseudo-terminal run in the build where the sandbox allows it,
  or are skipped there with a reason.
- **Versions:** `0.1.0` the first release; a CHANGELOG kept from the
  start.

### S13. The README and the demo

The README decides whether people try it. In this order:

1. **The name and one sentence:** "A teleprompter for live terminal
   demos: your commands, typed in advance, run for real."
2. **An animated GIF**, the first thing below the title: a short session
   (about 30 seconds, 120 by 32) telling a story, "Who's hammering our
   server?", an incident investigation on a fixed access log: the
   splash, a `cd` carrying over, a pipeline finding the top client, an
   audience question answered off-script (the pre-typed line cleared,
   another typed), the pipeline edited on the fly, `less` with a search.
   **Two panes** (tmux): teleprompt on the left (80 columns); on the
   right, hints narrating the beats and the keys pressed, each staying
   about 1.5 seconds (typed text shown as words). A small helper,
   `demo/keycast`, relays the keys to teleprompt unchanged and names
   each on the right as it passes, so the captions are the keys
   teleprompt received, when it received them; the hints advance on a
   key no deck uses, swallowed by the helper, so the tape times them
   too (Ctrl-], which VHS can type). Made reproducibly from
   `demo/readme.tape` with VHS (charmbracelet/vhs, in nixpkgs), so that
   it is regenerated when the program changes, not hand-recorded:
   `nix-build -A readme-gif` (VHS's headless browser runs in the Nix
   sandbox), the GIF committed as `demo/readme.gif` and linked by its
   absolute URL (the crate leaves `demo/` out). Its splash is ANSI art,
   a title pre-rendered with `figlet`: VHS's terminal (xterm.js) has no
   image protocol, and half-blocks look coarse at GIF size. About 35
   seconds, under 1 MB.
3. **Install,** in three lines: `cargo install teleprompt`, `nix-shell -p
   teleprompt` (once in nixpkgs), a release binary later if asked. Bash
   5.1 or later (on macOS, from Homebrew or Nix).
4. **Your first deck in 30 seconds:** a five-line script, its `.init`,
   the command that runs it.
5. **The keys** (S3), as a table.
6. **Why not a recording, or a typing simulator** (asciinema, doitlive,
   demo-magic): the commands really run, in a real shell, and you can
   change them live.
7. **Decks:** the format (lines, `\`, blocks), the siblings, the splash,
   the exit hooks, helpers in the `.init` (an example: a section banner
   with `figlet`, an image with the splash), `--check` and `--rehearse`
   (in CI), terminals (S9), `--doctor`. For an SVG splash with text:
   convert the text to paths, or use a PNG (D3).
8. **License, contributing.**

`demo/` holds the README's deck (`readme.sh`, `readme.init`,
`readme.splash.ans`), usable as a template; the stage (`stage`,
`tmux.conf`, `keycast`, `keyshow`, `readme.hints`); the VHS tape; the
GIF. The stage also works live, a person typing: a tutorial can use it,
with a deck and hints of its own.

## Decisions

- **D1. Bash in a pseudo-terminal, behind a transparent relay** (S4,
  S5). Approved by the maintainer 2026-12-15. Rather than:
  - **Bash as a child on the real terminal, fed through a pipe:** no
    relay, but teleprompt and Bash share one terminal, so teleprompt
    must hand it back and forth (process groups, terminal modes) and
    handle Ctrl-C and Ctrl-Z by hand, which took the prototype a whole
    spec (0345); and teleprompt can't keep a background job's output
    off the prompt;
  - **a terminal emulator** (as tmux is): it parses and redraws
    everything a command prints; much more code, many more ways to be
    wrong. The relay never interprets output, which keeps it small and
    faithful;
  - **an interactive Bash whose own readline shows the commands**
    (`read -e -i`, `bind -x`): no control over the display, the
    prototype's main source of bugs;
  - **a new Bash per command:** no state carried over, which is the
    point.

  Why the relay: it is faithful (bytes pass through unchanged, terminal
  queries are answered by the real terminal, a recording sees what the
  command wrote); signals and job control are the kernel's and Bash's,
  in a terminal of their own; teleprompt and the session can't disturb
  each other's terminal modes; teleprompt controls what reaches the
  screen between commands. Its costs, all requirements of S5: mirroring
  the terminal's settings and size, the handover of keys typed ahead,
  the partial line, modes a command leaves behind, one extra copy of
  every byte (negligible).
- **D2. `rustyline` as the line editor,** rather than libreadline through
  FFI (a C dependency and a coprocess) or `reedline`. Approved by the
  maintainer 2026-12-15.
  - **Why:** it covers S3's needs as it comes: a pre-filled buffer
    (`readline_with_initial`), file name completion
    (`FilenameCompleter`), Ctrl-Z on Unix, an external printer (S5's
    output between commands). It is lighter and its API stable. Keys
    that end the read with an action are a handler that records the
    action and returns `AcceptLine` or `Interrupt`; the action is read
    after the read ends.
  - **`reedline`** (Nushell's editor) is stronger on multi-line editing,
    but needs a pre-filled buffer by hand and file name completion
    written from scratch, and its API follows Nushell's needs.
  - **Checked 2026-12-15** with `rustyline` 19.0.0, by a test program
    driven through a pseudo-terminal, its screen read back by a terminal
    emulator (`pyte`): every requirement of S3 and S5 passes; no residue
    in 1,040 screen comparisons at 40×24 and 80×24 (wrapping,
    multi-line, tabs, CJK and emoji, a 30-line command). Not covered by
    the emulator: rewrapping on resize, checked by hand in kitty and
    xterm (test plan). Editing lines scrolled off the top can't work in
    any editor that draws in place; S6 rules it out.
  - **How a command is put in the editor:** the editor stays open while
    the presenter moves between commands, so that `rustyline` erases and
    redraws (the part that passed); only Enter and quitting end a read.
    `rustyline` has no public call that swaps the whole buffer cleanly
    (its replace command leaves the cursor at the start and puts the old
    text in the kill ring, where Ctrl-Y would paste it). Its history
    navigation does swap cleanly, so teleprompt gives it a history of
    one entry, the command to show, and asks for the previous entry.
    Deterministic, but it relies on how `rustyline` tracks its history
    position, so:
    - `rustyline` is pinned to an exact version (`=19.0.0`); an upgrade
      is a deliberate change, made only with S12's display tests
      passing;
    - those tests run in CI, so a change that breaks the swap fails
      there, not on stage;
    - undo (Ctrl-_) stops at the command as loaded, so it can't undo
      the swap itself.
  - **The prompt** keeps a fixed width while a read is open
    (`rustyline` measures it once per read): the index is padded
    (`( 3/42)`).
  - **`reedline`** was read, not built: clean buffer swaps, but single
    keys only (no chords), no file completion, Ctrl-Z bound to undo,
    Rust 1.95; and it asks the terminal for the cursor position on every
    read, with a 2-second fallback, the pattern G5 rules out.
- **D3. Our own image output,** rather than `viuer` or `ratatui-image`.
  Approved by the maintainer 2026-12-15.
  - **What:** the kitty and iTerm2 protocols (the image in base64, in
    chunks) and Unicode half-blocks are written here; sixel is encoded
    by `icy_sixel` (pure Rust). Decoding through the `image` crate,
    limited to PNG, JPEG and GIF. SVG rasterized by `resvg`, behind a
    feature `svg`, on by default, that a packager may turn off; without
    it, an SVG splash is a one-line warning (S8).
  - **Why:** S9's probe and `--doctor` are ours anyway, so detection
    lives in one place; exact control over the size and centering S8
    asks for; no C dependency. `viuer`'s sixel needs libsixel (C), and it
    probes the terminal on its own; `ratatui-image` brings all of
    `ratatui` for one picture, and its API changes often. The cost: a
    few hundred lines, tested by the escape sequences they write.
  - **SVG and fonts:** `resvg` renders text with the fonts installed on
    the machine; an SVG whose title is text may lose it on a bare
    system. The README says so (S13).
- **D4. The crates.io name reserved** at `0.0.0`, as prototools' crates
  were: a `0.0.0` crate whose description says it is reserved, published
  by the maintainer from their machine; the first real release comes
  from CI by trusted publishing, configured on crates.io once the GitHub
  repository exists. Done 2026-12-15: `teleprompt 0.0.0` on crates.io,
  published by douzebis.
- **D5. The name `teleprompt`.** Checked 2026-12-15: free on crates.io,
  in nixpkgs (which has an unrelated GUI `teleprompter`) and at
  `github.com/douzebis/teleprompt`. Taken on PyPI and npm by unrelated
  projects (a Python package; a browser teleprompter), which doesn't
  stop us; the README's first sentence says what this one is. Approved
  by the maintainer 2026-12-15.
- **D6. Multi-line commands marked by fenced blocks** (`#{` … `#}`, S2),
  rather than:
  - **guessing from Bash syntax** (open quotes, `<<`, `if`): right
    almost always, which G5 rules out (N6);
  - **asking `bash -n` where a command ends:** it accepts a
    here-document cut short with only a warning, so it can't tell an
    open one from a closed one;
  - **blank-line-separated paragraphs as commands:** breaks every
    prototype deck, where blank lines are pauses.

  Fences are comments, so the deck stays valid Bash (G3); explicit, so
  never wrong; lengthened like Markdown's, so any content fits.
  Approved by the maintainer 2026-12-15, with this spelling (over
  `#>>>` / `#<<<` and `# teleprompt: begin` / `end`).
- **D7. Safe defaults on stage** (S3, S7): Ctrl-C restores the command
  instead of quitting; Ctrl-D asks before quitting, and offers to save;
  the end of the script waits for the presenter; a hang-up, a kill or a
  panic leaves unsaved edits in `talk.sh.unsaved`; a session ended by
  `exit` can be restarted. Rather than the prototype's (Ctrl-C quits,
  the last command quits), where one slip ends the talk and stops what
  the deck started. Approved by the maintainer 2026-12-15, each part
  (Ctrl-C restores, quitting always asks, the `(end)` prompt, the
  restart offer), over: Ctrl-C doing nothing, or quitting after a
  confirmation; asking only when there is something to save; quitting
  after the last command; quitting, or restarting silently, when the
  session ends.
- **D8. Bash 5.1 or later, Rust as the dependencies need** (S4, S12).
  5.1 (2020) is in every maintained Linux distribution; macOS's
  `/bin/bash` (3.2) is not supported, and the message says how to get a
  newer one. Approved by the maintainer 2026-12-15 (the principle; the
  exact floor may rise if the session test, S4, needs a later Bash,
  recorded here).
- **D9. Ctrl-X chords as the alternatives to the function keys** (S3),
  rather than Alt: macOS terminals don't send Alt (Option) by default,
  and Emacs users know Ctrl-X; and rather than single Ctrl keys, almost
  all taken by readline. Approved by the maintainer 2026-12-15.

- **D10. An emergency stop, narrow** (S5): fires only when Bash owns the
  terminal during a step, and stops only the process groups the step
  created. Rather than:
  - **firing on any triple Ctrl-C:** it would also kill a program that
    uses Ctrl-C itself (Vim users press it repeatedly to leave insert
    mode);
  - **stopping every process group but Bash's:** it would also stop the
    deck's background servers, which the exit hooks exist to stop at the
    end, not mid-talk;
  - **waiting for Bash's fix:** teleprompt uses the presenter's Bash,
    whatever its version.

  Approved by the maintainer 2026-12-15.
- **D11. Syntax coloring from teleprompt's own lexer** (S2, S5, S6), the
  one that decides continuations, extended to classify what it reads:
  - **what is colored:** comments (blue), strings and here-document
    bodies (green), expansions (`$x`, `${…}`, the delimiters of `$(…)`
    and `$((…))`, backquotes; cyan), keywords in command position (`if`,
    `then`, `for`, `do`, `done`, `case`, `function`, …; magenta), command
    names (the first word of each simple command, after any
    assignments; bold), operators and redirections (`|`, `&&`, `;`, `>`,
    `<<`, …; yellow), and the backslash that ends a continued line (dim
    gray, so that a column of them doesn't read as a bar);
  - **what isn't:** whether a command exists, or is a builtin: that
    would take looking it up on `PATH` while typing, slower, and wrong
    when the session's `PATH` differs from teleprompt's;
  - **colors:** the 16 standard ones only, never fixed RGB, so that they
    follow the terminal's theme, light or dark;
  - **as run** (S5): the same colors, bold;
  - **text being typed** (an unclosed quote) is colored as the lexer
    reads it so far: the rest as a string, as in editors;
  - **opting out:** `--color never`, `NO_COLOR`, `TERM=dumb`: no color
    anywhere (syntax, prompt, messages, outcome lines);
  - **rather than** tree-sitter-bash (a C grammar and toolchain) or
    syntect (large, slower to start), neither needed at a command's
    size; and rather than a regular-expression highlighter, which gets
    wrong what Bash's reading rules decide (`x=#a`, `${#x}`, here-document
    bodies).

  Approved by the maintainer 2026-12-16.

## Test plan

As S12's tests, plus, before the first release:

1. The prototype's decks (`grehack2026.sh` with its `.init`, minus the
   helpers of N1 moved to the init) run unchanged, by hand, in kitty,
   xterm and tmux, and pass `--check`; in each, a resize while a
   wrapped and a multi-line command is in the editor leaves no residue
   (the emulator used by the tests doesn't rewrap, D2).
2. `teleprompt --doctor` in kitty, xterm, the Linux console, tmux, and
   `TERM=dumb`, each as S9 says.
3. The README's GIF regenerated (S13).
4. `cargo install --path .` with the declared `rust-version`.
5. `demo/readme.sh` passes `--rehearse` in CI.

## Measured outcome

Implemented 2026-12-15 to 2026-12-17, on Linux x86-64 and arm64 and macOS
(CI), against Bash 5.1.16, 5.2.15 and 5.3.15 (one test derivation runs
every test against each).

- **Tests:** about 90 unit tests; the lexer against Bash itself (1,780
  generated lines); the session contract (S4, 21 cases); the relay
  through a pseudo-terminal pair (S5, 13); the program in a
  pseudo-terminal, its screen read back by `vt100` (41: keys, residue,
  colors, the fence, signals, the splash, the probe); `--check` and
  `--rehearse` as a CI job runs them (8).
- **Found by the tests, and fixed by design, not by timing:**
  - a SIGINT reaching Bash while it reads a step's line cuts the line,
    and Bash runs the rest as a command line (S4): keys are held until
    the step began, and Bash ignores SIGINT between steps;
  - a stopped step's status is 146 on macOS, not 148 (S4);
  - the line editor dropped keys typed past an Enter (S5): rustyline's
    `buffer-redux`;
  - keys pending before a step were dropped when it ended (S5).
- **Known, from Bash** (S4 item 7): a Ctrl-C in the microseconds after a
  fork can be lost, and since 5.3 leave Bash stuck owning the terminal;
  the emergency stop recovers it (D10), and the tests use its code to do
  so. A Ctrl-Z there leaves the job not current; S5's message names it
  and gives `fg %N`. Both reported upstream as drafts, to be sent after
  the release.
- **Not covered by the tests:** images as a terminal draws them (the
  tests check the bytes each protocol writes); rewrapping on resize
  (S6); both are checked by hand in kitty and xterm.
