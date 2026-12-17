<!--
SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)

SPDX-License-Identifier: MIT
-->

# 0003 — beats, and the tutorial

Status: implemented
Implemented in: 2026-12-17
App: teleprompt
Refs: docs/specs/0001-teleprompt.md (S3 the keys, S6 messages above the
        prompt, S13 the README's demo and its two panes);
      oss-prototools specs 0356, 0366 and 0368 (protolens's beats:
        `--script beats/NAME`, steps whose `advance_when` predicates read
        the program's state), whose format this one reuses

## Background

The README's demo (0001 S13) narrates itself in a second pane, but its
hints advance on a key the tape presses (Ctrl-]): they follow the tape,
not the session. A tutorial needs the opposite, hints that follow what
the learner does: "press Up" must give way to the next hint when Up was
pressed, whatever else happened meanwhile.

protolens solved this for its demos: a beat file (`--script
beats/NAME`) lists steps, each with its text and an `advance_when` list of
predicates on protolens's own state; a step gives way to the next once its
predicates hold. A program checking its own state is exact where a pane
guessing from keystrokes is not (Up moves within a multi-line command, an
edit is undone, a search jumps).

## Goals

- **G1.** Hints that follow the session: each advances when the presenter
  or learner has done what it asks.
- **G2.** Keys to move between hints by hand, as a fallback.
- **G3.** One format for protolens's beats and teleprompt's: a demo
  author learns it once.
- **G4.** A tutorial nothing has to be fetched for: `teleprompt
  --tutorial`.
- **G5.** The README's demo on the same mechanism.

## Non-goals

- **N1.** Drawing a pane inside teleprompt's own screen: the relay is
  transparent (0001 D1) and never composes a screen; tmux does.
- **N2.** protolens's view directives (`node`, `fold`, `wire`, …): they
  describe protolens's tree view, which teleprompt doesn't have.
- **N3.** Predicates on a command's output: what a command prints is the
  command's, never parsed by teleprompt.
- **N4.** A stream of events for external tools (an overlay, notes on
  another screen): possible later, on the same state; not needed here.

## Specification

- **S1. `--beats FILE`:** the beats, in protolens's format: YAML, an
  optional `title`, then `steps`, each a `text` and an optional
  `advance_when` list. Unknown keys are errors. A file that can't be read
  or parsed stops teleprompt at start (exit 1), with its line; `--check`
  checks it too, and that each predicate names a command that exists.

      title: The keys of teleprompt
      steps:
        - text: |
            Each command is already typed. Press Enter to run it.
          advance_when:
            - ran: 1
        - text: |
            Press Up to come back to the command you ran.
          advance_when:
            - command: 1

- **S2. Predicates,** on teleprompt's state, as protolens's: the items of
  an `advance_when` list must all hold; `not:` holds when its list
  doesn't; a step without `advance_when` waits for the keys of S4.
  - `command: N`: command N is on the prompt;
  - `ran: N`: command N has run (reported, S4 of 0001), once at least
    since teleprompt started;
  - `failed: N`: command N's last run reported a status other than 0;
  - `edited: N`: command N differs from its saved text;
  - `count: N`: the deck holds N commands (a duplicate or a delete);
  - `at_end: true`: the prompt is at `(end)`;
  - `off_script: true`: a command typed at `(end)` has run;
  - `searching: true`: a search or a go-to is open (0001 S3);
  - `unsaved: false`: the script holds no unsaved change (a save);
  - `not: [...]`.
- **S3. When they are checked:** at start, after every key the line
  editor handles, after every command's report, after a save, a reload, a
  duplicate, a delete, an undo. A step whose predicates hold when it
  begins gives way at once to the next (protolens's behavior), so a beat
  already done is not asked for. The last step stays.
- **S4. Keys:** Ctrl-] the next beat, Ctrl-\ the previous one, at the
  prompt (S3 of 0001 gains them; neither is bound there today). A beat
  moved to by hand is checked like any other (S3).
- **S5. Where beats are shown:**
  - **inside tmux** (`TMUX` set): in a pane teleprompt opens to its right
    (`tmux split-window`, 40 columns, the focus kept on teleprompt),
    showing the title and the current beat, redrawn when it changes,
    closed when teleprompt quits. The pane runs teleprompt itself in a
    mode not listed in `--help` (`--show-beats FILE`), reading the beat
    from a file teleprompt rewrites;
  - **elsewhere:** each beat, when it becomes current, is printed above
    the prompt as a message (0001 S6), not dimmed: it is the point of the
    moment;
  - `--beats-pane never` keeps the messages inside tmux too;
  - `--beats-out FILE` (not listed in `--help`): the current beat kept
    in FILE only, for a stage that draws its own pane (S8). The pane
    mode ends when FILE goes, or when the teleprompt that opened it
    does.
- **S6. `teleprompt --tutorial`:** its deck (`tutorial.sh`, with
  `tutorial.init`) and its beats (`tutorial.beats`) are built into the
  binary; they are written to a new temporary directory, and teleprompt
  runs them there as `teleprompt --beats tutorial.beats tutorial.sh`, so
  that the learner's edits and Ctrl-S never touch anything else. The
  directory is the session's `HOME`, so the prompt reads `~` (short,
  the same on every machine, and `cd` alone stays in the tutorial). It
  is removed at quit. Outside tmux, with tmux installed and
  `--beats-pane` not `never`, teleprompt runs the same command line in a
  tmux session of its own (status bar off), for the pane of S5; it ends
  with the tutorial. Without tmux, the beats print above the prompt.
  A presenter's own deck never starts tmux: a talk runs in the terminal
  the presenter chose. The README names it in "Your first deck".
  The files are `tutorial/` in the repository, built in with
  `include_str!`.
- **S7. The tutorial's beats,** about 15, each one key or idea, in this
  order: Enter runs a command; the prompt follows a `cd`; Up and Down
  between commands; edit a command, then Ctrl-C restores it; F2
  duplicates, F3 deletes, Ctrl-X u undoes; a multi-line block, Up and
  Down within it; Ctrl-R searches; Ctrl-X g goes to a command; Ctrl-C
  interrupts a running command; `(end)` takes a command off the script;
  Ctrl-S saves (the temporary copy); F1 lists the keys; Ctrl-D quits.
  Each beat's predicates check what it asks.
- **S8. The README's demo** (0001 S13) gets `demo/readme.beats`, and its
  tape no longer presses Ctrl-]: the hints follow the session as in the
  tutorial. `demo/stage` passes `--beats-pane never` to teleprompt and
  draws its own right pane (the beat from `--beats-out`, the keys from
  keycast), so the GIF keeps its sticky keys; keycast no longer reads
  hints, and relays Ctrl-] like any key.

## Alternatives considered

### A hint pane that follows the keys it sees

keycast already sees every key. But a key's effect depends on
teleprompt's state: Up moves within a multi-line command or to the
previous one, Ctrl-C restores or reminds, Enter at `(end)` runs a command
off the script. Guessing it again outside teleprompt would be right most
of the time, which 0001 G5 rules out.

### teleprompt reports events; an external tool evaluates the beats

More general (any tool could read the events), but the beats' meaning
would live in two places, the program's state and the tool's
reconstruction of it. Kept as a possible addition (N4).

### A format of teleprompt's own

Simpler to start with, but a demo using both tools, as prototools' do,
would need two formats for the same idea.

## Test plan

1. Parsing: protolens's form accepted; an unknown key, a bad predicate,
   a command number past the deck refused, with the line.
2. Each predicate, true and false, on a state built in the test.
3. Advancing: a step whose predicates hold at once gives way; the last
   step stays; Ctrl-] and Ctrl-\ move by hand.
4. On screen (`tests/app.rs`): the tutorial's first beats followed by
   their keys outside tmux (messages above the prompt); `--tutorial`
   writes nothing outside its temporary directory, and removes it.
5. Inside tmux: the pane opens beside teleprompt, shows the current beat,
   closes at quit.
6. The README's GIF regenerated with its beats file; frames checked.

## Measured outcome

Implemented 2026-12-17.

- `src/beats.rs` (format, predicates, tracker), the editor's checks
  (every redraw, every report, a save, a reload), Ctrl-] and Ctrl-\, the
  tmux pane (`tmux split-window -h -l 40 -d`, closed at quit), messages
  elsewhere, `--tutorial` (17 beats), `--check --beats`, the README's
  demo on its beats.
- **Found on the way:** the beats saw a step's result before the deck
  moved on, so a beat asking to come back to that command looked done
  at once; the result is now given once the deck has moved.
- **Tests:** parsing, predicates, the tracker (unit); the tutorial
  followed key by key, Ctrl-] and Ctrl-\, its directory removed; inside
  tmux, a recording `tmux` checks the pane opened, its file updated, the
  pane closed; the pane mode drawing a file until it goes; `--check`
  refusing a beat naming a command past the deck. The GIF regenerated,
  its frames checked: the hints follow the session.
- **Amended the same day,** after a first try: `--tutorial` outside
  tmux opened no pane, and its prompt showed a long temporary path; it
  now starts its own tmux session, and its directory is its home.
- **Not covered:** a real tmux in the tests (a recording fake stands in);
  checked by hand.
