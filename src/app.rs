// SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
//
// SPDX-License-Identifier: MIT

//! Presenting a script (docs/specs/0001-teleprompt.md S3, S5, S6, S7): the
//! prompt, running each command through the relay, saving, quitting.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::cli::Cli;
use crate::editor::{self, Action, Deck, Editor, PromptInfo};
use crate::relay::{self, StepEnd, Terminal, Winch};
use crate::rescue::{self, Rescue};
use crate::save;
use crate::script::{self, Script};
use crate::session::{self, Event, Outcome, Session};
use crate::{picture, probe, splash};

/// S7: after the hang-up, Bash has 3 seconds before SIGTERM, then 2 more
/// before SIGKILL.
const END_GRACE: (Duration, Duration) = (Duration::from_secs(3), Duration::from_secs(2));

/// Whether to color (D11), decided once at start.
static COLOR: AtomicBool = AtomicBool::new(true);

/// `text` dimmed, unless without colors (S6, D11).
fn dim(text: &str) -> String {
    if COLOR.load(Ordering::Relaxed) {
        format!("\x1b[2m{text}\x1b[0m")
    } else {
        text.to_string()
    }
}

/// A dimmed line of teleprompt's own, outside a read (S6).
fn note(text: &str) {
    eprintln!("{}", dim(text));
}

/// Asks a one-key question on the terminal: the first key among `keys`
/// (lowercase) is the answer; Enter answers `default` if there is one;
/// Esc and Ctrl-C answer `cancel`.
fn ask(
    term: &mut Terminal,
    question: &str,
    keys: &str,
    default: Option<char>,
    cancel: char,
) -> char {
    use std::io::Write;
    let mut out = std::io::stdout();
    let _ = write!(out, "{} ", dim(question));
    let _ = out.flush();
    let answer = (|| -> std::io::Result<char> {
        term.raw()?;
        loop {
            let mut byte = [0u8; 1];
            // SAFETY: reads into a valid buffer from standard input.
            let n = unsafe { libc::read(0, byte.as_mut_ptr().cast(), 1) };
            if n <= 0 {
                return Ok(cancel);
            }
            let c = (byte[0] as char).to_ascii_lowercase();
            match byte[0] {
                b'\r' | b'\n' if default.is_some() => return Ok(default.expect("checked")),
                0x1b | 0x03 => return Ok(cancel),
                _ if keys.contains(c) => return Ok(c),
                _ => {}
            }
        }
    })()
    .unwrap_or(cancel);
    let _ = term.restore();
    println!("{answer}");
    answer
}

/// Whether a save could replace the script (S11): the file, or what its
/// links lead to, and its directory (the temporary file goes there).
fn writable(path: &Path) -> bool {
    let Ok(target) = save::target(path) else {
        return false;
    };
    let dir = match target.parent() {
        Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let ok = |p: &Path| {
        let Ok(c) = std::ffi::CString::new(p.as_os_str().as_encoded_bytes()) else {
            return false;
        };
        // SAFETY: access on a valid C string.
        unsafe { libc::access(c.as_ptr(), libc::W_OK) == 0 }
    };
    ok(&target) && ok(&dir)
}

/// Erases the `rows` rows a read took, the cursor on the row below them
/// (S6: no residue when a read ends without running its command).
fn erase(term: &Terminal, rows: usize) {
    use std::io::Write;
    if term.dumb || rows == 0 {
        return;
    }
    let mut out = std::io::stdout();
    let _ = write!(out, "\x1b[{rows}A\r\x1b[J");
    let _ = out.flush();
}

/// The working directory as the prompt shows it: `~` for the home.
fn display_cwd(pwd: &Path) -> String {
    match std::env::var_os("HOME").map(PathBuf::from) {
        Some(home) if pwd == home => "~".into(),
        Some(home) => match pwd.strip_prefix(&home) {
            Ok(rest) if !home.as_os_str().is_empty() && home != Path::new("/") => {
                format!("~/{}", rest.display())
            }
            _ => pwd.display().to_string(),
        },
        None => pwd.display().to_string(),
    }
}

/// A shell word holding `text` exactly.
pub fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

struct App {
    path: PathBuf,
    name: String,
    /// The file's bytes as last loaded or saved: a save first checks that
    /// the file still holds them (S7).
    on_disk: Vec<u8>,
    /// The commands as last loaded or saved: what "unsaved" compares to.
    file_commands: Vec<String>,
    shebang: Option<String>,
    init: Option<PathBuf>,
    strict_init: bool,
    options: session::Options,
}

impl App {
    fn unsaved(&self, deck: &Deck) -> bool {
        deck.texts() != self.file_commands
    }

    fn render(&self, deck: &Deck) -> String {
        script::render(&Script {
            shebang: self.shebang.clone(),
            commands: deck
                .texts()
                .into_iter()
                .map(|text| script::Command { text, line: 0 })
                .collect(),
        })
    }

    /// Ctrl-S (S7): saved atomically; if the file changed on disk since it
    /// was loaded or saved, asks first. Returns whether it saved.
    fn save(&mut self, term: &mut Terminal, deck: &mut Deck) -> bool {
        let content = self.render(deck);
        let mut path = self.path.clone();
        let current = std::fs::read(&self.path).ok();
        if !writable(&self.path) {
            let name = self.path.display();
            match ask(
                term,
                &format!("{name} isn't writable. Write a (c)opy, or (a)bort?"),
                "ca",
                None,
                'a',
            ) {
                'c' => path = save::copy_name(&self.path),
                _ => {
                    note("not saved");
                    return false;
                }
            }
        } else if current.as_deref() != Some(&self.on_disk[..]) {
            let name = self.path.display();
            match ask(
                term,
                &format!("{name} changed on disk since it was loaded. (o)verwrite, write a (c)opy, or (a)bort?"),
                "oca",
                None,
                'a',
            ) {
                'o' => {}
                'c' => path = save::copy_name(&self.path),
                _ => {
                    note("not saved");
                    return false;
                }
            }
        }
        match save::write_atomically(&path, content.as_bytes()) {
            Ok(()) => {
                note(&format!("saved {}", path.display()));
                if path == self.path {
                    self.on_disk = content.into_bytes();
                    self.file_commands = deck.texts();
                    deck.mark_saved();
                }
                true
            }
            Err(e) => {
                note(&format!("can't save {}: {e}", path.display()));
                false
            }
        }
    }

    /// Starts a session and runs the init file (S1, S4, S11).
    fn start(&self, term: &mut Terminal, winch: &Winch) -> Result<Session, String> {
        let mut session = Session::start(&self.options).map_err(|e| e.to_string())?;
        if let Some(init) = &self.init {
            let text = format!("source -- {}", shell_quote(&init.to_string_lossy()));
            match relay::run_step(term, &mut session, Some(winch), 0, &text) {
                Ok(StepEnd::Done {
                    outcome: Outcome::Ran(r),
                    ..
                }) if r.status != 0 && self.strict_init => {
                    return Err(format!(
                        "the init file {} failed (exit {})",
                        init.display(),
                        r.status
                    ));
                }
                Ok(StepEnd::Exited(_)) => {
                    return Err(format!(
                        "the init file {} ended the session",
                        init.display()
                    ))
                }
                Err(e) => return Err(e.to_string()),
                Ok(_) => {}
            }
        }
        Ok(session)
    }
}

/// Runs the exit hooks (S4): in the session if it lives, each failure
/// ignored; else each in a new `bash --noprofile --norc` in the last
/// working directory.
fn run_hooks(
    term: &mut Terminal,
    session: &mut Session,
    winch: &Winch,
    hooks: &[String],
    cwd: &Path,
) {
    for hook in hooks {
        if session.exited().is_none() {
            let _ = relay::run_step(term, session, Some(winch), 0, hook);
        } else {
            let _ = std::process::Command::new(session.bash())
                .args(["--noprofile", "--norc", "-c", hook])
                .current_dir(cwd)
                .status();
        }
    }
}

/// One read, the session's output printed above the prompt meanwhile (S5).
fn read(
    editor: &mut Editor,
    session: &mut Session,
    prefill: Option<String>,
) -> rustyline::Result<Action> {
    let printer = editor.printer();
    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let pump = scope.spawn(|| {
            while !stop.load(Ordering::Relaxed) {
                match session.next_event(Some(Duration::from_millis(50))) {
                    Ok(Some(Event::Output(bytes))) => {
                        let text = String::from_utf8_lossy(&bytes).into_owned();
                        let _ = printer.lock().expect("printer").print(text);
                    }
                    Ok(Some(Event::Exited(_))) | Err(_) => break,
                    _ => {}
                }
            }
        });
        let action = editor.read(prefill);
        stop.store(true, Ordering::Relaxed);
        let _ = pump.join();
        action
    })
}

/// S9's probe, or the choice made without it; and the keys typed while
/// it ran.
pub fn detect(
    term: &mut Terminal,
    chosen: Option<crate::cli::Graphics>,
    color: bool,
) -> (probe::Decision, Vec<u8>) {
    let env = probe::Env::from_process(color);
    if let Some(decision) = probe::without_asking(chosen, &env) {
        return (with_cell(decision, term), Vec::new());
    }
    match probe::ask(term) {
        Ok(Ok(answers)) => {
            let keys = answers.keys.clone();
            (with_cell(probe::decide(Some(&answers), &env), term), keys)
        }
        Ok(Err(keys)) => {
            note("the terminal answered no question: no images (see teleprompt --doctor, --graphics)");
            (probe::decide(None, &env), keys)
        }
        Err(_) => (probe::decide(None, &env), Vec::new()),
    }
}

/// The cell size in pixels from the terminal's size, when it didn't say.
fn with_cell(mut decision: probe::Decision, term: &Terminal) -> probe::Decision {
    if decision.cell.is_none() {
        if let Ok(s) = term.size() {
            if s.ws_xpixel > 0 && s.ws_ypixel > 0 && s.ws_row > 0 && s.ws_col > 0 {
                decision.cell = Some((s.ws_ypixel / s.ws_row, s.ws_xpixel / s.ws_col));
            }
        }
    }
    decision
}

/// Shows the splash (S8); never stops the demo.
fn show_splash(
    term: &mut Terminal,
    session: &mut Session,
    winch: &Winch,
    source: &splash::Source,
    decision: &probe::Decision,
    color: bool,
) {
    use std::io::Write;
    if !term.dumb {
        print!("\x1b[H\x1b[2J");
        let _ = std::io::stdout().flush();
    }
    match source {
        splash::Source::File(path) => {
            let size = term.size().map_or((24, 80), |s| (s.ws_row, s.ws_col));
            let target = picture::Target {
                graphics: decision.graphics,
                screen: size,
                cell: decision.cell,
                truecolor: probe::Env::from_process(color).truecolor(),
            };
            match splash::render_file(path, &target, color) {
                Ok(bytes) => {
                    let mut out = std::io::stdout();
                    let _ = out.write_all(&bytes);
                    let _ = out.flush();
                }
                Err(e) => note(&format!(
                    "the splash {} can't be shown: {e}",
                    path.display()
                )),
            }
        }
        splash::Source::Command(command) => {
            match relay::run_step(term, session, Some(winch), 0, command) {
                Ok(StepEnd::Done {
                    outcome: Outcome::Ran(r),
                    ..
                }) if r.status == 0 => {}
                _ => note(&format!("the splash command failed: {command}")),
            }
        }
    }
}

/// Presents the script; the program's exit status.
pub fn run(cli: &Cli, path: &Path, script: Script) -> ExitCode {
    let color = cli.color.resolve(
        std::env::var_os("NO_COLOR").as_deref(),
        std::env::var_os("TERM").as_deref(),
    );
    COLOR.store(color, Ordering::Relaxed);
    let mut term = match Terminal::new(0, 1) {
        Ok(mut term) => {
            term.color = color;
            term
        }
        Err(_) => {
            eprintln!("teleprompt: needs a terminal (standard input and output)");
            return ExitCode::FAILURE;
        }
    };
    let winch = match Winch::install() {
        Ok(w) => w,
        Err(e) => {
            eprintln!("teleprompt: {e}");
            return ExitCode::FAILURE;
        }
    };
    // Spec 0003: the beats read, and their pane opened, before anything is
    // drawn: the pane narrows this one, and what was drawn would be drawn
    // again.
    let mut beats_pane: Option<BeatsPane> = None;
    let mut pane_error: Option<String> = None;
    let beats = match &cli.beats {
        None => None,
        Some(path) => {
            let loaded = std::fs::read_to_string(path)
                .map_err(|e| e.to_string())
                .and_then(|text| crate::beats::parse(&text));
            let beats = match loaded {
                Ok(b) => b,
                Err(e) => {
                    eprintln!("teleprompt: {}: {e}", path.display());
                    return ExitCode::FAILURE;
                }
            };
            let show = match (&cli.beats_out, cli.beats_pane) {
                (Some(out), _) => editor::BeatsShow::File(out.clone()),
                (None, crate::cli::BeatsPane::Auto) if std::env::var_os("TMUX").is_some() => {
                    match BeatsPane::open() {
                        Ok(pane) => {
                            let file = pane.file.clone();
                            beats_pane = Some(pane);
                            editor::BeatsShow::File(file)
                        }
                        Err(e) => {
                            pane_error = Some(e.to_string());
                            editor::BeatsShow::Messages
                        }
                    }
                }
                _ => editor::BeatsShow::Messages,
            };
            Some((beats, show))
        }
    };
    let siblings = script::siblings(path);
    let init = if cli.no_init {
        None
    } else {
        cli.init.clone().or(siblings.init.clone())
    };
    // S9: what the terminal can do, asked once; keys typed meanwhile kept.
    let (decision, startup_keys) = detect(&mut term, cli.graphics, color);
    let template = cli
        .prompt
        .clone()
        .unwrap_or_else(|| editor::DEFAULT_PROMPT.to_string());
    if let Err(e) = editor::check_template(&template) {
        eprintln!("teleprompt: {e}");
        return ExitCode::from(2);
    }
    let absolute = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let count = script.commands.len();
    let mut options = session::Options::new();
    options.size = term.size().unwrap_or(options.size);
    options.termios = Some(*term.saved());
    options.env.extend([
        ("TELEPROMPT".into(), "1".into()),
        ("TELEPROMPT_SCRIPT".into(), absolute.into_os_string()),
        ("TELEPROMPT_COUNT".into(), count.to_string().into()),
        ("TELEPROMPT_INDEX".into(), "0".into()),
    ]);
    let commands: Vec<String> = script.commands.iter().map(|c| c.text.clone()).collect();
    let mut app = App {
        path: path.to_path_buf(),
        name: path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default(),
        on_disk: std::fs::read(path).unwrap_or_default(),
        file_commands: commands.clone(),
        shebang: script.shebang.clone(),
        init,
        strict_init: cli.strict_init,
        options,
    };
    let mut session = match app.start(&mut term, &winch) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("teleprompt: {e}");
            return ExitCode::FAILURE;
        }
    };

    // S8: the splash on a cleared screen, then the F1 reminder.
    if !cli.no_splash {
        let source = splash::source(
            false,
            cli.splash_cmd.as_deref(),
            cli.splash.as_deref(),
            siblings.splash.as_deref(),
        );
        if let Some(source) = source {
            show_splash(&mut term, &mut session, &winch, &source, &decision, color);
        }
        note("F1 or Ctrl-X h: the keys");
    }
    // S10: the check, quietly; problems named in one line.
    let problems = crate::check::check(path, &script, &app.options.bash, app.init.as_deref())
        .iter()
        .filter(|f| f.problem)
        .count();
    if problems > 0 {
        note(&format!(
            "{problems} problem(s) in this deck: see teleprompt --check"
        ));
    }
    // S11: a script that can't be written.
    if !writable(path) {
        note(&format!(
            "{} isn't writable: Ctrl-S will offer to write a copy",
            path.display()
        ));
    }

    let mut deck = Deck::new(commands);
    if let Some(n) = cli.start {
        deck.index = (n as usize - 1).min(deck.slots.len());
    }
    let info = |session: &Session, name: &str| PromptInfo {
        name: name.to_string(),
        cwd: session
            .last()
            .map(|r| display_cwd(&r.pwd))
            .unwrap_or_default(),
        status: session.last().map_or(0, |r| r.status),
    };
    let mut editor = match Editor::new(deck, template, info(&session, &app.name), color) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("teleprompt: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut typeahead: Vec<u8> = startup_keys;
    // Whether the session's exit hooks have run (when it ended by itself).
    let mut hooks_done = false;

    // Spec 0003: the beats, shown as set up at start.
    if let Some((beats, show)) = beats {
        if let Some(e) = pane_error {
            note(&format!(
                "can't open the beats pane ({e}): beats above the prompt"
            ));
        }
        editor.set_beats(
            crate::beats::Tracker::new(beats),
            show,
            editor::Facts {
                file_commands: app.file_commands.clone(),
                ..editor::Facts::default()
            },
        );
    }

    // S7: what an end without the presenter needs, kept current.
    rescue::update(|r| {
        *r = Some(Rescue {
            script: app.path.clone(),
            shebang: app.shebang.clone(),
            file_commands: app.file_commands.clone(),
            deck: editor.rescue_deck(),
            bash_pid: session.pid(),
            bash: session.bash().to_path_buf(),
            hooks: session.hooks().to_vec(),
            cwd: session
                .last()
                .map(|r| r.pwd.clone())
                .unwrap_or_else(|| PathBuf::from("/")),
            termios: Some(*term.saved()),
        })
    });
    if let Some(note_text) = rescue::leftover_note(&app.path) {
        note(&note_text);
    }

    loop {
        editor.set_info(info(&session, &app.name));
        rescue::update(|r| {
            if let Some(r) = r {
                r.bash_pid = session.pid();
                r.hooks = session.hooks().to_vec();
                r.cwd = session
                    .last()
                    .map(|l| l.pwd.clone())
                    .unwrap_or_else(|| r.cwd.clone());
                r.file_commands = app.file_commands.clone();
            }
        });
        // Keys a command left unread (S5's handover).
        let (prefill, run_now) = if typeahead.is_empty() {
            (None, None)
        } else {
            let current = editor.with_deck(|d| {
                if d.at_end() {
                    String::new()
                } else {
                    d.slots[d.index].text.clone()
                }
            });
            let (text, enter, rest) = editor::apply_typeahead(&current, &typeahead);
            typeahead = rest;
            if enter {
                (None, Some(text))
            } else {
                (Some(text), None)
            }
        };
        let action = match run_now {
            Some(text) => {
                editor.with_deck(|d| {
                    if !d.at_end() {
                        let i = d.index;
                        d.slots[i].text = text.clone();
                    }
                });
                Action::Run(text)
            }
            None => match read(&mut editor, &mut session, prefill) {
                Ok(a) => a,
                // The terminal is gone (S7): as on SIGHUP.
                Err(rustyline::error::ReadlineError::Eof) => rescue::end_on_signal(libc::SIGHUP),
                Err(e) => {
                    eprintln!("teleprompt: {e}");
                    break;
                }
            },
        };
        // A read that didn't run its command leaves no trace (S6).
        if !matches!(action, Action::Run(_)) {
            let cols = term.size().map_or(80, |s| s.ws_col as usize);
            erase(&term, editor.last_rows(cols));
        }
        match action {
            Action::Moved => continue,
            Action::Search | Action::Goto => {
                let found = if action == Action::Search {
                    editor.read_search()
                } else {
                    editor.read_goto()
                };
                let cols = term.size().map_or(80, |s| s.ws_col as usize);
                erase(&term, editor.last_rows(cols));
                match found {
                    Ok(Some(i)) => editor.with_deck(|d| d.index = i),
                    Ok(None) => {}
                    Err(rustyline::error::ReadlineError::Eof) => {
                        rescue::end_on_signal(libc::SIGHUP)
                    }
                    Err(e) => {
                        eprintln!("teleprompt: {e}");
                        break;
                    }
                }
            }
            Action::Reload => {
                let deck = editor.deck();
                let name = app.path.display().to_string();
                if app.unsaved(&deck)
                    && ask(
                        &mut term,
                        &format!("Discard your changes and reload {name}? (y/N)"),
                        "yn",
                        Some('n'),
                        'n',
                    ) != 'y'
                {
                    continue;
                }
                let loaded = std::fs::read(&app.path)
                    .map_err(|e| e.to_string())
                    .and_then(|bytes| {
                        script::parse(&bytes)
                            .map(|s| (bytes, s))
                            .map_err(|e| e.to_string())
                    });
                match loaded {
                    Ok((bytes, script)) => {
                        let commands: Vec<String> =
                            script.commands.into_iter().map(|c| c.text).collect();
                        app.on_disk = bytes;
                        app.shebang = script.shebang;
                        app.file_commands = commands.clone();
                        editor.with_deck(|d| {
                            let index = d.index;
                            *d = Deck::new(commands);
                            d.index = index.min(d.slots.len());
                        });
                        note(&format!("reloaded {name}"));
                        let reloaded = app.file_commands.clone();
                        editor.update_facts(|f| f.file_commands = reloaded);
                    }
                    Err(e) => note(&format!("can't reload {name}: {e}")),
                }
            }
            Action::Save => {
                let mut deck = editor.deck();
                app.save(&mut term, &mut deck);
                editor.with_deck(|d| *d = deck);
                let saved = app.file_commands.clone();
                editor.update_facts(|f| f.file_commands = saved);
            }
            Action::Quit => {
                let deck = editor.deck();
                let quit = if app.unsaved(&deck) {
                    match ask(
                        &mut term,
                        &format!(
                            "Save changes to {}? (y)es, (n)o, (c)ancel",
                            app.path.display()
                        ),
                        "ync",
                        None,
                        'c',
                    ) {
                        'y' => {
                            let mut deck = deck;
                            let saved = app.save(&mut term, &mut deck);
                            editor.with_deck(|d| *d = deck);
                            saved
                        }
                        'n' => true,
                        _ => false,
                    }
                } else {
                    ask(&mut term, "Quit? (y/N)", "yn", Some('n'), 'n') == 'y'
                };
                if quit {
                    break;
                }
            }
            Action::Run(text) => {
                let (at_end, index) = editor.with_deck(|d| (d.at_end(), d.index));
                let mut ran: Option<i32> = None;
                if !editor::is_inert(&text) {
                    match relay::run_step(&mut term, &mut session, Some(&winch), index + 1, &text) {
                        Ok(StepEnd::Done {
                            typeahead: keys,
                            outcome,
                        }) => {
                            // Keys still pending from before the step come
                            // first, then those it left unread.
                            typeahead.extend(keys);
                            // What the beats know of it (spec 0003 S2),
                            // given once the deck has moved on.
                            if let Outcome::Ran(r) = outcome {
                                ran = Some(r.status);
                            }
                        }
                        Ok(StepEnd::Exited(status)) => {
                            let hooks = session.hooks().to_vec();
                            let cwd = session
                                .last()
                                .map(|r| r.pwd.clone())
                                .unwrap_or_else(|| PathBuf::from("/"));
                            run_hooks(&mut term, &mut session, &winch, &hooks, &cwd);
                            hooks_done = true;
                            let code = status
                                .code()
                                .map_or_else(|| "a signal".to_string(), |c| format!("exit {c}"));
                            note(&format!("the session ended ({code})"));
                            if ask(
                                &mut term,
                                "Restart it (a new Bash, the init file again)? (Y/n)",
                                "yn",
                                Some('y'),
                                'n',
                            ) == 'y'
                            {
                                match app.start(&mut term, &winch) {
                                    Ok(s) => {
                                        session = s;
                                        hooks_done = false;
                                    }
                                    Err(e) => {
                                        eprintln!("teleprompt: {e}");
                                        break;
                                    }
                                }
                            } else {
                                break;
                            }
                        }
                        Err(e) => {
                            eprintln!("teleprompt: {e}");
                            break;
                        }
                    }
                }
                if !at_end {
                    editor.with_deck(|d| d.index += 1);
                }
                // The beats see the step's result with the deck as the
                // presenter now sees it (spec 0003 S3).
                if let Some(status) = ran {
                    editor.update_facts(|f| {
                        if at_end {
                            f.off_script = true;
                        } else {
                            f.ran.insert(index + 1);
                            if status == 0 {
                                f.failed.remove(&(index + 1));
                            } else {
                                f.failed.insert(index + 1);
                            }
                        }
                    });
                }
            }
        }
    }

    if !hooks_done {
        let hooks = session.hooks().to_vec();
        let cwd = session
            .last()
            .map(|r| r.pwd.clone())
            .unwrap_or_else(|| PathBuf::from("/"));
        run_hooks(&mut term, &mut session, &winch, &hooks, &cwd);
    }
    let _ = session.end(END_GRACE);
    drop(beats_pane);
    let _ = term.restore();
    ExitCode::SUCCESS
}

/// The beats' pane in tmux (spec 0003 S5): teleprompt itself, in its pane
/// mode, beside teleprompt, the focus kept here; closed when this ends.
struct BeatsPane {
    file: PathBuf,
    id: String,
}

impl BeatsPane {
    fn open() -> std::io::Result<BeatsPane> {
        let file = std::env::temp_dir().join(format!("teleprompt-beats-{}", std::process::id()));
        std::fs::write(&file, "")?;
        let me = std::env::current_exe()?;
        let command = format!(
            "TELEPROMPT_BEATS_PARENT={} {} --show-beats {}",
            std::process::id(),
            shell_quote(&me.to_string_lossy()),
            shell_quote(&file.to_string_lossy())
        );
        let before = pane_width();
        let out = std::process::Command::new("tmux")
            .args([
                "split-window",
                "-h",
                "-l",
                "40",
                "-d",
                "-P",
                "-F",
                "#{pane_id}",
                &command,
            ])
            .output()?;
        if !out.status.success() {
            return Err(std::io::Error::other(
                String::from_utf8_lossy(&out.stderr).trim().to_string(),
            ));
        }
        // tmux narrows this pane a moment after it answers: wait for it
        // (a second at most), or the first screen is drawn at the old
        // width, and drawn again.
        let deadline = std::time::Instant::now() + Duration::from_secs(1);
        while pane_width() == before && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(BeatsPane {
            file,
            id: String::from_utf8_lossy(&out.stdout).trim().to_string(),
        })
    }
}

impl Drop for BeatsPane {
    fn drop(&mut self) {
        let _ = std::process::Command::new("tmux")
            .args(["kill-pane", "-t", &self.id])
            .status();
        let _ = std::fs::remove_file(&self.file);
    }
}

/// The beats pane's own loop (spec 0003 S5, `--show-beats FILE`): shows
/// the title, the step's number and its text, redrawn when the file
/// changes; ends when teleprompt does.
pub fn show_beats(file: &Path) -> ExitCode {
    use std::io::Write;
    let parent: Option<libc::pid_t> = std::env::var("TELEPROMPT_BEATS_PARENT")
        .ok()
        .and_then(|p| p.parse().ok());
    let mut shown = None;
    print!("\x1b[?25l");
    loop {
        // SAFETY: kill with signal 0 only checks that the process exists.
        let alive = parent.is_none_or(|p| unsafe { libc::kill(p, 0) } == 0);
        let Ok(content) = std::fs::read_to_string(file) else {
            break;
        };
        if !alive {
            break;
        }
        let size = pane_width();
        if shown.as_ref() != Some(&(content.clone(), size)) {
            let mut lines = content.lines();
            let title = lines.next().unwrap_or("");
            let step = lines.next().unwrap_or("");
            let mut out = String::from("\x1b[H\x1b[2J");
            out.push_str(&format!(
                "\x1b[1;36m {title}\x1b[0m\x1b[2m  {step}\x1b[0m\r\n\r\n"
            ));
            // Paragraphs reflowed to the pane's width; the file's line
            // breaks within one are the author's editor's, not meant.
            let text = lines.collect::<Vec<_>>().join("\n");
            for (i, paragraph) in text.split("\n\n").enumerate() {
                if i > 0 {
                    out.push_str("\r\n");
                }
                let joined = paragraph.split_whitespace().collect::<Vec<_>>().join(" ");
                for piece in wrap(&joined, size - 2) {
                    out.push_str(&format!(" {piece}\r\n"));
                }
            }
            out.push_str("\r\n\x1b[2m Ctrl-] next · Ctrl-\\ previous\x1b[0m");
            let mut stdout = std::io::stdout();
            let _ = stdout.write_all(out.as_bytes());
            let _ = stdout.flush();
            shown = Some((content, size));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    ExitCode::SUCCESS
}

/// The terminal's width in columns, on standard output (at least 20).
fn pane_width() -> usize {
    // SAFETY: TIOCGWINSZ fills in a zeroed struct from standard output.
    unsafe {
        let mut s: libc::winsize = std::mem::zeroed();
        libc::ioctl(1, libc::TIOCGWINSZ as _, &mut s);
        s.ws_col.max(20) as usize
    }
}

/// Words wrapped to `width` columns (a line of its own kept empty).
fn wrap(line: &str, width: usize) -> Vec<String> {
    let mut out = vec![String::new()];
    for word in line.split(' ') {
        let last = out.last_mut().expect("one line");
        if !last.is_empty() && last.chars().count() + 1 + word.chars().count() > width {
            out.push(word.to_string());
        } else {
            if !last.is_empty() {
                last.push(' ');
            }
            last.push_str(word);
        }
    }
    out
}
