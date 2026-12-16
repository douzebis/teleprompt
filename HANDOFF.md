<!--
SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)

SPDX-License-Identifier: MIT
-->

# Handoff: polishing and publishing teleprompt

For the agent taking teleprompt from a specification to a published,
adopted tool. Written 2026-12-15 by the session that set the repository
up. Read this, then `instructions.md` (the standing rules), then
`docs/specs/0001-teleprompt.md` (what to build).

## The mission

Turn teleprompt into a small, polished, standalone program that people
want to install:

- **generic:** nothing of the project it came from (prototools);
- **published:** crates.io and nixpkgs;
- **CI** on GitHub, as the maintainer's other projects have it;
- **adopted:** a README that sells it in one screen, an animated demo,
  a sample deck to copy.

**Why it matters:** at every talk where the maintainer used the
prototype, the audience asked about teleprompt itself, often more than
about the tools it demonstrated. The interest is there; friction is
what stands between it and adoption. Without the "marketing material"
(README, GIF, a deck to copy), most people won't try it. Treat S13 of
the spec as a deliverable on a par with the code.

## What the maintainer decided

- **Generic:** no tie to prototools, in code, names or docs.
- **Bash only** to start (spec N2). Other shells later, if asked.
- **The splash must be generic:** files of several kinds, and a command
  for anything else (spec S8). The prototype's SVG title banner is a
  deck helper, not a feature.
- **Terminals:** best with capable ones, kitty first; graceful on
  everything else, down to `TERM=dumb` (spec S9).
- **Copyright and license:** MIT, "Copyright (c) 2026 Frederic Ruget"
  alone, the same as the maintainer's yb project. Headers written with
  `reuse annotate` only.
- **crates.io:** the name is booked: `teleprompt 0.0.0` published by
  douzebis on 2026-12-15, its description saying it is reserved. Real
  releases come from CI through trusted publishing.
- **nixpkgs:** the staged recipe follows the template and reviewers'
  conventions of the prototools packages already accepted in nixpkgs
  (`nixpkgs/README.md` lists them). Keep to it: it is what reviewers
  have already accepted.

## What exists

| path | state |
|---|---|
| `docs/specs/0001-teleprompt.md` | the specification, **draft**, decisions D1–D10 approved; the session's driver (S4) and the editor (D2) settled by experiment |
| `docs/specs/0002-releases.md`, `docs/releasing.md` | the release process, as prototools': tag, the nixpkgs gate, approval, trusted publishing; **implemented** but for the first release |
| `instructions.md` | the standing rules: specs, commits, lints, REUSE, builds |
| `src/rescue.rs` | ending without the presenter (S7): SIGHUP/SIGTERM on a thread of their own, the `.unsaved` file, the panic hook |
| `src/editor.rs`, `src/app.rs`, `src/save.rs` | the prompt and its keys (S3, S6, D2: rustyline pinned, the one-entry history swap), presenting a deck, saving, quitting (S7) |
| `src/relay.rs` | running a command (S5): raw terminal, byte relay, mirroring, SIGWINCH, the handover with typeahead, mode resets, partial line, outcome line, the emergency stop's trigger and question |
| `src/session.rs` | the Bash session (S4): pseudo-terminal, step and report pipes, RC, handshake, the contract; `probe` for `--version` |
| `src/script.rs`, `src/lexer.rs` | the script (S2): commands, blocks, continuation as Bash reads it, load errors, saving with the shortest safe fence, siblings |
| `src/main.rs`, `src/cli.rs` | the command line (S1): options, `--help`, `--version`, completion (`TELEPROMPT_COMPLETE`), the man page (`TELEPROMPT_GEN_MAN`); presenting a script answers "not implemented", exit 1 |
| `src/lib.rs`, `src/emergency.rs` | the emergency stop's process handling (S5, D10): trigger, foreground group, the step's process groups, the stop |
| `tests/emergency.rs` | its tests, on real sessions and process groups |
| `Cargo.toml`, `Cargo.lock` | the crate, `0.1.0-dev`: `clap`, `clap_complete` (pinned exactly), `clap_mangen`, `libc`; `rust-version = "1.85"`; `include` names what the crate holds |
| `default.nix`, `shell.nix` | crane build; `nix-build -A ci` runs fmt, clippy, the tests against Bash 5.1, 5.2 and 5.3, REUSE, nixfmt, the staged version rule, the package; `release-shell`; `nixpkgs-staging` and `-unstable` (pin `nix/unstable.json`); the dev shell adds `bash-5.1` (5.1.16, NixOS 22.05), `bash-5.2` (5.2.15, nixpkgs-23.11-darwin: prebuilt for macOS too), `bash-5.3` (the main pin's), python3 with `pyte`, `ruff` |
| `.github/workflows/nix.yaml` | CI: `nix-build -A ci` on Linux x86-64, Linux arm64, macOS; the crate packaged; the declared Rust version with plain cargo |
| `.github/workflows/nixpkgs-staging.yml`, `nixpkgs-unstable.yml` | the staged recipe built from the tree (pin and unstable pin), on changes and tags; weekly against today's nixos-unstable |
| `.github/workflows/publish.yaml` | release on a `v*` tag: check the version, package, then publish to crates.io by trusted publishing after approval in the `crates-io` environment; resumable (`scripts/publish-crate`) |
| `nixpkgs/pkgs/by-name/te/teleprompt/package.nix` | the staged recipe, hashes `lib.fakeHash` until the first tag |
| `nixpkgs/README.md` | the recipe's conventions; points to `docs/releasing.md` |
| `attic/` | the research behind spec 0001, kept for memory (its README) |
| `README.md` | an outline, aimed at adoption; the GIF's place marked |
| `CHANGELOG.md`, `LICENSE`, `LICENSES/`, `REUSE.toml` | in place; `reuse lint` passes |

On `main`, committed at the maintainer's word, pushed to
`github.com/douzebis/teleprompt` (public, created 2026-12-16).

## Open items, in order

1. ~~A lint finding~~: done 2026-12-15 (`nixfmt default.nix`, approved);
   `nix-build -A ci` passes.
2. **The maintainer's decisions on spec 0001** (D1–D9). Where they stand:
   - **D1, approved 2026-12-15:** Bash in a pseudo-terminal behind a
     transparent relay. How Bash is driven is settled (S4): an
     interactive Bash reading its steps from a pipe, each step one
     escaped line, reports from `PROMPT_COMMAND`. Known gaps, accepted:
     `$_` isn't carried between steps; `set -e` ends the session.
   - **D2, approved 2026-12-15:** `rustyline` 19.0.0, pinned exactly,
     checked through a pseudo-terminal (no residue in 1,040 screen
     comparisons); commands swapped in through a one-entry history.
   - **D10, approved 2026-12-15:** the emergency stop (S5).
   - **D3, approved 2026-12-15:** our own kitty, iTerm2 and half-block
     output, `icy_sixel` for sixel, `resvg` behind a default feature,
     the `image` crate limited to PNG, JPEG and GIF.
   - **D4:** done (the name reserved). **D8, approved 2026-12-15:** Bash
     5.1 or later; Rust raised as the dependencies need.
   - **D5, D6, D7, D9, approved 2026-12-15:** the name kept; `#{` / `#}`
     fenced blocks; safe defaults on stage; Ctrl-X chords. The
     maintainer's direction behind them: user-friendly defaults, robust
     over clever, the format extended but close to native Bash.
   - **All decisions are made.**
3. ~~Ctrl-Z then `fg`~~: done 2026-12-16, a Bash bug, explained and
   worked around (S4 item 7; `attic/fg-hang/RUNLOG.md`).
4. **The GitHub repository:** created 2026-12-16; trusted publishing set
   on crates.io by the maintainer. **The `crates-io` environment was not
   found by GitHub's API (2026-12-16)**: it must exist, with required
   approval and a `v*` tag rule, before the first tag
   (`docs/releasing.md`, setup).
5. **The implementation,** spec 0001 S1–S11, test by test (S12): the
   end-to-end tests through a pseudo-terminal are what proves the
   display and the session behave. Done: S1's parser; S2's loading and
   saving (`src/script.rs`; its continuation rule in `src/lexer.rs`,
   tested against Bash 5.1 and 5.3 in `tests/continuation.rs`); S4's
   session (`src/session.rs`, the contract in `tests/session.rs`, on 5.1
   and 5.3; keys held until a step began, SIGINT ignored between steps,
   found by those tests); S5's relay (`src/relay.rs`, `tests/relay.rs`:
   a pseudo-terminal pair plays the presenter's terminal); the editor
   and the program (`src/editor.rs`, `src/app.rs`, `src/save.rs`;
   `tests/app.rs`: the binary in a pseudo-terminal, its screen read back
   by `vt100`). teleprompt presents a deck end to end. Not yet: Ctrl-R,
   Ctrl-X g, Ctrl-X r (S3); the off-screen lines of a tall command (S6);
   syntax coloring (D11, agreed 2026-12-16: the lexer's spans, the 16
   ANSI colors, bold as run, line-ending backslashes dim, `--color`,
   NO_COLOR); the splash (S8); terminals and `--doctor` (S9); `--check` and
   `--rehearse` (S10); S11's edge cases; the README and the demo
   (S13). Left for them: S2's comment coloring (S6), its `\ `
   warning (S10); S4's init file and exit hooks run at quit (S7),
   `--doctor` (S9).
6. **The README and the demo** (S13): `demo/readme.tape` for VHS,
   `nix-build -A readme-gif`, a still screenshot from kitty for the
   image splash, a sample deck in `demo/`.
7. **Release 0.1.0:** the steps in `docs/releasing.md`; the nixpkgs
   PR (`teleprompt: init at 0.1.0`) with a PR description and a briefing
   for review, as the prototools PRs had (`../oss-prototools/nixpkgs/pr-*.md`
   are the models).

## The Bash Ctrl-C race, and the research files

The session research (2026-12-15) found a Bash bug: a Ctrl-C typed in
the microseconds after Bash forks a command is lost, and since Bash 5.3
Bash can be left owning the terminal, stuck until the command ends
(spec S4 item 7; the emergency stop, S5 and D10, is teleprompt's answer).
A note with the analysis and a tested partial fix was forwarded by the
maintainer to Fable, to confirm and file upstream (bug-bash). It is not
teleprompt's to file.

The research worth keeping is versioned in `attic/` (its README lists
what each part is): the note for Fable and its patch, the session and
editor research, and `fg-hang/` (the Ctrl-Z then fg bug, its RUNLOG,
captures and teleprompt's workaround). The working copy, with Bash's
sources and builds besides (devel 2fa8a80, without and with the patch;
280 MB, not versioned), is `/home/experiment/code/teleprompt-research/`;
the scripts' paths point there.

## The prototype

- `../oss-prototools/bin/teleprompt`: about 1,000 lines of Bash plus an
  embedded Python coprocess that loads libreadline through ctypes.
- Its specs: `../oss-prototools/docs/specs/0344-*`, `0345-*`, `0395-*`,
  `0399-*`.
- Decks using it: `../oss-prototools/grehack2026/grehack2026.sh` (with
  `.init` and `.splash`), `../oss-prototools/grpconf2026/`.

**Read it, copy nothing:** its headers name other copyright holders, and
this repository is the maintainer's alone. Don't modify anything under
`../oss-prototools`; another session works there.

What it taught, worth keeping in mind:
- **Commands run with `eval` in the prototype's own Bash process,** which
  is why `cd`, variables and functions persist. That is the property to
  preserve; D1 is how.
- **Most of its bugs were display bugs:** erasing and redrawing a
  multi-line or wrapped command at the right height after navigation.
  A proper line editor should own this; test it at several widths.
- **Suspend and resume** (Ctrl-Z, `fg`) took a whole spec (0345) to get
  right. Test it early.
- **Exit hooks** (`teleprompt_at_exit`) exist because decks start
  servers and captures that must stop when the demo does.
- **The "partial line" fix:** after a command whose output doesn't end
  with a newline, the prompt must start on a fresh line.

## Working with the maintainer

- Ask before anything irreversible or outward-facing: publishing,
  pushing, creating repositories, opening PRs.
- A question means an answer, not code. "DCAY" means don't code anything
  yet.
- Lints: one group at a time, with the why and the fix, then wait.
  `cargo fmt` needs no approval.
- Builds: tee to a file under `/tmp`, so that the maintainer can follow.
- Commits only when asked, with no `Co-Authored-By` trailer and no line
  starting with `#`.
- Keep the maintainer's own words in mind: "without such marketing
  material, there is too much friction for most people."
