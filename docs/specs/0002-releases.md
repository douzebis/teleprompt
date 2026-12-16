<!--
SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)

SPDX-License-Identifier: MIT
-->

# 0002 — releases

Status: implemented
Implemented in: 2026-12-16
App: the release process (crates.io, nixpkgs)
Refs: docs/specs/0001-teleprompt.md (S12: the repository, crates.io,
        the staged nixpkgs recipe; S1: the parser the recipe calls);
      oss-prototools specs 0412 (releases publish from CI: tag, approval,
        trusted publishing), 0423 (nothing uploaded before nixpkgs builds;
        the unstable pin), 0486 (approvals expire) and its
        `docs/releasing.md`, whose process this one reproduces

## Background

teleprompt is released as prototools is, which the maintainer wants kept:
a tag builds everything, CI uploads after the maintainer's approval, with
no stored token, and only once the nixpkgs recipe builds at the tag. Its
`publish.yaml` already has the tag, the approval and trusted publishing;
missing are the `-dev` check, a resumable upload, the nixpkgs checks, and
the written procedure. One crate, no PyPI, no mirror: what prototools
needs for those has no counterpart here.

## Goals

- **G1.** A pushed `vX.Y.Z` tag builds and checks the crate; the
  maintainer approves; CI uploads it to crates.io, with no stored token.
- **G2.** A tag that doesn't match `Cargo.toml`'s version, or names a
  `-dev` version, uploads nothing.
- **G3.** An upload that fails halfway finishes when its job is re-run.
- **G4.** Nothing is uploaded before the nixpkgs recipe builds and passes
  its tests at the tag.
- **G5.** The staged recipe is checked as nixpkgs builds it, on every
  change that can break it, and against nixpkgs' drift, weekly.
- **G6.** A written release procedure.

## Non-goals

- **N1.** Moving or deleting a tag. A tag whose release fails stays
  unpublished; the next patch version replaces it, and its CHANGELOG entry
  says why. (One exception, in G3's spirit: pushing the *same* tag object
  again, to rerun an upload whose approval expired; S9.)
- **N2.** Waiting for the nixpkgs PR's merge before uploading: it waits on
  a reviewer and changes nothing uploaded.
- **N3.** Workarounds in the nixpkgs recipe (`patches`, disabled tests):
  the fix is a release.
- **N4.** Automating the nixpkgs PR.
- **N5.** Binaries on GitHub releases: `cargo install` and nixpkgs are
  the channels (0001 S12).

## Specification

- **S1. `publish.yaml`**, on a pushed `v*` tag, in `douzebis/teleprompt`
  only (a fork's tags start nothing); by hand, a dry run (`crate` only):
  - `crate`: the tag is `v` plus `Cargo.toml`'s `package.version`, which
    has no `-dev` suffix; `cargo package --locked` in the release shell
    (S3), which builds the `.crate` alone as crates.io will receive it;
    the `.crate` is an artifact.
  - `publish` (needs `crate`), in the `crates-io` environment:
    `rust-lang/crates-io-auth-action` exchanges the job's OIDC token for a
    short-lived crates.io token; `scripts/publish-crate`, in the release
    shell, uploads with `--no-verify` (`crate` verified the same tagged
    source and lock file), unless crates.io already has this version, which
    it reports and skips (G3).
  - Third-party actions pinned by commit, as now.
- **S2. CI on `main` packages the crate** (`nix.yaml`, Linux x86-64): the
  same `cargo package --locked` in the release shell, so a packaging
  failure shows at the commit, not at the tag.
- **S3. The release shell:** `nix-shell -A release-shell`, cargo, rustc
  and curl from the main pin, used by CI and locally.
- **S4. What the crate holds:** `Cargo.toml`'s `include` lists it (the
  sources, `Cargo.lock`, README, CHANGELOG, LICENSE and LICENSES), so a
  new file in the repository stays out unless named; the README is the
  crate's page.
- **S5. The staged recipe, built from the local tree**
  (`nix-build -A nixpkgs-staging`): `nixpkgs/pkgs/by-name/te/teleprompt/package.nix`
  called as nixpkgs calls it, with `src` this tree's crate sources and
  `cargoDeps` vendored from `Cargo.lock`, so no hash changes between
  releases; its version the tree's (for `versionCheckHook`). The same
  against the nixos-unstable pin, `nix/unstable.json`
  (`nixpkgs-staging-unstable`), which `scripts/update-unstable-pin`
  moves; the pin is close to what the PR will build against.
- **S6. The version rule** (in `ci`, with nixfmt): at a release the staged
  version equals `Cargo.toml`'s; between releases `Cargo.toml` carries
  `X.Y.Z-dev` and the staged version is at most `X.Y.Z`.
- **S7. The staging workflows**, from the time the binary answers the
  recipe (`--version`, `TELEPROMPT_COMPLETE`, `TELEPROMPT_GEN_MAN`; 0001
  S1), so that they are green from their first run:
  - `nixpkgs-staging.yml`: S5's two builds, on a push to `main` touching
    `nixpkgs/`, `Cargo.toml`, `Cargo.lock` or `nix/unstable.json`, at
    every `v*` tag, and by hand; on Linux x86-64 and macOS (arm64), as
    nixpkgs' own CI builds;
  - `nixpkgs-unstable.yml`: Mondays 06:00 UTC and by hand, S5 against
    that day's nixos-unstable; a failure is nixpkgs' drift, dealt with
    before the pin moves. GitHub mails a failed scheduled run to whoever
    last changed its `cron` line, and disables a schedule after 60 days
    without repository activity.
- **S8. The procedure, `docs/releasing.md`** (replacing
  `nixpkgs/README.md`'s checklist, which points to it):
  1. move the unstable pin, push; `main` green (`Nix`,
     `nixpkgs staging`), and the weekly drift run;
  2. the release commit, `release: vX.Y.Z`: `Cargo.toml` and
     `Cargo.lock`, the staged recipe's `version`, `CHANGELOG.md`'s
     `## X.Y.Z — YYYY-MM-DD` heading under `Unreleased`; pushed, CI green;
  3. the tag, annotated (`teleprompt X.Y.Z`), pushed: the publish
     workflow builds, then waits;
  4. the gate (G4): the recipe's hashes at the tag; the nixpkgs PR
     (`teleprompt: init at X.Y.Z`, then `teleprompt: A.B.C -> X.Y.Z`)
     built and tested locally from current master, the package alone
     (never a whole-nixpkgs evaluation, which this host can't hold);
     pushed; its CI green;
  5. approve the upload, the same day (S9); or, if step 4 failed, reject
     it (N1);
  6. on `main`: the staged recipe with its hashes, then the next cycle,
     `X.Y.(Z+1)-dev` and an `Unreleased` section.
- **S9. Approvals expire:** GitHub cancels a deployment still waiting
  after 30 days, without notice, and a run can't be re-run after that.
  The procedure says to approve the day it waits; to rerun a lost upload,
  delete the tag on GitHub and push the same tag object back, which starts
  the tag's own workflow (prototools 0486 S1a).
- **S10. The one-time setup** (`docs/releasing.md`), done by the
  maintainer: the `crates-io` environment (required reviewer the
  maintainer; deployments from tags `v*` only, as a *tag* rule: a branch
  rule `v*` never matches a tag), created before the first tag, since a
  job naming a missing environment creates it unprotected; the crates.io
  trusted publisher on `teleprompt` (GitHub, `douzebis`, `teleprompt`,
  `publish.yaml`, `crates-io`).

## Alternatives considered

### A crates.io token as a repository secret

One stored token would do, but a leaked one publishes anything until
revoked; trusted publishing ties an upload to this repository, workflow and
environment.

### Upload as soon as the tag is pushed

nixpkgs builds from the GitHub tag: a release that crates.io has and
nixpkgs can't build can't be fixed in place, only by the next version. The
approval waits for the recipe (G4).

### The staging workflows now, red until the parser exists

A red check that is expected teaches ignoring red checks. The targets
exist now; the workflows come with the parser (S7).

## Test plan

1. The version check passes `v0.1.0` at `0.1.0`, fails `v0.1.1` and a
   `0.1.0-dev` version (the step's script, run locally).
2. `scripts/publish-crate` at `0.0.0` (on crates.io) skips, with no token
   and no upload attempted; at a version crates.io lacks, without a
   token, `cargo publish` stops on the missing token.
3. The release shell packages the crate; the `.crate` lists only S4's
   files.
4. `nixpkgs-staging` and `-unstable` build, the recipe's tests and
   version check included (once the parser exists); the version rule
   fails a staged version above the next release.
5. `actionlint` on the workflows, `shellcheck` on the scripts.
6. The first release: the workflow builds, waits, uploads after
   approval; `cargo install teleprompt` installs it.

## Measured outcome

Implemented 2026-12-16, but for test 6 (the first release).

- **S1–S8:** `publish.yaml`, `nix.yaml`'s packaging step,
  `release-shell`, `include`, `nixpkgs-staging` and `-unstable` (pin
  2026-12-16), the version rule in `ci`, the two staging workflows (with
  0001 S1's parser), `docs/releasing.md`.
- **Test plan:**
  1. The version check: `v0.1.0` at 0.1.0 passes; `v0.1.1` and
     `0.1.0-dev` fail, each with its message.
  2. `scripts/publish-crate`, with an empty `CARGO_HOME` and no token:
     at 0.0.0, "already on crates.io: skipped"; at 0.9.9, `cargo publish`
     stops ("no token found").
  3. The release shell packages and builds the crate; it holds
     `src/`, `tests/`, `Cargo.*`, README, CHANGELOG, LICENSE, LICENSES.
  4. `nixpkgs-staging` and `-unstable` build the recipe in full: the
     crate, its tests (the emergency stop's fork tests pass in the
     sandbox), `versionCheckHook`, the three completion scripts and the
     man page; `-unstable` also evaluates with today's nixos-unstable
     passed in, as the weekly run does. The version rule fails a staged 0.1.1 against
     0.1.0-dev, and passes 0.1.0 against 0.1.0.
  5. `actionlint` and `shellcheck` pass.
