<!--
SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)

SPDX-License-Identifier: MIT
-->

# teleprompt

**A teleprompter for live terminal demos: your commands, typed in
advance, run for real.**

> Work in progress: the program is being written
> (`docs/specs/0001-teleprompt.md`). This README is its outline; the
> animated demo comes with the first release.

<!-- The animated demo goes here: demo/readme.gif, made from
     demo/readme.tape by `nix-build -A readme-gif` (spec 0001 S13). -->

Write your demo as a script, one shell command per line. teleprompt shows
each command at a real prompt, already typed. Press Enter: it runs, for
real, in one Bash session that keeps your `cd`, variables and functions.
The next command appears. Step back and forth, fix a command in front of
the audience, answer a question with a new one, save the edited script.

No typos on stage, no forgotten step, and nothing faked: every command
runs.

## Install

    cargo install teleprompt

(nixpkgs: coming with the first release.)

## Your first deck

`hello.sh`:

    # Hello, audience
    cd /tmp
    ls -la
    echo "my variable is $GREETING"

`hello.init`, sourced into the session first:

    GREETING=hi

Then:

    teleprompt hello.sh

## Keys

| key | action |
|---|---|
| Enter | run the command |
| Up / Down | previous / next command |
| PgUp / PgDn | 10 commands back / forward |
| F1 | the keys |
| F2 / F3 | duplicate / delete the command |
| Ctrl-S | save the script |
| Ctrl-D | quit |

## Why not a recording, or a typing simulator?

A recording can't answer a question. A typing simulator fakes the
typing and often the output. teleprompt only saves you the typing: the
commands run in a real shell, and you can change them live.

## License

MIT. Copyright (c) 2026 Frederic Ruget.
