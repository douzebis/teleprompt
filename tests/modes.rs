// SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
//
// SPDX-License-Identifier: MIT

//! `--check` and `--rehearse` (docs/specs/0001-teleprompt.md S10) and
//! S11's edge cases that need no terminal: the binary run as a CI job
//! would, its output captured. Against the Bash `TELEPROMPT_BASH` names.

use std::path::PathBuf;
use std::process::Command;

fn deck(name: &str, text: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("teleprompt-modes-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("deck.sh");
    std::fs::write(&path, text).unwrap();
    (dir, path)
}

/// Runs teleprompt in `dir`; (exit code, standard output, standard error).
fn teleprompt(dir: &PathBuf, args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_teleprompt"))
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn check_finds_problems_with_their_lines() {
    let (dir, _) = deck(
        "check",
        "echo one\nif true; then\necho two \\ \n#{\ncat <<EOF\nhi\n#}\n# a comment\n",
    );
    let (code, out, _) = teleprompt(&dir, &["--check", "deck.sh"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("problem: deck.sh:2: command 2: syntax error"),
        "{out}"
    );
    assert!(
        out.contains("problem: deck.sh:3: command 3: a backslash followed by blanks"),
        "{out}"
    );
    assert!(
        out.contains("problem: deck.sh:6: command 4: warning: here-document"),
        "{out}"
    );
    assert!(out.contains("deck.sh: 3 problem(s), 0 note(s)"), "{out}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn check_notes_are_not_problems() {
    let tall: String = (1..=25).map(|k| format!("echo {k}\n")).collect();
    let (dir, _) = deck("notes", &format!("#{{\n{tall}#}}\n"));
    std::fs::write(dir.join("deck.init"), "x=1\n").unwrap();
    std::fs::write(dir.join("deck.splash"), "TITLE\n").unwrap();
    std::fs::write(dir.join("deck.sh.unsaved"), "echo old\n").unwrap();
    let (code, out, _) = teleprompt(&dir, &["--check", "deck.sh"]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("note: deck.sh:2: command 1 is 25 lines"),
        "{out}"
    );
    assert!(out.contains("note: the init file: deck.init"), "{out}");
    assert!(out.contains("note: the splash: deck.splash"), "{out}");
    assert!(out.contains("note: deck.sh.unsaved exists"), "{out}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn check_reads_the_init_file() {
    let (dir, _) = deck("check-init", "echo one\n");
    std::fs::write(dir.join("deck.init"), "f() {\n").unwrap();
    let (code, out, _) = teleprompt(&dir, &["--check", "deck.sh"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("problem: deck.init:"), "{out}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn rehearse_runs_everything_and_sums_up() {
    let (dir, _) = deck(
        "rehearse",
        "x=5\n# a comment\necho x=$x\nfalse\nsleep 100\necho last\n",
    );
    std::fs::write(dir.join("deck.init"), "echo FROM-INIT\n").unwrap();
    let (code, out, _) = teleprompt(&dir, &["--rehearse", "--timeout", "2", "deck.sh"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("FROM-INIT"), "{out}");
    assert!(out.contains("[3/6]$ echo x=$x\nx=5"), "{out}");
    assert!(!out.contains("a comment"), "{out}");
    assert!(out.contains("[4/6]$ false\n[exit 1]"), "{out}");
    assert!(out.contains("[timed out after 2s]"), "{out}");
    assert!(out.contains("[6/6]$ echo last\nlast"), "{out}");
    assert!(
        out.contains("rehearsal: failed: 4 (exit 1), 5 (timed out)"),
        "{out}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn rehearse_succeeds_when_every_command_does() {
    let (dir, _) = deck(
        "rehearse-ok",
        "teleprompt_at_exit 'touch hooked'\necho ok\n",
    );
    let (code, out, _) = teleprompt(&dir, &["--rehearse", "deck.sh"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("rehearsal: every command succeeded"), "{out}");
    assert!(dir.join("hooked").exists(), "the exit hook didn't run");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn rehearse_restarts_a_session_a_command_ended() {
    let (dir, _) = deck("rehearse-exit", "x=1\nexit 3\necho x=${x:-unset}\n");
    let (code, out, _) = teleprompt(&dir, &["--rehearse", "deck.sh"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("[the session ended]"), "{out}");
    assert!(out.contains("x=unset"), "{out}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_empty_script_says_so() {
    let (dir, _) = deck("empty", "#!/bin/bash\n");
    let (code, out, _) = teleprompt(&dir, &["deck.sh"]);
    assert_eq!(code, 0);
    assert!(out.contains("deck.sh: no commands to present"), "{out}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn start_past_the_end_is_a_usage_error() {
    let (dir, _) = deck("start", "echo one\necho two\n");
    let (code, _, err) = teleprompt(&dir, &["--start", "3", "deck.sh"]);
    assert_eq!(code, 2);
    assert!(err.contains("--start 3: deck.sh has 2 commands"), "{err}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn check_reads_the_beats() {
    let (dir, _) = deck("check-beats", "echo one\n");
    std::fs::write(
        dir.join("deck.beats"),
        "steps:\n  - text: Run command 2.\n    advance_when:\n      - ran: 2\n",
    )
    .unwrap();
    let (code, out, _) = teleprompt(&dir, &["--check", "--beats", "deck.beats", "deck.sh"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("deck.beats: command 2 is named, but the deck has 1 commands"),
        "{out}"
    );
    std::fs::write(dir.join("deck.beats"), "steps:\n  - text: x\n    when: 1\n").unwrap();
    let (code, out, _) = teleprompt(&dir, &["--check", "--beats", "deck.beats", "deck.sh"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("deck.beats: line 3"), "{out}");
    std::fs::remove_dir_all(&dir).unwrap();
}
