// SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
//
// SPDX-License-Identifier: MIT

//! teleprompt: a scripted demo shell (docs/specs/0001-teleprompt.md).
//!
//! The command line is parsed (S1): `--help`, `--version`, the completion
//! script and the man page work; the script is loaded (S2), its errors
//! reported; presenting, checking and rehearsing it are not implemented
//! yet.

use std::path::Path;
use std::process::ExitCode;

use teleprompt::{cli, script};

fn main() -> ExitCode {
    cli::complete_if_requested();
    if let Some(dir) = cli::man_dir_requested() {
        return match cli::write_man_page(Path::new(&dir)) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("teleprompt: can't write the man page: {e}");
                ExitCode::FAILURE
            }
        };
    }
    let cli = cli::parse();
    if cli.mode.version {
        print!("{}", cli::version_text());
        return ExitCode::SUCCESS;
    }
    // S2: a script that can't be loaded stops teleprompt before anything
    // runs, with its line.
    if let Some(path) = &cli.script {
        let loaded = std::fs::read(path)
            .map_err(|e| e.to_string())
            .and_then(|bytes| script::parse(&bytes).map_err(|e| e.to_string()));
        if let Err(e) = loaded {
            eprintln!("teleprompt: {}: {e}", path.display());
            return ExitCode::FAILURE;
        }
    }
    eprintln!(
        "teleprompt {}: not implemented yet (docs/specs/0001-teleprompt.md)",
        env!("CARGO_PKG_VERSION")
    );
    ExitCode::FAILURE
}
