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
  # The nixos-unstable pin of nix/unstable.json, moved by
  # scripts/update-unstable-pin (spec 0002 S5); the weekly drift check
  # passes today's nixos-unstable instead.
  unstable ?
    let
      pin = builtins.fromJSON (builtins.readFile ./nix/unstable.json);
    in
    fetchTarball {
      url = "https://github.com/NixOS/nixpkgs/archive/${pin.rev}.tar.gz";
      inherit (pin) sha256;
    },
}:

let
  crane = pkgs.callPackage (pkgs.fetchgit {
    url = "https://github.com/ipetkov/crane.git";
    rev = "80ceeec0dc94ef967c371dcdc56adb280328f591";
    sha256 = "sha256-e1idZdpnnHWuosI3KsBgAgrhMR05T2oqskXCmNzGPq0=";
  }) { inherit pkgs; };

  # What Cargo reads, and the README (the crate's readme, a doctest later);
  # not the attic, whose research programs aren't part of the crate.
  src = pkgs.lib.cleanSourceWith {
    src = pkgs.lib.cleanSource ./.;
    filter =
      path: type:
      !(pkgs.lib.hasPrefix (toString ./attic) path)
      && (
        crane.filterCargoSources path type
        || pkgs.lib.hasSuffix "/README.md" path
        # The tutorial, built into the binary (spec 0003 S6).
        || pkgs.lib.hasInfix "/tutorial" path
      );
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

  # The Bash versions teleprompt is tested against (spec 0001 D8, S12),
  # each from the last NixOS release that packaged it, prebuilt in the
  # binary cache, installed beside the current Bash as bash-5.1, bash-5.2,
  # bash-5.3: 5.1 the oldest supported (Ubuntu 22.04, RHEL 9), 5.2 (Ubuntu
  # 24.04, Debian 12), 5.3 the main pin's. Each is checked to be the version
  # its name says, so that moving a pin can't change it unnoticed.
  nixos2205 = import (fetchTarball {
    # nixos-22.05 @ 380be19fbd2d9079f677978361792cb25e8a3635, its last commit.
    url = "https://github.com/NixOS/nixpkgs/archive/380be19fbd2d9079f677978361792cb25e8a3635.tar.gz";
    sha256 = "154x9swf494mqwi4z8nbq2f0sp8pwp4fvx51lqzindjfbb9yxxv5";
  }) { system = pkgs.stdenv.hostPlatform.system; };
  nixos2311 = import (fetchTarball {
    # nixpkgs-23.11-darwin @ 7144d6241f02d171d25fba3edeaf15e0f2592105, its
    # last commit: the darwin channel advances only once macOS is built, so
    # its Bash is in the cache for macOS too (and for Linux, checked);
    # nixos-23.11's last commit had none for macOS (built from source, an
    # hour on CI).
    url = "https://github.com/NixOS/nixpkgs/archive/7144d6241f02d171d25fba3edeaf15e0f2592105.tar.gz";
    sha256 = "1lm7rkcbr7gg5zp62bga8iqyhg5hsvcly95hq0p3mcv7zq8n3wc2";
  }) { system = pkgs.stdenv.hostPlatform.system; };

  bashAt =
    minor: bash:
    assert pkgs.lib.assertMsg (
      pkgs.lib.versions.majorMinor bash.version == "5.${minor}"
    ) "bash-5.${minor} is Bash ${bash.version}";
    pkgs.runCommand "bash-5.${minor}" { meta.mainProgram = "bash-5.${minor}"; } ''
      mkdir -p $out/bin
      ln -s ${bash}/bin/bash $out/bin/bash-5.${minor}
    '';
  bash51 = bashAt "1" nixos2205.bashInteractive;
  bash52 = bashAt "2" nixos2311.bashInteractive;
  bash53 = bashAt "3" pkgs.bashInteractive;

  # The tests, against each supported Bash in turn (spec 0001 S12): built
  # once, run three times with TELEPROMPT_BASH set (crane's cargoTest,
  # with its one run replaced).
  rustTests = crane.mkCargoDerivation (
    common
    // {
      cargoArtifacts = deps;
      pnameSuffix = "-test";
      doCheck = true;
      nativeCheckInputs = [
        bash51
        bash52
        bash53
      ];
      buildPhaseCargoCommand = "";
      checkPhaseCargoCommand = ''
        for bash in bash-5.1 bash-5.2 bash-5.3; do
          echo "teleprompt's tests against $bash"
          TELEPROMPT_BASH=$bash cargoWithProfile test --locked
        done
      '';
    }
  );

  # The staged nixpkgs recipe, called as nixpkgs calls it, built from this
  # tree: its crate sources, the dependencies vendored from Cargo.lock, and
  # its version (for versionCheckHook); so no hash changes between releases
  # (spec 0002 S5).
  recipe = ./nixpkgs/pkgs/by-name/te/teleprompt/package.nix;
  stagedBuild =
    sp:
    (sp.callPackage recipe { }).overrideAttrs {
      inherit src version;
      cargoDeps = sp.rustPlatform.importCargoLock { lockFile = ./Cargo.lock; };
    };
  nixpkgsStaging = stagedBuild pkgs;
  nixpkgsStagingUnstable = stagedBuild (import unstable { });

  # The staged version fits Cargo.toml's (spec 0002 S6): equal at a
  # release; at most X.Y.Z while Cargo.toml carries X.Y.Z-dev.
  stagedVersion = (pkgs.callPackage recipe { }).version;
  nextRelease = pkgs.lib.removeSuffix "-dev" version;
  stagedVersionOk =
    if nextRelease != version then
      builtins.compareVersions stagedVersion nextRelease <= 0
    else
      stagedVersion == version;
  stagedVersionCheck = pkgs.runCommand "teleprompt-staged-version" { } (
    if stagedVersionOk then
      "touch $out"
    else
      ''
        echo "nixpkgs/: the staged recipe is ${stagedVersion}, which does not fit" \
          "Cargo.toml's ${version} (equal at a release, at most ${nextRelease} during development)" >&2
        exit 1
      ''
  );

  # The README's animated demo (spec 0001 S13), made by VHS from
  # demo/readme.tape: teleprompt in tmux, with keycast and keyshow.
  readmeGif =
    pkgs.runCommand "teleprompt-readme-gif"
      {
        nativeBuildInputs = [
          pkgs.vhs
          pkgs.tmux
          pkgs.bashInteractive
          pkgs.python3
          pkgs.less
          pkgs.coreutils
          pkgs.ncurses
          package
        ];
        FONTCONFIG_FILE = pkgs.makeFontsConf { fontDirectories = [ pkgs.jetbrains-mono ]; };
        # UTF-8 for tmux and the keys' names (→, ×).
        LANG = "C.UTF-8";
      }
      ''
        cp -r ${./demo} demo
        chmod -R u+w demo
        # No /usr/bin/env in the sandbox.
        patchShebangs demo
        export HOME=$PWD/home
        mkdir -p $HOME
        export TELEPROMPT=${package}/bin/teleprompt
        cd demo
        vhs readme.tape
        cp readme.gif $out
      '';

  # What publish.yaml and the packaging check on main run in (spec 0002 S3).
  releaseShell = pkgs.mkShell {
    name = "teleprompt-release";
    nativeBuildInputs = [
      pkgs.cargo
      pkgs.rustc
      pkgs.curl
    ];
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
      bash52
      bash53
      # Reads a terminal's screen back, for display tests and experiments.
      (pkgs.python3.withPackages (ps: [ ps.pyte ]))
      # Python's linter, which the edit hook runs on Python files.
      pkgs.ruff
      # Backtraces of a hung Bash, for the session's investigations.
      pkgs.gdb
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
  bash-5_2 = bash52;
  bash-5_3 = bash53;
  release-shell = releaseShell;
  readme-gif = readmeGif;
  nixpkgs-staging = nixpkgsStaging;
  nixpkgs-staging-unstable = nixpkgsStagingUnstable;

  # Everything CI checks, in one build.
  ci = pkgs.linkFarmFromDrvs "teleprompt-ci" [
    package
    rustFmt
    rustClippy
    rustTests
    reuseLint
    nixFmt
    stagedVersionCheck
  ];
}
