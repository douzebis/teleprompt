// SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
//
// SPDX-License-Identifier: MIT

//! The lexer's continuation rule against Bash itself (docs/specs/
//! 0001-teleprompt.md S2): on generated lines ending in backslashes, and on
//! the cases its unit tests name, `lexer::continues` must agree with what
//! Bash does with the next line.
//!
//! The oracle: Bash runs `LINE`, then `echo __M__`, with a DEBUG trap
//! printing each command it runs. `<echo __M__>` alone means LINE ended;
//! otherwise the next line was joined to it (as an argument, or into a
//! comment). A probe on which Bash reports a syntax error says nothing (a
//! syntax error ends the script) and is skipped, as is an unclosed quote,
//! which Bash reports at the end of input, and a line whose backslash
//! follows `;`, `|` or `&`, where joining changes nothing Bash runs.

use std::io::Write;
use std::process::{Command, Stdio};

use teleprompt::lexer::continues;

fn bash() -> String {
    std::env::var("TELEPROMPT_BASH").unwrap_or_else(|_| "bash".into())
}

/// What Bash does after `line`: `Some(true)` if it joined the next line,
/// `Some(false)` if it ended there, `None` if the probe can't tell.
fn bash_continues(line: &str, dir: &std::path::Path) -> Option<bool> {
    // After `;`, `|` or `&` (and blanks), the next line starts a command
    // whether it is joined or not: nothing in what Bash runs shows which.
    let before = line.trim_end_matches('\\').trim_end_matches([' ', '\t']);
    if before.ends_with([';', '|', '&']) {
        return None;
    }
    let script = format!("trap 'printf \"<%s>\\n\" \"$BASH_COMMAND\"' DEBUG\n{line}\necho __M__\n");
    let mut child = Command::new(bash())
        .args(["--norc", "--noprofile", "-s"])
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("bash runs");
    child
        .stdin
        .take()
        .expect("piped")
        .write_all(script.as_bytes())
        .expect("bash reads its script");
    let out = child.wait_with_output().expect("bash ends");
    let stderr = String::from_utf8_lossy(&out.stderr);
    if stderr.contains("syntax error") || stderr.contains("unexpected EOF") {
        return None;
    }
    let ended = String::from_utf8_lossy(&out.stdout)
        .lines()
        .any(|l| l == "<echo __M__>");
    Some(!ended)
}

/// A directory for one test's probes (a line may redirect into a file).
fn scratch(test: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "teleprompt-continuation-{test}-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("scratch directory");
    dir
}

/// The cases the lexer's unit tests name, and the probes they came from.
const NAMED: &[&str] = &[
    "echo a \\",
    "echo a \\\\",
    "echo a \\\\\\",
    "echo a \\ ",
    "echo 'a' \\",
    "echo $'a\\'' \\",
    "# note \\",
    "echo a # note \\",
    "echo a;#x \\",
    "echo a|#x \\",
    "echo a&#x \\",
    "echo a#b \\",
    "x=#a \\",
    "echo $# \\",
    "echo ${#x} \\",
    "echo {a,#b} \\",
    "echo a\\#b \\",
    "echo \"a#\" \\",
    "echo $(echo a)#b \\",
    "echo $((1#1)) \\",
    "(echo a)#b \\",
    "echo `echo a` #b \\",
];

#[test]
fn the_named_cases_agree_with_bash() {
    let dir = scratch("named");
    let mut disagree = Vec::new();
    for line in NAMED {
        if let Some(bash) = bash_continues(line, &dir) {
            if bash != continues(line) {
                disagree.push(format!("{line:?}: bash {bash}, lexer {}", !bash));
            }
        }
    }
    std::fs::remove_dir_all(&dir).ok();
    assert!(disagree.is_empty(), "{disagree:#?}");
}

/// A small deterministic generator (xorshift), so a failure reproduces.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// Mostly complete constructs, so that most lines are valid Bash; single
/// characters, rarer, for the unbalanced and the odd.
const PIECES: &[&str] = &[
    "a",
    "a",
    " ",
    " ",
    " ",
    "\t",
    "#",
    "#",
    " #",
    "a#b",
    "=",
    ",",
    "$",
    "$#",
    "\\#",
    "\\ ",
    "\\\\",
    "'a'",
    "'a\\'",
    "'#'",
    "\"a\"",
    "\"a\\\"\"",
    "\"#\"",
    "\"$(a)\"",
    "$'a'",
    "$'a\\''",
    "$'\\\\'",
    "$\"a\"",
    "$(a)",
    "$(a #b\n)",
    "${a}",
    "${#a}",
    "${a:-#}",
    "$((1))",
    "$((1#1))",
    "`a`",
    "(a)",
    "{a,b}",
    "{a,#b}",
    ";",
    "|",
    "&",
    ">",
    "'",
    "\"",
    "(",
    ")",
    "{",
    "}",
    "`",
];

#[test]
fn generated_lines_agree_with_bash() {
    let dir = scratch("generated");
    let mut rng = Rng(0x7e1e_9a0b_5eed_1234);
    let (mut agreed, mut skipped, mut joined) = (0, 0, 0);
    let mut disagree = Vec::new();
    for _ in 0..3000 {
        let mut line = String::from("echo ");
        for _ in 0..rng.below(10) {
            line.push_str(PIECES[rng.below(PIECES.len())]);
        }
        for _ in 0..=rng.below(3) {
            line.push('\\');
        }
        match bash_continues(&line, &dir) {
            None => skipped += 1,
            Some(bash) if bash == continues(&line) => {
                agreed += 1;
                joined += usize::from(bash);
            }
            Some(bash) => disagree.push(format!("{line:?}: bash {bash}")),
        }
    }
    std::fs::remove_dir_all(&dir).ok();
    eprintln!(
        "{agreed} agreed ({joined} joined), {skipped} skipped, {} disagreed",
        disagree.len()
    );
    assert!(
        disagree.is_empty(),
        "{} disagreements ({agreed} agreed, {skipped} skipped): {disagree:#?}",
        disagree.len()
    );
    // The comparison must have covered both answers, and most lines.
    assert!(
        agreed >= 1500 && joined >= 300 && agreed - joined >= 300,
        "too few comparisons: {agreed} agreed ({joined} joined), {skipped} skipped"
    );
}
