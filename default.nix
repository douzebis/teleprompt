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

  # The repository's files as git sees them, committed or not: .gitignore
  # applied (the sandbox has no .git for the tools to read it from), so
  # that build outputs such as target/ are not checked as sources.
  repoFiles = pkgs.nix-gitignore.gitignoreSource [ ] ./.;

  # Every file has its license and copyright (REUSE).
  reuseLint = pkgs.runCommand "teleprompt-reuse-lint" { nativeBuildInputs = [ pkgs.reuse ]; } ''
    cp -r ${repoFiles} src
    chmod -R u+w src
    cd src
    reuse lint
    touch $out
  '';

  # Every .nix file is formatted as nixpkgs formats them.
  nixFmt = pkgs.runCommand "teleprompt-nix-fmt" { nativeBuildInputs = [ pkgs.nixfmt ]; } ''
    find ${repoFiles} -name '*.nix' -print0 | xargs -0 nixfmt --check
    touch $out
  '';

  # The oldest Bash teleprompt supports (spec 0001 D8), for testing the
  # session against it (S12). nixpkgs has only the current Bash; this one
  # is installed as bash-5.1, beside it.
  bash51 = pkgs.stdenv.mkDerivation {
    pname = "bash";
    version = "5.1";
    src = pkgs.fetchurl {
      url = "mirror://gnu/bash/bash-5.1.tar.gz";
      sha256 = "1alv68wplnfdm6mh39hm57060xgssb9vqca4yr1cyva0c342n0fc";
    };
    # Written before C23, which current compilers default to.
    env.NIX_CFLAGS_COMPILE = "-std=gnu17";
    # ncurses, as nixpkgs' Bash: the bundled termcap no longer compiles.
    buildInputs = [ pkgs.ncurses ];
    configureFlags = [
      "--without-bash-malloc"
      "--with-curses"
    ];
    postInstall = ''
      mv $out/bin/bash $out/bin/bash-5.1
      rm -f $out/bin/bashbug
    '';
    meta.mainProgram = "bash-5.1";
  };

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
      bash51
      # Reads a terminal's screen back, for display tests and experiments.
      (pkgs.python3.withPackages (ps: [ ps.pyte ]))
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
  bash-5_1 = bash51;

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
