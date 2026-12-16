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

/// What a character is, for syntax coloring (D11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Plain,
    Comment,
    /// Quoted text and here-document bodies.
    String,
    /// `$x`, `${…}`, the delimiters of `$(…)` and `$((…))`, backquotes.
    Expansion,
    /// `if`, `then`, `for`, … in command position.
    Keyword,
    /// The first word of a simple command.
    Command,
    /// `|`, `&&`, `;`, `>`, `<<`, … and a subshell's parentheses.
    Operator,
    /// A backslash that ends a continued line.
    Continuation,
}

/// The syntax kinds of `text`, as runs: (byte range, kind), covering it
/// all, in order. Display only (D11).
pub fn kinds(text: &str) -> Vec<(std::ops::Range<usize>, Kind)> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut paint = vec![Kind::Plain; chars.len()];
    scan_painting(text, true, Some(&mut paint));
    let mut runs: Vec<(std::ops::Range<usize>, Kind)> = Vec::new();
    for (k, &(byte, c)) in chars.iter().enumerate() {
        let end = byte + c.len_utf8();
        match runs.last_mut() {
            Some((range, kind)) if *kind == paint[k] => range.end = end,
            _ => runs.push((byte..end, paint[k])),
        }
    }
    runs
}

/// Words that are keywords in command position, and whether a command
/// may follow them directly.
const KEYWORDS: &[(&str, bool)] = &[
    ("if", true),
    ("then", true),
    ("else", true),
    ("elif", true),
    ("fi", false),
    ("for", false),
    ("select", false),
    ("while", true),
    ("until", true),
    ("do", true),
    ("done", false),
    ("case", false),
    ("esac", false),
    ("in", false),
    ("function", true),
    ("time", true),
    ("coproc", true),
    ("!", true),
    ("{", true),
    ("}", false),
    ("[[", false),
    ("]]", false),
];

/// The words of command text, for coloring: where the current one starts,
/// whether it is still plain (no quote, expansion or escape), whether a
/// command name may come here, whether it is a redirection's file, and
/// after `for`, `select` or `case` (1: the name comes; 2: `in` may come).
struct Words {
    start: Option<usize>,
    plain: bool,
    command_position: bool,
    redirect_target: bool,
    after_loop: u8,
}

impl Words {
    /// The current word ends at `end`: paints it if it is a keyword or a
    /// command name.
    fn end(&mut self, chars: &[char], end: usize, mark: &mut dyn FnMut(usize, usize, Kind)) {
        let Some(start) = self.start.take() else {
            return;
        };
        let plain = std::mem::replace(&mut self.plain, true);
        let text: String = chars[start..end].iter().collect();
        let after_loop = std::mem::take(&mut self.after_loop);
        if self.redirect_target {
            self.redirect_target = false;
        } else if after_loop == 1 {
            self.after_loop = 2;
        } else if after_loop == 2 && plain && text == "in" {
            mark(start, end, Kind::Keyword);
        } else if self.command_position {
            match KEYWORDS.iter().find(|(k, _)| *k == text).filter(|_| plain) {
                Some(&(keyword, follows)) => {
                    mark(start, end, Kind::Keyword);
                    self.command_position = follows;
                    if matches!(keyword, "for" | "select" | "case") {
                        self.after_loop = 1;
                    }
                }
                // `x=1 cmd`: a command may still follow.
                None if is_assignment(&text) => {}
                None => {
                    if plain {
                        mark(start, end, Kind::Command);
                    }
                    self.command_position = false;
                }
            }
        }
    }
}

/// Whether `word` starts with an assignment's name and `=` (`x=`, `x+=`).
fn is_assignment(word: &str) -> bool {
    let Some(eq) = word.find('=') else {
        return false;
    };
    let name = word[..eq].strip_suffix('+').unwrap_or(&word[..eq]);
    let mut chars = name.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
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
    scan_painting(text, heredocs, None)
}

/// The kind each context gives what it reads.
fn context_kind(ctx: Ctx) -> Kind {
    match ctx {
        Ctx::Command(_) => Kind::Plain,
        Ctx::Single | Ctx::AnsiC | Ctx::Double => Kind::String,
        Ctx::Backquote | Ctx::Brace | Ctx::Arith(_) => Kind::Expansion,
        Ctx::Comment => Kind::Comment,
    }
}

/// The scan, painting each character's kind into `paint` if given.
fn scan_painting(text: &str, heredocs: bool, mut paint: Option<&mut Vec<Kind>>) -> Scan {
    let chars: Vec<char> = text.chars().collect();
    let mut mark = |from: usize, to: usize, kind: Kind| {
        if let Some(p) = paint.as_deref_mut() {
            for k in p.iter_mut().take(to.min(chars.len())).skip(from) {
                *k = kind;
            }
        }
    };
    let mut words = Words {
        start: None,
        plain: true,
        command_position: true,
        redirect_target: false,
        after_loop: 0,
    };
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
        mark(i, i + 1, context_kind(ctx));

        if matches!(ctx, Ctx::Command(_)) {
            let boundary = matches!(
                c,
                ' ' | '\t' | '\n' | '|' | '&' | ';' | '<' | '>' | '(' | ')'
            );
            if boundary {
                words.end(&chars, i, &mut mark);
            } else if token_start && words.start.is_none() && c != '#' {
                words.start = Some(i);
                words.plain = true;
            }
        }

        // `$name`, `$1`, `$?`…: an expansion, in command text and in double
        // quotes.
        if c == '$' && matches!(ctx, Ctx::Command(_) | Ctx::Double | Ctx::Brace) {
            let len = match next {
                Some(n) if n.is_ascii_alphabetic() || n == '_' => {
                    1 + chars[i + 1..]
                        .iter()
                        .take_while(|c| c.is_ascii_alphanumeric() || **c == '_')
                        .count()
                }
                Some(n) if n.is_ascii_digit() || "@*#?$!-".contains(n) => 2,
                _ => 0,
            };
            if len > 0 {
                mark(i, i + len, Kind::Expansion);
                words.plain = false;
                token_start = false;
                i += len;
                continue;
            }
        }

        // A backslash: the last character decides; otherwise it escapes the
        // next one (in a comment or single quotes, it is a plain character).
        if c == '\\' && !matches!(ctx, Ctx::Comment | Ctx::Single) {
            if next.is_none() {
                if ctx != Ctx::AnsiC {
                    mark(i, i + 1, Kind::Continuation);
                }
                words.end(&chars, i, &mut mark);
                return Scan {
                    continues: ctx != Ctx::AnsiC,
                    comments,
                };
            }
            if next == Some('\n') {
                mark(i, i + 1, Kind::Continuation);
            } else {
                mark(i, i + 2, context_kind(ctx));
                words.plain = false;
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
            mark(i, i + 2 + usize::from(strip_tabs), Kind::Operator);
            mark(i + 2 + usize::from(strip_tabs), after, Kind::String);
            words.end(&chars, i, &mut mark);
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
            let kind = match inner {
                Ctx::Command(Nest::Subshell) => Kind::Operator,
                Ctx::Command(Nest::Substitution) => Kind::Expansion,
                other => context_kind(other),
            };
            mark(i, i + width, kind);
            if inner == Ctx::Comment {
                comment_start = i;
            } else if matches!(inner, Ctx::Command(_)) {
                words.command_position = true;
                words.start = None;
            } else {
                words.plain = false;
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
                    mark(i, i + 2, Kind::Expansion);
                    token_start = false;
                    i += 1;
                }
                _ => {}
            },
            Ctx::Command(nest) => match c {
                ' ' | '\t' => token_start = true,
                '\n' | '|' | '&' | ';' => {
                    if c != '\n' {
                        mark(i, i + 1, Kind::Operator);
                    }
                    words.command_position = true;
                    token_start = true;
                }
                '<' | '>' => {
                    mark(i, i + 1, Kind::Operator);
                    words.redirect_target = true;
                    token_start = true;
                }
                ')' if nest != Nest::Top => {
                    stack.pop();
                    // `$(…)` ends inside a word; a subshell's `)` is an
                    // operator, after which a token starts.
                    mark(
                        i,
                        i + 1,
                        if nest == Nest::Subshell {
                            Kind::Operator
                        } else {
                            Kind::Expansion
                        },
                    );
                    token_start = nest == Nest::Subshell;
                    words.command_position = false;
                    words.plain = false;
                }
                ')' => {
                    mark(i, i + 1, Kind::Operator);
                    token_start = true;
                }
                _ => token_start = false,
            },
            _ => {}
        }
        i += 1;
        // A line ended in command text: the here-documents it announced
        // follow.
        if c == '\n' && !pending.is_empty() && matches!(stack.last(), Some(Ctx::Command(_))) {
            let body = i;
            i = skip_bodies(&chars, i, &mut pending);
            mark(body, i, Kind::String);
        }
    }
    if stack.last() == Some(&Ctx::Comment) {
        comments.push((comment_start, chars.len()));
    }
    if matches!(stack.last(), Some(Ctx::Command(_))) {
        words.end(&chars, chars.len(), &mut mark);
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

    use super::Kind;

    /// The pieces of `text` of `kind`, in order.
    fn painted(text: &str, kind: Kind) -> Vec<&str> {
        super::kinds(text)
            .into_iter()
            .filter(|(_, k)| *k == kind)
            .map(|(r, _)| &text[r])
            .collect()
    }

    #[test]
    fn the_runs_cover_the_text() {
        for text in [
            "",
            "echo a",
            "x=1 ls -l | grep 'a b' > out # c",
            "é ${x} $(ls) \\\nb",
        ] {
            let runs = super::kinds(text);
            let joined: String = runs.iter().map(|(r, _)| &text[r.clone()]).collect();
            assert_eq!(joined, text);
        }
    }

    #[test]
    fn command_names_and_keywords() {
        let text = "if grep -q x f; then echo yes; fi";
        assert_eq!(painted(text, Kind::Keyword), ["if", "then", "fi"]);
        assert_eq!(painted(text, Kind::Command), ["grep", "echo"]);
        // After an assignment, a command still comes.
        assert_eq!(painted("LC_ALL=C sort f", Kind::Command), ["sort"]);
        // An argument is not a command, even a keyword's word.
        assert_eq!(painted("echo if then", Kind::Command), ["echo"]);
        assert!(painted("echo if then", Kind::Keyword).is_empty());
        // After for, the variable; after do, a command.
        let text = "for i in 1 2; do echo $i; done";
        assert_eq!(painted(text, Kind::Keyword), ["for", "in", "do", "done"]);
        assert_eq!(painted(text, Kind::Command), ["echo"]);
        // Each command of a pipeline and a list.
        assert_eq!(
            painted("a | b && c; d", Kind::Command),
            ["a", "b", "c", "d"]
        );
        // Inside a substitution, and in a subshell.
        assert_eq!(
            painted("echo $(date); (cd /; ls)", Kind::Command),
            ["echo", "date", "cd", "ls"]
        );
        // A redirection's file is not a command.
        assert_eq!(painted("> out echo a", Kind::Command), ["echo"]);
    }

    #[test]
    fn strings_expansions_operators() {
        let text = "echo 'a b' \"c $x d\" $'e' ${y:-z} $1 $? >> f 2>&1 | wc";
        assert_eq!(
            painted(text, Kind::String),
            ["'a b'", "\"c ", " d\"", "$'e'"]
        );
        assert_eq!(
            painted(text, Kind::Expansion),
            ["$x", "${y:-z}", "$1", "$?"]
        );
        assert_eq!(painted(text, Kind::Operator), [">>", ">&", "|"]);
    }

    #[test]
    fn substitution_delimiters_are_expansions() {
        let text = "echo $(ls) $((1 + 2)) `pwd`";
        assert_eq!(
            painted(text, Kind::Expansion),
            ["$(", ")", "$((1 + 2))", "`pwd`"]
        );
    }

    #[test]
    fn here_documents_are_strings() {
        let text = "cat <<'EOF' > f\nname: demo\n# not a comment\nEOF\necho done";
        assert_eq!(
            painted(text, Kind::String),
            ["'EOF'", "name: demo\n# not a comment\nEOF\n"]
        );
        assert_eq!(painted(text, Kind::Comment), Vec::<&str>::new());
        assert_eq!(painted(text, Kind::Command), ["cat", "echo"]);
    }

    #[test]
    fn line_ending_backslashes_are_continuations() {
        let text = "printf '%s\\n' \\\n  one \\\n  two";
        assert_eq!(painted(text, Kind::Continuation), ["\\", "\\"]);
        // An escaped character is not one.
        assert!(painted("echo a\\ b", Kind::Continuation).is_empty());
        // At the very end, as it is being typed.
        assert_eq!(painted("echo a \\", Kind::Continuation), ["\\"]);
    }

    #[test]
    fn an_unclosed_quote_colors_the_rest() {
        assert_eq!(painted("echo 'abc def", Kind::String), ["'abc def"]);
    }

    #[test]
    fn earlier_lines_carry_their_state() {
        assert!(continues("echo \"a \\\nb\" \\"));
        assert!(!continues("echo 'a \\\nb \\"));
        // Backslash-newline joins the token: `a#b`, no comment.
        assert!(continues("echo a\\\n#b \\"));
    }
}
