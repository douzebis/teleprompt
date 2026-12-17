// SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
//
// SPDX-License-Identifier: MIT

//! teleprompt end to end (docs/specs/0001-teleprompt.md S3, S5, S6, S7,
//! S12): the binary in a pseudo-terminal, its screen read back by a
//! terminal emulator (`vt100`), keys typed as a presenter would. Against
//! the Bash `TELEPROMPT_BASH` names.

use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(10);
const ROWS: u16 = 24;
const COLS: u16 = 80;

thread_local! {
    /// The size of the next terminal this test launches.
    static SIZE: std::cell::Cell<(u16, u16)> = const { std::cell::Cell::new((ROWS, COLS)) };
    /// What the next terminal answers to S9's questions, if anything (a
    /// real terminal answers at least DA1; vt100 answers nothing).
    static ANSWER: std::cell::Cell<Option<&'static [u8]>> = const { std::cell::Cell::new(None) };
}

/// teleprompt running in a terminal, as a presenter sees it.
struct Screen {
    master: Arc<OwnedFd>,
    child: Child,
    parser: Arc<Mutex<vt100::Parser>>,
    dir: PathBuf,
    cols: u16,
    /// Stops the reader thread (which waits with poll, so it can stop).
    stop: Arc<std::sync::atomic::AtomicBool>,
    reader: Option<std::thread::JoinHandle<()>>,
}

impl Screen {
    /// teleprompt on `deck` (written as `deck.sh` in a fresh directory,
    /// which is also `HOME` and the working directory).
    fn launch(name: &str, deck: &str, args: &[&str]) -> Screen {
        let mut argv: Vec<String> = vec![env!("CARGO_BIN_EXE_teleprompt").into()];
        argv.extend(args.iter().map(|a| a.to_string()));
        argv.push("deck.sh".into());
        Screen::spawn(name, deck, &argv)
    }

    /// As `launch`, with extra environment variables.
    fn launch_env(name: &str, deck: &str, env: &[(&str, &str)]) -> Screen {
        let dir =
            std::env::temp_dir().join(format!("teleprompt-app-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let argv = [
            env!("CARGO_BIN_EXE_teleprompt").to_string(),
            "deck.sh".into(),
        ];
        let vars: Vec<(String, String)> = env
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        Screen::spawn_with(dir, deck, &argv, &vars)
    }

    /// An interactive Bash with job control in the terminal, as a
    /// presenter's shell, `teleprompt deck.sh` typed at its prompt.
    fn launch_in_shell(name: &str, deck: &str) -> Screen {
        let bash = std::env::var("TELEPROMPT_BASH").unwrap_or_else(|_| "bash".into());
        let argv = [bash, "--norc".into(), "--noprofile".into(), "-i".into()];
        let s = Screen::spawn(name, deck, &argv);
        s.keys(format!("PS1='$ '; {} deck.sh\r", env!("CARGO_BIN_EXE_teleprompt")).as_bytes());
        s
    }

    /// As `launch`, with `deck.sh.unsaved` already there.
    fn spawn_keeping(name: &str, deck: &str, unsaved: &str) -> Screen {
        let dir =
            std::env::temp_dir().join(format!("teleprompt-app-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("deck.sh.unsaved"), unsaved).unwrap();
        Screen::spawn_in(
            dir,
            deck,
            &[env!("CARGO_BIN_EXE_teleprompt").into(), "deck.sh".into()],
        )
    }

    fn spawn(name: &str, deck: &str, argv: &[String]) -> Screen {
        let dir =
            std::env::temp_dir().join(format!("teleprompt-app-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Screen::spawn_in(dir, deck, argv)
    }

    fn spawn_in(dir: PathBuf, deck: &str, argv: &[String]) -> Screen {
        Screen::spawn_with(dir, deck, argv, &[])
    }

    fn spawn_with(dir: PathBuf, deck: &str, argv: &[String], env: &[(String, String)]) -> Screen {
        if std::fs::read_to_string(dir.join("deck.sh")).ok().as_deref() != Some(deck) {
            std::fs::write(dir.join("deck.sh"), deck).unwrap();
        }
        let (mut master, mut slave) = (0, 0);
        let mut ws = libc::winsize {
            ws_row: SIZE.get().0,
            ws_col: SIZE.get().1,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        // SAFETY: openpty fills in the two descriptors.
        let rc = unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &raw mut ws,
            )
        };
        assert_eq!(rc, 0);
        // SAFETY: openpty just created both; each is owned once.
        let (master, slave) =
            unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
        // Not inherited by teleprompt: it would keep the terminal open
        // (and a hang-up would never come).
        for fd in [master.as_raw_fd(), slave.as_raw_fd()] {
            // SAFETY: plain fcntl on valid descriptors.
            unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
        }
        let slave_raw = slave.as_raw_fd();
        let mut command = Command::new(&argv[0]);
        command
            .args(&argv[1..])
            .current_dir(&dir)
            .env("HOME", &dir)
            .env("TERM", "xterm-256color")
            .env("LC_ALL", "C.UTF-8")
            .env_remove("NO_COLOR")
            .envs(env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::from(slave.try_clone().unwrap()))
            .stdout(Stdio::from(slave.try_clone().unwrap()))
            .stderr(Stdio::from(slave));
        // SAFETY: only async-signal-safe calls between fork and exec.
        unsafe {
            command.pre_exec(move || {
                libc::setsid();
                libc::ioctl(slave_raw, libc::TIOCSCTTY as _, 0);
                Ok(())
            });
        }
        let child = command.spawn().unwrap();
        let master = Arc::new(master);
        let parser = Arc::new(Mutex::new(vt100::Parser::new(
            SIZE.get().0.try_into().unwrap(),
            SIZE.get().1.try_into().unwrap(),
            0,
        )));
        let (fd, sink) = (master.clone(), parser.clone());
        let answer = ANSWER.get();
        let mut seen = Vec::new();
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stopping = stop.clone();
        let reader = std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while !stopping.load(std::sync::atomic::Ordering::Relaxed) {
                let mut pollfd = libc::pollfd {
                    fd: fd.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                };
                // SAFETY: polls one valid descriptor.
                if unsafe { libc::poll(&mut pollfd, 1, 50) } <= 0 {
                    continue;
                }
                // SAFETY: reads into a valid buffer from a descriptor kept
                // alive by the Arc.
                let n = unsafe { libc::read(fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
                if n <= 0 {
                    break;
                }
                sink.lock().unwrap().process(&buf[..n as usize]);
                // Answer DA1 as the terminal played would.
                if let Some(answer) = answer {
                    seen.extend_from_slice(&buf[..n as usize]);
                    if let Some(at) = seen.windows(3).position(|w| w == b"\x1b[c") {
                        // SAFETY: writes from a valid buffer to a valid
                        // descriptor.
                        unsafe {
                            libc::write(fd.as_raw_fd(), answer.as_ptr().cast(), answer.len())
                        };
                        seen.drain(..at + 3);
                    }
                }
            }
        });
        Screen {
            master,
            child,
            parser,
            dir,
            stop,
            reader: Some(reader),
            cols: SIZE.get().1,
        }
    }

    /// Closes the terminal, as closing its window does: teleprompt, its
    /// session leader, gets SIGHUP.
    fn hang_up(&mut self) {
        // The reader first: a read in progress would keep the side open.
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(reader) = self.reader.take() {
            reader.join().unwrap();
        }
        let null = std::fs::File::options()
            .read(true)
            .write(true)
            .open("/dev/null")
            .unwrap();
        // SAFETY: duplicates a valid descriptor over the terminal's side,
        // closing it in place.
        unsafe { libc::dup2(null.as_raw_fd(), self.master.as_raw_fd()) };
    }

    fn signal(&self, signal: libc::c_int) {
        // SAFETY: plain kill.
        unsafe { libc::kill(self.child.id() as libc::pid_t, signal) };
    }

    fn keys(&self, keys: &[u8]) {
        // SAFETY: writes from a valid buffer to a valid descriptor.
        unsafe { libc::write(self.master.as_raw_fd(), keys.as_ptr().cast(), keys.len()) };
    }

    /// The screen's rows, trailing spaces trimmed.
    fn rows(&self) -> Vec<String> {
        let parser = self.parser.lock().unwrap();
        parser
            .screen()
            .rows(0, self.cols)
            .map(|r| r.trim_end().to_string())
            .collect()
    }

    fn text(&self) -> String {
        self.rows().join("\n")
    }

    /// Waits until `pred` holds of the screen's rows.
    fn wait(&self, what: &str, pred: impl Fn(&[String]) -> bool) {
        let deadline = Instant::now() + LIMIT;
        while !pred(&self.rows()) {
            assert!(
                Instant::now() < deadline,
                "never: {what}\nscreen:\n{}",
                self.text()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Waits until some row is exactly `row`.
    fn wait_row(&self, row: &str) {
        self.wait(row, |rows| rows.iter().any(|r| r == row));
    }

    /// Waits until the screen contains `text`.
    fn wait_text(&self, text: &str) {
        self.wait(text, |rows| rows.join("\n").contains(text));
    }

    /// The row the cursor is on.
    fn cursor_row(&self) -> String {
        let row = self.parser.lock().unwrap().screen().cursor_position().0;
        self.rows()[row as usize].clone()
    }

    fn wait_cursor_row(&self, row: &str) {
        let deadline = Instant::now() + LIMIT;
        while self.cursor_row() != row {
            assert!(
                Instant::now() < deadline,
                "cursor never on {row:?}\nscreen:\n{}",
                self.text()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Waits for teleprompt to exit; its status.
    fn exit_code(&mut self) -> i32 {
        let deadline = Instant::now() + LIMIT;
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status.code().unwrap_or(-1);
            }
            assert!(
                Instant::now() < deadline,
                "teleprompt didn't exit\nscreen:\n{}",
                self.text()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn deck(&self) -> String {
        std::fs::read_to_string(self.dir.join("deck.sh")).unwrap()
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

const ENTER: &[u8] = b"\r";
const CTRL_C: &[u8] = b"\x03";
const CTRL_D: &[u8] = b"\x04";
const CTRL_N: &[u8] = b"\x0e";
const CTRL_P: &[u8] = b"\x10";
const CTRL_S: &[u8] = b"\x13";

#[test]
fn a_deck_is_presented_command_by_command() {
    let s = Screen::launch("present", "echo one\necho two\n", &[]);
    s.wait_cursor_row("[deck:~ (1/2)]$ echo one");
    s.keys(ENTER);
    s.wait_row("one");
    s.wait_cursor_row("[deck:~ (2/2)]$ echo two");
    s.keys(ENTER);
    s.wait_row("two");
    s.wait_cursor_row("[deck:~ (end)]$");
}

#[test]
fn edits_are_kept_and_ctrl_c_restores() {
    let s = Screen::launch("edits", "echo one\necho two\n", &[]);
    s.wait_cursor_row("[deck:~ (1/2)]$ echo one");
    s.keys(b"X");
    s.wait_cursor_row("[deck:~ (1/2)]$ echo oneX");
    s.keys(CTRL_N);
    s.wait_cursor_row("[deck:~ (2/2)]$ echo two");
    s.keys(CTRL_P);
    s.wait_cursor_row("[deck:~ (1/2)]$ echo oneX");
    s.keys(CTRL_C);
    s.wait_cursor_row("[deck:~ (1/2)]$ echo one");
    // Unchanged: a reminder of how to quit.
    s.keys(CTRL_C);
    s.wait_text("Ctrl-D quits");
}

#[test]
fn the_end_takes_a_typed_command() {
    let s = Screen::launch("end", "echo one\n", &[]);
    s.wait_cursor_row("[deck:~ (1/1)]$ echo one");
    s.keys(ENTER);
    s.wait_cursor_row("[deck:~ (end)]$");
    s.keys(b"echo typed\r");
    s.wait_row("typed");
    s.wait_cursor_row("[deck:~ (end)]$");
    // Ctrl-P goes back into the script.
    s.keys(CTRL_P);
    s.wait_cursor_row("[deck:~ (1/1)]$ echo one");
}

#[test]
fn blank_and_comment_commands_send_nothing() {
    let s = Screen::launch("inert", "false\n# --- part 2 ---\n\necho status=$?\n", &[]);
    for _ in 0..4 {
        s.keys(ENTER);
    }
    s.wait_row("status=1");
}

#[test]
fn state_carries_over_and_the_prompt_follows_the_directory() {
    let s = Screen::launch("cd", "mkdir -p sub && cd sub\nx=5\necho x=$x\n", &[]);
    s.keys(ENTER);
    s.wait_cursor_row("[deck:~/sub (2/3)]$ x=5");
    s.keys(ENTER);
    s.keys(ENTER);
    s.wait_row("x=5");
}

#[test]
fn a_failure_is_named() {
    let s = Screen::launch("fail", "(exit 3)\n", &[]);
    s.keys(ENTER);
    s.wait_row("[exit 3]");
}

#[test]
fn quitting_asks_and_ends() {
    let mut s = Screen::launch("quit", "echo one\n", &[]);
    s.wait_cursor_row("[deck:~ (1/1)]$ echo one");
    s.keys(CTRL_D);
    s.wait_text("Quit? (y/N)");
    s.keys(b"y");
    assert_eq!(s.exit_code(), 0);
}

#[test]
fn quitting_with_changes_offers_to_save() {
    let mut s = Screen::launch("unsaved", "echo one\n", &[]);
    s.wait_cursor_row("[deck:~ (1/1)]$ echo one");
    s.keys(b" two");
    s.keys(CTRL_D);
    s.wait_text("Save changes to deck.sh? (y)es, (n)o, (c)ancel");
    s.keys(b"n");
    assert_eq!(s.exit_code(), 0);
    assert_eq!(s.deck(), "echo one\n");
}

#[test]
fn ctrl_s_saves() {
    let mut s = Screen::launch("save", "#!/bin/bash\necho one\necho two\n", &[]);
    s.wait_cursor_row("[deck:~ (1/2)]$ echo one");
    s.keys(b" uno");
    s.keys(CTRL_S);
    s.wait_text("saved deck.sh");
    assert_eq!(s.deck(), "#!/bin/bash\necho one uno\necho two\n");
    s.keys(CTRL_D);
    s.wait_text("Quit? (y/N)");
    s.keys(b"y");
    assert_eq!(s.exit_code(), 0);
}

#[test]
fn duplicate_delete_and_undo() {
    let s = Screen::launch("dup", "echo one\necho two\n", &[]);
    s.wait_cursor_row("[deck:~ (1/2)]$ echo one");
    // F2: duplicate.
    s.keys(b"\x1bOQ");
    s.wait_cursor_row("[deck:~ (2/3)]$ echo one");
    // F3: delete the copy.
    s.keys(b"\x1bOR");
    s.wait_cursor_row("[deck:~ (2/2)]$ echo two");
    // Ctrl-X u: undo the delete.
    s.keys(b"\x18u");
    s.wait_cursor_row("[deck:~ (2/3)]$ echo one");
}

#[test]
fn keys_left_unread_land_on_the_next_command() {
    let s = Screen::launch("typeahead", "echo READY; sleep 0.5\necho next\n", &[]);
    s.wait_cursor_row("[deck:~ (1/2)]$ echo READY; sleep 0.5");
    s.keys(ENTER);
    s.wait_row("READY");
    s.keys(b"hello");
    s.wait_cursor_row("[deck:~ (2/2)]$ echo nexthello");
}

#[test]
fn background_output_is_printed_above_the_prompt() {
    let s = Screen::launch("bg", "(sleep 0.3; echo BACKGROUND) &\necho next\n", &[]);
    s.keys(ENTER);
    s.wait_text("BACKGROUND");
    s.wait_cursor_row("[deck:~ (2/2)]$ echo next");
}

#[test]
fn moving_between_commands_leaves_no_residue() {
    let long = format!("echo {}", "word ".repeat(40));
    let deck = format!("{long}\nfor i in 1 2; do\n  echo $i\ndone\necho short\n");
    // The multi-line command is a block in the file.
    let deck = deck.replace(
        "for i in 1 2; do\n  echo $i\ndone\n",
        "#{\nfor i in 1 2; do\n  echo $i\ndone\n#}\n",
    );
    let s = Screen::launch("residue", &deck, &[]);
    s.wait_text("word word");
    s.keys(CTRL_N);
    s.wait_text("for i in 1 2; do");
    s.keys(CTRL_N);
    s.wait_cursor_row("[deck:~ (3/3)]$ echo short");
    // Nothing of the longer commands is left on screen.
    let rows = s.rows();
    let text = rows.join("\n");
    assert!(!text.contains("word"), "{text}");
    assert!(!text.contains("done"), "{text}");
    s.keys(CTRL_P);
    s.keys(CTRL_P);
    s.wait_text("word word");
    s.keys(CTRL_N);
    s.keys(CTRL_N);
    s.wait_cursor_row("[deck:~ (3/3)]$ echo short");
    let text = s.text();
    assert!(!text.contains("word") && !text.contains("done"), "{text}");
}

#[test]
fn the_prompt_follows_a_count_that_gains_a_digit() {
    let deck: String = (1..=9).map(|k| format!("echo {k}\n")).collect();
    let s = Screen::launch("digits", &deck, &[]);
    s.wait_cursor_row("[deck:~ (1/9)]$ echo 1");
    s.keys(b"\x1bOQ");
    s.wait_cursor_row("[deck:~ ( 2/10)]$ echo 1");
    s.keys(CTRL_N);
    s.wait_cursor_row("[deck:~ ( 3/10)]$ echo 2");
}

#[test]
fn f1_prints_the_keys_above_the_prompt() {
    let s = Screen::launch("help", "echo one\n", &[]);
    s.wait_cursor_row("[deck:~ (1/1)]$ echo one");
    s.keys(b"\x1bOP");
    s.wait_text("F2/Ctrl-X d duplicate");
    s.wait_cursor_row("[deck:~ (1/1)]$ echo one");
}

#[test]
fn ctrl_x_enter_breaks_the_line() {
    let s = Screen::launch("newline", "echo a\n", &[]);
    s.wait_cursor_row("[deck:~ (1/1)]$ echo a");
    s.keys(b"\x18\r");
    s.keys(b"echo b");
    s.wait_cursor_row("echo b");
    s.keys(ENTER);
    s.wait_row("a");
    s.wait_row("b");
}

#[test]
fn tab_completes_file_names() {
    let s = Screen::launch("tab", "cat \n", &[]);
    std::fs::write(s.dir.join("notes-unique.txt"), "NOTES\n").unwrap();
    s.wait_cursor_row("[deck:~ (1/1)]$ cat");
    s.keys(b"notes-u\t");
    s.wait_cursor_row("[deck:~ (1/1)]$ cat notes-unique.txt");
    s.keys(ENTER);
    s.wait_row("NOTES");
}

const HOOK_DECK: &str = "teleprompt_at_exit 'touch hooked'\necho one\n";

#[test]
fn sigterm_saves_the_edits_aside_and_runs_the_hooks() {
    let mut s = Screen::launch("sigterm", HOOK_DECK, &[]);
    s.keys(ENTER);
    s.wait_cursor_row("[deck:~ (2/2)]$ echo one");
    // An edit in progress, not yet moved away from.
    s.keys(b" two");
    s.wait_cursor_row("[deck:~ (2/2)]$ echo one two");
    s.signal(libc::SIGTERM);
    assert_eq!(s.exit_code(), 128 + libc::SIGTERM);
    assert_eq!(s.deck(), HOOK_DECK);
    let unsaved = std::fs::read_to_string(s.dir.join("deck.sh.unsaved")).unwrap();
    assert_eq!(unsaved, "teleprompt_at_exit 'touch hooked'\necho one two\n");
    assert!(s.dir.join("hooked").exists(), "the exit hook didn't run");
}

#[test]
fn sigterm_without_changes_leaves_no_unsaved_file() {
    let mut s = Screen::launch("sigterm-clean", "echo one\n", &[]);
    s.wait_cursor_row("[deck:~ (1/1)]$ echo one");
    s.signal(libc::SIGTERM);
    assert_eq!(s.exit_code(), 128 + libc::SIGTERM);
    assert!(!s.dir.join("deck.sh.unsaved").exists());
}

#[test]
fn a_closed_terminal_saves_the_edits_aside() {
    let mut s = Screen::launch("sighup", HOOK_DECK, &[]);
    s.keys(ENTER);
    s.wait_cursor_row("[deck:~ (2/2)]$ echo one");
    s.keys(b" two");
    s.wait_cursor_row("[deck:~ (2/2)]$ echo one two");
    s.hang_up();
    assert_eq!(s.exit_code(), 128 + libc::SIGHUP);
    let unsaved = std::fs::read_to_string(s.dir.join("deck.sh.unsaved")).unwrap();
    assert!(unsaved.contains("echo one two"), "{unsaved}");
    assert!(s.dir.join("hooked").exists(), "the exit hook didn't run");
}

#[test]
fn a_leftover_unsaved_file_is_reported_at_start() {
    let s = Screen::spawn_keeping("leftover", "echo one\n", "echo old\n");
    s.wait_text("deck.sh.unsaved exists (from ");
    s.wait_cursor_row("[deck:~ (1/1)]$ echo one");
}

#[test]
fn ctrl_z_at_the_prompt_suspends_teleprompt_and_fg_resumes_it() {
    let s = Screen::launch_in_shell("suspend", "echo one\n");
    s.wait_cursor_row("[deck:~ (1/1)]$ echo one");
    s.keys(b"\x1a");
    s.wait_text("Stopped");
    s.keys(b"fg\r");
    s.wait_cursor_row("[deck:~ (1/1)]$ echo one");
    s.keys(ENTER);
    s.wait_row("one");
}

impl Screen {
    /// The color, boldness and dimness of the first cell showing `text`.
    fn style_of(&self, text: &str) -> (vt100::Color, bool, bool) {
        let rows = self.rows();
        let (row, col) = rows
            .iter()
            .enumerate()
            .find_map(|(r, line)| {
                line.find(text)
                    .map(|byte| (r, line[..byte].chars().count()))
            })
            .unwrap_or_else(|| panic!("{text:?} not on screen:\n{}", self.text()));
        let parser = self.parser.lock().unwrap();
        let cell = parser.screen().cell(row as u16, col as u16).unwrap();
        (cell.fgcolor(), cell.bold(), cell.dim())
    }
}

const COLOR_DECK: &str = "echo 'hi' # note\nprintf '%s\\n' \\\n  one\n";

#[test]
fn commands_are_shown_in_syntax_colors() {
    use vt100::Color::{Default, Idx};
    let s = Screen::launch("colors", COLOR_DECK, &[]);
    s.wait_cursor_row("[deck:~ (1/2)]$ echo 'hi' # note");
    assert_eq!(
        s.style_of("echo"),
        (Default, true, false),
        "the command name, bold"
    );
    assert_eq!(
        s.style_of("'hi'"),
        (Idx(2), false, false),
        "a string, green"
    );
    assert_eq!(
        s.style_of("# note"),
        (Idx(4), false, false),
        "a comment, blue"
    );
    assert_eq!(
        s.style_of("[deck"),
        (Idx(8), false, false),
        "the prompt, gray"
    );
    // As run: the same colors, bold.
    s.keys(ENTER);
    s.wait_row("hi");
    assert_eq!(s.style_of("'hi'"), (Idx(2), true, false));
    assert_eq!(s.style_of("# note"), (Idx(4), true, false));
    // A line-ending backslash: dim gray.
    s.wait_text("printf '%s\\n' \\");
    let row = s
        .rows()
        .iter()
        .position(|r| r.ends_with("printf '%s\\n' \\"))
        .unwrap();
    let col = s.rows()[row].chars().count() - 1;
    let parser = s.parser.lock().unwrap();
    let cell = parser.screen().cell(row as u16, col as u16).unwrap();
    assert_eq!((cell.fgcolor(), cell.dim()), (Idx(8), true));
}

#[test]
fn color_never_and_no_color_turn_colors_off() {
    use vt100::Color::Default;
    for (name, args, no_color) in [
        ("never", &["--color", "never"][..], false),
        ("nocolor", &[][..], true),
    ] {
        let s = if no_color {
            Screen::launch_env(name, COLOR_DECK, &[("NO_COLOR", "1")])
        } else {
            Screen::launch(name, COLOR_DECK, args)
        };
        s.wait_cursor_row("[deck:~ (1/2)]$ echo 'hi' # note");
        for piece in ["[deck", "echo", "'hi'", "# note"] {
            assert_eq!(
                s.style_of(piece),
                (Default, false, false),
                "{name}: {piece}"
            );
        }
    }
}

const SEARCH_DECK: &str = "echo alpha\necho beta\nls -l\necho gamma\necho alphabet\n";

#[test]
fn ctrl_r_searches_and_enter_goes_to_the_match() {
    let s = Screen::launch("search", SEARCH_DECK, &[]);
    s.wait_cursor_row("[deck:~ (1/5)]$ echo alpha");
    // From command 1, going back around: alphabet (5), then alpha (1).
    s.keys(b"\x12");
    s.wait_cursor_row("(search)");
    s.keys(b"alph");
    s.wait_text("→ 5: echo alphabet");
    s.keys(b"\x12");
    s.wait_text("→ 1: echo alpha");
    s.keys(b"\x12");
    s.wait_text("→ 5: echo alphabet");
    s.keys(ENTER);
    s.wait_cursor_row("[deck:~ (5/5)]$ echo alphabet");
    // Neither the search line nor the command it left is still shown.
    let text = s.text();
    assert!(!text.contains("(search)"), "{text}");
    assert_eq!(text.matches("echo alpha").count(), 1, "{text}");
}

#[test]
fn a_search_can_be_cancelled() {
    let s = Screen::launch("search-cancel", SEARCH_DECK, &[]);
    s.wait_cursor_row("[deck:~ (1/5)]$ echo alpha");
    s.keys(b"\x12gam");
    s.wait_text("→ 4: echo gamma");
    s.keys(b"\x07");
    s.wait_cursor_row("[deck:~ (1/5)]$ echo alpha");
    assert!(!s.text().contains("(search)"), "{}", s.text());
}

#[test]
fn ctrl_x_g_goes_to_a_command() {
    let s = Screen::launch("goto", SEARCH_DECK, &[]);
    s.wait_cursor_row("[deck:~ (1/5)]$ echo alpha");
    s.keys(b"\x18g");
    s.wait_cursor_row("(go to)    (1 to 5)");
    s.keys(b"3");
    s.wait_text("→ 3: ls -l");
    s.keys(ENTER);
    s.wait_cursor_row("[deck:~ (3/5)]$ ls -l");
}

#[test]
fn ctrl_x_r_reloads_the_script() {
    let s = Screen::launch("reload", "echo one\necho two\n", &[]);
    s.wait_cursor_row("[deck:~ (1/2)]$ echo one");
    std::fs::write(s.dir.join("deck.sh"), "echo uno\necho dos\necho tres\n").unwrap();
    s.keys(b"\x18r");
    s.wait_text("reloaded deck.sh");
    s.wait_cursor_row("[deck:~ (1/3)]$ echo uno");
    // With changes: it asks first.
    s.keys(b"X");
    s.keys(b"\x18r");
    s.wait_text("Discard your changes and reload deck.sh? (y/N)");
    s.keys(b"n");
    s.wait_cursor_row("[deck:~ (1/3)]$ echo unoX");
}

#[test]
fn saving_leaves_no_copy_of_the_command_line() {
    let s = Screen::launch("save-residue", "echo one\n", &[]);
    s.wait_cursor_row("[deck:~ (1/1)]$ echo one");
    s.keys(b" two");
    s.keys(CTRL_S);
    s.wait_text("saved deck.sh");
    s.wait_cursor_row("[deck:~ (1/1)]$ echo one two");
    assert_eq!(s.text().matches("echo one two").count(), 1, "{}", s.text());
}

/// A command of 30 lines, as a block.
fn tall_deck() -> String {
    let lines: Vec<String> = (1..=30).map(|k| format!("echo {k}")).collect();
    format!("#{{\n{}\n#}}\n", lines.join("\n"))
}

/// Up as far as it goes in a command taller than the screen: the cursor
/// stops on the first line still on screen, with a note; an edit there
/// lands there; Ctrl-Home is refused too; the command runs whole.
fn the_fence_holds(name: &str, rows: u16, cols: u16, first_visible: &str) {
    SIZE.set((rows, cols));
    let s = Screen::launch(name, &tall_deck(), &[]);
    s.wait_cursor_row("echo 30");
    for _ in 0..40 {
        s.keys(b"\x1b[A");
    }
    s.wait_text("lines above are off screen");
    s.wait_cursor_row(first_visible);
    s.keys(b"X");
    s.wait_cursor_row(&format!("{first_visible}X"));
    s.keys(b"\x1b[1;5H");
    s.wait_cursor_row(&format!("{first_visible}X"));
    s.wait_text("(lines above are off screen)");
    s.keys(ENTER);
    s.wait_row("30");
}

#[test]
fn the_fence_holds_on_24_rows() {
    the_fence_holds("fence-24", 24, 80, "echo 7");
}

#[test]
fn the_fence_holds_on_15_rows() {
    the_fence_holds("fence-15", 15, 40, "echo 16");
}

#[test]
fn a_splash_and_the_reminder_come_first() {
    let dir = std::env::temp_dir().join(format!("teleprompt-app-splash-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("deck.splash"), "MY TALK TITLE\n").unwrap();
    let argv = [
        env!("CARGO_BIN_EXE_teleprompt").to_string(),
        "deck.sh".into(),
    ];
    let s = Screen::spawn_in(dir, "echo one\n", &argv);
    s.wait_row("MY TALK TITLE");
    s.wait_row("F1 or Ctrl-X h: the keys");
    s.wait_cursor_row("[deck:~ (1/1)]$ echo one");
}

#[test]
fn a_splash_command_runs_in_the_session() {
    let s = Screen::launch(
        "splash-cmd",
        "echo one\n",
        &["--splash-cmd", "echo TITLE-$TELEPROMPT_COUNT"],
    );
    s.wait_row("TITLE-1");
    s.wait_cursor_row("[deck:~ (1/1)]$ echo one");
}

#[test]
fn no_splash_means_no_reminder_either() {
    let s = Screen::launch("no-splash", "echo one\n", &["--no-splash"]);
    s.wait_cursor_row("[deck:~ (1/1)]$ echo one");
    assert!(!s.text().contains("F1 or Ctrl-X h"), "{}", s.text());
}

#[test]
fn a_splash_that_cant_be_shown_is_a_warning() {
    let dir = std::env::temp_dir().join(format!("teleprompt-app-badsplash-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("deck.splash.png"), "not a png").unwrap();
    let argv = [
        env!("CARGO_BIN_EXE_teleprompt").to_string(),
        "deck.sh".into(),
    ];
    let s = Screen::spawn_in(dir, "echo one\n", &argv);
    s.wait_text("the splash deck.splash.png can't be shown");
    s.wait_cursor_row("[deck:~ (1/1)]$ echo one");
}

/// `--doctor` in a terminal answering as `answer`; its report.
fn doctor(name: &str, answer: Option<&'static [u8]>) -> Screen {
    ANSWER.set(answer);
    let argv = [
        env!("CARGO_BIN_EXE_teleprompt").to_string(),
        "--doctor".into(),
    ];
    let s = Screen::spawn(name, "", &argv);
    ANSWER.set(None);
    s
}

#[test]
fn the_probe_finds_kitty() {
    let s = doctor(
        "probe-kitty",
        Some(b"\x1b_Gi=31;OK\x1b\\\x1b[6;20;10t\x1b[?62;22c"),
    );
    s.wait_text("images: Kitty, kitty's graphics query answered");
    s.wait_text("cell: 10x20 pixels");
}

#[test]
fn the_probe_finds_sixel() {
    let s = doctor("probe-sixel", Some(b"\x1b[?62;4;22c"));
    s.wait_text("images: Sixel, the device attributes list sixel");
}

#[test]
fn the_probe_falls_back_to_half_blocks() {
    let s = doctor("probe-blocks", Some(b"\x1b[?62;22c"));
    s.wait_text("images: Blocks, no image protocol: half-blocks");
}

#[test]
fn a_terminal_that_answers_nothing_gets_no_images() {
    let s = doctor("probe-silent", None);
    s.wait_text("images: None, the terminal answered nothing");
}

#[test]
fn problems_are_named_in_one_line_at_start() {
    let s = Screen::launch("problems", "echo one\nif true; then\n", &[]);
    s.wait_text("1 problem(s) in this deck: see teleprompt --check");
    s.wait_cursor_row("[deck:~ (1/2)]$ echo one");
}

#[test]
fn an_unwritable_script_is_saved_as_a_copy() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("teleprompt-app-readonly-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("deck.sh"), "echo one\n").unwrap();
    std::fs::set_permissions(dir.join("deck.sh"), std::fs::Permissions::from_mode(0o444)).unwrap();
    let argv = [
        env!("CARGO_BIN_EXE_teleprompt").to_string(),
        "deck.sh".into(),
    ];
    let s = Screen::spawn_in(dir.clone(), "echo one\n", &argv);
    s.wait_text("deck.sh isn't writable: Ctrl-S will offer to write a copy");
    s.keys(b" two");
    s.keys(CTRL_S);
    s.wait_text("deck.sh isn't writable. Write a (c)opy, or (a)bort?");
    s.keys(b"c");
    s.wait_text("saved deck.edited.sh");
    assert_eq!(
        std::fs::read_to_string(dir.join("deck.edited.sh")).unwrap(),
        "echo one two\n"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("deck.sh")).unwrap(),
        "echo one\n"
    );
}

#[test]
fn the_tutorial_beats_follow_the_session() {
    let argv = [
        env!("CARGO_BIN_EXE_teleprompt").to_string(),
        "--tutorial".into(),
        // The beats above the prompt: no tmux session of its own.
        "--beats-pane".into(),
        "never".into(),
    ];
    let mut s = Screen::spawn("tutorial", "", &argv);
    let pid = s.child.id();
    s.wait_text("Press Enter to run it.");
    // Its directory is the session's home.
    s.wait_text("[tutorial:~ (1/7)]$");
    s.keys(ENTER);
    s.wait_text("It ran, for real");
    s.keys(ENTER);
    s.wait_text("shell is real; a cd carries over");
    s.keys(b"\x1b[A");
    s.wait_text("Press Down to come back to command 3.");
    // By hand: Ctrl-] the next beat, Ctrl-\ the previous.
    s.keys(b"\x1d");
    s.wait_text("Command 3 asks to be edited");
    s.keys(b"\x1c");
    s.wait("the previous beat shown again", |rows| {
        rows.iter()
            .filter(|r| r.contains("Press Down to come back"))
            .count()
            == 2
    });
    s.keys(CTRL_D);
    s.wait_text("Quit? (y/N)");
    s.keys(b"y");
    assert_eq!(s.exit_code(), 0);
    let dir = std::env::temp_dir().join(format!("teleprompt-tutorial-{pid}"));
    assert!(!dir.exists(), "{} left behind", dir.display());
}

const BEATS: &str = "title: Two beats
steps:
  - text: Run the first command.
    advance_when:
      - ran: 1
  - text: Well done.
";

#[test]
fn inside_tmux_the_beats_get_a_pane() {
    let dir = std::env::temp_dir().join(format!("teleprompt-app-tmux-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    std::fs::write(dir.join("deck.beats"), BEATS).unwrap();
    // A tmux that records what it is asked, and answers a pane id.
    let fake = dir.join("bin/tmux");
    std::fs::write(
        &fake,
        "#!/bin/sh\necho \"$*\" >> \"$(dirname \"$0\")/../tmux.log\"\necho %42\n",
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!(
        "{}:{}",
        dir.join("bin").display(),
        std::env::var("PATH").unwrap()
    );
    let argv = [
        env!("CARGO_BIN_EXE_teleprompt").to_string(),
        "--beats".into(),
        "deck.beats".into(),
        "deck.sh".into(),
    ];
    let env = [
        ("TMUX".to_string(), "fake".to_string()),
        ("PATH".to_string(), path),
    ];
    let mut s = Screen::spawn_with(dir.clone(), "echo one\n", &argv, &env);
    s.wait_cursor_row("[deck:~ (1/1)]$ echo one");
    let log = std::fs::read_to_string(dir.join("tmux.log")).unwrap();
    assert!(
        log.starts_with("split-window -h -l 40 -d -P -F #{pane_id} TELEPROMPT_BEATS_PARENT="),
        "{log}"
    );
    let file = log
        .split("--show-beats ")
        .nth(1)
        .unwrap()
        .trim()
        .trim_matches('\'')
        .to_string();
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "Two beats\n1/2\nRun the first command.\n"
    );
    // Beats aren't printed above the prompt then.
    assert!(!s.text().contains("Run the first command."), "{}", s.text());
    s.keys(ENTER);
    s.wait_row("one");
    let deadline = Instant::now() + LIMIT;
    while std::fs::read_to_string(&file).unwrap_or_default() != "Two beats\n2/2\nWell done.\n" {
        assert!(Instant::now() < deadline, "the beat didn't move");
        std::thread::sleep(Duration::from_millis(10));
    }
    s.wait_cursor_row("[deck:~ (end)]$");
    s.keys(CTRL_D);
    s.wait_text("Quit? (y/N)");
    s.keys(b"y");
    assert_eq!(s.exit_code(), 0);
    let log = std::fs::read_to_string(dir.join("tmux.log")).unwrap();
    assert!(log.contains("kill-pane -t %42"), "{log}");
    assert!(!std::path::Path::new(&file).exists());
}

#[test]
fn the_beats_pane_shows_the_file_until_it_goes() {
    let dir = std::env::temp_dir().join(format!("teleprompt-app-pane-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("beat"), "The title\n3/9\nDo this, then that.\n").unwrap();
    let argv = [
        env!("CARGO_BIN_EXE_teleprompt").to_string(),
        "--show-beats".into(),
        "beat".into(),
    ];
    let mut s = Screen::spawn_in(dir.clone(), "", &argv);
    s.wait_text("The title  3/9");
    s.wait_text("Do this, then that.");
    std::fs::write(dir.join("beat"), "The title\n4/9\nNow the next.\n").unwrap();
    s.wait_text("Now the next.");
    std::fs::remove_file(dir.join("beat")).unwrap();
    assert_eq!(s.exit_code(), 0);
}
