<!--
SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)

SPDX-License-Identifier: MIT
-->

# Working on teleprompt

Read `HANDOFF.md` first (the mission and what is open), then this (the
standing rules), then `docs/specs/0001-teleprompt.md` (what to build).

## What this is

teleprompt is a scripted demo shell: the presenter writes a demo as a
script of shell commands; teleprompt shows them one at a time at a real
prompt, already typed; Enter runs each one for real in one persistent
Bash session. It started as a Bash prototype inside another project
(prototools) and is being rewritten here as a standalone Rust program,
published on crates.io and nixpkgs.

People ask about it at every demo: the README and its animated demo
matter as much as the code (spec 0001 S13).

## The prototype: read it, copy nothing

- `../oss-prototools/bin/teleprompt`: the Bash prototype and its Python
  readline coprocess. Read it to learn the behavior; spec 0001 S1–S7
  already lists it.
- Its specs: `../oss-prototools/docs/specs/0344-*`, `0345-*`, `0395-*`,
  `0399-*`.
- Decks to test against: `../oss-prototools/grehack2026/grehack2026.sh`
  (with `.init`, `.splash`), `../oss-prototools/grpconf2026/`.

**Copy no code, text or header from the prototype.** Its headers name
other copyright holders; this repository is © Frederic Ruget alone, MIT.
Write everything anew. Don't modify anything under `../oss-prototools`:
it belongs to another session.

## Rules

- **Specs** live in `docs/specs/NNNN-title.md`, from
  `docs/specs/0000-template.md`. Before implementing one, read it fully
  and flag what is ambiguous. Implement only Goals and Specification,
  never Non-goals. After: `Status: implemented`, `Implemented in:
  YYYY-MM-DD`, the spec's path in the commit message. The decisions of
  spec 0001 (D1–D9) need the maintainer's approval before code that
  depends on them.
- **Commits:** only when the maintainer asks. No `Co-Authored-By`
  trailer. No line starting with `#` in a message (git drops it).
- **American English** everywhere.
- **Lints** (rustfmt, clippy, nixfmt, REUSE): group errors by cause,
  present the first group with why and a fix, and wait for approval.
  `cargo fmt` needs none. Never silence a lint with a pragma or an
  `allow`: fix the cause.
- **Builds:** tee their output to a file under `/tmp`, so that the
  maintainer can follow it.
- **A question, "Thoughts?" or "DCAY"** (don't code anything yet) asks
  for an answer, not code.

## Licensing (REUSE)

Every file carries its license: an SPDX header, or a `.license` sidecar
for files that can't hold one. Never write a header by hand:

    reuse annotate \
      --copyright "Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)" \
      --license MIT --merge-copyrights --fallback-dot-license FILE

`reuse lint` must pass before a commit; CI runs it.

## Building and checking

    nix-shell                 # the development shell (cargo, clippy, reuse, nixfmt)
    nix-build -A ci           # everything CI checks: fmt, clippy, tests, REUSE, nixfmt, the package
    nix-build -A teleprompt   # the package

`.github/workflows/nix.yaml` runs `nix-build -A ci` on Linux (x86-64,
arm64) and macOS, and the declared `rust-version` with plain cargo.

## Releasing

`nixpkgs/README.md` has the steps: the version in `Cargo.toml` and the
staged nixpkgs recipe, the CHANGELOG, a `v` tag, the publish workflow
(crates.io trusted publishing, approved by the maintainer), then the
nixpkgs PR. The staged recipe follows the template and review
conventions of the prototools packages already in nixpkgs.

The crates.io name `teleprompt` is reserved by a `0.0.0` placeholder,
published by douzebis on 2026-12-15 (spec 0001 D4). Trusted publishing must be configured on crates.io
(owner: douzebis; repository `douzebis/teleprompt`; workflow
`publish.yaml`; environment `crates-io`) once the GitHub repository
exists, before the first release.

## Where things stand (2026-12-15)

- The repository: layout, license, Nix build, CI, the staged nixpkgs
  recipe, a stub binary that says it isn't implemented.
- `docs/specs/0001-teleprompt.md`: drafted; decisions D1–D9 approved by the
  maintainer.
- The GitHub repository `douzebis/teleprompt` doesn't exist yet: the
  maintainer creates it.
- Next: the early tests (S4 session contract, D2 editor), then the
  implementation, then the README and its demo (S13).
