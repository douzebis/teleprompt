<!--
SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)

SPDX-License-Identifier: MIT
-->

# Changelog

## Unreleased

- The repository: layout, license, Nix build, CI, the staged nixpkgs
  recipe, and the specification (`docs/specs/0001-teleprompt.md`).
- The command line: the options, `--help`, `--version`, shell completion
  (`TELEPROMPT_COMPLETE=bash|zsh|fish`) and the man page
  (`TELEPROMPT_GEN_MAN=DIR`). Presenting a script isn't implemented yet.
- The script is loaded: one command per line, lines continued by `\` as
  Bash continues them, `#{` … `#}` blocks; a broken file is reported with
  its line, and nothing runs.
- The Bash session: one interactive Bash in a pseudo-terminal, steps sent
  one line each, a report after each (status, directory, stopped jobs),
  Bash 5.1 or later required and checked by its own report. `--version`
  also names the Bash teleprompt would run.
- Running a command: teleprompt relays between the terminal and the
  session byte for byte, the terminal's settings and size mirrored; after
  a command, the modes it left on are reset, the partial line is closed,
  and a failure or a stop is named (`[exit 3]`, `[stopped: job 1, fg
  resumes it]`); keys a command left unread come back to the prompt; a
  third Ctrl-C while Bash is stuck offers to stop the step's processes.
- teleprompt presents a deck: the next command at the prompt
  (`[talk:~/dir (3/42)]$`), Enter to run it, Up/Down, Ctrl-P/Ctrl-N,
  PgUp/PgDn, duplicate, delete and undo, Ctrl-C to restore, Ctrl-X Enter
  for a line break, file name completion, F1 for the keys; edits kept;
  comments shown in blue; `(end)` after the last command; Ctrl-S saves
  (atomically, asking if the file changed on disk); Ctrl-D quits, asking;
  the exit hooks run; a session ended by a command can be restarted.
- A closed terminal or a kill (SIGHUP, SIGTERM) and a panic end cleanly:
  unsaved changes, the line being edited included, go to
  `talk.sh.unsaved` beside the script (reported at the next start, never
  loaded), the terminal is restored, the session ended; the exit hooks
  run on a signal. Ctrl-Z at the prompt suspends teleprompt alone.
- Commands are shown with syntax coloring: comments, strings, expansions,
  keywords, command names, operators, and dim line-ending backslashes; in
  the terminal's own 16 colors; bold as run. `--color auto|always|never`;
  `NO_COLOR` and `TERM=dumb` are respected.
- Ctrl-R searches the commands (the match shown as you type, Ctrl-R again
  for the next one back), Ctrl-X g goes to command N, Ctrl-X r reloads
  the script from disk; a read that ends without running its command
  leaves nothing behind on screen.
- A command taller than the terminal can be edited where it shows: the
  cursor never goes into its lines scrolled off the top (a dimmed note
  says so).
- The splash: a text file, ANSI art, an image (PNG, JPEG, GIF, SVG) or a
  command, shown on a cleared screen before the first prompt, then a
  reminder of F1. Images use the best the terminal offers (kitty, iTerm2,
  sixel, Unicode half-blocks), found by asking the terminal once at
  start. `teleprompt --doctor` reports what was found and why.
- `teleprompt --check deck.sh` asks Bash about each command and reports
  problems (syntax errors, unclosed here-documents, a backslash followed
  by spaces) with their lines, exit 1 if any, and notes; the problems are
  counted in one line at start. `teleprompt --rehearse deck.sh` runs the
  whole deck unattended, interrupting a command after `--timeout`
  seconds, and sums up; both work without a terminal, in CI.
- An empty deck, `--start` past the end, and a script that can't be
  written (Ctrl-S then offers a copy) are handled.
- The README, with an animated demo ("Who's hammering our server?")
  made reproducibly by `nix-build -A readme-gif`: teleprompt in one pane,
  the story's hints and the keys pressed in the other.
- Beats (`--beats FILE`, protolens's format): hints that follow the
  session, each giving way once done; in a tmux pane beside teleprompt,
  or above the prompt; Ctrl-] and Ctrl-\\ move between them by hand.
- `teleprompt --tutorial`: a deck and its beats, built in, teaching the
  keys step by step.
- Releases: from a tag, uploaded to crates.io after the nixpkgs recipe
  builds and the maintainer approves (`docs/releasing.md`).
