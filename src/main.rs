// SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
//
// SPDX-License-Identifier: MIT

//! teleprompt: a scripted demo shell (docs/specs/0001-teleprompt.md).
//!
//! The command line (S1), the script loaded (S2), then presented (S3 to
//! S7, `app`). Checking, rehearsing and `--doctor` are not implemented
//! yet.

use std::path::Path;
use std::process::ExitCode;

use teleprompt::{app, cli, rescue, script};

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
    let Some(path) = cli.script.clone() else {
        eprintln!("teleprompt: --doctor is not implemented yet (docs/specs/0001-teleprompt.md S9)");
        return ExitCode::FAILURE;
    };
    // S2: a script that can't be loaded stops teleprompt before anything
    // runs, with its line.
    let loaded = std::fs::read(&path)
        .map_err(|e| e.to_string())
        .and_then(|bytes| script::parse(&bytes).map_err(|e| e.to_string()));
    let script = match loaded {
        Ok(script) => script,
        Err(e) => {
            eprintln!("teleprompt: {}: {e}", path.display());
            return ExitCode::FAILURE;
        }
    };
    if cli.mode.check || cli.mode.rehearse {
        eprintln!("teleprompt: --check and --rehearse are not implemented yet (docs/specs/0001-teleprompt.md S10)");
        return ExitCode::FAILURE;
    }
    // S7: SIGHUP, SIGTERM and panics end teleprompt cleanly; installed
    // before any other thread starts.
    if let Err(e) = rescue::watch_signals() {
        eprintln!("teleprompt: {e}");
        return ExitCode::FAILURE;
    }
    rescue::on_panic();
    app::run(&cli, &path, script)
}
