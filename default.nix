# SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
#
# SPDX-License-Identifier: MIT

{
  pkgs ? import (fetchTarball {
    # nixos-unstable @ e7439b6b14ad3cc35d05608ebca9bce01a25f5f8 (2026-10-08),
    # the same pin as yb: close to nixpkgs master, which builds the nixpkgs
    # package.
    url = "https://github.com/NixOS/nixpkgs/archive/e7439b6b14ad3cc35d05608ebca9bce01a25f5f8.tar.gz";
    sha256 = "19y4py973w62z4qb7gzn0chjs67ihxy8rbjb7g71iyk8yz7z5k8z";
  }) { },
}:

let
  crane = pkgs.callPackage (pkgs.fetchgit {
    url = "https://github.com/ipetkov/crane.git";
    rev = "80ceeec0dc94ef967c371dcdc56adb280328f591";
    sha256 = "sha256-e1idZdpnnHWuosI3KsBgAgrhMR05T2oqskXCmNzGPq0=";
  }) { inherit pkgs; };

  # What Cargo reads, and the README (the crate's readme, a doctest later).
  src = pkgs.lib.cleanSourceWith {
    src = pkgs.lib.cleanSource ./.;
    filter = path: type: crane.filterCargoSources path type || pkgs.lib.hasSuffix "/README.md" path;
  };

  version = (pkgs.lib.importTOML ./Cargo.toml).package.version;

  common = {
    inherit src version;
    pname = "teleprompt";
    strictDeps = true;
  };

  # Rebuilt only when Cargo.lock or a dependency changes.
  deps = crane.buildDepsOnly (common // { pname = "teleprompt-deps"; });

  package = crane.buildPackage (
    common
    // {
      cargoArtifacts = deps;
      doCheck = false;
      meta = {
        description = "Scripted demo shell for live terminal demos";
        mainProgram = "teleprompt";
        license = pkgs.lib.licenses.mit;
      };
    }
  );

  rustFmt = crane.cargoFmt common;

  rustClippy = crane.cargoClippy (
    common
    // {
      cargoArtifacts = deps;
      cargoClippyExtraArgs = "--all-targets -- --deny warnings";
    }
  );

  rustTests = crane.cargoTest (common // { cargoArtifacts = deps; });

  # Every file has its license and copyright (REUSE).
  reuseLint = pkgs.runCommand "teleprompt-reuse-lint" { nativeBuildInputs = [ pkgs.reuse ]; } ''
    cp -r ${pkgs.lib.cleanSource ./.} src
    chmod -R u+w src
    cd src
    reuse lint
    touch $out
  '';

  # Every .nix file is formatted as nixpkgs formats them.
  nixFmt = pkgs.runCommand "teleprompt-nix-fmt" { nativeBuildInputs = [ pkgs.nixfmt ]; } ''
    find ${pkgs.lib.cleanSource ./.} -name '*.nix' -print0 | xargs -0 nixfmt --check
    touch $out
  '';

  devShell = pkgs.mkShell {
    name = "teleprompt-dev";
    nativeBuildInputs = [
      pkgs.cargo
      pkgs.rustc
      pkgs.rustfmt
      pkgs.clippy
      pkgs.rust-analyzer
      pkgs.reuse
      pkgs.nixfmt
      pkgs.bashInteractive
    ];
    # Lets hooks tell this repository's shell from another's.
    NIXSHELL_REPO = toString ./.;
  };
in
{
  inherit package;
  teleprompt = package;
  rust-fmt = rustFmt;
  rust-clippy = rustClippy;
  rust-tests = rustTests;
  reuse-lint = reuseLint;
  nix-fmt = nixFmt;
  dev-shell = devShell;

  # Everything CI checks, in one build.
  ci = pkgs.linkFarmFromDrvs "teleprompt-ci" [
    package
    rustFmt
    rustClippy
    rustTests
    reuseLint
    nixFmt
  ];
}
