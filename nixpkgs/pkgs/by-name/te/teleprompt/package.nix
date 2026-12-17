{
  lib,
  stdenv,
  rustPlatform,
  fetchFromGitHub,
  installShellFiles,
  versionCheckHook,

  # passthru
  nix-update-script,
}:

rustPlatform.buildRustPackage (finalAttrs: {
  pname = "teleprompt";
  version = "0.1.0";
  __structuredAttrs = true;

  src = fetchFromGitHub {
    owner = "douzebis";
    repo = "teleprompt";
    tag = "v${finalAttrs.version}";
    hash = "sha256-5kKGUALx4Bq4xM/IPSuDWBhpdp1d4OM6iI1NItBFUb4=";
  };

  cargoHash = "sha256-cXG+cnV/90K4e3mJ28lTa6QaneHVH61rx//cHPTwluA=";

  nativeBuildInputs = [ installShellFiles ];

  postInstall = lib.optionalString (stdenv.buildPlatform.canExecute stdenv.hostPlatform) ''
    installShellCompletion --cmd teleprompt \
      --bash <(TELEPROMPT_COMPLETE=bash $out/bin/teleprompt) \
      --zsh <(TELEPROMPT_COMPLETE=zsh $out/bin/teleprompt) \
      --fish <(TELEPROMPT_COMPLETE=fish $out/bin/teleprompt)
    TELEPROMPT_GEN_MAN=$out/share/man/man1 $out/bin/teleprompt
  '';

  nativeInstallCheckInputs = [ versionCheckHook ];
  doInstallCheck = true;

  # Only v-prefixed release tags
  passthru.updateScript = nix-update-script {
    extraArgs = [
      "--version-regex"
      "^v(\\d+\\.\\d+\\.\\d+)$"
    ];
  };

  meta = {
    description = "Scripted demo shell for live terminal demos";
    longDescription = ''
      teleprompt steps through a script of shell commands at a real
      prompt, each one already typed: Enter runs it for real, in one
      persistent Bash session, then the next one appears. The presenter
      can step back and forth, edit a command on the fly, and save the
      edited script.
    '';
    homepage = "https://github.com/douzebis/teleprompt";
    changelog = "https://github.com/douzebis/teleprompt/blob/${finalAttrs.src.rev}/CHANGELOG.md";
    license = lib.licenses.mit;
    maintainers = with lib.maintainers; [ douzebis ];
    mainProgram = "teleprompt";
    platforms = lib.platforms.unix;
  };
})
