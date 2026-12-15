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
| `docs/specs/0001-teleprompt.md` | the specification, **draft**, decisions D1–D9 approved; two technical points settled by tests first (S4, D2) |
| `instructions.md` | the standing rules: specs, commits, lints, REUSE, builds |
| `src/main.rs` | a stub that says it isn't implemented and exits 2 |
| `Cargo.toml`, `Cargo.lock` | the crate, `0.1.0-dev`, no dependency yet, `rust-version = "1.85"` |
| `default.nix`, `shell.nix` | crane build; `nix-build -A ci` runs fmt, clippy, tests, REUSE, nixfmt, the package |
| `.github/workflows/nix.yaml` | CI: `nix-build -A ci` on Linux x86-64, Linux arm64, macOS; the declared Rust version with plain cargo |
| `.github/workflows/publish.yaml` | release on a `v*` tag: verify, then publish to crates.io by trusted publishing, after approval in the `crates-io` environment |
| `nixpkgs/pkgs/by-name/te/teleprompt/package.nix` | the staged recipe, hashes `lib.fakeHash` until the first tag |
| `nixpkgs/README.md` | the recipe's conventions, and the release steps |
| `README.md` | an outline, aimed at adoption; the GIF's place marked |
| `CHANGELOG.md`, `LICENSE`, `LICENSES/`, `REUSE.toml` | in place; `reuse lint` passes |

**Nothing is committed yet.** The repository is initialized on `main`
with every file untracked: the first commit is the maintainer's call.

## Open items, in order

1. ~~A lint finding~~: done 2026-12-15 (`nixfmt default.nix`, approved);
   `nix-build -A ci` passes.
2. **The maintainer's decisions on spec 0001** (D1–D9). Where they stand:
   - **D1, approved 2026-12-15:** Bash in a pseudo-terminal behind a
     transparent relay. One point stays open: how Bash is driven so
     that it meets the session contract (S4, items 1–8); an early
     automated test settles it, and a gap goes to the maintainer.
   - **D2, approved 2026-12-15:** `rustyline`, on the condition of a
     redraw test at narrow widths first (the spec says what it shows);
     `reedline` if it fails.
   - **D3, approved 2026-12-15:** our own kitty, iTerm2 and half-block
     output, `icy_sixel` for sixel, `resvg` behind a default feature,
     the `image` crate limited to PNG, JPEG and GIF.
   - **D4:** done (the name reserved). **D8, approved 2026-12-15:** Bash
     5.1 or later; Rust raised as the dependencies need.
   - **D5, D6, D7, D9, approved 2026-12-15:** the name kept; `#{` / `#}`
     fenced blocks; safe defaults on stage; Ctrl-X chords. The
     maintainer's direction behind them: user-friendly defaults, robust
     over clever, the format extended but close to native Bash.
   - **All decisions are made.** What stays open is technical, settled
     by tests at the start of the implementation: how Bash is driven
     (S4's session contract) and `rustyline`'s redraw and chords (D2).
3. **The first commit,** at the maintainer's word.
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
