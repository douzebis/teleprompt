// SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
//
// SPDX-License-Identifier: MIT

//! Running a command (docs/specs/0001-teleprompt.md S5): while a step runs,
//! teleprompt relays between the real terminal and the session's
//! pseudo-terminal, byte for byte, both ways, interpreting nothing; Ctrl-C
//! and Ctrl-Z are bytes the pseudo-terminal turns into signals.
//!
//! - The real terminal is raw for the step; the pseudo-terminal has the
//!   real terminal's settings (as they were before) and size, the size
//!   again on every SIGWINCH.
//! - The session's report is the only switch between the command and the
//!   line editor: keys read before it go to the command; keys the command
//!   left unread are taken back for the editor (S5's handover).
//! - After the step: the modes a command may leave on are turned off, the
//!   partial line is closed (zsh's method), and the outcome is shown.
//! - The emergency stop (D10): a third Ctrl-C within 2 seconds while Bash
//!   owns the terminal offers to stop the processes the step started.

use std::io::{self, Write};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};
use std::process::ExitStatus;
use std::sync::atomic::{AtomicI32, Ordering};
use std::time::{Duration, Instant};

use crate::emergency::{self, StepGroups, Trigger};
use crate::session::{self, Event, Outcome, Report, Session};

/// What turns off the modes a command may leave on (S5): cursor shown,
/// attributes reset, mouse tracking off (each protocol), keypad normal,
/// bracketed paste off, kitty keyboard flags cleared. Not the alternate
/// screen: leaving it when a program already did moves the cursor on many
/// terminals.
pub const MODE_RESETS: &str = concat!(
    "\x1b[?25h",
    "\x1b[0m",
    "\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1005l\x1b[?1006l\x1b[?1015l\x1b[?1016l",
    "\x1b>",
    "\x1b[?2004l",
    "\x1b[=0;1u",
);

/// The real terminal: two descriptors (input and output, often the same
/// terminal), its settings as they were when teleprompt started.
pub struct Terminal {
    input: RawFd,
    output: RawFd,
    saved: libc::termios,
    raw: bool,
    /// `TERM=dumb`: no escape sequences (S5, S9).
    pub dumb: bool,
    /// Colors in teleprompt's own lines (D11).
    pub color: bool,
}

impl Terminal {
    /// The terminal on `input` and `output`, which the caller keeps open
    /// while this lives.
    pub fn new(input: RawFd, output: RawFd) -> io::Result<Terminal> {
        // SAFETY: the caller keeps the descriptor open.
        let saved = session::termios(unsafe { BorrowedFd::borrow_raw(input) })?;
        Ok(Terminal {
            input,
            output,
            saved,
            raw: false,
            dumb: std::env::var_os("TERM").is_some_and(|t| t == "dumb"),
            color: true,
        })
    }

    /// Its settings as they were before teleprompt changed them: what the
    /// pseudo-terminal mirrors.
    pub fn saved(&self) -> &libc::termios {
        &self.saved
    }

    /// Its size, in cells and pixels.
    pub fn size(&self) -> io::Result<libc::winsize> {
        // SAFETY: TIOCGWINSZ fills in a zeroed struct from a valid descriptor.
        unsafe {
            let mut size: libc::winsize = std::mem::zeroed();
            if libc::ioctl(self.output, libc::TIOCGWINSZ as _, &mut size) != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(size)
        }
    }

    /// Raw: every byte as typed, for the relay; output as written.
    pub fn raw(&mut self) -> io::Result<()> {
        let mut raw = self.saved;
        // SAFETY: cfmakeraw edits a valid struct; tcsetattr applies it.
        unsafe {
            libc::cfmakeraw(&mut raw);
            if libc::tcsetattr(self.input, libc::TCSANOW, &raw) != 0 {
                return Err(io::Error::last_os_error());
            }
        }
        self.raw = true;
        Ok(())
    }

    /// Back to the settings it had.
    pub fn restore(&mut self) -> io::Result<()> {
        if self.raw {
            // SAFETY: applies the saved settings to a valid descriptor.
            if unsafe { libc::tcsetattr(self.input, libc::TCSANOW, &self.saved) } != 0 {
                return Err(io::Error::last_os_error());
            }
            self.raw = false;
        }
        Ok(())
    }

    fn write(&self, data: &[u8]) -> io::Result<()> {
        // SAFETY: the caller keeps the descriptor open; File is not dropped
        // (into_raw_fd), so it isn't closed here.
        let mut out =
            std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(self.output) });
        out.write_all(data)?;
        out.flush()
    }

    fn read(&self, buf: &mut [u8]) -> io::Result<usize> {
        // SAFETY: reads into a valid buffer from a valid descriptor.
        let n = unsafe { libc::read(self.input, buf.as_mut_ptr().cast(), buf.len()) };
        if n < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(n as usize)
    }

    /// Writes bytes to the terminal, as they are.
    pub fn write_out(&self, data: &[u8]) -> io::Result<()> {
        self.write(data)
    }

    /// Reads what the terminal sent within `timeout`; `None` if nothing.
    pub fn read_within(&self, buf: &mut [u8], timeout: Duration) -> io::Result<Option<usize>> {
        let ready = poll(&[Some(self.input_fd())], timeout)?;
        if !ready[0] {
            return Ok(None);
        }
        self.read(buf).map(Some)
    }

    fn input_fd(&self) -> BorrowedFd<'_> {
        // SAFETY: the caller keeps the descriptor open.
        unsafe { BorrowedFd::borrow_raw(self.input) }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.restore();
    }
}

/// The write end of the SIGWINCH self-pipe, for the handler.
static WINCH: AtomicI32 = AtomicI32::new(-1);

extern "C" fn on_winch(_: libc::c_int) {
    let fd = WINCH.load(Ordering::Relaxed);
    if fd >= 0 {
        // SAFETY: write is async-signal-safe; a full pipe already says it.
        unsafe { libc::write(fd, b"w".as_ptr().cast(), 1) };
    }
}

/// SIGWINCH as a readable descriptor: the relay waits on it with the rest.
pub struct Winch {
    read: OwnedFd,
    write: OwnedFd,
}

impl Winch {
    /// Installs the handler (once per process).
    pub fn install() -> io::Result<Winch> {
        let mut fds = [0; 2];
        // SAFETY: pipe fills in two descriptors.
        if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: pipe just created both; each is owned once.
        let (read, write) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
        for fd in [&read, &write] {
            // SAFETY: plain fcntl on valid descriptors.
            unsafe {
                libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC);
                let flags = libc::fcntl(fd.as_raw_fd(), libc::F_GETFL);
                libc::fcntl(fd.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK);
            }
        }
        WINCH.store(write.as_raw_fd(), Ordering::Relaxed);
        // SAFETY: installs a handler that only writes to a pipe.
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = on_winch as *const () as usize;
            action.sa_flags = libc::SA_RESTART;
            libc::sigemptyset(&mut action.sa_mask);
            if libc::sigaction(libc::SIGWINCH, &action, std::ptr::null_mut()) != 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(Winch { read, write })
    }

    /// As if SIGWINCH arrived (the tests' way to resize).
    pub fn notify(&self) {
        // SAFETY: writes one byte to a valid descriptor.
        unsafe { libc::write(self.write.as_raw_fd(), b"w".as_ptr().cast(), 1) };
    }

    /// A handle that can do [`Winch::notify`] from another thread.
    pub fn notifier(&self) -> io::Result<WinchNotifier> {
        Ok(WinchNotifier(self.write.try_clone()?))
    }

    /// Whether it fired since the last call; empties the pipe.
    fn fired(&self) -> bool {
        let mut buf = [0u8; 64];
        let mut any = false;
        // SAFETY: reads into a valid buffer from a valid descriptor.
        while unsafe { libc::read(self.read.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) } > 0 {
            any = true;
        }
        any
    }
}

/// [`Winch::notify`], from anywhere.
pub struct WinchNotifier(OwnedFd);

impl WinchNotifier {
    pub fn notify(&self) {
        // SAFETY: writes one byte to a valid descriptor.
        unsafe { libc::write(self.0.as_raw_fd(), b"w".as_ptr().cast(), 1) };
    }
}

impl Drop for Winch {
    fn drop(&mut self) {
        // The handler stops writing to this pipe before it closes.
        let _ = WINCH.compare_exchange(
            self.write.as_raw_fd(),
            -1,
            Ordering::Relaxed,
            Ordering::Relaxed,
        );
    }
}

/// How a step ended.
#[derive(Debug)]
pub enum StepEnd {
    /// It reported; `typeahead` holds the keys it left unread, for the
    /// line editor (S5's handover).
    Done {
        outcome: Outcome,
        typeahead: Vec<u8>,
    },
    /// Bash exited (S4 items 8, 9).
    Exited(ExitStatus),
}

/// The line that says how a step ended, if anything is to be said (S5).
pub fn outcome_line(outcome: &Outcome) -> Option<String> {
    match outcome {
        Outcome::Discarded(_) => Some("[interrupted]".into()),
        Outcome::Ran(Report {
            stopped: Some(stopped),
            ..
        }) => Some(match stopped.jobs.iter().max() {
            Some(job) if stopped.current => format!("[stopped: job {job}, fg resumes it]"),
            Some(job) => format!("[stopped: job {job}; Bash lost track of it, use fg %{job}]"),
            None => "[stopped]".into(),
        }),
        Outcome::Ran(Report { status: 0, .. }) => None,
        Outcome::Ran(Report { status, .. }) => Some(format!("[exit {status}]")),
    }
}

/// Polls descriptors (`None` entries skipped), at most `timeout`; returns
/// which are readable.
fn poll(fds: &[Option<BorrowedFd<'_>>], timeout: Duration) -> io::Result<Vec<bool>> {
    let mut pollfds: Vec<libc::pollfd> = fds
        .iter()
        .map(|fd| libc::pollfd {
            fd: fd.map_or(-1, |f| f.as_raw_fd()),
            events: libc::POLLIN,
            revents: 0,
        })
        .collect();
    // SAFETY: polls a valid array; negative descriptors are ignored.
    let n = unsafe {
        libc::poll(
            pollfds.as_mut_ptr(),
            pollfds.len() as libc::nfds_t,
            timeout.as_millis() as libc::c_int,
        )
    };
    if n < 0 {
        let e = io::Error::last_os_error();
        if e.kind() != io::ErrorKind::Interrupted {
            return Err(e);
        }
    }
    Ok(pollfds
        .iter()
        .map(|p| p.revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0)
        .collect())
}

/// Runs one step: sends it, relays until Bash reports it (or exits), then
/// closes the partial line, resets the modes and shows the outcome.
pub fn run_step(
    term: &mut Terminal,
    session: &mut Session,
    winch: Option<&Winch>,
    index: usize,
    text: &str,
) -> io::Result<StepEnd> {
    term.raw()?;
    let result = relay(term, session, winch, index, text);
    let restored = term.restore();
    let end = result?;
    restored?;
    Ok(end)
}

fn relay(
    term: &mut Terminal,
    session: &mut Session,
    winch: Option<&Winch>,
    index: usize,
    text: &str,
) -> io::Result<StepEnd> {
    // D10's scope: the groups present before the step are never touched.
    let groups = StepGroups::record(session.pid())?;
    let mut trigger = Trigger::new();
    let mut last_byte = b'\n';
    // A resize at the prompt reaches the session now (S5).
    sync_size(term, session)?;
    session.send(index, text)?;
    loop {
        // The session first: its report is the only switch, and keys still
        // unread when it comes belong to the editor.
        while let Some(event) = session.next_event(Some(Duration::ZERO))? {
            match event {
                Event::Output(bytes) => {
                    if let Some(&b) = bytes.last() {
                        last_byte = b;
                    }
                    term.write(&bytes)?;
                }
                Event::Step(outcome) => {
                    after(term, &outcome, last_byte)?;
                    let typeahead = session.take_typeahead()?;
                    return Ok(StepEnd::Done { outcome, typeahead });
                }
                Event::Exited(status) => {
                    after_output(term, last_byte)?;
                    return Ok(StepEnd::Exited(status));
                }
            }
        }
        let [output, reports] = session.poll_fds();
        let ready = poll(
            &[
                Some(term.input_fd()),
                Some(output),
                Some(reports),
                winch.map(|w| w.read.as_fd()),
            ],
            // Bash's exit is learned from waitpid, which poll can't wait on.
            Duration::from_millis(20),
        )?;
        if winch.is_some_and(|w| ready[3] && w.fired()) {
            sync_size(term, session)?;
        }
        if ready[0] {
            let mut keys = [0u8; 4096];
            let n = term.read(&mut keys)?;
            if n == 0 {
                continue;
            }
            let keys = &keys[..n];
            session.keys(keys)?;
            if let Some(intr) = session.interrupt_char()? {
                let now = Instant::now();
                let fired = keys
                    .iter()
                    .filter(|&&b| b == intr)
                    .fold(false, |f, _| trigger.press(now) || f);
                if fired && emergency::foreground_group(session.master())? == session.pid() {
                    emergency_stop(term, &groups)?;
                    trigger.reset();
                }
            }
        }
    }
}

/// Gives the pseudo-terminal the real terminal's size, if it differs.
fn sync_size(term: &Terminal, session: &Session) -> io::Result<()> {
    let real = term.size()?;
    let current = session.size()?;
    if (real.ws_row, real.ws_col, real.ws_xpixel, real.ws_ypixel)
        != (
            current.ws_row,
            current.ws_col,
            current.ws_xpixel,
            current.ws_ypixel,
        )
    {
        session.set_size(real)?;
    }
    Ok(())
}

/// D10's action: names the step's process groups and asks; on yes, stops
/// them (SIGINT, then SIGKILL after the grace period).
fn emergency_stop(term: &mut Terminal, groups: &StepGroups) -> io::Result<()> {
    let created = groups.created()?;
    if created.is_empty() {
        term.write(b"\r\n[teleprompt: Bash isn't answering Ctrl-C, and this step started no process to stop]\r\n")?;
        return Ok(());
    }
    let names: Vec<String> = created.iter().map(|&g| emergency::describe(g)).collect();
    let ask = format!(
        "\r\n[teleprompt: Bash isn't answering Ctrl-C; this step's processes: {}] Stop them? (Y/n) ",
        names.join(", ")
    );
    term.write(ask.as_bytes())?;
    let yes = loop {
        let ready = poll(&[Some(term.input_fd())], Duration::from_millis(100))?;
        if !ready[0] {
            // The session's output waits in the pseudo-terminal meanwhile,
            // shown once answered, not over the question.
            continue;
        }
        let mut key = [0u8; 64];
        let n = term.read(&mut key)?;
        match key[..n].iter().find_map(|&b| match b {
            b'\r' | b'\n' | b'y' | b'Y' => Some(true),
            b'n' | b'N' | 0x1b => Some(false),
            _ => None,
        }) {
            Some(answer) => break answer,
            None => continue,
        }
    };
    if !yes {
        term.write(b"no\r\n[teleprompt: nothing stopped]\r\n")?;
        return Ok(());
    }
    term.write(b"yes\r\n")?;
    let stopped = emergency::stop(groups, emergency::GRACE)?;
    term.write(
        format!(
            "[teleprompt: interrupted {}, killed {}]\r\n",
            stopped.interrupted.len(),
            stopped.killed.len()
        )
        .as_bytes(),
    )
}

/// After the output of a step that ended: the modes reset, the partial
/// line closed (S5).
fn after_output(term: &mut Terminal, last_byte: u8) -> io::Result<()> {
    if term.dumb {
        if last_byte != b'\n' {
            term.write(b"\r\n")?;
        }
        return Ok(());
    }
    // zsh's method, without its mark: a line's width of spaces, then back
    // and erase. Output ending at column 1 leaves the cursor there, on the
    // same line (the last space waits to wrap); mid-line, the spaces wrap,
    // giving a fresh line. Attributes are reset first, so the spaces are
    // plain.
    let width = term.size().map(|s| s.ws_col).unwrap_or(0).max(1) as usize;
    let mut out = String::from(MODE_RESETS);
    out.push_str(&" ".repeat(width));
    out.push_str("\r\x1b[K");
    term.write(out.as_bytes())
}

fn after(term: &mut Terminal, outcome: &Outcome, last_byte: u8) -> io::Result<()> {
    after_output(term, last_byte)?;
    if let Some(line) = outcome_line(outcome) {
        let colored = if term.dumb || !term.color {
            format!("{line}\r\n")
        } else {
            // Red for a failure or an interruption, yellow for a stop.
            let color = if matches!(
                outcome,
                Outcome::Ran(Report {
                    stopped: Some(_),
                    ..
                })
            ) {
                33
            } else {
                31
            };
            format!("\x1b[{color}m{line}\x1b[0m\r\n")
        };
        term.write(colored.as_bytes())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::Stopped;
    use std::path::PathBuf;

    fn ran(status: i32, stopped: Option<Stopped>) -> Outcome {
        Outcome::Ran(Report {
            seq: 1,
            status,
            pwd: PathBuf::from("/"),
            stopped,
        })
    }

    #[test]
    fn the_outcome_line_says_what_happened() {
        assert_eq!(outcome_line(&ran(0, None)), None);
        assert_eq!(outcome_line(&ran(2, None)).as_deref(), Some("[exit 2]"));
        assert_eq!(outcome_line(&ran(130, None)).as_deref(), Some("[exit 130]"));
        let stopped = |current, jobs: Vec<u32>| Some(Stopped { current, jobs });
        assert_eq!(
            outcome_line(&ran(148, stopped(true, vec![1, 2]))).as_deref(),
            Some("[stopped: job 2, fg resumes it]")
        );
        assert_eq!(
            outcome_line(&ran(148, stopped(false, vec![2]))).as_deref(),
            Some("[stopped: job 2; Bash lost track of it, use fg %2]")
        );
        let discarded = Outcome::Discarded(Report {
            seq: 2,
            status: 130,
            pwd: PathBuf::from("/"),
            stopped: None,
        });
        assert_eq!(outcome_line(&discarded).as_deref(), Some("[interrupted]"));
    }
}
