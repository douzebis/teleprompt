// SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
//
// SPDX-License-Identifier: MIT

//! Rehearsing a deck (docs/specs/0001-teleprompt.md S10): every command in
//! order, in a session as S4 (the init file, the exit hooks), with no
//! pauses and no keys; each shown as run, its output on standard output.
//! A command still running after the timeout is sent Ctrl-C, as a
//! presenter would; if it doesn't come back, the session is restarted.
//! No terminal needed: usable in CI.

use std::io::Write;
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use crate::editor;
use crate::script::Script;
use crate::session::{self, Event, Outcome, Session};

/// After the timeout's Ctrl-C, how long the command has to end.
const AFTER_CTRL_C: Duration = Duration::from_secs(5);

/// How a command went.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Result {
    Status(i32),
    TimedOut,
    /// It ended the session (`exit`, `exec`).
    Ended,
}

struct Rehearsal {
    options: session::Options,
    init: Option<std::path::PathBuf>,
    color: bool,
    out: std::io::Stdout,
    last_byte: u8,
}

impl Rehearsal {
    fn start(&mut self) -> std::result::Result<Session, String> {
        let mut session = Session::start(&self.options).map_err(|e| e.to_string())?;
        if let Some(init) = self.init.clone() {
            let text = format!(
                "source -- '{}'",
                init.to_string_lossy().replace('\'', r"'\''")
            );
            if let (Result::Status(s), _) = self.run(&mut session, 0, &text, None) {
                if s != 0 {
                    self.say(&format!(
                        "[the init file {} failed: exit {s}]",
                        init.display()
                    ));
                }
            }
        }
        Ok(session)
    }

    fn say(&mut self, line: &str) {
        if self.last_byte != b'\n' {
            let _ = self.out.write_all(b"\n");
        }
        let _ = writeln!(self.out, "{line}");
        self.last_byte = b'\n';
    }

    /// Runs one step; its result, and whether the session must be
    /// restarted.
    fn run(
        &mut self,
        session: &mut Session,
        index: usize,
        text: &str,
        timeout: Option<Duration>,
    ) -> (Result, bool) {
        if session.send(index, text).is_err() {
            return (Result::Ended, true);
        }
        let started = Instant::now();
        let mut interrupted: Option<Instant> = None;
        loop {
            match session.next_event(Some(Duration::from_millis(50))) {
                Ok(Some(Event::Output(bytes))) => {
                    let _ = self.out.write_all(&bytes);
                    let _ = self.out.flush();
                    if let Some(&b) = bytes.last() {
                        self.last_byte = b;
                    }
                }
                Ok(Some(Event::Step(Outcome::Ran(r)))) => {
                    return (
                        if interrupted.is_some() {
                            Result::TimedOut
                        } else {
                            Result::Status(r.status)
                        },
                        false,
                    );
                }
                Ok(Some(Event::Step(Outcome::Discarded(_)))) => return (Result::TimedOut, false),
                Ok(Some(Event::Exited(_))) | Err(_) => return (Result::Ended, true),
                Ok(None) => {}
            }
            let Some(limit) = timeout else { continue };
            match interrupted {
                None if started.elapsed() >= limit => {
                    // As a presenter would: Ctrl-C through the terminal.
                    let intr = session.interrupt_char().ok().flatten().unwrap_or(0x03);
                    let _ = session.keys(&[intr]);
                    interrupted = Some(Instant::now());
                }
                Some(at) if at.elapsed() >= AFTER_CTRL_C => return (Result::TimedOut, true),
                _ => {}
            }
        }
    }
}

/// `--rehearse` (S10); the program's exit status.
pub fn run(
    path: &Path,
    script: &Script,
    init: Option<&Path>,
    timeout: Duration,
    color: bool,
) -> ExitCode {
    let absolute = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut options = session::Options::new();
    options.env.extend([
        ("TELEPROMPT".into(), "1".into()),
        ("TELEPROMPT_SCRIPT".into(), absolute.into_os_string()),
        (
            "TELEPROMPT_COUNT".into(),
            script.commands.len().to_string().into(),
        ),
        ("TELEPROMPT_INDEX".into(), "0".into()),
    ]);
    let mut rehearsal = Rehearsal {
        options,
        init: init.map(Path::to_path_buf),
        color,
        out: std::io::stdout(),
        last_byte: b'\n',
    };
    let mut session = match rehearsal.start() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("teleprompt: {e}");
            return ExitCode::FAILURE;
        }
    };
    let count = script.commands.len();
    let mut failed: Vec<String> = Vec::new();
    for (k, command) in script.commands.iter().enumerate() {
        if editor::is_inert(&command.text) {
            continue;
        }
        let number = k + 1;
        // As run (S5): the prompt, the command bold.
        let shown = if rehearsal.color {
            format!(
                "\x1b[90m[{number}/{count}]$\x1b[0m {}",
                editor::paint(&command.text, true)
            )
        } else {
            format!("[{number}/{count}]$ {}", command.text)
        };
        rehearsal.say(&shown);
        let (result, restart) = rehearsal.run(&mut session, number, &command.text, Some(timeout));
        match &result {
            Result::Status(0) => {}
            Result::Status(s) => {
                rehearsal.say(&format!("[exit {s}]"));
                failed.push(format!("{number} (exit {s})"));
            }
            Result::TimedOut => {
                rehearsal.say(&format!("[timed out after {}s]", timeout.as_secs()));
                failed.push(format!("{number} (timed out)"));
            }
            Result::Ended => rehearsal.say("[the session ended]"),
        }
        if restart {
            if result == Result::Ended {
                // An `exit` in a deck: run its hooks, as S7 does.
                run_hooks(&mut rehearsal, &mut session);
            }
            session.kill();
            session = match rehearsal.start() {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("teleprompt: {e}");
                    return ExitCode::FAILURE;
                }
            };
        }
    }
    run_hooks(&mut rehearsal, &mut session);
    let _ = session.end((Duration::from_secs(3), Duration::from_secs(2)));
    if failed.is_empty() {
        rehearsal.say("rehearsal: every command succeeded");
        ExitCode::SUCCESS
    } else {
        rehearsal.say(&format!("rehearsal: failed: {}", failed.join(", ")));
        ExitCode::FAILURE
    }
}

/// The exit hooks (S4): in the session if it lives, else in a new Bash.
fn run_hooks(rehearsal: &mut Rehearsal, session: &mut Session) {
    let hooks = session.hooks().to_vec();
    for hook in hooks {
        if session.exited().is_none() {
            rehearsal.run(session, 0, &hook, Some(Duration::from_secs(10)));
        } else {
            let cwd = session
                .last()
                .map(|r| r.pwd.clone())
                .unwrap_or_else(|| "/".into());
            let _ = std::process::Command::new(session.bash())
                .args(["--noprofile", "--norc", "-c", &hook])
                .current_dir(cwd)
                .status();
        }
    }
}
