// SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
//
// SPDX-License-Identifier: MIT

//! Running a command (docs/specs/0001-teleprompt.md S5), end to end: a
//! pseudo-terminal pair plays the presenter's terminal. The relay gets its
//! slave side as the real terminal; the test types into its master side
//! and reads what the terminal was sent. Against the Bash
//! `TELEPROMPT_BASH` names (S12).

use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::process::ExitStatus;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use teleprompt::relay::{self, StepEnd, Terminal, Winch, MODE_RESETS};
use teleprompt::session::{Options, Outcome, Session};

/// The presenter's terminal, faked, with teleprompt's session behind it.
struct Rig {
    /// The terminal's screen side: what the test types into and reads.
    screen: Arc<OwnedFd>,
    shown: Arc<Mutex<Vec<u8>>>,
    term: Terminal,
    session: Session,
    winch: Winch,
    /// Kept open while `term` uses it.
    _slave: OwnedFd,
}

fn size(rows: u16, cols: u16) -> libc::winsize {
    libc::winsize {
        ws_row: rows,
        ws_col: cols,
        ws_xpixel: cols * 9,
        ws_ypixel: rows * 18,
    }
}

/// A terminal of `rows` by `cols`; `tweak` may change its settings before
/// teleprompt starts (and mirrors them).
fn rig_with(rows: u16, cols: u16, tweak: impl FnOnce(&mut libc::termios)) -> Rig {
    let (mut master, mut slave) = (0, 0);
    let mut ws = size(rows, cols);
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
    assert_eq!(rc, 0, "openpty");
    // SAFETY: openpty just created both; each is owned once.
    let (screen, slave) = unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
    // Not inherited by the session's processes.
    for fd in [screen.as_raw_fd(), slave.as_raw_fd()] {
        // SAFETY: plain fcntl on valid descriptors.
        unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
    }
    // SAFETY: plain termios calls on a valid descriptor.
    unsafe {
        let mut t: libc::termios = std::mem::zeroed();
        libc::tcgetattr(slave.as_raw_fd(), &mut t);
        tweak(&mut t);
        libc::tcsetattr(slave.as_raw_fd(), libc::TCSANOW, &t);
    }
    let term = Terminal::new(slave.as_raw_fd(), slave.as_raw_fd()).unwrap();
    let mut options = Options::new();
    options.size = term.size().unwrap();
    options.termios = Some(*term.saved());
    options.env.push(("LC_ALL".into(), "C".into()));
    let session = Session::start(&options).unwrap_or_else(|e| panic!("session: {e}"));
    let screen = Arc::new(screen);
    let shown = Arc::new(Mutex::new(Vec::new()));
    let (fd, sink) = (screen.clone(), shown.clone());
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        loop {
            // SAFETY: reads into a valid buffer from a descriptor kept
            // alive by the Arc.
            let n = unsafe { libc::read(fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
            if n <= 0 {
                break;
            }
            sink.lock().unwrap().extend_from_slice(&buf[..n as usize]);
        }
    });
    Rig {
        screen,
        shown,
        term,
        session,
        winch: Winch::install().unwrap(),
        _slave: slave,
    }
}

fn rig() -> Rig {
    rig_with(24, 80, |_| {})
}

impl Rig {
    fn step(&mut self, text: &str) -> StepEnd {
        relay::run_step(
            &mut self.term,
            &mut self.session,
            Some(&self.winch),
            1,
            text,
        )
        .unwrap()
    }

    fn shown(&self) -> String {
        String::from_utf8_lossy(&self.shown.lock().unwrap()).into_owned()
    }

    /// A typist: runs `act` on the terminal's screen side, from another
    /// thread, whenever what is shown changes, until `act` returns true or
    /// 10 seconds pass.
    fn typist(
        &self,
        mut act: impl FnMut(&str, &dyn Fn(&[u8])) -> bool + Send + 'static,
    ) -> std::thread::JoinHandle<()> {
        let (screen, shown) = (self.screen.clone(), self.shown.clone());
        std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(10);
            let fd: RawFd = screen.as_raw_fd();
            let type_keys = move |keys: &[u8]| {
                // SAFETY: writes from a valid buffer to a valid descriptor.
                unsafe { libc::write(fd, keys.as_ptr().cast(), keys.len()) };
            };
            while Instant::now() < deadline {
                let now = String::from_utf8_lossy(&shown.lock().unwrap()).into_owned();
                if act(&now, &type_keys) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        })
    }

    /// Types `keys` once `marker` is shown.
    fn type_after(&self, marker: &'static str, keys: &'static [u8]) -> std::thread::JoinHandle<()> {
        self.typist(move |shown, type_keys| {
            if shown.contains(marker) {
                type_keys(keys);
                return true;
            }
            false
        })
    }

    /// Waits until what is shown contains `text` (the reader runs apart).
    fn wait_shown(&self, text: &str) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !self.shown().contains(text) {
            assert!(
                Instant::now() < deadline,
                "never shown: {text:?} in {:?}",
                self.shown()
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

fn done(end: StepEnd) -> (Outcome, Vec<u8>) {
    match end {
        StepEnd::Done { outcome, typeahead } => (outcome, typeahead),
        StepEnd::Exited(status) => panic!("the session exited: {status:?}"),
    }
}

fn status(outcome: &Outcome) -> i32 {
    match outcome {
        Outcome::Ran(r) => r.status,
        other => panic!("{other:?}"),
    }
}

#[test]
fn output_is_relayed_and_the_partial_line_closed() {
    let mut r = rig();
    let (outcome, _) = done(r.step("printf abc"));
    assert_eq!(status(&outcome), 0);
    let closing = format!("abc{MODE_RESETS}{}\r\x1b[K", " ".repeat(80));
    r.wait_shown(&closing);
}

#[test]
fn a_dumb_terminal_gets_a_newline_and_no_escapes() {
    let mut r = rig();
    r.term.dumb = true;
    done(r.step("printf abc"));
    r.wait_shown("abc\r\n");
    assert!(!r.shown().contains('\x1b'), "{:?}", r.shown());
}

#[test]
fn keys_reach_the_command() {
    let mut r = rig();
    let typist = r.type_after("ASK", b"yes\r");
    let (outcome, typeahead) = done(r.step("echo ASK; read -r x; echo \"got:$x\""));
    typist.join().unwrap();
    assert_eq!(status(&outcome), 0);
    r.wait_shown("got:yes");
    assert!(typeahead.is_empty(), "{typeahead:?}");
}

/// Presses `key` every 300 ms once `marker` shows, answering yes if the
/// emergency stop asks (Bash 5.3 can be left owning the terminal, S4
/// item 7), until the step ends.
fn pressing(r: &Rig, marker: &'static str, key: &'static [u8]) -> std::thread::JoinHandle<()> {
    let mut last: Option<Instant> = None;
    let mut answered = false;
    let mut presses = 0;
    r.typist(move |shown, type_keys| {
        if shown.contains("Stop them?") && !answered {
            type_keys(b"y");
            answered = true;
        }
        if shown.contains(marker)
            && !answered
            && presses < 12
            && last.is_none_or(|t| t.elapsed() > Duration::from_millis(300))
        {
            type_keys(key);
            presses += 1;
            last = Some(Instant::now());
        }
        shown.contains("[exit ") || shown.contains("[stopped")
    })
}

#[test]
fn ctrl_c_interrupts_and_says_so() {
    let mut r = rig();
    let typist = pressing(&r, "RUNNING", b"\x03");
    let (outcome, _) = done(r.step("echo RU''NNING; sleep 100"));
    typist.join().unwrap();
    assert_eq!(status(&outcome), 130, "{:?}", r.shown());
    r.wait_shown("[exit 130]");
}

#[test]
fn ctrl_z_stops_and_names_the_job() {
    let mut r = rig();
    let typist = pressing(&r, "RUNNING", b"\x1a");
    let (outcome, _) = done(r.step("echo RU''NNING; sleep 100"));
    typist.join().unwrap();
    assert!(
        matches!(&outcome, Outcome::Ran(rep) if rep.stopped.is_some()),
        "{outcome:?}"
    );
    r.wait_shown("[stopped: job 1, fg resumes it]");
}

#[test]
fn a_failure_shows_its_status() {
    let mut r = rig();
    done(r.step("(exit 3)"));
    r.wait_shown("[exit 3]");
}

#[test]
fn the_size_is_mirrored_and_follows_a_resize() {
    let mut r = rig_with(33, 101, |_| {});
    done(r.step("stty size"));
    r.wait_shown("33 101");
    // During a step: the terminal resized, SIGWINCH (its self-pipe).
    let screen = r.screen.clone();
    let winch = r.winch.notifier().unwrap();
    let typist = r.typist(move |shown, _| {
        if shown.contains("READY") {
            let ws = size(40, 120);
            // SAFETY: sets a valid descriptor's size from a valid struct.
            unsafe { libc::ioctl(screen.as_raw_fd(), libc::TIOCSWINSZ as _, &ws) };
            winch.notify();
            return true;
        }
        false
    });
    done(r.step("echo READY; sleep 0.5; stty size"));
    typist.join().unwrap();
    r.wait_shown("40 120");
    // At the prompt: picked up when the next step starts.
    let ws = size(20, 70);
    // SAFETY: as above.
    unsafe { libc::ioctl(r.screen.as_raw_fd(), libc::TIOCSWINSZ as _, &ws) };
    done(r.step("stty size"));
    r.wait_shown("20 70");
}

#[test]
fn the_settings_are_mirrored() {
    let mut r = rig_with(24, 80, |t| t.c_cc[libc::VINTR] = 0x18);
    done(r.step("stty -a"));
    r.wait_shown("intr = ^X");
}

#[test]
fn keys_left_unread_go_to_the_editor() {
    let mut r = rig();
    // A backspace typed during the sleep is applied by the terminal.
    let typist = r.type_after("READY", b"helx\x7flo");
    let (outcome, typeahead) = done(r.step("echo READY; sleep 0.5"));
    typist.join().unwrap();
    assert_eq!(status(&outcome), 0);
    assert_eq!(String::from_utf8_lossy(&typeahead), "hello");
    // And nothing reaches the next step's commands.
    let typist = r.type_after("NEXT", b"\x04");
    done(r.step("echo NEXT; read -r x; echo \"read:[$x]\""));
    typist.join().unwrap();
    r.wait_shown("read:[]");
}

#[test]
fn an_enter_typed_ahead_comes_back_with_its_line() {
    let mut r = rig();
    let typist = r.type_after("READY", b"ab\r");
    let (_, typeahead) = done(r.step("echo READY; sleep 0.5"));
    typist.join().unwrap();
    assert_eq!(String::from_utf8_lossy(&typeahead), "ab\n");
}

#[test]
fn the_emergency_stop_frees_a_stuck_step() {
    let mut r = rig();
    // The stuck state, deterministically: Bash owns the terminal while a
    // child it waits for runs, and ignores SIGINT.
    let mut presses = 0;
    let mut last: Option<Instant> = None;
    let mut answered = false;
    let typist = r.typist(move |shown, type_keys| {
        if shown.contains("Stop them?") && !answered {
            type_keys(b"y");
            answered = true;
            return true;
        }
        if shown.contains("READY")
            && presses < 3
            && last.is_none_or(|t| t.elapsed() > Duration::from_millis(100))
        {
            type_keys(b"\x03");
            presses += 1;
            last = Some(Instant::now());
        }
        false
    });
    let started = Instant::now();
    let (outcome, _) = done(r.step("trap '' INT; echo READY; sleep 100 & wait; trap - INT"));
    typist.join().unwrap();
    assert_eq!(status(&outcome), 0, "{:?}", r.shown());
    assert!(started.elapsed() < Duration::from_secs(10));
    let shown = r.shown();
    assert!(shown.contains("this step's processes:"), "{shown:?}");
    assert!(shown.contains("sleep 100"), "{shown:?}");
    assert!(shown.contains("killed 1"), "{shown:?}");
}

#[test]
fn ctrl_c_in_a_program_that_handles_it_never_fires_the_stop() {
    let mut r = rig();
    let typist = r.typist({
        let mut presses = 0;
        move |shown, type_keys| {
            if shown.contains("READY") && presses < 3 {
                type_keys(b"\x03");
                presses += 1;
                std::thread::sleep(Duration::from_millis(100));
            }
            presses == 3
        }
    });
    let (outcome, _) = done(r.step(
        "bash -c 'trap \"echo caught\" INT; echo READY; for i in 1 2 3 4 5 6 7 8; do sleep 0.2; done'",
    ));
    typist.join().unwrap();
    let shown = r.shown();
    assert!(!shown.contains("Stop them?"), "{shown:?}");
    assert!(shown.contains("caught"), "{shown:?}");
    let _ = outcome;
}

#[test]
fn exit_ends_the_session() {
    let mut r = rig();
    match r.step("exit 3") {
        StepEnd::Exited(status) => assert_eq!(ExitStatus::code(&status), Some(3)),
        other => panic!("{other:?}"),
    }
}
