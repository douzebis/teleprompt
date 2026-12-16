// SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
//
// SPDX-License-Identifier: MIT

//! teleprompt: a scripted demo shell (docs/specs/0001-teleprompt.md).
//!
//! The command line is parsed (S1): `--help`, `--version`, the completion
//! script and the man page work; presenting, checking and rehearsing a
//! script are not implemented yet.

use std::path::Path;
use std::process::ExitCode;

use teleprompt::cli;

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
    let _cli = cli::parse();
    eprintln!(
        "teleprompt {}: not implemented yet (docs/specs/0001-teleprompt.md)",
        env!("CARGO_PKG_VERSION")
    );
    ExitCode::FAILURE
}
