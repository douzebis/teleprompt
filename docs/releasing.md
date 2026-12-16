<!--
SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)

SPDX-License-Identifier: MIT
-->

# Releasing teleprompt

A release is a `vX.Y.Z` tag on `main`. The tag starts
`.github/workflows/publish.yaml`, which packages the crate, then waits for
the maintainer's approval before uploading it to crates.io (spec 0002).

**The rule:** nothing is uploaded before the nixpkgs recipe builds and
passes its tests at the tag. A tag that fails that check is never
published; the next patch version replaces it, and its CHANGELOG entry
says this one was tagged and not published, and why. Tags are never moved
(one exception: pushing the same tag object again, below).

## Before the tag

1. **Move the nixos-unstable pin**, and push:

   ```bash
   scripts/update-unstable-pin
   git commit -m "nix: the nixos-unstable pin at <date>" nix/unstable.json
   ```

2. **`main` green:** `Nix`, `nixpkgs staging` (both jobs), and the last
   weekly `nixpkgs unstable drift` run; a red drift run is dealt with
   first.

## The release

3. **The release commit**, `release: vX.Y.Z`:
   - `version` in `Cargo.toml`, and `Cargo.lock` (`cargo update -w`);
   - `version` in `nixpkgs/pkgs/by-name/te/teleprompt/package.nix`; its
     hashes follow the tag;
   - `CHANGELOG.md`: the `## X.Y.Z — YYYY-MM-DD` heading under
     `Unreleased`, which stays, empty.

   Push; wait for CI.

4. **The tag**, annotated, on the release commit:

   ```bash
   git tag -a vX.Y.Z -m "teleprompt X.Y.Z"
   git push origin vX.Y.Z
   ```

   The publish workflow packages the crate (artifact `crate`), then waits
   for approval. Approve or reject it **the same day as the gate below**:
   GitHub cancels a deployment still waiting after 30 days, without
   notice, and the run can't be re-run after that.

## The gate

5. **The hashes at the tag:** in the staged recipe, set `hash` and
   `cargoHash` from a build of it at the tag (`lib.fakeHash` first; the
   build reports each).

6. **The nixpkgs PR**, from a checkout of current nixpkgs `master`: copy
   the staged recipe, build the package alone with its tests and version
   check (`nix-build -A teleprompt`), never a whole-nixpkgs evaluation
   (`nixpkgs-review` included), which this host can't hold. Push; open
   the PR (`teleprompt: init at X.Y.Z`, then `teleprompt: A.B.C ->
   X.Y.Z`); its CI must be green.

7. **Approve**, or not:
   - **green:** approve the `crates-io` deployment; check
     `cargo install teleprompt` installs X.Y.Z;
   - **red:** reject it. The tag stays, unpublished; fix, and release the
     next patch version.

## After

8. **On `main`:** the staged recipe with its hashes
   (`nixpkgs: the staged recipe at vX.Y.Z, with its hashes`), then the
   next cycle (`chore: start the X.Y.(Z+1)-dev cycle`): `X.Y.(Z+1)-dev`
   in `Cargo.toml` and `Cargo.lock`.

## When an upload was lost

A failed upload is re-run from the run's page: the upload skips a version
crates.io already has (`scripts/publish-crate`). If the approval expired
(30 days), the run can't be re-run: delete the tag on GitHub and push the
same tag object back, which starts the tag's own workflow; the tag, its
commit and nixpkgs' hash are unchanged.

```bash
git push origin :refs/tags/vX.Y.Z
git push origin vX.Y.Z
```

## Publishing setup (once)

What `publish.yaml` relies on, outside the repository (spec 0002 S10):

- **The GitHub environment `crates-io`** (repository Settings,
  Environments): required reviewer the maintainer; deployment branches and
  tags restricted to the tag pattern `v*`, as a **tag** rule (a branch
  rule `v*` never matches a tag). It must exist before the first tag: a
  job naming a missing environment creates it, unprotected.
- **crates.io**, `teleprompt`'s Settings, Trusted Publishing: GitHub,
  owner `douzebis`, repository `teleprompt`, workflow `publish.yaml`,
  environment `crates-io`.
