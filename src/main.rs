// SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
//
// SPDX-License-Identifier: MIT

//! teleprompt: a scripted demo shell (docs/specs/0001-teleprompt.md).
//!
//! The command line (S1), the script loaded (S2), then presented (S3 to
//! S7, `app`); `--doctor` (S9); `--check` and `--rehearse` (S10).

use std::path::Path;
use std::process::ExitCode;

use teleprompt::{app, check, cli, doctor, rehearse, rescue, script, session};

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
        return doctor::run(&cli);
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
    let siblings = script::siblings(&path);
    let init = if cli.no_init {
        None
    } else {
        cli.init.clone().or(siblings.init)
    };
    let color = cli.color.resolve(
        std::env::var_os("NO_COLOR").as_deref(),
        std::env::var_os("TERM").as_deref(),
    );
    // S10.
    if cli.mode.check {
        let findings = check::check(
            &path,
            &script,
            &session::Options::new().bash,
            init.as_deref(),
        );
        let problems = findings.iter().filter(|f| f.problem).count();
        for f in &findings {
            println!("{}: {}", if f.problem { "problem" } else { "note" }, f.text);
        }
        println!(
            "{}: {problems} problem(s), {} note(s)",
            path.display(),
            findings.len() - problems
        );
        return if problems == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    if cli.mode.rehearse {
        let timeout = std::time::Duration::from_secs(cli.timeout.unwrap_or(60));
        return rehearse::run(&path, &script, init.as_deref(), timeout, color);
    }
    // S11.
    if script.commands.is_empty() {
        println!("{}: no commands to present", path.display());
        return ExitCode::SUCCESS;
    }
    if let Some(n) = cli.start {
        if n as usize > script.commands.len() {
            eprintln!(
                "teleprompt: --start {n}: {} has {} commands",
                path.display(),
                script.commands.len()
            );
            return ExitCode::from(2);
        }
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
