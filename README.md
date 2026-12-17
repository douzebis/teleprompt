<!--
SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)

SPDX-License-Identifier: MIT
-->

# teleprompt

**A teleprompter for live terminal demos: your commands, typed in
advance, run for real.**

![teleprompt presenting "Who's hammering our server?": each command
already typed, run with Enter, one edited live, one typed off-script; on
the right, what each step shows and the keys pressed](https://raw.githubusercontent.com/douzebis/teleprompt/main/demo/readme.gif)

Write your demo as a script, one shell command per line. teleprompt shows
each command at a real prompt, already typed. Press Enter: it runs, for
real, in one Bash session that keeps your `cd`, variables and functions.
The next command appears. Step back and forth, fix a command in front of
the audience, answer a question with a command you type on the spot,
save the edited script.

No typos on stage, no forgotten step, and nothing faked: every command
runs.

## Install

    cargo install teleprompt

With Nix, once it is in nixpkgs: `nix-shell -p teleprompt`.

teleprompt runs your demo in Bash 5.1 or later. macOS ships Bash 3.2:
install a newer one (`brew install bash`, or Nix), and set
`TELEPROMPT_BASH` if it isn't first on your `PATH`.

## Your first deck in 30 seconds

`hello.sh`, one command per line:

    # Hello, audience
    cd /tmp
    ls -la
    echo "my greeting is $GREETING"

`hello.init`, sourced into the session before the first command:

    GREETING=hi

Then:

    teleprompt hello.sh

The comment line shows too: Enter moves past it without running
anything, a natural place to pause and talk.

To learn the keys hands-on: `teleprompt --tutorial`. Its hints follow
what you do, in a pane beside it (with tmux installed; otherwise above
the prompt).

## The keys

| key | action |
|---|---|
| Enter | run the command as edited |
| Up, Down | in a multi-line command, move between its lines; then the previous, next command |
| Ctrl-P, Ctrl-N | the previous, next command |
| PgUp, PgDn | 10 commands back, forward |
| Ctrl-R | search the commands (Ctrl-R again: the next match back) |
| Ctrl-X g | go to command N |
| F1, Ctrl-X h | the keys |
| F2, Ctrl-X d | duplicate the command |
| F3, Ctrl-X k | delete the command |
| Ctrl-X u | undo the last delete or duplicate |
| Ctrl-X Enter | a line break (the command becomes multi-line) |
| Ctrl-C | restore the command to its saved text |
| Ctrl-D | quit (asking first) |
| Ctrl-S | save the script |
| Ctrl-X r | reload the script from disk |
| Tab | complete a file name |
| Ctrl-Z | suspend teleprompt; `fg` resumes it |

Every other key edits the line as in Bash (Ctrl-A, Ctrl-E, Ctrl-W,
Ctrl-K, Ctrl-U, ...). Edits are kept when you move between commands.
After the last command, the prompt says `(end)` and takes any command
you type.

While a command runs, every key goes to it: Ctrl-C interrupts it,
Ctrl-Z stops it (`fg` brings it back), full-screen programs work as in
any terminal.

## Why not a recording, or a typing simulator?

A recording (asciinema) can't answer a question. A typing simulator
(doitlive, demo-magic) fakes the typing, and often its shell is not
quite yours. teleprompt only saves you the typing: the commands run in a
real Bash, and you can change them live.

## Decks

**The format** is a Bash script, so your editor highlights it and
`bash -n` checks it:

- one command per line; a line ending in `\` continues on the next, as
  in Bash;
- a command over several lines (a loop, a here-document, a long comment)
  goes between `#{` and `#}`, each alone on its line; both are comments,
  so the file stays valid Bash. A block containing a `#}` line uses a
  longer fence, `#{{` to `#}}`:

      #{
      cat > config.yaml <<'EOF'
      name: demo
      EOF
      #}

- blank and comment lines are commands that run nothing: pauses.

**Siblings**, found by the script's name (`talk.sh` → `talk`):

- `talk.init`: Bash sourced into the session first, for variables,
  functions and set-up the audience needn't see;
- `talk.splash` (text), `.ans` (ANSI art) or `.png`, `.jpg`, `.gif`,
  `.svg` (an image): shown on a cleared screen before the first command.
  Or `--splash-cmd 'figlet -c "My talk"'` to draw the title with any
  tool.

**Beats:** `--beats talk.beats` shows hints that follow the session, one
at a time: each step says what to do, and gives way to the next once it
is done (a command run, edited, reached; `(end)`; a save). Inside tmux
they get a pane beside teleprompt; elsewhere they print above the
prompt; Ctrl-] and Ctrl-\ move between them by hand. The format is
protolens's:

    title: My talk
    steps:
      - text: Run the first command.
        advance_when:
          - ran: 1
      - text: Now edit the pipeline, and run it again.
        advance_when:
          - edited: 3
          - command: 4

**Cleaning up:** `teleprompt_at_exit 'kill $server_pid'` in the init
file or a command registers a command that runs when you quit, so a
server the demo started doesn't outlive it.

**Helpers in the init file** are plain Bash. A section banner:

    banner() { clear; figlet -c "$*"; }

then `banner Part 2` in the deck.

**Checking a deck:** `teleprompt --check talk.sh` asks Bash about every
command and reports syntax errors and forgotten blocks, with their line;
exit 1 if there are any. `teleprompt --rehearse talk.sh` runs the whole
deck unattended and reports what failed or hung (`--timeout`, 60 seconds
by default). Neither needs a terminal: run them in CI to keep a talk
working as the tools it shows evolve.

**Terminals:** teleprompt asks the terminal what it can do and shows
images with the best it offers: kitty's graphics, iTerm2's, sixel, or
colored Unicode half-blocks. `teleprompt --doctor` says what it found,
and why. `--graphics` and `TELEPROMPT_GRAPHICS` choose for it;
`--color never` and `NO_COLOR` turn colors off. An SVG splash renders
text with the fonts installed on the machine: convert its text to paths,
or use a PNG, for a talk given elsewhere.

**Mishaps:** if the terminal closes or teleprompt is killed, your
unsaved edits go to `talk.sh.unsaved`, next to the script.

## License

MIT. Copyright (c) 2026 Frederic Ruget.

Contributions are welcome: see `docs/specs/` for how the program is
specified, and `nix-build -A ci` for what CI checks.
