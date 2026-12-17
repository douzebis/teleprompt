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
    // Spec 0003 S5: the beats pane, which teleprompt starts in tmux.
    if let Some(file) = &cli.mode.show_beats {
        return app::show_beats(file);
    }
    // Spec 0003 S6: the tutorial, in a temporary directory.
    if cli.mode.tutorial {
        return tutorial(&cli);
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
        let mut findings = check::check(
            &path,
            &script,
            &session::Options::new().bash,
            init.as_deref(),
        );
        if let Some(beats) = &cli.beats {
            findings.extend(check::check_beats(beats, script.commands.len()));
        }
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

/// The tutorial's files (spec 0003 S6), built in.
const TUTORIAL: &[(&str, &str)] = &[
    ("tutorial.sh", include_str!("../tutorial/tutorial.sh")),
    ("tutorial.init", include_str!("../tutorial/tutorial.init")),
    ("tutorial.beats", include_str!("../tutorial/tutorial.beats")),
];

/// `--tutorial` (spec 0003 S6): its files written to a new temporary
/// directory, presented there with their beats; the directory removed
/// at quit.
fn tutorial(cli: &cli::Cli) -> ExitCode {
    // Outside tmux, with tmux installed: the tutorial in a tmux session of
    // its own, for its pane (spec 0003 S6).
    if cli.beats_pane == cli::BeatsPane::Auto && std::env::var_os("TMUX").is_none() {
        if let Some(code) = tutorial_in_tmux() {
            return code;
        }
    }
    let dir = std::env::temp_dir().join(format!("teleprompt-tutorial-{}", std::process::id()));
    let written = std::fs::create_dir(&dir).and_then(|()| {
        TUTORIAL
            .iter()
            .try_for_each(|(name, text)| std::fs::write(dir.join(name), text))
    });
    if let Err(e) = written {
        eprintln!(
            "teleprompt: can't write the tutorial in {}: {e}",
            dir.display()
        );
        return ExitCode::FAILURE;
    }
    // The directory is the session's home, so the prompt reads `~`
    // (spec 0003 S6). Set before any thread starts.
    std::env::set_var("HOME", &dir);
    let path = dir.join("tutorial.sh");
    let script = script::parse(TUTORIAL[0].1.as_bytes()).expect("the tutorial's deck loads");
    let mut cli = cli.clone();
    cli.mode.tutorial = false;
    cli.beats = Some(dir.join("tutorial.beats"));
    if let Err(e) = rescue::watch_signals() {
        eprintln!("teleprompt: {e}");
        return ExitCode::FAILURE;
    }
    rescue::on_panic();
    let code = app::run(&cli, &path, script);
    let _ = std::fs::remove_dir_all(&dir);
    code
}

/// Runs this same command line in a new tmux session, its status bar off;
/// `None` if tmux isn't installed or couldn't start (then the tutorial
/// runs here, its beats above the prompt).
fn tutorial_in_tmux() -> Option<ExitCode> {
    let me = std::env::current_exe().ok()?;
    let command = std::iter::once(me.to_string_lossy().into_owned())
        .chain(std::env::args().skip(1))
        .map(|a| app::shell_quote(&a))
        .collect::<Vec<_>>()
        .join(" ");
    let status = std::process::Command::new("tmux")
        .args([
            "-u",
            "new-session",
            &command,
            ";",
            "set-option",
            "status",
            "off",
        ])
        .status()
        .ok()?;
    // The tutorial's own end is tmux's success; a failure is tmux's.
    status.success().then_some(ExitCode::SUCCESS)
}
