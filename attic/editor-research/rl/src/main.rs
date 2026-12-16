// SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
//
// SPDX-License-Identifier: MIT

// Throwaway probe: can rustyline host teleprompt's prompt loop?
// Design under test: one read per command run; navigation, duplicate,
// delete, restore happen *inside* the read (Cmd::Replace), so rustyline
// owns every redraw. Only Enter (run) and Ctrl-D (quit) end the read.
use std::borrow::Cow;
use std::sync::{Arc, Mutex};

use rustyline::completion::{Completer, FilenameCompleter, Pair};
use rustyline::highlight::{CmdKind, Highlighter};
use rustyline::hint::Hinter;
use rustyline::history::{History, SearchDirection, SearchResult};
use rustyline::validate::Validator;
use rustyline::{
    Cmd, ConditionalEventHandler, Config, Context, Editor, Event, EventContext, EventHandler,
    ExternalPrinter, Helper, KeyCode, KeyEvent, Modifiers, Movement, RepeatCount,
};

#[derive(Default)]
struct St {
    deck: Vec<String>,
    saved: Vec<String>,
    idx: usize,
    loaded: String, // text the slot had when it was entered (undo guard)
    target: String, // text the history-loader hands to rustyline
    hist_mode: bool,
    accepted: bool,
    quit: bool,
}

type Shared = Arc<Mutex<St>>;
type Printer = Arc<Mutex<Box<dyn ExternalPrinter + Send>>>;

struct H {
    st: Shared,
    files: FilenameCompleter,
}
impl Helper for H {}
impl Hinter for H {
    type Hint = String;
}
impl Validator for H {}
impl Completer for H {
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
impl Highlighter for H {
    fn highlight<'l>(&self, line: &'l str, _pos: usize) -> Cow<'l, str> {
        if self.st.lock().unwrap().accepted {
            Cow::Owned(format!("\x1b[1;37m{line}\x1b[0m"))
        } else {
            Cow::Borrowed(line)
        }
    }
    fn highlight_prompt<'b, 's: 'b, 'p: 'b>(&'s self, _p: &'p str, _d: bool) -> Cow<'b, str> {
        let st = self.st.lock().unwrap();
        Cow::Owned(format!("\x1b[90m{}\x1b[0m", prompt(st.idx, st.deck.len())))
    }
    fn highlight_char(&self, _l: &str, _p: usize, _k: CmdKind) -> bool {
        true
    }
}

/// Replace the whole buffer, cursor at its end.
/// "replace" mode: Cmd::Replace (cursor lands at start, text goes to kill ring).
/// "hist" mode: a fake history whose only entry is st.target; rustyline's own
/// history swap puts the cursor at the end and leaves the kill ring alone.
fn swap(st: &mut St, text: String) -> Cmd {
    if st.hist_mode {
        st.target = text;
        Cmd::PreviousHistory
    } else {
        Cmd::Replace(Movement::WholeBuffer, Some(text))
    }
}

struct Loader(Shared);
impl History for Loader {
    fn get(&self, _i: usize, _d: SearchDirection) -> rustyline::Result<Option<SearchResult<'_>>> {
        let t = self.0.lock().unwrap().target.clone();
        Ok(Some(SearchResult {
            entry: Cow::Owned(t),
            idx: 1,
            pos: 0,
        }))
    }
    fn add(&mut self, _l: &str) -> rustyline::Result<bool> {
        Ok(false)
    }
    fn add_owned(&mut self, _l: String) -> rustyline::Result<bool> {
        Ok(false)
    }
    fn len(&self) -> usize {
        3
    }
    fn is_empty(&self) -> bool {
        false
    }
    fn set_max_len(&mut self, _l: usize) -> rustyline::Result<()> {
        Ok(())
    }
    fn ignore_dups(&mut self, _y: bool) -> rustyline::Result<()> {
        Ok(())
    }
    fn ignore_space(&mut self, _y: bool) {}
    fn save(&mut self, _p: &std::path::Path) -> rustyline::Result<()> {
        Ok(())
    }
    fn append(&mut self, _p: &std::path::Path) -> rustyline::Result<()> {
        Ok(())
    }
    fn load(&mut self, _p: &std::path::Path) -> rustyline::Result<()> {
        Ok(())
    }
    fn clear(&mut self) -> rustyline::Result<()> {
        Ok(())
    }
    fn search(
        &self,
        _t: &str,
        _s: usize,
        _d: SearchDirection,
    ) -> rustyline::Result<Option<SearchResult<'_>>> {
        Ok(None)
    }
    fn starts_with(
        &self,
        _t: &str,
        _s: usize,
        _d: SearchDirection,
    ) -> rustyline::Result<Option<SearchResult<'_>>> {
        Ok(None)
    }
}

fn prompt(idx: usize, n: usize) -> String {
    let w = n.to_string().len();
    format!("[demo ({:>w$}/{n})]$ ", idx + 1)
}

#[derive(Clone, Copy)]
enum Act {
    Prev(bool), // bool: only when on first line (Up) vs always (Ctrl-P)
    Next(bool),
    PgUp,
    PgDn,
    Help,
    Dup,
    Del,
    Restore,
    CtrlD,
    Save,
    Enter,
    UndoGuard,
    BgPrint,
}

struct K {
    a: Act,
    st: Shared,
    pr: Printer,
}

fn on_first_line(ctx: &EventContext) -> bool {
    !ctx.line()[..ctx.pos()].contains('\n')
}
fn on_last_line(ctx: &EventContext) -> bool {
    !ctx.line()[ctx.pos()..].contains('\n')
}

impl ConditionalEventHandler for K {
    fn handle(&self, _e: &Event, _n: RepeatCount, _p: bool, ctx: &EventContext) -> Option<Cmd> {
        let mut st = self.st.lock().unwrap();
        let cur = ctx.line().to_string();
        let i = st.idx;
        let goto = |st: &mut St, j: usize| {
            st.deck[i] = cur.clone();
            st.idx = j;
            st.loaded = st.deck[j].clone();
            let t = st.deck[j].clone();
            Some(swap(st, t))
        };
        let n = st.deck.len();
        match self.a {
            Act::Prev(ml) => {
                if ml && !on_first_line(ctx) {
                    return None; // default: move up a line inside the command
                }
                if i == 0 {
                    return Some(Cmd::Noop);
                }
                goto(&mut st, i - 1)
            }
            Act::Next(ml) => {
                if ml && !on_last_line(ctx) {
                    return None;
                }
                if i + 1 >= n {
                    return Some(Cmd::Noop);
                }
                goto(&mut st, i + 1)
            }
            Act::PgUp => goto(&mut st, i.saturating_sub(10)),
            Act::PgDn => goto(&mut st, (i + 10).min(n - 1)),
            Act::Help => {
                drop(st);
                let _ = self.pr.lock().unwrap().print("HELP: keys...".into());
                Some(Cmd::Noop)
            }
            Act::BgPrint => {
                let pr = self.pr.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    let _ = pr.lock().unwrap().print("BACKGROUND JOB OUTPUT".into());
                });
                Some(Cmd::Noop)
            }
            Act::Dup => {
                st.deck[i] = cur.clone();
                st.deck.insert(i + 1, cur.clone());
                st.saved.insert(i + 1, cur.clone());
                st.idx = i + 1;
                st.loaded = cur.clone();
                Some(swap(&mut st, cur))
            }
            Act::Del => {
                if n == 1 {
                    return Some(Cmd::Noop);
                }
                st.deck.remove(i);
                st.saved.remove(i);
                let j = i.min(st.deck.len() - 1);
                st.idx = j;
                st.loaded = st.deck[j].clone();
                let t = st.deck[j].clone();
                Some(swap(&mut st, t))
            }
            Act::Restore => {
                let s = st.saved[i].clone();
                if s == cur {
                    drop(st);
                    let _ = self.pr.lock().unwrap().print("(Ctrl-D quits)".into());
                    return Some(Cmd::Noop);
                }
                st.loaded = s.clone();
                Some(swap(&mut st, s))
            }
            Act::CtrlD => {
                if ctx.pos() == ctx.line().len() {
                    st.quit = true;
                    Some(Cmd::AcceptLine)
                } else {
                    None
                }
            }
            Act::Save => {
                st.deck[i] = cur;
                st.saved = st.deck.clone();
                drop(st);
                let _ = self.pr.lock().unwrap().print("saved".into());
                Some(Cmd::Noop)
            }
            Act::Enter => {
                st.accepted = true;
                Some(Cmd::AcceptLine)
            }
            Act::UndoGuard => {
                if cur == st.loaded {
                    Some(Cmd::Noop)
                } else {
                    None
                }
            }
        }
    }
}

fn main() -> rustyline::Result<()> {
    let start: usize = std::env::args().nth(1).map_or(0, |s| s.parse().unwrap());
    let long = "echo this is a long command that wraps several times at forty columns of width, really long indeed".to_string();
    let multi = "for i in 1 2 3; do\n  echo \"line $i\"\ndone".to_string();
    let tall: String = (1..=30)
        .map(|k| format!("echo tall {k}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut deck = vec![
        "echo hello".to_string(),
        long,
        multi,
        "printf 'a\\tb\\n'\t# a tab before this comment".to_string(),
        "echo 日本語のテキスト 🎉 emoji ok".to_string(),
        "ls".to_string(),
    ];
    for k in 0..8 {
        deck.push(format!("echo filler {k}"));
    }
    deck.push(tall);
    deck.push("echo last".to_string());

    let st: Shared = Arc::new(Mutex::new(St {
        saved: deck.clone(),
        deck,
        idx: start,
        hist_mode: std::env::var("MODE").as_deref() == Ok("hist"),
        ..Default::default()
    }));
    let cfg = Config::builder().auto_add_history(false).build();
    let mut rl: Editor<H, Loader> = Editor::with_history(cfg, Loader(st.clone()))?;
    rl.set_helper(Some(H {
        st: st.clone(),
        files: FilenameCompleter::new(),
    }));
    let pr: Printer = Arc::new(Mutex::new(Box::new(rl.create_external_printer()?)));

    let b = |rl: &mut Editor<H, Loader>, ev: Event, a: Act| {
        rl.bind_sequence(
            ev,
            EventHandler::Conditional(Box::new(K {
                a,
                st: st.clone(),
                pr: pr.clone(),
            })),
        );
    };
    let k = |c: KeyCode| Event::from(KeyEvent(c, Modifiers::NONE));
    let cx = |c: char| Event::KeySeq(vec![KeyEvent::ctrl('X'), KeyEvent::new(c, Modifiers::NONE)]);
    b(&mut rl, k(KeyCode::Up), Act::Prev(true));
    b(&mut rl, k(KeyCode::Down), Act::Next(true));
    b(&mut rl, Event::from(KeyEvent::ctrl('P')), Act::Prev(false));
    b(&mut rl, Event::from(KeyEvent::ctrl('N')), Act::Next(false));
    b(&mut rl, k(KeyCode::PageUp), Act::PgUp);
    b(&mut rl, k(KeyCode::PageDown), Act::PgDn);
    b(&mut rl, k(KeyCode::F(1)), Act::Help);
    b(&mut rl, k(KeyCode::F(2)), Act::Dup);
    b(&mut rl, k(KeyCode::F(3)), Act::Del);
    b(&mut rl, k(KeyCode::F(5)), Act::BgPrint);
    b(&mut rl, cx('h'), Act::Help);
    b(&mut rl, cx('d'), Act::Dup);
    b(&mut rl, cx('k'), Act::Del);
    b(&mut rl, Event::from(KeyEvent::ctrl('C')), Act::Restore);
    b(&mut rl, Event::from(KeyEvent::ctrl('D')), Act::CtrlD);
    b(&mut rl, Event::from(KeyEvent::ctrl('S')), Act::Save);
    b(&mut rl, k(KeyCode::Enter), Act::Enter);
    b(&mut rl, Event::from(KeyEvent::ctrl('_')), Act::UndoGuard);
    rl.bind_sequence(
        Event::KeySeq(vec![
            KeyEvent::ctrl('X'),
            KeyEvent(KeyCode::Enter, Modifiers::NONE),
        ]),
        EventHandler::Simple(Cmd::Newline),
    );

    print!("\x1b[H\x1b[2J");
    loop {
        let (text, n) = {
            let mut s = st.lock().unwrap();
            s.accepted = false;
            s.loaded = s.deck[s.idx].clone();
            (s.deck[s.idx].clone(), s.deck.len())
        };
        let p = prompt(st.lock().unwrap().idx, n);
        let line = rl.readline_with_initial(&p, (&text, ""))?;
        let mut s = st.lock().unwrap();
        if s.quit {
            println!("QUIT");
            break;
        }
        let i = s.idx;
        s.deck[i] = line.clone();
        println!("RAN<{}>", line.replace('\n', "\\n"));
        if i + 1 < s.deck.len() {
            s.idx += 1;
        }
    }
    Ok(())
}
