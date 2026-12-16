// SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
//
// SPDX-License-Identifier: MIT

//! The script (deck): a valid Bash file, split into teleprompt's commands,
//! and written back (docs/specs/0001-teleprompt.md S2).
//!
//! - One command per line; a line ending in a continuing `\` (Bash's rule,
//!   `lexer::continues`) continues on the next. A fence line in a
//!   continuation is part of it, as Bash reads it (`echo a \` then `#}` is
//!   `echo a #}`).
//! - A block: the lines between `#{` and `#}` (or longer fences, `#{{` to
//!   `#}}`), whatever they hold.
//! - Blank and comment-only lines are commands; a first line starting with
//!   `#!` is not, and is kept.
//! - A command's text is its lines as written, joined with newlines.

use std::fmt;
use std::path::{Path, PathBuf};

use crate::lexer;

/// A loaded script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Script {
    /// The `#!` line, without its newline, if the file starts with one.
    pub shebang: Option<String>,
    pub commands: Vec<Command>,
}

/// One command: what runs, exactly, and where it starts in the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    /// Its lines, joined with newlines, without a final newline; a block's
    /// text is the lines between its fences.
    pub text: String,
    /// The line it starts on (1-based): a block's, its opening fence.
    pub line: usize,
}

/// Why a file can't be loaded; teleprompt doesn't start (exit 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadError {
    /// A UTF-8 byte-order mark at the start.
    ByteOrderMark,
    /// A NUL byte: no Bash string can hold one.
    Nul {
        line: usize,
    },
    NotUtf8 {
        line: usize,
    },
    /// Windows line endings.
    Crlf {
        line: usize,
    },
    /// A block opened and never closed: the opening fence's line.
    Unclosed {
        line: usize,
        fence: String,
    },
    /// A closing fence with no block open.
    StrayClose {
        line: usize,
    },
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::ByteOrderMark => write!(
                f,
                "line 1: the file starts with a UTF-8 byte-order mark, which Bash would read as part \
                 of the first command; remove it (e.g. sed -i '1s/^\\xEF\\xBB\\xBF//' FILE)"
            ),
            LoadError::Nul { line } => write!(
                f,
                "line {line}: a NUL byte, which no Bash string can hold"
            ),
            LoadError::NotUtf8 { line } => write!(f, "line {line}: not UTF-8"),
            LoadError::Crlf { line } => write!(
                f,
                "line {line}: Windows line endings (CRLF); convert the file with dos2unix"
            ),
            LoadError::Unclosed { line, fence } => {
                let close = closing(fence.len() - 1);
                write!(f, "line {line}: the block opened by {fence} is never closed by {close}")
            }
            LoadError::StrayClose { line } => {
                write!(f, "line {line}: a closing fence with no block open")
            }
        }
    }
}

impl std::error::Error for LoadError {}

/// A fence line: `#` and n braces, spaces and tabs around. Returns
/// `Some((true, n))` for an opening fence, `Some((false, n))` for a
/// closing one.
fn fence(line: &str) -> Option<(bool, usize)> {
    let body = line.trim_matches([' ', '\t']).strip_prefix('#')?;
    let n = body.len();
    if n == 0 {
        return None;
    }
    if body.bytes().all(|b| b == b'{') {
        Some((true, n))
    } else if body.bytes().all(|b| b == b'}') {
        Some((false, n))
    } else {
        None
    }
}

fn opening(n: usize) -> String {
    format!("#{}", "{".repeat(n))
}

fn closing(n: usize) -> String {
    format!("#{}", "}".repeat(n))
}

/// The line on which byte `offset` lies (1-based).
fn line_of(bytes: &[u8], offset: usize) -> usize {
    1 + bytes[..offset].iter().filter(|&&b| b == b'\n').count()
}

/// Loads a script from its bytes. Either the whole file loads, or nothing
/// does.
pub fn parse(bytes: &[u8]) -> Result<Script, LoadError> {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Err(LoadError::ByteOrderMark);
    }
    if let Some(at) = bytes.iter().position(|&b| b == 0) {
        return Err(LoadError::Nul {
            line: line_of(bytes, at),
        });
    }
    let text = std::str::from_utf8(bytes).map_err(|e| LoadError::NotUtf8 {
        line: line_of(bytes, e.valid_up_to()),
    })?;
    if let Some(at) = text.find("\r\n") {
        return Err(LoadError::Crlf {
            line: line_of(bytes, at),
        });
    }

    let mut lines: Vec<&str> = text.split('\n').collect();
    // A final newline ends the last line; it doesn't start another.
    if lines.last() == Some(&"") {
        lines.pop();
    }

    let mut shebang = None;
    let mut first = 0;
    if lines.first().is_some_and(|l| l.starts_with("#!")) {
        shebang = Some(lines[0].to_string());
        first = 1;
    }

    let mut commands = Vec::new();
    let mut i = first;
    while i < lines.len() {
        let start = i + 1;
        match fence(lines[i]) {
            Some((true, n)) => {
                let close = (i + 1..lines.len()).find(|&k| fence(lines[k]) == Some((false, n)));
                let Some(end) = close else {
                    return Err(LoadError::Unclosed {
                        line: start,
                        fence: opening(n),
                    });
                };
                commands.push(Command {
                    text: lines[i + 1..end].join("\n"),
                    line: start,
                });
                i = end + 1;
            }
            Some((false, _)) => return Err(LoadError::StrayClose { line: start }),
            None => {
                let mut text = lines[i].to_string();
                i += 1;
                while lexer::continues(&text) && i < lines.len() {
                    text.push('\n');
                    text.push_str(lines[i]);
                    i += 1;
                }
                commands.push(Command { text, line: start });
            }
        }
    }
    Ok(Script { shebang, commands })
}

/// How a command is written back.
#[derive(Debug, PartialEq, Eq)]
enum Form {
    /// As its line, or its continued lines.
    Lines,
    /// Between fences of this many braces.
    Block(usize),
}

/// The form that reads back as the same command: lines when they would,
/// else a block with the shortest fence none of its lines closes.
fn form(text: &str, first: bool) -> Form {
    let lines: Vec<&str> = text.split('\n').collect();
    let reads_back = fence(lines[0]).is_none()
        && !(first && lines[0].starts_with("#!"))
        && (1..=lines.len()).all(|k| lexer::continues(&lines[..k].join("\n")) == (k < lines.len()));
    if reads_back {
        return Form::Lines;
    }
    let n = (1..)
        .find(|&n| lines.iter().all(|l| fence(l) != Some((false, n))))
        .expect("some fence is longer than every line");
    Form::Block(n)
}

/// Writes a script back (S7's save): each command in the form that reads
/// back as the same command; `parse(render(s)) == s` but for the commands'
/// line numbers.
pub fn render(script: &Script) -> String {
    let mut out = String::new();
    if let Some(line) = &script.shebang {
        out.push_str(line);
        out.push('\n');
    }
    for (k, command) in script.commands.iter().enumerate() {
        let first = k == 0 && script.shebang.is_none();
        match form(&command.text, first) {
            Form::Lines => {
                out.push_str(&command.text);
                out.push('\n');
            }
            Form::Block(n) => {
                out.push_str(&opening(n));
                out.push('\n');
                out.push_str(&command.text);
                out.push('\n');
                out.push_str(&closing(n));
                out.push('\n');
            }
        }
    }
    out
}

/// The files beside a script, by its stem (`talk.sh` → `talk`): the init
/// file `talk.init`, and the splash `talk.splash` or `talk.splash.EXT`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Siblings {
    pub init: Option<PathBuf>,
    pub splash: Option<PathBuf>,
}

/// The script's siblings that exist. Among several `STEM.splash.EXT`, the
/// first by name, after a plain `STEM.splash`, so the choice is stable.
pub fn siblings(script: &Path) -> Siblings {
    let dir = match script.parent() {
        Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let Some(stem) = script.file_stem().and_then(|s| s.to_str()) else {
        return Siblings::default();
    };
    let init = dir.join(format!("{stem}.init"));
    let plain = dir.join(format!("{stem}.splash"));
    let splash = if plain.is_file() {
        Some(plain)
    } else {
        let prefix = format!("{stem}.splash.");
        let mut found: Vec<PathBuf> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_str()
                    .is_some_and(|n| n.starts_with(&prefix) && n.len() > prefix.len())
            })
            .map(|e| e.path())
            .filter(|p| p.is_file())
            .collect();
        found.sort();
        found.into_iter().next()
    };
    Siblings {
        init: init.is_file().then_some(init),
        splash,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str) -> Vec<String> {
        parse(src.as_bytes())
            .unwrap()
            .commands
            .into_iter()
            .map(|c| c.text)
            .collect()
    }

    #[test]
    fn one_command_per_line() {
        assert_eq!(texts("echo a\necho b\n"), ["echo a", "echo b"]);
        assert_eq!(texts("echo a\necho b"), ["echo a", "echo b"]);
    }

    #[test]
    fn blank_and_comment_lines_are_commands() {
        assert_eq!(
            texts("a\n\n# --- Part 2 ---\nb\n"),
            ["a", "", "# --- Part 2 ---", "b"]
        );
    }

    #[test]
    fn a_continued_line_takes_the_next() {
        assert_eq!(
            texts("echo a \\\n  b \\\n  c\nd\n"),
            ["echo a \\\n  b \\\n  c", "d"]
        );
        // Bash's rule: no continuation after a space, in quotes or a comment.
        assert_eq!(texts("echo a \\ \nb\n"), ["echo a \\ ", "b"]);
        assert_eq!(texts("# note \\\nb\n"), ["# note \\", "b"]);
        assert_eq!(texts("echo 'a\\\nb\n"), ["echo 'a\\", "b"]);
    }

    #[test]
    fn a_continuation_at_the_end_ends_there() {
        assert_eq!(texts("echo a \\\n"), ["echo a \\"]);
    }

    #[test]
    fn a_fence_in_a_continuation_is_part_of_it() {
        assert_eq!(texts("echo a \\\n#}\nb\n"), ["echo a \\\n#}", "b"]);
    }

    #[test]
    fn a_block_is_one_command() {
        let src = "#{\ncat > c.yaml <<'EOF'\nname: demo\n# not a step\nEOF\n#}\necho done\n";
        assert_eq!(
            texts(src),
            [
                "cat > c.yaml <<'EOF'\nname: demo\n# not a step\nEOF",
                "echo done"
            ]
        );
        let script = parse(src.as_bytes()).unwrap();
        assert_eq!(script.commands[0].line, 1);
        assert_eq!(script.commands[1].line, 7);
    }

    #[test]
    fn fences_allow_blanks_around() {
        assert_eq!(texts("  #{ \t\na\nb\n\t#}  \n"), ["a\nb"]);
    }

    #[test]
    fn a_longer_fence_holds_a_shorter_one() {
        assert_eq!(texts("#{{\n#}\n#{\n#}}\n"), ["#}\n#{"]);
    }

    #[test]
    fn a_fence_needs_braces_alone() {
        assert_eq!(texts("#{ setup\n#}x\n#\n"), ["#{ setup", "#}x", "#"]);
    }

    #[test]
    fn the_shebang_is_kept_apart() {
        let script = parse(b"#!/usr/bin/env bash\necho a\n").unwrap();
        assert_eq!(script.shebang.as_deref(), Some("#!/usr/bin/env bash"));
        assert_eq!(script.commands.len(), 1);
        assert_eq!(script.commands[0].line, 2);
        // Only on the first line.
        assert_eq!(texts("echo a\n#!x\n"), ["echo a", "#!x"]);
    }

    #[test]
    fn an_empty_file_has_no_commands() {
        assert_eq!(texts(""), Vec::<String>::new());
    }

    #[test]
    fn errors_name_their_line() {
        let err = |src: &[u8]| parse(src).unwrap_err();
        assert_eq!(
            err(b"a\n#{\nb\n"),
            LoadError::Unclosed {
                line: 2,
                fence: "#{".into()
            }
        );
        assert_eq!(
            err(b"#{{\nb\n#}\n"),
            LoadError::Unclosed {
                line: 1,
                fence: "#{{".into()
            }
        );
        assert_eq!(err(b"a\n#}\n"), LoadError::StrayClose { line: 2 });
        assert_eq!(err(b"a\nb\0\n"), LoadError::Nul { line: 2 });
        assert_eq!(err(b"a\n\nb\xff\n"), LoadError::NotUtf8 { line: 3 });
        assert_eq!(err(b"a\nb\r\nc\n"), LoadError::Crlf { line: 2 });
        assert_eq!(err(b"\xEF\xBB\xBFecho a\n"), LoadError::ByteOrderMark);
    }

    #[test]
    fn error_messages_say_what_to_do() {
        let msg = |src: &[u8]| parse(src).unwrap_err().to_string();
        assert!(msg(b"a\r\n").contains("dos2unix"));
        assert!(msg(b"#{{\n").contains("never closed by #}}"));
        assert!(msg(b"\xEF\xBB\xBF").contains("byte-order mark"));
    }

    #[test]
    fn a_lone_carriage_return_is_text() {
        assert_eq!(texts("echo a\rb\n"), ["echo a\rb"]);
    }

    fn round_trip(commands: &[&str], shebang: Option<&str>) -> String {
        let script = Script {
            shebang: shebang.map(String::from),
            commands: commands
                .iter()
                .map(|t| Command {
                    text: t.to_string(),
                    line: 0,
                })
                .collect(),
        };
        let saved = render(&script);
        let loaded = parse(saved.as_bytes()).unwrap();
        assert_eq!(loaded.shebang, script.shebang, "{saved}");
        let back: Vec<&str> = loaded.commands.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(back, commands, "{saved}");
        saved
    }

    #[test]
    fn saving_uses_the_plainest_form() {
        assert_eq!(round_trip(&["echo a", "", "# c"], None), "echo a\n\n# c\n");
        assert_eq!(round_trip(&["echo a \\\n  b"], None), "echo a \\\n  b\n");
        assert_eq!(
            round_trip(&["for i in 1 2; do\n  echo $i\ndone"], None),
            "#{\nfor i in 1 2; do\n  echo $i\ndone\n#}\n"
        );
    }

    #[test]
    fn saving_picks_the_shortest_safe_fence() {
        assert_eq!(round_trip(&["a\n#}\nb"], None), "#{{\na\n#}\nb\n#}}\n");
        assert_eq!(
            round_trip(&["a\n#}\n#}}"], None),
            "#{{{\na\n#}\n#}}\n#}}}\n"
        );
    }

    #[test]
    fn saving_blocks_what_would_read_back_otherwise() {
        // A one-line command ending in a continuing backslash.
        assert_eq!(
            round_trip(&["echo a \\", "b"], None),
            "#{\necho a \\\n#}\nb\n"
        );
        // Fences.
        assert_eq!(
            round_trip(&["#{", "#}}"], None),
            "#{\n#{\n#}\n#{\n#}}\n#}\n"
        );
        // A first command that would read back as the shebang.
        assert_eq!(round_trip(&["#!x", "#!y"], None), "#{\n#!x\n#}\n#!y\n");
        assert_eq!(
            round_trip(&["#!x"], Some("#!/bin/bash")),
            "#!/bin/bash\n#!x\n"
        );
        // Lines that continue, then one that also does.
        round_trip(&["echo a \\\nb \\"], None);
    }

    #[test]
    fn siblings_by_stem() {
        let dir = std::env::temp_dir().join(format!("teleprompt-siblings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("talk.sh");
        assert_eq!(siblings(&script), Siblings::default());
        std::fs::write(dir.join("talk.init"), "").unwrap();
        std::fs::write(dir.join("talk.splash.txt"), "").unwrap();
        std::fs::write(dir.join("talk.splash.png"), "").unwrap();
        std::fs::write(dir.join("other.init"), "").unwrap();
        let found = siblings(&script);
        assert_eq!(found.init, Some(dir.join("talk.init")));
        assert_eq!(found.splash, Some(dir.join("talk.splash.png")));
        std::fs::write(dir.join("talk.splash"), "").unwrap();
        assert_eq!(siblings(&script).splash, Some(dir.join("talk.splash")));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
