// SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
//
// SPDX-License-Identifier: MIT

//! Checking a deck (docs/specs/0001-teleprompt.md S10): Bash itself reads
//! each command (`bash -n`), and a few things a presenter would want to
//! know. Problems would break the talk (exit 1); notes are information.

use std::path::Path;
use std::process::{Command, Stdio};

use crate::editor;
use crate::rescue;
use crate::script::{self, Script};
use crate::session::{self, OLDEST};

/// One thing `--check` found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// A problem (exit 1), or a note.
    pub problem: bool,
    pub text: String,
}

/// Commands this tall are noted (S6: their lines above the screen can't
/// be edited).
pub const TALL: usize = 20;

/// What Bash says of `text` (`bash -n`, `LC_ALL=C`): (line within the
/// text, message), without the echo of the offending text.
fn bash_says(bash: &Path, text: &str) -> std::io::Result<Vec<(usize, String)>> {
    use std::io::Write;
    let mut child = Command::new(bash)
        .args(["--norc", "--noprofile", "-n"])
        .env("LC_ALL", "C")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut input = child.stdin.take().expect("piped");
    // A final newline, as in a file.
    input.write_all(format!("{text}\n").as_bytes())?;
    drop(input);
    let out = child.wait_with_output()?;
    let mut said = Vec::new();
    for line in String::from_utf8_lossy(&out.stderr).lines() {
        let Some((_, rest)) = line.split_once(": line ") else {
            continue;
        };
        let Some((n, message)) = rest.split_once(": ") else {
            continue;
        };
        // The echo of the offending text: `fi'.
        if message.starts_with('`') && message.ends_with('\'') {
            continue;
        }
        if let Ok(n) = n.parse::<usize>() {
            said.push((n, message.to_string()));
        }
    }
    Ok(said)
}

/// Whether a line ends in a backslash followed by blanks: Bash then
/// continues nothing (S2), which is almost always a mistake.
fn backslash_then_blanks(line: &str) -> bool {
    let trimmed = line.trim_end_matches([' ', '\t']);
    trimmed.len() < line.len() && trimmed.chars().rev().take_while(|&c| c == '\\').count() % 2 == 1
}

/// Checks a loaded script (S10).
pub fn check(
    path: &Path,
    script: &Script,
    bash: &std::ffi::OsStr,
    init: Option<&Path>,
) -> Vec<Finding> {
    let name = path.display();
    let mut findings = Vec::new();
    let problem = |text: String| Finding {
        problem: true,
        text,
    };
    let note = |text: String| Finding {
        problem: false,
        text,
    };

    let Some(bash) = session::resolve(bash) else {
        findings.push(problem(format!(
            "{} not found: no Bash to check with (TELEPROMPT_BASH names one)",
            bash.to_string_lossy()
        )));
        return findings;
    };
    match session::probe(bash.as_os_str(), session::HANDSHAKE_TIMEOUT) {
        Ok((_, v)) if !v.supported() => findings.push(problem(format!(
            "{} is Bash {}, older than {}.{}",
            bash.display(),
            v.full,
            OLDEST.0,
            OLDEST.1
        ))),
        Ok((_, v)) if !v.tested() => findings.push(note(format!(
            "{} is Bash {}, newer than teleprompt was tested with",
            bash.display(),
            v.full
        ))),
        Ok(_) => {}
        Err(_) => findings.push(problem(format!("{} is not Bash", bash.display()))),
    }

    // A block's text starts on the line after its fence.
    let raw = std::fs::read_to_string(path).unwrap_or_default();
    let file_lines: Vec<&str> = raw.lines().collect();
    for (k, command) in script.commands.iter().enumerate() {
        let number = k + 1;
        let lines: Vec<&str> = command.text.split('\n').collect();
        let is_block = file_lines
            .get(command.line.saturating_sub(1))
            .is_some_and(|l| l.trim_start().starts_with("#{"));
        let first = command.line + usize::from(is_block);
        let last = first + lines.len() - 1;
        if editor::is_inert(&command.text) {
            continue;
        }
        match bash_says(&bash, &command.text) {
            Ok(said) => {
                for (n, message) in said {
                    let line = (first + n.saturating_sub(1)).min(last);
                    findings.push(problem(format!(
                        "{name}:{line}: command {number}: {message}"
                    )));
                }
            }
            Err(e) => findings.push(problem(format!("can't run {}: {e}", bash.display()))),
        }
        if !is_block {
            for (n, line) in lines.iter().enumerate() {
                if backslash_then_blanks(line) {
                    findings.push(problem(format!(
                        "{name}:{}: command {number}: a backslash followed by blanks ends the line, it doesn't continue it",
                        first + n
                    )));
                }
            }
        }
        if lines.len() > TALL {
            findings.push(note(format!(
                "{name}:{first}: command {number} is {} lines: those above the screen can't be edited",
                lines.len()
            )));
        }
    }

    let siblings = script::siblings(path);
    if let Some(init) = init {
        findings.push(note(format!("the init file: {}", init.display())));
        match std::fs::read_to_string(init) {
            Ok(text) => {
                if let Ok(said) = bash_says(&bash, &text) {
                    for (n, message) in said {
                        findings.push(problem(format!("{}:{n}: {message}", init.display())));
                    }
                }
            }
            Err(e) => findings.push(problem(format!(
                "can't read the init file {}: {e}",
                init.display()
            ))),
        }
    }
    if let Some(splash) = &siblings.splash {
        findings.push(note(format!("the splash: {}", splash.display())));
    }
    let unsaved = rescue::unsaved_path(path);
    if unsaved.exists() {
        findings.push(note(format!(
            "{} exists: unsaved changes from an earlier run",
            unsaved.display()
        )));
    }
    findings
}

/// `--check` with `--beats` (spec 0003 S1): the beat file reads, and each
/// predicate names a command the deck has.
pub fn check_beats(path: &Path, count: usize) -> Vec<Finding> {
    let name = path.display();
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => {
            return vec![Finding {
                problem: true,
                text: format!("can't read the beats {name}: {e}"),
            }]
        }
    };
    match crate::beats::parse(&text) {
        Err(e) => vec![Finding {
            problem: true,
            text: format!("{name}: {e}"),
        }],
        Ok(beats) => crate::beats::named_commands(&beats)
            .into_iter()
            .filter(|&n| n == 0 || n > count)
            .map(|n| Finding {
                problem: true,
                text: format!("{name}: command {n} is named, but the deck has {count} commands"),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_backslash_then_blanks_is_found() {
        assert!(backslash_then_blanks("echo a \\ "));
        assert!(backslash_then_blanks("echo a \\\t"));
        assert!(!backslash_then_blanks("echo a \\"));
        assert!(!backslash_then_blanks("echo a \\\\ "));
        assert!(!backslash_then_blanks("echo a "));
    }

    #[test]
    fn bash_reports_with_its_lines() {
        let bash = session::resolve("bash".as_ref()).expect("bash on PATH");
        let said = bash_says(&bash, "echo a\nfi").unwrap();
        assert_eq!(
            said,
            [(2, "syntax error near unexpected token `fi'".to_string())]
        );
        let said = bash_says(&bash, "cat <<EOF\nhi").unwrap();
        assert_eq!(said.len(), 1);
        assert!(said[0].1.contains("here-document"), "{said:?}");
        assert!(bash_says(&bash, "echo fine").unwrap().is_empty());
    }
}
