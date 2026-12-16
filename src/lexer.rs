// SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
//
// SPDX-License-Identifier: MIT

//! Where Bash's quoting and comments put a command's text. The script's
//! reader needs one answer from it: whether a line ends in a continuing
//! backslash (docs/specs/0001-teleprompt.md S2). Bash's rule, followed here
//! and tested against Bash itself (tests/continuation.rs): the text ends in
//! an unescaped `\`, outside single quotes, `$'…'` and comments. A comment
//! starts at a `#` that begins a token: at the start, or after a blank or
//! one of `| & ; ( ) < >` (Bash's `read_token`, once blanks are skipped).
//!
//! Not modeled, as no one-line command depends on them: here-document
//! bodies, and a `case` pattern's `)` inside `$(…)`.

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
    let chars: Vec<char> = text.chars().collect();
    let mut stack = vec![Ctx::Command(Nest::Top)];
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
                return ctx != Ctx::AnsiC;
            }
            // Backslash-newline vanishes, leaving the token as it was; any
            // other escape is part of a word.
            if matches!(ctx, Ctx::Command(_)) && next != Some('\n') {
                token_start = false;
            }
            i += 2;
            continue;
        }

        if let Some((width, inner)) = opening(&chars, i, ctx, token_start) {
            stack.push(inner);
            token_start = matches!(inner, Ctx::Command(_));
            i += width;
            continue;
        }

        match ctx {
            Ctx::Comment => {
                if c == '\n' {
                    stack.pop();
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
    }
    false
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

    #[test]
    fn earlier_lines_carry_their_state() {
        assert!(continues("echo \"a \\\nb\" \\"));
        assert!(!continues("echo 'a \\\nb \\"));
        // Backslash-newline joins the token: `a#b`, no comment.
        assert!(continues("echo a\\\n#b \\"));
    }
}
