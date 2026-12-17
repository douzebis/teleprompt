// SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
//
// SPDX-License-Identifier: MIT

//! The prompt and its keys (docs/specs/0001-teleprompt.md S3, S6; D2):
//! the current command in `rustyline`, cursor at its end, the deck's other
//! commands a key away.
//!
//! - The editor stays open while the presenter moves between commands, so
//!   that `rustyline` erases and redraws; a read ends only to run, save,
//!   quit, or cross `(end)` (whose prompt is another width).
//! - A command is swapped in through a history of one entry, the command
//!   to show (`Cmd::PreviousHistory`): `rustyline`'s history navigation
//!   swaps cleanly, cursor at the end, kill ring untouched (D2). Undo stops
//!   at the command as loaded.
//! - The prompt keeps its width within a read (`rustyline` measures it
//!   once): the index is padded.

use std::borrow::Cow;
use std::sync::{Arc, Mutex};

use rustyline::completion::{Completer, FilenameCompleter, Pair};
use rustyline::highlight::{CmdKind, Highlighter};
use rustyline::hint::Hinter;
use rustyline::history::{History, SearchDirection, SearchResult};
use rustyline::validate::Validator;
use rustyline::{
    Cmd, ConditionalEventHandler, Config, Context, Editor as Rustyline, Event, EventContext,
    EventHandler, ExternalPrinter, Helper, KeyCode, KeyEvent, Modifiers, RepeatCount,
};

use crate::lexer;

/// One command of the deck: its text as edited, and as last loaded or
/// saved (what Ctrl-C restores).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slot {
    pub text: String,
    pub saved: String,
}

#[derive(Debug, Clone)]
enum Undo {
    Deleted { at: usize, slot: Slot },
    Duplicated { at: usize },
}

/// The deck being presented: its commands, the current one (`len()` is
/// `(end)`), what Ctrl-X u can undo.
#[derive(Debug, Clone)]
pub struct Deck {
    pub slots: Vec<Slot>,
    pub index: usize,
    undo: Vec<Undo>,
}

impl Deck {
    pub fn new(commands: Vec<String>) -> Deck {
        Deck {
            slots: commands
                .into_iter()
                .map(|text| Slot {
                    saved: text.clone(),
                    text,
                })
                .collect(),
            index: 0,
            undo: Vec::new(),
        }
    }

    pub fn at_end(&self) -> bool {
        self.index >= self.slots.len()
    }

    /// The commands as they now stand.
    pub fn texts(&self) -> Vec<String> {
        self.slots.iter().map(|s| s.text.clone()).collect()
    }

    /// After a save: what is saved is what Ctrl-C restores.
    pub fn mark_saved(&mut self) {
        for slot in &mut self.slots {
            slot.saved = slot.text.clone();
        }
    }

    fn duplicate(&mut self, current: &str) {
        let i = self.index;
        self.slots[i].text = current.to_string();
        let copy = Slot {
            text: current.to_string(),
            saved: current.to_string(),
        };
        self.slots.insert(i + 1, copy);
        self.undo.push(Undo::Duplicated { at: i + 1 });
        self.index = i + 1;
    }

    fn delete(&mut self, current: &str) {
        let i = self.index;
        let mut slot = self.slots.remove(i);
        slot.text = current.to_string();
        self.undo.push(Undo::Deleted { at: i, slot });
        self.index = i.min(self.slots.len());
    }

    /// Undoes the last delete or duplicate; false if there is none.
    fn undo(&mut self, current: &str) -> bool {
        if !self.at_end() {
            self.slots[self.index].text = current.to_string();
        }
        match self.undo.pop() {
            Some(Undo::Deleted { at, slot }) => {
                self.slots.insert(at, slot);
                self.index = at;
                true
            }
            Some(Undo::Duplicated { at }) => {
                self.slots.remove(at);
                self.index = at.saturating_sub(1).min(self.slots.len());
                true
            }
            None => false,
        }
    }
}

/// Whether a command sends nothing to Bash: blank, or comments only (S2:
/// Enter moves past it, `$?` kept).
pub fn is_inert(text: &str) -> bool {
    let mut rest = text.to_string();
    for range in lexer::comments(text).into_iter().rev() {
        rest.replace_range(range, "");
    }
    rest.trim().is_empty()
}

/// What the prompt shows (S6).
#[derive(Debug, Clone)]
pub struct PromptInfo {
    /// The script's stem.
    pub name: String,
    /// The working directory as Bash has it, `~` for the home.
    pub cwd: String,
    /// The last command's status.
    pub status: i32,
}

/// The default prompt template (S6): `[talk:~/dir (3/42)]$ ` in gray.
pub const DEFAULT_PROMPT: &str = "{gray}[{name}:{cwd} ({index}/{count})]$ {reset}";
/// At `(end)`.
const END_PROMPT: &str = "{gray}[{name}:{cwd} (end)]$ {reset}";

const COLORS: &[(&str, &str)] = &[
    ("reset", "\x1b[0m"),
    ("bold", "\x1b[1m"),
    ("dim", "\x1b[2m"),
    ("gray", "\x1b[90m"),
    ("red", "\x1b[31m"),
    ("green", "\x1b[32m"),
    ("yellow", "\x1b[33m"),
    ("blue", "\x1b[34m"),
    ("magenta", "\x1b[35m"),
    ("cyan", "\x1b[36m"),
    ("white", "\x1b[37m"),
];

/// Checks a `--prompt` template: every `{…}` a known placeholder.
pub fn check_template(template: &str) -> Result<(), String> {
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let close = after
            .find('}')
            .ok_or_else(|| format!("unclosed {{ in the prompt template: {template:?}"))?;
        let name = &after[..close];
        let known = ["name", "cwd", "index", "count", "status"].contains(&name)
            || COLORS.iter().any(|(c, _)| *c == name);
        if !known {
            return Err(format!("unknown {{{name}}} in the prompt template"));
        }
        rest = &after[close + 1..];
    }
    Ok(())
}

/// The prompt, styled and plain (`rustyline` measures the plain one): the
/// index padded to the count's width, so moving keeps the width.
pub fn render_prompt(
    template: &str,
    info: &PromptInfo,
    index: usize,
    count: usize,
) -> (String, String) {
    let width = count.to_string().len();
    let values = [
        ("name", info.name.clone()),
        ("cwd", info.cwd.clone()),
        ("index", format!("{:>width$}", index + 1)),
        ("count", count.to_string()),
        ("status", info.status.to_string()),
    ];
    let (mut styled, mut plain) = (String::new(), String::new());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        styled.push_str(&rest[..open]);
        plain.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            break;
        };
        let name = &after[..close];
        if let Some((_, v)) = values.iter().find(|(k, _)| *k == name) {
            styled.push_str(v);
            plain.push_str(v);
        } else if let Some((_, code)) = COLORS.iter().find(|(k, _)| *k == name) {
            styled.push_str(code);
        }
        rest = &after[close + 1..];
    }
    styled.push_str(rest);
    plain.push_str(rest);
    (styled, plain)
}

/// Typeahead (S5's handover) applied to the next command: its text, the
/// command to show, and whether an Enter among it runs that line at once,
/// with what follows the Enter. Keys that aren't text are dropped: the
/// editor takes keys only from the terminal.
pub fn apply_typeahead(command: &str, typeahead: &[u8]) -> (String, bool, Vec<u8>) {
    let (line, enter, rest) = match typeahead.iter().position(|&b| b == b'\n' || b == b'\r') {
        Some(at) => (&typeahead[..at], true, typeahead[at + 1..].to_vec()),
        None => (typeahead, false, Vec::new()),
    };
    let text = String::from_utf8_lossy(line);
    let mut out = command.to_string();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            // An escape sequence (an arrow, a function key): dropped whole.
            if chars.peek() == Some(&'[') || chars.peek() == Some(&'O') {
                chars.next();
                while let Some(&n) = chars.peek() {
                    chars.next();
                    if ('@'..='~').contains(&n) {
                        break;
                    }
                }
            }
            continue;
        }
        if !c.is_control() {
            out.push(c);
        }
    }
    (out, enter, rest)
}

/// Why a read ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Enter: run this text (the current command as edited, or a command
    /// typed at `(end)`).
    Run(String),
    /// Ctrl-S.
    Save,
    /// Ctrl-D at the end of the line, or on an empty one.
    Quit,
    /// Moved into or out of `(end)`, or the count changed width: read
    /// again with the other prompt.
    Moved,
    /// Ctrl-R: search the commands.
    Search,
    /// Ctrl-X g: go to command N.
    Goto,
    /// Ctrl-X r: reload the script from disk.
    Reload,
}

/// What a read is for: the command, or a mini-read (Ctrl-R, Ctrl-X g).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Normal,
    /// Ctrl-R pressed `skip` more times: that many matches further back.
    Search {
        skip: usize,
    },
    Goto,
}

/// How a mini-read ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mini {
    Accept,
    Cancel,
}

/// The command a search for `query` finds (S3's Ctrl-R): going back from
/// the one before `from`, around to `from` itself, the `skip`th match,
/// cycling.
/// Case-insensitive unless the query has a capital letter.
pub fn search(commands: &[String], from: usize, query: &str, skip: usize) -> Option<usize> {
    if query.is_empty() || commands.is_empty() {
        return None;
    }
    let fold = !query.chars().any(char::is_uppercase);
    let matches = |text: &str| {
        if fold {
            text.to_lowercase().contains(&query.to_lowercase())
        } else {
            text.contains(query)
        }
    };
    let n = commands.len();
    let from = from.min(n);
    let found: Vec<usize> = (1..=n)
        .map(|k| (from + n - k) % n)
        .filter(|&i| matches(&commands[i]))
        .collect();
    // Past the last match, around again.
    (!found.is_empty()).then(|| found[skip % found.len()])
}

/// The rows a read took on screen, as `rustyline` lays it out: grapheme
/// clusters by their width, tabs to the next multiple of 8, a wrap when one
/// would pass the edge, an exact fit going to the next row; plus the
/// newline after the read. What to erase when a read ends without running
/// its command (S6: no residue).
pub fn read_rows(prompt: &str, text: &str, cols: usize) -> usize {
    layout_end(&format!("{prompt}{text}"), cols).0 + 1
}

/// Where `text`, drawn from the top left, leaves the cursor (row, column),
/// as `rustyline` lays it out (see [`read_rows`]).
pub fn layout_end(text: &str, cols: usize) -> (usize, usize) {
    use unicode_segmentation::UnicodeSegmentation;
    use unicode_width::UnicodeWidthStr;
    let cols = cols.max(1);
    let (mut row, mut col) = (0usize, 0usize);
    for g in text.graphemes(true) {
        if g == "\n" {
            row += 1;
            col = 0;
            continue;
        }
        let w = if g == "\t" { 8 - col % 8 } else { g.width() };
        col += w;
        if col > cols {
            row += 1;
            col = w;
        }
    }
    if col == cols {
        row += 1;
        col = 0;
    }
    (row, col)
}

/// Whether moving the cursor to `to` in `line` would take it off screen
/// (S6): in a read taller than the screen, its first rows have scrolled off
/// the top, and a terminal can't scroll back. The read's last row is at the
/// bottom of the screen (a read starts with the cursor at the end, and
/// what is drawn below the cursor never scrolls).
pub fn off_screen(prompt: &str, line: &str, to: usize, cols: usize, rows: usize) -> bool {
    let end = layout_end(&format!("{prompt}{line}"), cols).0;
    let first_visible = (end + 1).saturating_sub(rows.max(1));
    first_visible > 0 && layout_end(&format!("{prompt}{}", &line[..to]), cols).0 < first_visible
}

/// Where a key that moves the cursor back would take it (S6's fence): the
/// keys that can reach an earlier row. `None` for any other key.
fn moved_back(line: &str, pos: usize, key: &KeyEvent) -> Option<usize> {
    use unicode_segmentation::UnicodeSegmentation;
    let before = &line[..pos];
    let previous = || {
        before
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(i, _)| i)
    };
    let line_start = || before.rfind('\n').map_or(0, |i| i + 1);
    let word_start = || {
        let trimmed = before.trim_end_matches(|c: char| !c.is_alphanumeric());
        trimmed
            .rfind(|c: char| !c.is_alphanumeric())
            .map_or(0, |i| i + 1)
    };
    match (key.0, key.1) {
        (KeyCode::Left, Modifiers::NONE) | (KeyCode::Backspace, _) => Some(previous()),
        (KeyCode::Char('B' | 'H'), Modifiers::CTRL) => Some(previous()),
        (KeyCode::Home, Modifiers::NONE) | (KeyCode::Char('A'), Modifiers::CTRL) => {
            Some(line_start())
        }
        (KeyCode::Home, Modifiers::CTRL) | (KeyCode::Char('<'), Modifiers::ALT) => Some(0),
        (KeyCode::Left, Modifiers::CTRL) | (KeyCode::Char('b' | 'B'), Modifiers::ALT) => {
            Some(word_start())
        }
        _ => None,
    }
}

/// Where Up takes the cursor within a multi-line command: the same column
/// on the line above, as `rustyline`'s line-up does.
fn line_up(line: &str, pos: usize) -> usize {
    let start = line[..pos].rfind('\n').map_or(0, |i| i + 1);
    let column = line[start..pos].chars().count();
    let above_end = start.saturating_sub(1);
    let above_start = line[..above_end].rfind('\n').map_or(0, |i| i + 1);
    line[above_start..above_end]
        .char_indices()
        .nth(column)
        .map_or(above_end, |(i, _)| above_start + i)
}

/// The terminal's size (rows, columns), from standard output.
fn screen_size() -> (usize, usize) {
    // SAFETY: TIOCGWINSZ fills in a zeroed struct.
    unsafe {
        let mut size: libc::winsize = std::mem::zeroed();
        if libc::ioctl(1, libc::TIOCGWINSZ as _, &mut size) == 0
            && size.ws_row > 0
            && size.ws_col > 0
        {
            (size.ws_row as usize, size.ws_col as usize)
        } else {
            (24, 80)
        }
    }
}

/// The note when a key is refused by the fence (S6).
const OFF_SCREEN: &str = "lines above are off screen";

/// The state the key handlers share with the read.
struct State {
    deck: Deck,
    /// What the history hands `rustyline` on the next swap.
    target: String,
    /// The current command's text when it was swapped in (undo guard).
    loaded: String,
    /// The read is ending with Enter: the highlighter draws it as run.
    accepted: bool,
    action: Option<Action>,
    template: String,
    info: PromptInfo,
    /// The number of commands when the read began: the prompt's width
    /// follows its digits.
    count: usize,
    /// The line being edited, as last drawn: what an end without the
    /// presenter saves (S7).
    current: Option<String>,
    mode: Mode,
    mini: Option<Mini>,
    /// The read's prompt as drawn, without colors: part of the layout.
    prompt: String,
    /// S6's off-screen note, shown as a hint while the line and cursor
    /// are as they were when a key was refused.
    note: Option<(String, usize)>,
    /// Spec 0003: the beats, if any.
    beats: Option<BeatsRun>,
}

/// Where beats are shown (spec 0003 S5).
#[derive(Debug, Clone)]
pub enum BeatsShow {
    /// Above the prompt, as messages.
    Messages,
    /// In a file a pane (or a stage) shows: the title, `k/n`, the text.
    File(std::path::PathBuf),
}

/// What the program knows of the session, for the beats' predicates
/// (spec 0003 S2): the editor knows the rest.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    pub ran: std::collections::BTreeSet<usize>,
    pub failed: std::collections::BTreeSet<usize>,
    pub off_script: bool,
    /// The commands as last loaded or saved.
    pub file_commands: Vec<String>,
}

struct BeatsRun {
    tracker: crate::beats::Tracker,
    show: BeatsShow,
    facts: Facts,
}

impl State {
    /// The state the beats' predicates read, the line being edited
    /// included.
    fn beats_state(&self, facts: &Facts) -> crate::beats::State {
        let mut texts = self.deck.texts();
        if let (false, Some(current)) = (self.deck.at_end(), &self.current) {
            texts[self.deck.index] = current.clone();
        }
        let edited = texts
            .iter()
            .zip(&self.deck.slots)
            .enumerate()
            .filter(|(_, (text, slot))| **text != slot.saved)
            .map(|(i, _)| i + 1)
            .collect();
        crate::beats::State {
            command: (!self.deck.at_end()).then_some(self.deck.index + 1),
            ran: facts.ran.clone(),
            failed: facts.failed.clone(),
            edited,
            count: self.deck.slots.len(),
            off_script: facts.off_script,
            searching: self.mode != Mode::Normal,
            unsaved: texts != facts.file_commands,
        }
    }

    /// Checks the beats (spec 0003 S3); shows the current one if it
    /// changed.
    fn check_beats(&mut self, printer: &Printer) {
        let Some(run) = self.beats.as_ref() else {
            return;
        };
        let state = self.beats_state(&run.facts);
        let run = self.beats.as_mut().expect("checked");
        if run.tracker.check(&state) {
            show_beat(run, printer);
        }
    }
}

/// Shows the current beat where it goes (spec 0003 S5).
fn show_beat(run: &BeatsRun, printer: &Printer) {
    let (k, text) = run.tracker.current();
    match &run.show {
        BeatsShow::Messages => {
            let _ = printer
                .lock()
                .expect("printer")
                .print(format!("\n{text}\n"));
        }
        BeatsShow::File(path) => {
            let content = format!(
                "{}\n{}/{}\n{text}\n",
                run.tracker.title().unwrap_or(""),
                k + 1,
                run.tracker.len()
            );
            // Whole or not at all, for the pane reading it.
            let _ = crate::save::write_atomically(path, content.as_bytes());
        }
    }
}

type Shared = Arc<Mutex<State>>;
type Printer = Arc<Mutex<Box<dyn ExternalPrinter + Send>>>;

struct TeleHelper {
    state: Shared,
    files: FilenameCompleter,
    printer: Printer,
    /// D11: colors at all.
    color: bool,
}

impl Helper for TeleHelper {}
impl Hinter for TeleHelper {
    type Hint = String;

    /// In a mini-read, what Enter would go to (S3); in a read, S6's
    /// off-screen note.
    fn hint(&self, line: &str, pos: usize, _ctx: &Context<'_>) -> Option<String> {
        let st = self.state.lock().expect("state");
        let commands = st.deck.texts();
        let target = match st.mode {
            Mode::Normal => {
                return match &st.note {
                    Some((noted, at)) if noted == line && *at == pos => {
                        Some(format!("   ({OFF_SCREEN})"))
                    }
                    _ => None,
                };
            }
            Mode::Search { skip } => {
                if line.is_empty() {
                    return None;
                }
                search(&commands, st.deck.index, line, skip)
            }
            Mode::Goto => match line.trim().parse::<usize>() {
                Ok(n) if (1..=commands.len()).contains(&n) => Some(n - 1),
                _ => return Some(format!("   (1 to {})", commands.len())),
            },
        };
        Some(match target {
            Some(i) => {
                let first = commands[i].lines().next().unwrap_or("");
                let more = if commands[i].contains('\n') {
                    " …"
                } else {
                    ""
                };
                format!("   → {}: {first}{more}", i + 1)
            }
            None => "   (no match)".to_string(),
        })
    }
}
impl Validator for TeleHelper {}

impl Completer for TeleHelper {
    type Candidate = Pair;
    fn complete(
        &self,
        line: &str,
        pos: usize,
        ctx: &Context<'_>,
    ) -> rustyline::Result<(usize, Vec<Pair>)> {
        self.files.complete(line, pos, ctx)
    }
}

/// The SGR parameters of a kind (D11): the 16 standard colors, bold as
/// run; a line-ending backslash stays dim either way.
fn sgr(kind: lexer::Kind, as_run: bool) -> &'static str {
    use lexer::Kind::*;
    match (kind, as_run) {
        (Continuation, _) => "2;90",
        (Plain, false) => "",
        (Plain, true) => "1",
        (Comment, false) => "34",
        (Comment, true) => "1;34",
        (String, false) => "32",
        (String, true) => "1;32",
        (Expansion, false) => "36",
        (Expansion, true) => "1;36",
        (Keyword, false) => "35",
        (Keyword, true) => "1;35",
        (Command, _) => "1",
        (Operator, false) => "33",
        (Operator, true) => "1;33",
    }
}

/// A command in its syntax colors (D11), bold if `as_run` (S5). Only
/// escape sequences are added: the text, and so its width, is unchanged.
pub fn paint(line: &str, as_run: bool) -> String {
    let mut out = String::with_capacity(line.len() * 2);
    for (range, kind) in lexer::kinds(line) {
        let code = sgr(kind, as_run);
        if code.is_empty() {
            out.push_str("\x1b[0m");
        } else {
            out.push_str("\x1b[0;");
            out.push_str(code);
            out.push('m');
        }
        out.push_str(&line[range]);
    }
    out.push_str("\x1b[0m");
    out
}

impl Highlighter for TeleHelper {
    fn highlight<'l>(&self, line: &'l str, _pos: usize) -> Cow<'l, str> {
        let accepted = {
            let mut st = self.state.lock().expect("state");
            if st.mode == Mode::Normal {
                st.current = Some(line.to_string());
            }
            st.check_beats(&self.printer);
            st.accepted
        };
        let mini = self.state.lock().expect("state").mode != Mode::Normal;
        if !self.color || mini {
            Cow::Borrowed(line)
        } else {
            Cow::Owned(paint(line, accepted))
        }
    }

    fn highlight_prompt<'b, 's: 'b, 'p: 'b>(
        &'s self,
        prompt: &'p str,
        _default: bool,
    ) -> Cow<'b, str> {
        let st = self.state.lock().expect("state");
        if st.deck.at_end() || st.mode != Mode::Normal {
            return Cow::Borrowed(prompt);
        }
        let (styled, plain) =
            render_prompt(&st.template, &st.info, st.deck.index, st.deck.slots.len());
        Cow::Owned(if self.color { styled } else { plain })
    }

    fn highlight_hint<'h>(&self, hint: &'h str) -> Cow<'h, str> {
        if self.color {
            Cow::Owned(format!("\x1b[2m{hint}\x1b[0m"))
        } else {
            Cow::Borrowed(hint)
        }
    }

    fn highlight_char(&self, _line: &str, _pos: usize, _kind: CmdKind) -> bool {
        true
    }
}

/// The history of one entry: the command to swap in.
struct OneEntry(Shared);

impl History for OneEntry {
    fn get(
        &self,
        _index: usize,
        _dir: SearchDirection,
    ) -> rustyline::Result<Option<SearchResult<'_>>> {
        let target = self.0.lock().expect("state").target.clone();
        Ok(Some(SearchResult {
            entry: Cow::Owned(target),
            idx: 1,
            pos: 0,
        }))
    }
    fn add(&mut self, _line: &str) -> rustyline::Result<bool> {
        Ok(false)
    }
    fn add_owned(&mut self, _line: String) -> rustyline::Result<bool> {
        Ok(false)
    }
    // Long enough that a previous entry always exists.
    fn len(&self) -> usize {
        3
    }
    fn is_empty(&self) -> bool {
        false
    }
    fn set_max_len(&mut self, _len: usize) -> rustyline::Result<()> {
        Ok(())
    }
    fn ignore_dups(&mut self, _yes: bool) -> rustyline::Result<()> {
        Ok(())
    }
    fn ignore_space(&mut self, _yes: bool) {}
    fn save(&mut self, _path: &std::path::Path) -> rustyline::Result<()> {
        Ok(())
    }
    fn append(&mut self, _path: &std::path::Path) -> rustyline::Result<()> {
        Ok(())
    }
    fn load(&mut self, _path: &std::path::Path) -> rustyline::Result<()> {
        Ok(())
    }
    fn clear(&mut self) -> rustyline::Result<()> {
        Ok(())
    }
    fn search(
        &self,
        _term: &str,
        _start: usize,
        _dir: SearchDirection,
    ) -> rustyline::Result<Option<SearchResult<'_>>> {
        Ok(None)
    }
    fn starts_with(
        &self,
        _term: &str,
        _start: usize,
        _dir: SearchDirection,
    ) -> rustyline::Result<Option<SearchResult<'_>>> {
        Ok(None)
    }
}

/// The keys of S3 that `rustyline` doesn't do as wanted.
#[derive(Debug, Clone, Copy)]
enum Key {
    /// Up (only from the first line: true) or Ctrl-P.
    Previous(bool),
    /// Down (only from the last line: true) or Ctrl-N.
    Next(bool),
    PageUp,
    PageDown,
    Help,
    Duplicate,
    Delete,
    UndoDeck,
    Restore,
    CtrlD,
    Save,
    Enter,
    UndoGuard,
    Search,
    Goto,
    Reload,
    /// Esc, Ctrl-G: leaves a mini-read.
    Cancel,
    /// Every other key: refused if it would take the cursor off screen.
    Fence,
    /// Ctrl-], Ctrl-\\: the next, the previous beat (spec 0003 S4).
    Beat(bool),
}

struct Handler {
    key: Key,
    state: Shared,
    printer: Printer,
    color: bool,
}

/// The keys, as F1 prints them (S3).
pub const HELP: &str = "\
Enter run · Up/Down lines, then commands · Ctrl-P/Ctrl-N previous/next · PgUp/PgDn 10 commands
F1/Ctrl-X h these keys · F2/Ctrl-X d duplicate · F3/Ctrl-X k delete · Ctrl-X u undo · Ctrl-X Enter line break
Ctrl-C restore · Ctrl-S save · Ctrl-D quit · Tab file names · Ctrl-Z suspend";

/// A message above the prompt, dimmed (S6), unless without colors (D11).
fn message(printer: &Printer, text: &str, color: bool) {
    let text = if color {
        format!("\x1b[2m{text}\x1b[0m")
    } else {
        text.to_string()
    };
    let _ = printer.lock().expect("printer").print(text);
}

impl Handler {
    /// Moves to command `to` (`len()`: `(end)`), keeping the current
    /// edits. Crossing `(end)` ends the read.
    fn go(&self, st: &mut State, current: &str, to: usize) -> Cmd {
        let was_end = st.deck.at_end();
        if !was_end {
            let i = st.deck.index;
            st.deck.slots[i].text = current.to_string();
        }
        st.deck.index = to;
        if was_end != st.deck.at_end() {
            st.action = Some(Action::Moved);
            return Cmd::AcceptLine;
        }
        self.swap_in(st)
    }

    /// After the deck grew or shrank: if the count has another number of
    /// digits, the prompt's width changes, and the read restarts so that
    /// `rustyline` measures it again; else the command is swapped in.
    fn after_resize(&self, st: &mut State) -> Cmd {
        if st.deck.slots.len().to_string().len() != st.count.to_string().len() {
            st.action = Some(Action::Moved);
            return Cmd::AcceptLine;
        }
        self.swap_in(st)
    }

    fn swap_in(&self, st: &mut State) -> Cmd {
        let text = if st.deck.at_end() {
            String::new()
        } else {
            st.deck.slots[st.deck.index].text.clone()
        };
        st.loaded = text.clone();
        st.target = text;
        Cmd::PreviousHistory
    }
}

impl ConditionalEventHandler for Handler {
    fn handle(
        &self,
        event: &Event,
        _n: RepeatCount,
        _positive: bool,
        ctx: &EventContext,
    ) -> Option<Cmd> {
        let mut st = self.state.lock().expect("state");
        let current = ctx.line().to_string();
        let count = st.deck.slots.len();
        let i = st.deck.index;
        let first_line = !ctx.line()[..ctx.pos()].contains('\n');
        let last_line = !ctx.line()[ctx.pos()..].contains('\n');
        // In a mini-read: Enter accepts, Ctrl-C, Esc and Ctrl-G cancel,
        // Ctrl-R again finds the next match back; other keys of S3 do
        // nothing there.
        if st.mode != Mode::Normal {
            return Some(match (self.key, st.mode) {
                (Key::Enter, _) => {
                    st.mini = Some(Mini::Accept);
                    Cmd::AcceptLine
                }
                (Key::Restore | Key::Cancel, _) => {
                    st.mini = Some(Mini::Cancel);
                    Cmd::AcceptLine
                }
                (Key::Search, Mode::Search { skip }) => {
                    st.mode = Mode::Search { skip: skip + 1 };
                    Cmd::Repaint
                }
                // Editing keys keep their meaning (Ctrl-D deletes).
                (Key::CtrlD | Key::UndoGuard | Key::Fence, _) => return None,
                (Key::Beat(forward), _) => {
                    if let Some(run) = st.beats.as_mut() {
                        if run.tracker.step(forward) {
                            show_beat(run, &self.printer);
                        }
                    }
                    Cmd::Noop
                }
                _ => Cmd::Noop,
            });
        }
        match self.key {
            Key::Previous(within) => {
                if within && !first_line {
                    let (rows, cols) = screen_size();
                    let to = line_up(ctx.line(), ctx.pos());
                    if off_screen(&st.prompt, ctx.line(), to, cols, rows) {
                        // Above the prompt it would be off screen too: the
                        // note goes after the command, as a hint.
                        st.note = Some((current, ctx.pos()));
                        return Some(Cmd::Repaint);
                    }
                    return None;
                }
                if i == 0 {
                    return Some(Cmd::Noop);
                }
                Some(self.go(&mut st, &current, i - 1))
            }
            Key::Next(within) => {
                if within && !last_line {
                    return None;
                }
                if st.deck.at_end() {
                    return Some(Cmd::Noop);
                }
                Some(self.go(&mut st, &current, i + 1))
            }
            Key::PageUp => {
                if i == 0 {
                    return Some(Cmd::Noop);
                }
                Some(self.go(&mut st, &current, i.saturating_sub(10)))
            }
            Key::PageDown => {
                if st.deck.at_end() || count == 0 {
                    return Some(Cmd::Noop);
                }
                Some(self.go(&mut st, &current, (i + 10).min(count - 1)))
            }
            Key::Help => {
                drop(st);
                message(&self.printer, HELP, self.color);
                Some(Cmd::Noop)
            }
            Key::Duplicate => {
                if st.deck.at_end() {
                    return Some(Cmd::Noop);
                }
                st.deck.duplicate(&current);
                Some(self.after_resize(&mut st))
            }
            Key::Delete => {
                if st.deck.at_end() {
                    return Some(Cmd::Noop);
                }
                st.deck.delete(&current);
                if st.deck.at_end() {
                    st.action = Some(Action::Moved);
                    return Some(Cmd::AcceptLine);
                }
                Some(self.after_resize(&mut st))
            }
            Key::UndoDeck => {
                let was_end = st.deck.at_end();
                if !st.deck.undo(&current) {
                    drop(st);
                    message(&self.printer, "nothing to undo", self.color);
                    return Some(Cmd::Noop);
                }
                if was_end != st.deck.at_end() {
                    st.action = Some(Action::Moved);
                    return Some(Cmd::AcceptLine);
                }
                Some(self.after_resize(&mut st))
            }
            Key::Restore => {
                if st.deck.at_end() {
                    return Some(if current.is_empty() {
                        drop(st);
                        message(&self.printer, "Ctrl-D quits", self.color);
                        Cmd::Noop
                    } else {
                        st.target = String::new();
                        st.loaded = String::new();
                        Cmd::PreviousHistory
                    });
                }
                let saved = st.deck.slots[i].saved.clone();
                if saved == current {
                    drop(st);
                    message(&self.printer, "Ctrl-D quits", self.color);
                    return Some(Cmd::Noop);
                }
                st.deck.slots[i].text = saved;
                Some(self.swap_in(&mut st))
            }
            Key::CtrlD => {
                if ctx.pos() == ctx.line().len() || ctx.line().is_empty() {
                    if !st.deck.at_end() {
                        st.deck.slots[i].text = current;
                    }
                    st.action = Some(Action::Quit);
                    Some(Cmd::AcceptLine)
                } else {
                    // Elsewhere: delete the character under the cursor.
                    None
                }
            }
            Key::Save => {
                if !st.deck.at_end() {
                    st.deck.slots[i].text = current;
                }
                st.action = Some(Action::Save);
                Some(Cmd::AcceptLine)
            }
            Key::Enter => {
                st.accepted = true;
                Some(Cmd::AcceptLine)
            }
            Key::Search | Key::Goto | Key::Reload => {
                if !st.deck.at_end() {
                    st.deck.slots[i].text = current;
                }
                st.action = Some(match self.key {
                    Key::Search => Action::Search,
                    Key::Goto => Action::Goto,
                    _ => Action::Reload,
                });
                Some(Cmd::AcceptLine)
            }
            Key::Cancel => Some(Cmd::Noop),
            Key::Beat(forward) => {
                if let Some(run) = st.beats.as_mut() {
                    if run.tracker.step(forward) {
                        show_beat(run, &self.printer);
                    }
                }
                Some(Cmd::Noop)
            }
            Key::Fence => {
                let Event::KeySeq(keys) = event else {
                    return None;
                };
                let to = moved_back(ctx.line(), ctx.pos(), keys.first()?)?;
                let (rows, cols) = screen_size();
                if off_screen(&st.prompt, ctx.line(), to, cols, rows) {
                    st.note = Some((current, ctx.pos()));
                    return Some(Cmd::Repaint);
                }
                None
            }
            Key::UndoGuard => {
                // Undo stops at the command as loaded: it can't undo a swap.
                if current == st.loaded {
                    Some(Cmd::Noop)
                } else {
                    None
                }
            }
        }
    }
}

/// The line editor.
pub struct Editor {
    rl: Rustyline<TeleHelper, OneEntry>,
    state: Shared,
    printer: Printer,
    color: bool,
    /// The last read's prompt (plain) and line, to erase it (S6).
    last: (String, String),
}

impl Editor {
    pub fn new(
        deck: Deck,
        template: String,
        info: PromptInfo,
        color: bool,
    ) -> rustyline::Result<Editor> {
        let state: Shared = Arc::new(Mutex::new(State {
            deck,
            target: String::new(),
            loaded: String::new(),
            accepted: false,
            action: None,
            template,
            info,
            count: 0,
            current: None,
            mode: Mode::Normal,
            mini: None,
            prompt: String::new(),
            note: None,
            beats: None,
        }));
        let config = Config::builder().auto_add_history(false).build();
        let mut rl: Rustyline<TeleHelper, OneEntry> =
            Rustyline::with_history(config, OneEntry(state.clone()))?;
        let printer: Printer = Arc::new(Mutex::new(Box::new(rl.create_external_printer()?)));
        rl.set_helper(Some(TeleHelper {
            state: state.clone(),
            files: FilenameCompleter::new(),
            printer: printer.clone(),
            color,
        }));
        let mut editor = Editor {
            rl,
            state,
            printer,
            color,
            last: (String::new(), String::new()),
        };
        editor.bind_keys();
        Ok(editor)
    }

    fn bind_keys(&mut self) {
        let plain = |c: KeyCode| Event::from(KeyEvent(c, Modifiers::NONE));
        let chord =
            |c: char| Event::KeySeq(vec![KeyEvent::ctrl('X'), KeyEvent::new(c, Modifiers::NONE)]);
        let bindings = [
            (plain(KeyCode::Up), Key::Previous(true)),
            (plain(KeyCode::Down), Key::Next(true)),
            (Event::from(KeyEvent::ctrl('P')), Key::Previous(false)),
            (Event::from(KeyEvent::ctrl('N')), Key::Next(false)),
            (plain(KeyCode::PageUp), Key::PageUp),
            (plain(KeyCode::PageDown), Key::PageDown),
            (plain(KeyCode::F(1)), Key::Help),
            (chord('h'), Key::Help),
            (plain(KeyCode::F(2)), Key::Duplicate),
            (chord('d'), Key::Duplicate),
            (plain(KeyCode::F(3)), Key::Delete),
            (chord('k'), Key::Delete),
            (chord('u'), Key::UndoDeck),
            (Event::from(KeyEvent::ctrl('C')), Key::Restore),
            (Event::from(KeyEvent::ctrl('D')), Key::CtrlD),
            (Event::from(KeyEvent::ctrl('S')), Key::Save),
            (plain(KeyCode::Enter), Key::Enter),
            (Event::from(KeyEvent::ctrl('_')), Key::UndoGuard),
            (Event::from(KeyEvent::ctrl('R')), Key::Search),
            (chord('g'), Key::Goto),
            (chord('r'), Key::Reload),
            (plain(KeyCode::Esc), Key::Cancel),
            (Event::from(KeyEvent::ctrl('G')), Key::Cancel),
            (Event::from(KeyEvent::ctrl(']')), Key::Beat(true)),
            (Event::from(KeyEvent::ctrl('\\')), Key::Beat(false)),
            (Event::Any, Key::Fence),
        ];
        for (event, key) in bindings {
            self.rl.bind_sequence(
                event,
                EventHandler::Conditional(Box::new(Handler {
                    key,
                    state: self.state.clone(),
                    printer: self.printer.clone(),
                    color: self.color,
                })),
            );
        }
        self.rl.bind_sequence(
            Event::KeySeq(vec![
                KeyEvent::ctrl('X'),
                KeyEvent(KeyCode::Enter, Modifiers::NONE),
            ]),
            EventHandler::Simple(Cmd::Newline),
        );
    }

    /// A message above the prompt (S6): during a read, through the
    /// editor; outside one, on its own line.
    pub fn printer(&self) -> Printer {
        self.printer.clone()
    }

    /// The deck, as the reads leave it.
    pub fn deck(&self) -> Deck {
        self.state.lock().expect("state").deck.clone()
    }

    pub fn with_deck<R>(&self, f: impl FnOnce(&mut Deck) -> R) -> R {
        f(&mut self.state.lock().expect("state").deck)
    }

    /// The commands as edited, the line being edited included: for an end
    /// without the presenter (S7). Never blocks (a panic may come while
    /// the state is held): `None` if it can't be read now.
    pub fn rescue_deck(&self) -> Box<dyn Fn() -> Option<Vec<String>> + Send> {
        let state = self.state.clone();
        Box::new(move || {
            let st = match state.try_lock() {
                Ok(st) => st,
                Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
                Err(std::sync::TryLockError::WouldBlock) => return None,
            };
            let mut texts = st.deck.texts();
            if let (false, Some(current)) = (st.deck.at_end(), &st.current) {
                texts[st.deck.index] = current.clone();
            }
            Some(texts)
        })
    }

    /// Starts the beats (spec 0003): shows the first, after checking it.
    pub fn set_beats(&self, tracker: crate::beats::Tracker, show: BeatsShow, facts: Facts) {
        let mut st = self.state.lock().expect("state");
        st.beats = Some(BeatsRun {
            tracker,
            show,
            facts,
        });
        let run = st.beats.as_ref().expect("set");
        show_beat(run, &self.printer);
        st.check_beats(&self.printer);
    }

    /// What the program knows changed (a command ran, a save): the beats
    /// are checked again (spec 0003 S3).
    pub fn update_facts(&self, f: impl FnOnce(&mut Facts)) {
        let mut st = self.state.lock().expect("state");
        if let Some(run) = st.beats.as_mut() {
            f(&mut run.facts);
        }
        st.check_beats(&self.printer);
    }

    pub fn set_info(&self, info: PromptInfo) {
        self.state.lock().expect("state").info = info;
    }

    /// The rows the last read took (to erase it, S6), at `cols` columns.
    pub fn last_rows(&self, cols: usize) -> usize {
        read_rows(&self.last.0, &self.last.1, cols)
    }

    /// A mini-read of `prompt` in `mode` (S3): what was typed, if accepted,
    /// with the mode as the read left it (Ctrl-R's skip count).
    fn mini_read(&mut self, prompt: &str, mode: Mode) -> rustyline::Result<Option<(String, Mode)>> {
        {
            let mut st = self.state.lock().expect("state");
            st.mode = mode;
            st.mini = None;
            st.prompt = prompt.to_string();
        }
        let result = self.rl.readline_with_initial(prompt, ("", ""));
        let mut st = self.state.lock().expect("state");
        let ended = std::mem::replace(&mut st.mode, Mode::Normal);
        let line = match result {
            Ok(line) => line,
            Err(rustyline::error::ReadlineError::Interrupted) => String::new(),
            Err(e) => return Err(e),
        };
        self.last = (prompt.to_string(), line.clone());
        Ok((st.mini.take() == Some(Mini::Accept)).then_some((line, ended)))
    }

    /// Ctrl-R (S3): searches the commands, live; Enter goes to the match.
    pub fn read_search(&mut self) -> rustyline::Result<Option<usize>> {
        let Some((query, ended)) = self.mini_read("(search) ", Mode::Search { skip: 0 })? else {
            return Ok(None);
        };
        let skip = match ended {
            Mode::Search { skip } => skip,
            _ => 0,
        };
        let st = self.state.lock().expect("state");
        Ok(search(&st.deck.texts(), st.deck.index, &query, skip))
    }

    /// Ctrl-X g (S3): command N.
    pub fn read_goto(&mut self) -> rustyline::Result<Option<usize>> {
        let count = self.state.lock().expect("state").deck.slots.len();
        let answer = self.mini_read("(go to) ", Mode::Goto)?;
        Ok(answer
            .and_then(|(a, _)| a.trim().parse::<usize>().ok())
            .filter(|n| (1..=count).contains(n))
            .map(|n| n - 1))
    }

    /// One read: the current command (or `prefill` instead of its text),
    /// until Enter, Ctrl-S, Ctrl-D or a move across `(end)`.
    pub fn read(&mut self, prefill: Option<String>) -> rustyline::Result<Action> {
        let (prompt, plain, text) = {
            let mut st = self.state.lock().expect("state");
            st.accepted = false;
            st.action = None;
            st.current = None;
            let count = st.deck.slots.len();
            st.count = count;
            let text = if st.deck.at_end() {
                String::new()
            } else {
                st.deck.slots[st.deck.index].text.clone()
            };
            st.loaded = text.clone();
            let template = if st.deck.at_end() {
                END_PROMPT
            } else {
                st.template.as_str()
            };
            let (styled, plain) = render_prompt(template, &st.info, st.deck.index, count);
            // At (end), where no highlighting replaces it, the prompt goes as
            // is; rustyline skips escape sequences when measuring it.
            let prompt = if st.deck.at_end() && self.color {
                styled
            } else {
                plain.clone()
            };
            st.prompt = plain.clone();
            (prompt, plain, prefill.unwrap_or(text))
        };
        let result = self.rl.readline_with_initial(&prompt, (&text, ""));
        let mut st = self.state.lock().expect("state");
        let line = match result {
            Ok(line) => line,
            Err(rustyline::error::ReadlineError::Interrupted) => String::new(),
            // The terminal is gone: the caller ends as on SIGHUP (S7).
            Err(rustyline::error::ReadlineError::Eof) => {
                return Err(rustyline::error::ReadlineError::Eof)
            }
            Err(e) => return Err(e),
        };
        self.last = (plain, line.clone());
        if let Some(action) = st.action.take() {
            return Ok(action);
        }
        if !st.deck.at_end() {
            let i = st.deck.index;
            st.deck.slots[i].text = line.clone();
        }
        Ok(Action::Run(line))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info() -> PromptInfo {
        PromptInfo {
            name: "talk".into(),
            cwd: "~/dir".into(),
            status: 0,
        }
    }

    #[test]
    fn the_default_prompt_pads_the_index() {
        let (styled, plain) = render_prompt(DEFAULT_PROMPT, &info(), 2, 42);
        assert_eq!(plain, "[talk:~/dir ( 3/42)]$ ");
        assert_eq!(styled, "\x1b[90m[talk:~/dir ( 3/42)]$ \x1b[0m");
        let (_, end) = render_prompt(END_PROMPT, &info(), 42, 42);
        assert_eq!(end, "[talk:~/dir (end)]$ ");
    }

    #[test]
    fn templates_are_checked() {
        assert!(check_template("$ ").is_ok());
        assert!(check_template("{bold}{name}{reset} {status}> ").is_ok());
        assert!(check_template("{nope}").is_err());
        assert!(check_template("{cwd").is_err());
    }

    #[test]
    fn blank_and_comment_commands_are_inert() {
        assert!(is_inert(""));
        assert!(is_inert("   "));
        assert!(is_inert("# --- Part 2 ---"));
        assert!(is_inert("# a\n\n  # b"));
        assert!(!is_inert("echo a # b"));
        assert!(!is_inert("echo '#'"));
    }

    #[test]
    fn typeahead_is_applied_as_text() {
        assert_eq!(
            apply_typeahead("ls", b"hello"),
            ("lshello".into(), false, vec![])
        );
        assert_eq!(
            apply_typeahead("ls", b" -l\nmore"),
            ("ls -l".into(), true, b"more".to_vec())
        );
        // An arrow, a tab, a control key: dropped.
        assert_eq!(
            apply_typeahead("ls", b"a\x1b[Ab\tc\x01d"),
            ("lsabcd".into(), false, vec![])
        );
        assert_eq!(apply_typeahead("echo ", "é".as_bytes()).0, "echo é");
    }

    #[test]
    fn painting_only_adds_escape_sequences() {
        let strip = |s: &str| {
            let mut out = String::new();
            let mut chars = s.chars();
            while let Some(c) = chars.next() {
                if c == '\x1b' {
                    for n in chars.by_ref() {
                        if n == 'm' {
                            break;
                        }
                    }
                } else {
                    out.push(c);
                }
            }
            out
        };
        for line in [
            "echo 'a' # b",
            "for i in 1 2; do\n  ls \\\n -l\ndone",
            "日本 $x",
            "",
            "cat <<E\n# x\nE",
        ] {
            assert_eq!(strip(&paint(line, false)), line);
            assert_eq!(strip(&paint(line, true)), line);
        }
    }

    #[test]
    fn painting_uses_the_kinds_colors() {
        assert_eq!(
            paint("ls # c", false),
            "\x1b[0;1mls\x1b[0m \x1b[0;34m# c\x1b[0m"
        );
        assert_eq!(
            paint("ls \\", true),
            "\x1b[0;1mls\x1b[0;1m \x1b[0;2;90m\\\x1b[0m"
        );
    }

    #[test]
    fn search_goes_back_around_and_folds_case() {
        let commands: Vec<String> = ["ls -l", "echo one", "LS", "cat f", "ls /"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        // From command 4 (cat f), back: 3 (LS), then 1 (ls -l), then around to 5.
        assert_eq!(search(&commands, 3, "ls", 0), Some(2));
        assert_eq!(search(&commands, 3, "ls", 1), Some(0));
        assert_eq!(search(&commands, 3, "ls", 2), Some(4));
        // A capital letter: case-sensitive.
        assert_eq!(search(&commands, 3, "LS", 0), Some(2));
        assert_eq!(search(&commands, 3, "LS", 1), Some(2));
        assert_eq!(search(&commands, 3, "nope", 0), None);
        assert_eq!(search(&commands, 3, "", 0), None);
    }

    #[test]
    fn the_fence_finds_the_rows_off_screen() {
        // 30 lines, the last at the bottom of a 24-row screen: rows 0 to 5
        // (`echo 1` to `echo 6`) are off screen.
        let line: String = (1..=30)
            .map(|k| format!("echo {k}"))
            .collect::<Vec<_>>()
            .join("\n");
        let at = |text: &str, k: usize| text.match_indices("echo").nth(k - 1).unwrap().0;
        assert!(off_screen("$ ", &line, at(&line, 6), 80, 24));
        assert!(!off_screen("$ ", &line, at(&line, 7), 80, 24));
        // A taller screen, fewer rows off; tall enough, none.
        assert!(off_screen("$ ", &line, at(&line, 2), 80, 28));
        assert!(!off_screen("$ ", &line, at(&line, 3), 80, 28));
        assert!(!off_screen("$ ", &line, 0, 80, 30));
        assert!(!off_screen("$ ", "echo a", 0, 80, 2));
        // Wrapping counts: at 20 columns a first line of 52 columns takes 3
        // rows, so 9 rows are off (the long line, then `echo 1` to `echo 6`).
        let wrapped = format!("echo {}\n{line}", "x".repeat(45));
        assert!(off_screen("$ ", &wrapped, at(&wrapped, 7), 20, 24));
        assert!(!off_screen("$ ", &wrapped, at(&wrapped, 8), 20, 24));
    }

    #[test]
    fn keys_that_move_back_are_predicted() {
        let line = "echo one\necho two words";
        let pos = line.len();
        let key = |code, mods| KeyEvent(code, mods);
        assert_eq!(
            moved_back(line, pos, &key(KeyCode::Left, Modifiers::NONE)),
            Some(pos - 1)
        );
        assert_eq!(
            moved_back(line, pos, &key(KeyCode::Char('A'), Modifiers::CTRL)),
            Some(9)
        );
        assert_eq!(
            moved_back(line, pos, &key(KeyCode::Home, Modifiers::NONE)),
            Some(9)
        );
        assert_eq!(
            moved_back(line, pos, &key(KeyCode::Home, Modifiers::CTRL)),
            Some(0)
        );
        assert_eq!(
            moved_back(line, pos, &key(KeyCode::Char('b'), Modifiers::ALT)),
            Some(18)
        );
        assert_eq!(
            moved_back(line, pos, &key(KeyCode::Char('x'), Modifiers::NONE)),
            None
        );
        assert_eq!(line_up(line, pos), 8);
        assert_eq!(line_up(line, 13), 4);
    }

    #[test]
    fn read_rows_lays_out_as_rustyline_does() {
        // The prompt and line, then the newline after the read.
        assert_eq!(read_rows("$ ", "ls", 80), 1);
        // An exact fit goes to the next row.
        assert_eq!(read_rows("$ ", &"x".repeat(78), 80), 2);
        assert_eq!(read_rows("$ ", &"x".repeat(77), 80), 1);
        // A wrap.
        assert_eq!(read_rows("$ ", &"x".repeat(100), 80), 2);
        // Wide characters: one that would pass the edge wraps whole.
        assert_eq!(read_rows("", &format!("{}日", "x".repeat(79)), 80), 2);
        // Tabs to the next multiple of 8; lines.
        assert_eq!(read_rows("", "a\tb", 80), 1);
        assert_eq!(read_rows("$ ", "a\nb\nc", 80), 3);
    }

    #[test]
    fn the_deck_duplicates_deletes_and_undoes() {
        let mut deck = Deck::new(vec!["a".into(), "b".into()]);
        deck.duplicate("a1");
        assert_eq!(deck.texts(), ["a1", "a1", "b"]);
        assert_eq!(deck.index, 1);
        deck.delete("a1x");
        assert_eq!(deck.texts(), ["a1", "b"]);
        assert!(deck.undo("b"));
        assert_eq!(deck.texts(), ["a1", "a1x", "b"]);
        assert_eq!(deck.index, 1);
        assert!(deck.undo("a1x"));
        assert_eq!(deck.texts(), ["a1", "b"]);
        assert!(!deck.undo("a1"));
    }
}
