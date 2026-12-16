// SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
//
// SPDX-License-Identifier: MIT

//! Where Bash's quoting and comments put a command's text. Two answers
//! (docs/specs/0001-teleprompt.md S2): whether a line ends in a continuing
//! backslash, for the script's reader; where the comments are, for the
//! display (here-document bodies hold none). Bash's rule, followed here
//! and tested against Bash itself (tests/continuation.rs): the text ends in
//! an unescaped `\`, outside single quotes, `$'…'` and comments. A comment
//! starts at a `#` that begins a token: at the start, or after a blank or
//! one of `| & ; ( ) < >` (Bash's `read_token`, once blanks are skipped).
//!
//! Not modeled: a `case` pattern's `)` inside `$(…)`; here-document bodies
//! for the continuation rule (no one-line command has one).

/// Where the lexer is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ctx {
    /// Command text: the top level (`Top`), `$(…)`, `<(…)` and `>(…)`
    /// (`Substitution`), or a subshell's `(…)` (`Subshell`).
    Command(Nest),
    Single,
    AnsiC,
    Double,
    Backquote,
    /// `${…}`.
    Brace,
    /// `$((…))`, with its depth of inner parentheses.
    Arith(u32),
    /// From `#` to the end of the line.
    Comment,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Nest {
    Top,
    Substitution,
    Subshell,
}

/// Whether `text` (a command's lines so far, joined with newlines) ends in
/// a backslash that continues it onto the next line, as Bash reads it.
pub fn continues(text: &str) -> bool {
    scan(text, false).continues
}

/// The comment parts of `text`, as byte ranges: what S2 shows in another
/// color. Here-document bodies hold none. Display only: a wrong range
/// never changes what runs.
pub fn comments(text: &str) -> Vec<std::ops::Range<usize>> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let byte = |i: usize| chars.get(i).map_or(text.len(), |&(b, _)| b);
    scan(text, true)
        .comments
        .into_iter()
        .map(|(a, b)| byte(a)..byte(b))
        .collect()
}

struct Scan {
    continues: bool,
    /// Character ranges.
    comments: Vec<(usize, usize)>,
}

/// A here-document announced on the current line: its delimiter, and
/// whether its lines' leading tabs are stripped (`<<-`).
struct HereDoc {
    delimiter: String,
    strip_tabs: bool,
}

/// The delimiter word after `<<` or `<<-` at `i`: its text with quotes and
/// backslashes removed, and where it ends.
fn here_word(chars: &[char], mut i: usize) -> (String, usize) {
    while matches!(chars.get(i), Some(' ' | '\t')) {
        i += 1;
    }
    let mut word = String::new();
    while let Some(&c) = chars.get(i) {
        match c {
            ' ' | '\t' | '\n' | ';' | '&' | '|' | '<' | '>' | '(' | ')' => break,
            '\'' | '"' => {
                i += 1;
                while let Some(&q) = chars.get(i) {
                    i += 1;
                    if q == c {
                        break;
                    }
                    word.push(q);
                }
                continue;
            }
            '\\' => {
                if let Some(&n) = chars.get(i + 1) {
                    word.push(n);
                }
                i += 2;
                continue;
            }
            _ => word.push(c),
        }
        i += 1;
    }
    (word, i)
}

/// Skips the bodies of `pending` here-documents starting at `i` (the start
/// of a line); returns where the next line starts.
fn skip_bodies(chars: &[char], mut i: usize, pending: &mut Vec<HereDoc>) -> usize {
    for doc in pending.drain(..) {
        while i < chars.len() {
            let end = (i..chars.len())
                .find(|&k| chars[k] == '\n')
                .unwrap_or(chars.len());
            let line: String = chars[i..end].iter().collect();
            let line = if doc.strip_tabs {
                line.trim_start_matches('\t')
            } else {
                &line
            };
            i = (end + 1).min(chars.len());
            if line == doc.delimiter {
                break;
            }
        }
    }
    i
}

/// Bash's reading of `text`: where it continues, where its comments are;
/// here-document bodies modeled if `heredocs` (for the comments: the
/// continuation rule is the one tested against Bash, which doesn't need
/// them).
fn scan(text: &str, heredocs: bool) -> Scan {
    let chars: Vec<char> = text.chars().collect();
    let mut stack = vec![Ctx::Command(Nest::Top)];
    let mut comments = Vec::new();
    let mut comment_start = 0;
    let mut pending: Vec<HereDoc> = Vec::new();
    // In command text: whether the next character begins a token.
    let mut token_start = true;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        let ctx = *stack.last().expect("the bottom context is never popped");

        // A backslash: the last character decides; otherwise it escapes the
        // next one (in a comment or single quotes, it is a plain character).
        if c == '\\' && !matches!(ctx, Ctx::Comment | Ctx::Single) {
            if next.is_none() {
                return Scan {
                    continues: ctx != Ctx::AnsiC,
                    comments,
                };
            }
            // Backslash-newline vanishes, leaving the token as it was; any
            // other escape is part of a word.
            if matches!(ctx, Ctx::Command(_)) && next != Some('\n') {
                token_start = false;
            }
            i += 2;
            continue;
        }

        // A here-document's operator, in command text (not `<<<`).
        if heredocs
            && matches!(ctx, Ctx::Command(_))
            && c == '<'
            && next == Some('<')
            && chars.get(i + 2) != Some(&'<')
        {
            let strip_tabs = chars.get(i + 2) == Some(&'-');
            let (delimiter, after) = here_word(&chars, i + 2 + usize::from(strip_tabs));
            if !delimiter.is_empty() {
                pending.push(HereDoc {
                    delimiter,
                    strip_tabs,
                });
            }
            token_start = false;
            i = after;
            continue;
        }

        if let Some((width, inner)) = opening(&chars, i, ctx, token_start) {
            stack.push(inner);
            if inner == Ctx::Comment {
                comment_start = i;
            }
            token_start = matches!(inner, Ctx::Command(_));
            i += width;
            continue;
        }

        match ctx {
            Ctx::Comment => {
                if c == '\n' {
                    stack.pop();
                    comments.push((comment_start, i));
                    token_start = true;
                }
            }
            Ctx::Single | Ctx::AnsiC if c == '\'' => {
                stack.pop();
                token_start = false;
            }
            Ctx::Double if c == '"' => {
                stack.pop();
                token_start = false;
            }
            Ctx::Backquote if c == '`' => {
                stack.pop();
                token_start = false;
            }
            Ctx::Brace if c == '}' => {
                stack.pop();
                token_start = false;
            }
            Ctx::Arith(depth) => match c {
                '(' => *stack.last_mut().expect("in arith") = Ctx::Arith(depth + 1),
                ')' if depth > 0 => *stack.last_mut().expect("in arith") = Ctx::Arith(depth - 1),
                ')' if next == Some(')') => {
                    stack.pop();
                    token_start = false;
                    i += 1;
                }
                _ => {}
            },
            Ctx::Command(nest) => match c {
                ' ' | '\t' | '\n' | '|' | '&' | ';' | '<' | '>' => token_start = true,
                ')' if nest != Nest::Top => {
                    stack.pop();
                    // `$(…)` ends inside a word; a subshell's `)` is an
                    // operator, after which a token starts.
                    token_start = nest == Nest::Subshell;
                }
                ')' => token_start = true,
                _ => token_start = false,
            },
            _ => {}
        }
        i += 1;
        // A line ended in command text: the here-documents it announced
        // follow.
        if c == '\n' && !pending.is_empty() && matches!(stack.last(), Some(Ctx::Command(_))) {
            i = skip_bodies(&chars, i, &mut pending);
        }
    }
    if stack.last() == Some(&Ctx::Comment) {
        comments.push((comment_start, chars.len()));
    }
    Scan {
        continues: false,
        comments,
    }
}

/// What opens at `i` in context `ctx`, if anything: its width and the
/// context it opens.
fn opening(chars: &[char], i: usize, ctx: Ctx, token_start: bool) -> Option<(usize, Ctx)> {
    let at = |k: usize| chars.get(i + k).copied();
    let command = matches!(ctx, Ctx::Command(_));
    // Substitutions open in command text and in the expanding contexts.
    let expanding = command || matches!(ctx, Ctx::Double | Ctx::Brace | Ctx::Backquote);
    match (at(0)?, at(1), at(2)) {
        ('#', _, _) if command && token_start => Some((1, Ctx::Comment)),
        ('$', Some('('), Some('(')) if expanding => Some((3, Ctx::Arith(0))),
        ('$', Some('('), _) if expanding => Some((2, Ctx::Command(Nest::Substitution))),
        ('$', Some('{'), _) if expanding => Some((2, Ctx::Brace)),
        ('$', Some('\''), _) if command || ctx == Ctx::Brace => Some((2, Ctx::AnsiC)),
        ('$', Some('"'), _) if command || ctx == Ctx::Brace => Some((2, Ctx::Double)),
        ('`', _, _) if expanding && ctx != Ctx::Backquote => Some((1, Ctx::Backquote)),
        ('<' | '>', Some('('), _) if command => Some((2, Ctx::Command(Nest::Substitution))),
        ('(', _, _) if command => Some((1, Ctx::Command(Nest::Subshell))),
        ('\'', _, _) if command || ctx == Ctx::Brace => Some((1, Ctx::Single)),
        ('"', _, _) if command || ctx == Ctx::Brace => Some((1, Ctx::Double)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::continues;

    #[test]
    fn a_final_backslash_continues() {
        assert!(continues("echo a \\"));
        assert!(continues("echo a\\"));
        assert!(continues("\\"));
    }

    #[test]
    fn an_escaped_backslash_does_not() {
        assert!(!continues("echo a \\\\"));
        assert!(continues("echo a \\\\\\"));
    }

    #[test]
    fn spaces_after_the_backslash_end_the_line() {
        assert!(!continues("echo a \\ "));
        assert!(!continues("echo a \\\t"));
    }

    #[test]
    fn single_quotes_and_ansi_c_quotes_hold_it() {
        assert!(!continues("echo 'a\\"));
        assert!(!continues("echo $'a\\"));
        assert!(continues("echo 'a' \\"));
        assert!(continues("echo $'a\\'' \\"));
    }

    #[test]
    fn double_quotes_and_expansions_do_not() {
        assert!(continues("echo \"a\\"));
        assert!(continues("echo ${x:-a\\"));
        assert!(continues("echo $(echo a \\"));
        assert!(continues("echo `echo a\\"));
    }

    #[test]
    fn a_comment_holds_it() {
        assert!(!continues("# note \\"));
        assert!(!continues("echo a # note \\"));
        assert!(!continues("echo a;#x \\"));
        assert!(!continues("echo a|#x \\"));
        assert!(!continues("echo a>#b \\"));
        assert!(!continues("echo $(echo a # c ) \\"));
    }

    #[test]
    fn a_hash_inside_a_word_is_not_a_comment() {
        assert!(continues("echo a#b \\"));
        assert!(continues("x=#a \\"));
        assert!(continues("echo $# \\"));
        assert!(continues("echo ${#x} \\"));
        assert!(continues("echo {a,#b} \\"));
        assert!(continues("echo a\\#b \\"));
        assert!(continues("echo \"a#\" \\"));
        assert!(continues("echo $(echo a)#b \\"));
        assert!(continues("echo $((1#1)) \\"));
    }

    #[test]
    fn a_subshell_ends_before_an_operator() {
        assert!(!continues("(echo a)#b \\"));
    }

    fn commented(text: &str) -> Vec<&str> {
        super::comments(text)
            .into_iter()
            .map(|r| &text[r])
            .collect()
    }

    #[test]
    fn comments_are_found_as_bash_reads_them() {
        assert_eq!(commented("echo a # note"), ["# note"]);
        assert_eq!(commented("# only"), ["# only"]);
        assert_eq!(
            commented("echo a#b ${#x} '#' \"#\" \\# $#"),
            Vec::<&str>::new()
        );
        assert_eq!(commented("a # one\nb # two"), ["# one", "# two"]);
        assert_eq!(commented("echo é # café"), ["# café"]);
    }

    #[test]
    fn here_document_bodies_hold_no_comments() {
        let text =
            "cat > c.yaml <<'EOF' # the file\nname: demo\n# not a step\nEOF\necho done # after";
        assert_eq!(commented(text), ["# the file", "# after"]);
        let text = "cat <<-END\n\t# body\n\tEND\n# after";
        assert_eq!(commented(text), ["# after"]);
        let text = "cat <<A <<\"B\"\n# a\nA\n# b\nB\n# c";
        assert_eq!(commented(text), ["# c"]);
        // A here-string is not one.
        assert_eq!(commented("cat <<< x # c"), ["# c"]);
    }

    #[test]
    fn earlier_lines_carry_their_state() {
        assert!(continues("echo \"a \\\nb\" \\"));
        assert!(!continues("echo 'a \\\nb \\"));
        // Backslash-newline joins the token: `a#b`, no comment.
        assert!(continues("echo a\\\n#b \\"));
    }
}
