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
- Releases: from a tag, uploaded to crates.io after the nixpkgs recipe
  builds and the maintainer approves (`docs/releasing.md`).
