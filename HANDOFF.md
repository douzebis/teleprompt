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
| `instructions.md` | the standing rules: specs, commits, lints, REUSE, builds |
| `src/main.rs` | a stub that says it isn't implemented and exits 2 |
| `src/lib.rs`, `src/emergency.rs` | the emergency stop's process handling (S5, D10): trigger, foreground group, the step's process groups, the stop |
| `tests/emergency.rs` | its tests, on real sessions and process groups |
| `Cargo.toml`, `Cargo.lock` | the crate, `0.1.0-dev`, `libc` its one dependency, `rust-version = "1.85"` |
| `default.nix`, `shell.nix` | crane build; `nix-build -A ci` runs fmt, clippy, tests, REUSE, nixfmt, the package; the dev shell adds `bash-5.1` (5.1.16, from NixOS 22.05), python3 with `pyte`, `ruff` |
| `.github/workflows/nix.yaml` | CI: `nix-build -A ci` on Linux x86-64, Linux arm64, macOS; the declared Rust version with plain cargo |
| `.github/workflows/publish.yaml` | release on a `v*` tag: verify, then publish to crates.io by trusted publishing, after approval in the `crates-io` environment |
| `nixpkgs/pkgs/by-name/te/teleprompt/package.nix` | the staged recipe, hashes `lib.fakeHash` until the first tag |
| `nixpkgs/README.md` | the recipe's conventions, and the release steps |
| `README.md` | an outline, aimed at adoption; the GIF's place marked |
| `CHANGELOG.md`, `LICENSE`, `LICENSES/`, `REUSE.toml` | in place; `reuse lint` passes |

On `main`, committed at the maintainer's word; not pushed (no GitHub
repository yet).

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
3. **Before the session is built on S4's design:** Ctrl-Z then `fg`
   hung once in 1,000 runs on Bash 5.3, cause unknown. Investigate it to
   the execution path (a hang caught in the act, strace timelines,
   Bash's source), in the main session, with the maintainer following.
   The research's harness and traces: see "The Bash Ctrl-C race" below.
4. **The GitHub repository** `douzebis/teleprompt`: the maintainer
   creates it. Then, on crates.io, trusted publishing for that
   repository, workflow `publish.yaml`, environment `crates-io`; and on
   GitHub, the `crates-io` environment with required approval, `v*` tags
   only. The token used for the booking should be revoked (the
   maintainer was told).
5. **The implementation,** spec 0001 S1–S11, test by test (S12): the
   end-to-end tests through a pseudo-terminal are what proves the
   display and the session behave.
6. **The README and the demo** (S13): `demo/readme.tape` for VHS,
   `nix-build -A readme-gif`, a still screenshot from kitty for the
   image splash, a sample deck in `demo/`.
7. **Release 0.1.0:** the steps in `nixpkgs/README.md`; then the nixpkgs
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

The research files are kept outside the repository, in
`/home/experiment/code/teleprompt-research/` (280 MB, not versioned):

| path | what |
|---|---|
| `bash-sigint-fork-race-note.md`, `.diff` | the note for Fable, and its patch |
| `session-research/` | the session harness (`harness.py`, `rc_c.bash`, `tests.py`), the hang tools (`verify_hang.py`, `hangstats.py`, `capture_owner.py`, `fgcase.py`), `traces/`, Bash 5.3's source, the logs |
| `editor-research/` | the `rustyline` test program and its screen checks (D2) |
| `bash-devel/`, `bash-patched/` | Bash's `devel` branch (2fa8a80), built, without and with the patch |

The note itself names the copies in the previous session's scratchpad,
which may be gone; the files are the same here.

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
