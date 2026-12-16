// SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
//
// SPDX-License-Identifier: MIT

//! The Bash session (docs/specs/0001-teleprompt.md S4): one interactive
//! Bash in a pseudo-terminal, reading its steps from a pipe, reporting on
//! another.
//!
//! - Bash: `bash --noprofile --noediting --rcfile RC -i`, session leader of
//!   the pseudo-terminal (its job-control terminal, taken from standard
//!   error); standard input the step pipe; standard output and error the
//!   pseudo-terminal.
//! - The RC ([`RC`]) arrives on a pipe (`--rcfile /dev/fd/202`), so nothing
//!   is written to disk. Its first act is the handshake (`H`), Bash's own
//!   `BASH_VERSINFO`; then `PROMPT_COMMAND` reports after every step (`R`:
//!   the step's number, status, `$PWD`, and after a stop, the stopped
//!   jobs); `teleprompt_at_exit` sends exit hooks (`X`). All on fd 201,
//!   NUL-separated fields: no Bash string holds a NUL.
//! - A step is one line: its number, the previous status restored, and the
//!   text as `$'…'` with every other byte escaped, run by `eval` with the
//!   terminal as standard input.
//! - Keys reach the terminal only once the step's first statement has
//!   said it began (`B`): Bash has then read the whole line, so a Ctrl-C
//!   can interrupt the step but never cut its line (a cut line's rest runs
//!   as a command line). Should a step still be discarded, a stale report
//!   shows it, and a sync line tells whether it ran (Bash reads in order).
//! - Liveness: `waitpid` on Bash, never an end of file.

use std::collections::{HashSet, VecDeque};
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

/// The descriptor of the report pipe in Bash, high, out of a deck's way.
const REPORT_FD: RawFd = 201;
/// The descriptor Bash reads its RC from, closed by the RC once read.
const RC_FD: RawFd = 202;

/// The oldest Bash supported (D8).
pub const OLDEST: (u32, u32) = (5, 1);
/// The newest Bash the tests ran against: a newer one runs, and `--doctor`
/// and `--check` say it is untested.
pub const NEWEST_TESTED: (u32, u32) = (5, 3);

/// How long Bash has to send its handshake: the only timeout, on a path
/// that is already a failure (not Bash at all).
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

/// The session's RC: read once, from a pipe. The handshake comes first,
/// before anything an old Bash would trip on.
pub const RC: &str = r#"builtin printf 'H\0%s\0%s\0%s\0%s\0' "${BASH_VERSINFO[0]}" "${BASH_VERSINFO[1]}" "${BASH_VERSINFO[2]}" "$BASH_VERSION" >&201
exec 202<&-
set +H
set +o history
unset HISTFILE
PS1= PS2= PS0=
__tp_seq=0 __tp_st=0 __tp_idle= __tp_int=
# The status of the previous step, for the next (S4 item 3).
__tp_restore() { return "$__tp_st"; }
# A step's first statement: its number and index, "began" (the whole line
# has been read: Bash reads a line before running any of it), and the
# previous status restored for the step's text.
__tp_begin() {
    __tp_seq=$1 TELEPROMPT_INDEX=$2
    __tp_busy
    builtin printf 'B\0%s\0' "$1" >&201
    return "$__tp_st"
}
# Between steps Bash ignores SIGINT: a Ctrl-C meant for the step that just
# ended may become a signal only now, and one reaching Bash while it reads
# a line cuts the line, the rest then running as a command line. The
# deck's own SIGINT trap, if any, is kept and given back for each step.
__tp_idle() {
    if [[ -z $__tp_idle ]]; then
        __tp_int=$(builtin trap -p INT)
        builtin trap '' INT
        __tp_idle=1
    fi
}
__tp_busy() {
    if [[ -n $__tp_idle ]]; then
        builtin eval "${__tp_int:-builtin trap - INT}"
        __tp_idle=
    fi
}
# S4: exit hooks, sent when registered.
teleprompt_at_exit() { builtin printf 'X\0%s\0' "$*" >&201; }
# The stopped jobs (S4, S5): "CURRENT N1 N2 ...", CURRENT 1 if Bash has a
# live current job. Job numbers are read from the "[N]" heading `jobs -s`
# lines, each verified: `jobs -p %N` must be a stopped job's leader.
__tp_stopped_jobs() {
    local IFS=$' \t\n' current=0 line n pid
    local -A stopped_pid=() seen=() live_pid=()
    local -a numbers=()
    for pid in $(builtin jobs -s -p); do stopped_pid[$pid]=1; live_pid[$pid]=1; done
    for pid in $(builtin jobs -r -p); do live_pid[$pid]=1; done
    pid=$(builtin jobs -p %+ 2>/dev/null) && [[ -n ${live_pid[$pid]-} ]] && current=1
    while IFS= builtin read -r line; do
        [[ $line =~ ^\[([0-9]+)\] ]] || continue
        n=${BASH_REMATCH[1]}
        [[ -n ${seen[$n]-} ]] && continue
        seen[$n]=1
        pid=$(builtin jobs -p "%$n" 2>/dev/null) || continue
        [[ -n ${stopped_pid[$pid]-} ]] && numbers+=("$n")
    done < <(builtin jobs -s)
    builtin printf '%s' "$current${numbers[*]:+ ${numbers[*]}}"
}
__tp_report() {
    __tp_st=$?
    __tp_idle
    local jobs=
    # Stopped: 128 + a stop signal's number, which differs between systems
    # (SIGTSTP is 20 on Linux, 18 on macOS); Bash names it.
    if ((__tp_st > 128)); then
        case $(builtin kill -l "$__tp_st" 2>/dev/null) in
        TSTP | STOP | TTIN | TTOU) jobs=$(__tp_stopped_jobs) ;;
        esac
    fi
    builtin printf 'R\0%s\0%s\0%s\0%s\0' "$__tp_seq" "$__tp_st" "$PWD" "$jobs" >&201
}
PROMPT_COMMAND=__tp_report
"#;

/// Bash's own report of its version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BashVersion {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
    /// `BASH_VERSION`, as Bash spells it.
    pub full: String,
}

impl BashVersion {
    pub fn supported(&self) -> bool {
        (self.major, self.minor) >= OLDEST
    }
    pub fn tested(&self) -> bool {
        (self.major, self.minor) <= NEWEST_TESTED
    }
}

/// Why the session didn't start.
#[derive(Debug)]
pub enum StartError {
    /// No such program.
    NotFound {
        bash: OsString,
    },
    /// It ended, or sent no handshake in time: not Bash.
    NotBash {
        bash: PathBuf,
    },
    TooOld {
        bash: PathBuf,
        version: BashVersion,
    },
    Io(io::Error),
}

impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (lo, hi) = OLDEST;
        match self {
            StartError::NotFound { bash } => write!(
                f,
                "{} not found (set TELEPROMPT_BASH to Bash {lo}.{hi} or later)",
                bash.to_string_lossy()
            ),
            StartError::NotBash { bash } => {
                write!(f, "{} is not Bash {lo}.{hi} or later", bash.display())
            }
            StartError::TooOld { bash, version } => write!(
                f,
                "{} is Bash {}, older than {lo}.{hi}; install a newer one (macOS ships 3.2: \
                 brew install bash) and set TELEPROMPT_BASH if it isn't first on PATH",
                bash.display(),
                version.full
            ),
            StartError::Io(e) => write!(f, "can't start Bash: {e}"),
        }
    }
}

impl std::error::Error for StartError {}

impl From<io::Error> for StartError {
    fn from(e: io::Error) -> Self {
        StartError::Io(e)
    }
}

/// How to start a session.
#[derive(Debug, Clone)]
pub struct Options {
    /// The Bash to run: `TELEPROMPT_BASH`, else `bash` on `PATH`.
    pub bash: OsString,
    /// Variables added to the session's environment.
    pub env: Vec<(OsString, OsString)>,
    /// The pseudo-terminal's size, in cells and pixels (S5: the real
    /// terminal's).
    pub size: libc::winsize,
    /// The pseudo-terminal's settings (S5: the real terminal's, as they
    /// were before teleprompt made it raw); the system's defaults if none.
    pub termios: Option<libc::termios>,
    pub handshake_timeout: Duration,
}

impl Options {
    /// The defaults: the Bash S4 names, 24 by 80, the system's terminal
    /// settings, the handshake's timeout.
    pub fn new() -> Self {
        Options {
            bash: std::env::var_os("TELEPROMPT_BASH").unwrap_or_else(|| "bash".into()),
            env: Vec::new(),
            size: libc::winsize {
                ws_row: 24,
                ws_col: 80,
                ws_xpixel: 0,
                ws_ypixel: 0,
            },
            termios: None,
            handshake_timeout: HANDSHAKE_TIMEOUT,
        }
    }
}

impl Default for Options {
    fn default() -> Self {
        Self::new()
    }
}

/// The stopped jobs, after a step that ended stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stopped {
    /// Whether Bash has a live current job: if not, `fg` alone fails (Bash's
    /// fork-window bug, S4 item 7) and `fg %N` is the way.
    pub current: bool,
    /// The stopped jobs' numbers.
    pub jobs: Vec<u32>,
}

/// What Bash reports after a step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub seq: u64,
    pub status: i32,
    pub pwd: PathBuf,
    /// After a step that ended stopped (128 + the stop signal's number:
    /// 148 for SIGTSTP on Linux, 146 on macOS).
    pub stopped: Option<Stopped>,
}

/// How a step ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Ran(Report),
    /// A Ctrl-C made Bash discard it before it began: it never ran. The
    /// report is the sync's, Bash's state after.
    Discarded(Report),
}

/// What the session produces.
#[derive(Debug)]
pub enum Event {
    /// Bytes Bash and its commands wrote to the terminal.
    Output(Vec<u8>),
    /// The step being waited for ended.
    Step(Outcome),
    /// Bash exited (S4 items 8 and 9).
    Exited(ExitStatus),
}

/// A running session.
pub struct Session {
    child: Child,
    bash: PathBuf,
    version: BashVersion,
    master: OwnedFd,
    /// The terminal's other side, kept to read its settings and to take
    /// back the keys a step left unread (S5's handover).
    slave: OwnedFd,
    steps: File,
    reports: File,
    buf: Vec<u8>,
    queue: VecDeque<Event>,
    seq: u64,
    awaiting: Option<u64>,
    /// Whether the awaited step's line has been read whole.
    began: bool,
    /// Keys typed before the step began, written once it has.
    held: Vec<u8>,
    syncs: HashSet<u64>,
    exited: Option<ExitStatus>,
    last: Option<Report>,
    hooks: Vec<String>,
}

/// Messages on the report pipe.
#[derive(Debug, PartialEq, Eq)]
enum Message {
    Handshake(BashVersion),
    /// Bash has read the step's whole line and began running it.
    Began(u64),
    Report(Report),
    Hook(String),
}

/// Takes the complete messages off the front of `buf`.
fn messages(buf: &mut Vec<u8>) -> Vec<Message> {
    let mut out = Vec::new();
    loop {
        let fields: Vec<&[u8]> = buf.split(|&b| b == 0).collect();
        // The last piece is what follows the last NUL: incomplete.
        let complete = &fields[..fields.len() - 1];
        let Some(tag) = complete.first() else { break };
        let need = match *tag {
            b"H" => 5,
            b"R" => 5,
            b"X" => 2,
            b"B" => 2,
            // Not ours (a deck writing to fd 201): skip one field.
            _ => 1,
        };
        if complete.len() < need {
            break;
        }
        let text = |k: usize| String::from_utf8_lossy(complete[k]).into_owned();
        let num = |k: usize| text(k).parse::<i64>().ok();
        let message = match *tag {
            b"H" => match (num(1), num(2), num(3)) {
                (Some(major), Some(minor), Some(patch)) => Some(Message::Handshake(BashVersion {
                    major: major as u32,
                    minor: minor as u32,
                    patch: patch as u32,
                    full: text(4),
                })),
                _ => None,
            },
            b"R" => match (num(1), num(2)) {
                (Some(seq), Some(status)) => Some(Message::Report(Report {
                    seq: seq as u64,
                    status: status as i32,
                    pwd: PathBuf::from(OsStr::from_bytes(complete[3])),
                    stopped: parse_stopped(&text(4)),
                })),
                _ => None,
            },
            b"X" => Some(Message::Hook(text(1))),
            b"B" => num(1).map(|seq| Message::Began(seq as u64)),
            _ => None,
        };
        let consumed: usize = complete[..need].iter().map(|f| f.len() + 1).sum();
        buf.drain(..consumed);
        out.extend(message);
    }
    out
}

fn parse_stopped(field: &str) -> Option<Stopped> {
    let mut words = field.split(' ');
    let current = match words.next()? {
        "1" => true,
        "0" => false,
        _ => return None,
    };
    let jobs = words.filter_map(|w| w.parse().ok()).collect();
    Some(Stopped { current, jobs })
}

/// A step's line: `__tp_begin` (its number, `TELEPROMPT_INDEX`, "began",
/// the previous status restored), then the text, every byte but a few
/// plain ones escaped, so the line holds none of Bash's special characters
/// and is one line.
pub fn step_line(seq: u64, index: usize, text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() * 2 + 3);
    quoted.push_str("$'");
    for &b in text.as_bytes() {
        if b.is_ascii_alphanumeric() || b" _-./,:=+".contains(&b) {
            quoted.push(b as char);
        } else {
            quoted.push_str(&format!("\\x{b:02x}"));
        }
    }
    quoted.push('\'');
    format!("__tp_begin {seq} {index}; eval -- {quoted} </dev/tty\n")
}

/// A pipe, both ends close-on-exec.
fn pipe() -> io::Result<(OwnedFd, OwnedFd)> {
    let mut fds = [0; 2];
    // SAFETY: pipe fills in two descriptors.
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: pipe just created both; each is owned once.
    let ends = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
    cloexec(ends.0.as_fd())?;
    cloexec(ends.1.as_fd())?;
    Ok(ends)
}

fn cloexec(fd: BorrowedFd<'_>) -> io::Result<()> {
    // SAFETY: plain fcntl on a valid descriptor.
    if unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// A terminal's settings.
pub fn termios(fd: BorrowedFd<'_>) -> io::Result<libc::termios> {
    // SAFETY: tcgetattr fills in a zeroed struct from a valid descriptor.
    unsafe {
        let mut t: libc::termios = std::mem::zeroed();
        if libc::tcgetattr(fd.as_raw_fd(), &mut t) != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(t)
    }
}

fn nonblocking(fd: BorrowedFd<'_>) -> io::Result<()> {
    // SAFETY: plain fcntl on a valid descriptor.
    unsafe {
        let flags = libc::fcntl(fd.as_raw_fd(), libc::F_GETFL);
        if flags < 0 || libc::fcntl(fd.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK) != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

/// The program a name runs: itself if it holds a `/`, else the first
/// executable of that name on `PATH`.
pub fn resolve(program: &OsStr) -> Option<PathBuf> {
    let path = Path::new(program);
    if program.as_encoded_bytes().contains(&b'/') {
        return path.is_file().then(|| path.to_path_buf());
    }
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(program))
        .find(|candidate| {
            use std::os::unix::fs::PermissionsExt;
            std::fs::metadata(candidate)
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
}

/// Why [`probe`] found no Bash version.
#[derive(Debug)]
pub enum ProbeError {
    NotFound,
    NotBash(PathBuf),
}

/// Asks a Bash its version, plainly (`bash -c`, no session): for
/// `--version`, which must work where no pseudo-terminal does (S4).
pub fn probe(bash: &OsStr, timeout: Duration) -> Result<(PathBuf, BashVersion), ProbeError> {
    let path = resolve(bash).ok_or(ProbeError::NotFound)?;
    let not_bash = || ProbeError::NotBash(path.clone());
    let mut child = Command::new(&path)
        .args(["--norc", "--noprofile", "-c"])
        .arg(r#"builtin printf '%s\n' "${BASH_VERSINFO[0]}" "${BASH_VERSINFO[1]}" "${BASH_VERSINFO[2]}" "$BASH_VERSION""#)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| not_bash())?;
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(not_bash());
            }
        }
    }
    let mut out = String::new();
    child
        .stdout
        .take()
        .ok_or_else(not_bash)?
        .read_to_string(&mut out)
        .map_err(|_| not_bash())?;
    let lines: Vec<&str> = out.lines().collect();
    match lines.as_slice() {
        [major, minor, patch, full] => match (major.parse(), minor.parse(), patch.parse()) {
            (Ok(major), Ok(minor), Ok(patch)) => Ok((
                path.clone(),
                BashVersion {
                    major,
                    minor,
                    patch,
                    full: full.to_string(),
                },
            )),
            _ => Err(not_bash()),
        },
        _ => Err(not_bash()),
    }
}

impl Session {
    /// Starts Bash and waits for its handshake: a Bash too old, or not Bash
    /// at all, is refused (S4, S11).
    pub fn start(options: &Options) -> Result<Session, StartError> {
        let bash = resolve(&options.bash).ok_or_else(|| StartError::NotFound {
            bash: options.bash.clone(),
        })?;

        let (mut master, mut slave) = (0, 0);
        let mut size = options.size;
        // SAFETY: openpty fills in the two descriptors.
        let rc = unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                // Raw: libc declares it `*const` on Linux, `*mut` on macOS.
                &raw mut size,
            )
        };
        if rc != 0 {
            return Err(io::Error::last_os_error().into());
        }
        // SAFETY: openpty just created both; each is owned once.
        let (master, slave) =
            unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
        cloexec(master.as_fd())?;
        cloexec(slave.as_fd())?;
        if let Some(termios) = &options.termios {
            // SAFETY: sets a valid descriptor's settings from a valid struct.
            if unsafe { libc::tcsetattr(slave.as_raw_fd(), libc::TCSANOW, termios) } != 0 {
                return Err(io::Error::last_os_error().into());
            }
        }

        let (steps_r, steps_w) = pipe()?;
        let (reports_r, reports_w) = pipe()?;
        let (rc_r, rc_w) = pipe()?;

        let slave_raw = slave.as_raw_fd();
        let reports_raw = reports_w.as_raw_fd();
        let rc_raw = rc_r.as_raw_fd();
        let mut command = Command::new(&bash);
        command
            .args(["--noprofile", "--noediting", "--rcfile"])
            .arg(format!("/dev/fd/{RC_FD}"))
            .arg("-i")
            .stdin(Stdio::from(steps_r))
            .stdout(Stdio::from(slave.try_clone()?))
            .stderr(Stdio::from(slave.try_clone()?))
            .envs(options.env.iter().map(|(k, v)| (k, v)))
            // The session's own, last: no environment sets them (SHELLOPTS
            // could turn on history expansion or errexit, S4 items 5, 9).
            .env_remove("PROMPT_COMMAND")
            .env_remove("SHELLOPTS")
            .env_remove("BASHOPTS");
        // SAFETY: only async-signal-safe calls between fork and exec.
        unsafe {
            command.pre_exec(move || {
                if libc::setsid() < 0 {
                    return Err(io::Error::last_os_error());
                }
                if libc::ioctl(slave_raw, libc::TIOCSCTTY as _, 0) != 0 {
                    return Err(io::Error::last_os_error());
                }
                if libc::dup2(reports_raw, REPORT_FD) < 0 || libc::dup2(rc_raw, RC_FD) < 0 {
                    return Err(io::Error::last_os_error());
                }
                for signal in [
                    libc::SIGINT,
                    libc::SIGQUIT,
                    libc::SIGTSTP,
                    libc::SIGTTIN,
                    libc::SIGTTOU,
                    libc::SIGCHLD,
                    libc::SIGPIPE,
                ] {
                    libc::signal(signal, libc::SIG_DFL);
                }
                Ok(())
            });
        }
        let child = match command.spawn() {
            Ok(child) => child,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Err(StartError::NotFound {
                    bash: options.bash.clone(),
                })
            }
            Err(e) => return Err(e.into()),
        };
        drop((reports_w, rc_r));

        // The RC fits a pipe's buffer; a non-Bash program may never read
        // it, so a full pipe must not block.
        nonblocking(rc_w.as_fd())?;
        let mut rc_w = File::from(rc_w);
        if let Err(e) = rc_w.write_all(RC.as_bytes()) {
            if e.kind() != io::ErrorKind::WouldBlock && e.kind() != io::ErrorKind::BrokenPipe {
                return Err(e.into());
            }
        }
        drop(rc_w);

        nonblocking(master.as_fd())?;
        nonblocking(reports_r.as_fd())?;
        let session = Session {
            child,
            bash,
            version: BashVersion {
                major: 0,
                minor: 0,
                patch: 0,
                full: String::new(),
            },
            master,
            slave,
            steps: File::from(steps_w),
            reports: File::from(reports_r),
            buf: Vec::new(),
            queue: VecDeque::new(),
            seq: 0,
            awaiting: None,
            began: false,
            held: Vec::new(),
            syncs: HashSet::new(),
            exited: None,
            last: None,
            hooks: Vec::new(),
        };
        session.handshake(options.handshake_timeout)
    }

    fn handshake(mut self, timeout: Duration) -> Result<Session, StartError> {
        let deadline = Instant::now() + timeout;
        let mut version = None;
        let mut ready = false;
        while !ready {
            let now = Instant::now();
            if now >= deadline || self.exited.is_some() {
                let bash = self.bash.clone();
                self.kill();
                return Err(match version {
                    Some(version) if !BashVersion::supported(&version) => {
                        StartError::TooOld { bash, version }
                    }
                    _ => StartError::NotBash { bash },
                });
            }
            self.pump(Some(deadline - now))?;
            for message in messages(&mut self.buf) {
                match message {
                    Message::Handshake(v) => {
                        if !v.supported() {
                            let bash = self.bash.clone();
                            self.kill();
                            return Err(StartError::TooOld { bash, version: v });
                        }
                        version = Some(v);
                    }
                    // The first prompt's report: the RC ran.
                    Message::Report(r) if version.is_some() && r.seq == 0 => {
                        self.last = Some(r);
                        ready = true;
                    }
                    Message::Hook(h) => self.hooks.push(h),
                    _ => {}
                }
            }
        }
        self.version = version.expect("ready after the handshake");
        // Output written before the first step (Bash's own messages) stays
        // queued for the caller.
        Ok(self)
    }

    /// The Bash running, as resolved.
    pub fn bash(&self) -> &Path {
        &self.bash
    }

    /// Bash's version, from the handshake.
    pub fn version(&self) -> &BashVersion {
        &self.version
    }

    /// Bash's process (the session leader, its group's id).
    pub fn pid(&self) -> libc::pid_t {
        self.child.id() as libc::pid_t
    }

    /// The pseudo-terminal's controlling side, for the relay (S5).
    pub fn master(&self) -> BorrowedFd<'_> {
        self.master.as_fd()
    }

    /// The descriptors to wait on with the keyboard: the terminal's output,
    /// the reports. When either is readable, `next_event(Some(ZERO))`.
    pub fn poll_fds(&self) -> [BorrowedFd<'_>; 2] {
        [self.master.as_fd(), self.reports.as_fd()]
    }

    /// The pseudo-terminal's size.
    pub fn size(&self) -> io::Result<libc::winsize> {
        // SAFETY: TIOCGWINSZ fills in a zeroed struct from a valid descriptor.
        unsafe {
            let mut size: libc::winsize = std::mem::zeroed();
            if libc::ioctl(self.master.as_raw_fd(), libc::TIOCGWINSZ as _, &mut size) != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(size)
        }
    }

    /// Resizes the pseudo-terminal (S5): its foreground job gets SIGWINCH.
    pub fn set_size(&self, size: libc::winsize) -> io::Result<()> {
        // SAFETY: sets a valid descriptor's size from a valid struct.
        if unsafe { libc::ioctl(self.master.as_raw_fd(), libc::TIOCSWINSZ as _, &size) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// The pseudo-terminal's interrupt character while its signals are on
    /// (S5: the emergency stop counts it), or `None`.
    pub fn interrupt_char(&self) -> io::Result<Option<u8>> {
        let t = termios(self.slave.as_fd())?;
        let c = t.c_cc[libc::VINTR];
        Ok((t.c_lflag & libc::ISIG != 0 && c != 0).then_some(c))
    }

    /// The keys the last step left unread (S5's handover): those held
    /// because the step never began, then those still in the terminal's
    /// input queue, already echoed and line-edited by the terminal. Read
    /// as readline would on taking the terminal over: line mode off for
    /// the read, the settings then put back. Only between steps.
    pub fn take_typeahead(&mut self) -> io::Result<Vec<u8>> {
        if self.awaiting.is_some() {
            return Err(io::Error::other("a step is running"));
        }
        let mut keys = std::mem::take(&mut self.held);
        let fd = self.slave.as_raw_fd();
        let saved = termios(self.slave.as_fd())?;
        let mut raw = saved;
        raw.c_lflag &= !(libc::ICANON | libc::ECHO);
        raw.c_cc[libc::VMIN] = 0;
        raw.c_cc[libc::VTIME] = 0;
        // SAFETY: sets a valid descriptor's settings from a valid struct.
        if unsafe { libc::tcsetattr(fd, libc::TCSANOW, &raw) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let mut chunk = [0u8; 1024];
        let read = loop {
            // SAFETY: reads into a valid buffer from a valid descriptor.
            let n = unsafe { libc::read(fd, chunk.as_mut_ptr().cast(), chunk.len()) };
            match n {
                n if n > 0 => keys.extend_from_slice(&chunk[..n as usize]),
                0 => break Ok(()),
                _ => {
                    let e = io::Error::last_os_error();
                    if e.kind() == io::ErrorKind::Interrupted {
                        continue;
                    }
                    break if e.kind() == io::ErrorKind::WouldBlock {
                        Ok(())
                    } else {
                        Err(e)
                    };
                }
            }
        };
        // SAFETY: as above, the saved settings.
        let restored = unsafe { libc::tcsetattr(fd, libc::TCSANOW, &saved) };
        read?;
        if restored != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(keys)
    }

    /// The last report: status and working directory after the last step.
    pub fn last(&self) -> Option<&Report> {
        self.last.as_ref()
    }

    /// The exit hooks registered so far, in order.
    pub fn hooks(&self) -> &[String] {
        &self.hooks
    }

    /// Whether Bash has exited (as `waitpid` reported).
    pub fn exited(&self) -> Option<ExitStatus> {
        self.exited
    }

    /// Writes keys to the terminal, as typed, while a step runs. Until the
    /// step's line has been read whole, they are held, in order: a Ctrl-C
    /// reaching Bash while it reads a line cuts the line, and Bash runs
    /// the rest of it as a command line (seen on 5.1). Held keys go out
    /// when the step begins, microseconds later; keys with no step running
    /// wait for the next one.
    pub fn keys(&mut self, data: &[u8]) -> io::Result<()> {
        if self.awaiting.is_some() && self.began {
            self.write_terminal(data)
        } else {
            self.held.extend_from_slice(data);
            Ok(())
        }
    }

    fn write_terminal(&self, data: &[u8]) -> io::Result<()> {
        let mut rest = data;
        while !rest.is_empty() {
            // SAFETY: writes from a valid buffer to a valid descriptor.
            let n =
                unsafe { libc::write(self.master.as_raw_fd(), rest.as_ptr().cast(), rest.len()) };
            if n < 0 {
                let e = io::Error::last_os_error();
                if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::Interrupted {
                    std::thread::sleep(Duration::from_millis(1));
                    continue;
                }
                return Err(e);
            }
            rest = &rest[n as usize..];
        }
        Ok(())
    }

    /// Sends a step: command number `index` (1-based) with its text. One at
    /// a time: the next waits for this one's [`Event::Step`].
    pub fn send(&mut self, index: usize, text: &str) -> io::Result<u64> {
        if self.awaiting.is_some() {
            return Err(io::Error::other("a step is already running"));
        }
        if text.contains('\0') {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "a NUL byte, which no Bash string can hold",
            ));
        }
        self.seq += 1;
        self.steps
            .write_all(step_line(self.seq, index, text).as_bytes())?;
        self.awaiting = Some(self.seq);
        self.began = false;
        Ok(self.seq)
    }

    /// The next event, waiting at most `timeout` (`None`: until one comes;
    /// zero: what is there now, without waiting). Returns `Ok(None)` on
    /// timeout. After [`Event::Exited`], always
    /// `Ok(None)` at once.
    pub fn next_event(&mut self, timeout: Option<Duration>) -> io::Result<Option<Event>> {
        let deadline = timeout.map(|t| Instant::now() + t);
        loop {
            if let Some(event) = self.queue.pop_front() {
                return Ok(Some(event));
            }
            if self.exited.is_some() {
                return Ok(None);
            }
            let left = deadline.map(|d| d.saturating_duration_since(Instant::now()));
            self.pump(left)?;
            for message in messages(&mut self.buf) {
                self.take(message)?;
            }
            if let Some(status) = self.exited {
                // Everything Bash wrote before it ended comes first.
                self.drain_output();
                self.queue.push_back(Event::Exited(status));
            }
            // Read at least once, then give up when time is up.
            if self.queue.is_empty() && left == Some(Duration::ZERO) {
                return Ok(None);
            }
        }
    }

    fn take(&mut self, message: Message) -> io::Result<()> {
        match message {
            Message::Hook(h) => self.hooks.push(h),
            Message::Handshake(_) => {}
            Message::Began(seq) => {
                if self.awaiting == Some(seq) && !self.began {
                    self.began = true;
                    let held = std::mem::take(&mut self.held);
                    self.write_terminal(&held)?;
                }
            }
            Message::Report(r) => {
                self.last = Some(r.clone());
                let Some(seq) = self.awaiting else {
                    // A report with no step running (a Ctrl-C at idle), or a
                    // sync's late one.
                    self.syncs.remove(&r.seq);
                    return Ok(());
                };
                if r.seq == seq {
                    self.awaiting = None;
                    self.queue.push_back(Event::Step(Outcome::Ran(r)));
                } else if self.syncs.remove(&r.seq) {
                    // A sync sent for this step (numbered after it): Bash
                    // reads in order and the step's line came first, so a
                    // sync answered first means the step was thrown away.
                    // A sync numbered before the step was an earlier step's,
                    // still in Bash's input when that step reported: dropped.
                    if r.seq > seq {
                        self.awaiting = None;
                        self.queue.push_back(Event::Step(Outcome::Discarded(r)));
                    }
                } else if r.seq < seq {
                    // Stale: Bash prompted again without running the step,
                    // or before reading it. Ask where it stands.
                    self.seq += 1;
                    let sync = self.seq;
                    self.syncs.insert(sync);
                    self.steps
                        .write_all(format!("__tp_seq={sync}; __tp_restore\n").as_bytes())?;
                }
            }
        }
        Ok(())
    }

    /// Waits for readable output or reports, or Bash's exit, up to
    /// `timeout`; reads what is there.
    fn pump(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        // Bash's exit is learned from waitpid, which poll can't wait on:
        // waits are sliced.
        const SLICE: Duration = Duration::from_millis(20);
        let wait = timeout.map_or(SLICE, |t| t.min(SLICE));
        let mut fds = [
            libc::pollfd {
                fd: self.master.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: self.reports.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        // SAFETY: polls two valid descriptors.
        let n = unsafe { libc::poll(fds.as_mut_ptr(), 2, wait.as_millis() as libc::c_int) };
        if n < 0 {
            let e = io::Error::last_os_error();
            if e.kind() != io::ErrorKind::Interrupted {
                return Err(e);
            }
        }
        self.drain_output();
        let mut chunk = [0u8; 4096];
        loop {
            match self.reports.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => self.buf.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        if self.exited.is_none() {
            if let Some(status) = self.child.try_wait()? {
                self.exited = Some(status);
                // Reports written just before the exit.
                loop {
                    match self.reports.read(&mut chunk) {
                        Ok(0) => break,
                        Ok(n) => self.buf.extend_from_slice(&chunk[..n]),
                        Err(_) => break,
                    }
                }
            }
        }
        Ok(())
    }

    fn drain_output(&mut self) {
        let mut chunk = [0u8; 4096];
        loop {
            // SAFETY: reads into a valid buffer from a valid descriptor.
            let n = unsafe {
                libc::read(
                    self.master.as_raw_fd(),
                    chunk.as_mut_ptr().cast(),
                    chunk.len(),
                )
            };
            if n <= 0 {
                // EAGAIN: nothing more; EIO: no slave side open any more.
                break;
            }
            self.queue
                .push_back(Event::Output(chunk[..n as usize].to_vec()));
        }
    }

    /// Ends the session as S7 says: Bash asked to end (an end of file on
    /// its input), the pseudo-terminal closed (which hangs up what the
    /// session still runs, stopped jobs included), then, if Bash is still
    /// there after `grace.0`, SIGTERM, and SIGKILL after `grace.1`. Each
    /// descriptor is closed in place (`/dev/null` put over it).
    pub fn end(&mut self, grace: (Duration, Duration)) -> io::Result<ExitStatus> {
        if let Some(status) = self.exited {
            return Ok(status);
        }
        let null = File::options().read(true).write(true).open("/dev/null")?;
        for fd in [
            self.steps.as_raw_fd(),
            self.master.as_raw_fd(),
            self.slave.as_raw_fd(),
        ] {
            // SAFETY: duplicates a valid descriptor over another.
            if unsafe { libc::dup2(null.as_raw_fd(), fd) } < 0 {
                return Err(io::Error::last_os_error());
            }
        }
        let pid = self.pid();
        for (wait, signal) in [(grace.0, libc::SIGTERM), (grace.1, libc::SIGKILL)] {
            let deadline = Instant::now() + wait;
            while Instant::now() < deadline {
                if let Some(status) = self.child.try_wait()? {
                    self.exited = Some(status);
                    return Ok(status);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            // SAFETY: plain kill.
            unsafe { libc::kill(pid, signal) };
        }
        self.kill();
        Ok(self.exited.expect("killed"))
    }

    /// Ends the session at once: every process of Bash's session killed.
    pub fn kill(&mut self) {
        if self.exited.is_none() {
            let sid = self.pid();
            if let Ok(groups) = crate::emergency::session_groups(sid) {
                for group in groups {
                    // SAFETY: plain kill.
                    unsafe { libc::kill(-group, libc::SIGKILL) };
                }
            }
            // SAFETY: plain kill.
            unsafe { libc::kill(-sid, libc::SIGKILL) };
            if let Ok(status) = self.child.wait() {
                self.exited = Some(status);
            }
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.kill();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_is_one_plain_line() {
        let line = step_line(7, 3, "cat <<'EOF'\n$x \"q\" \\\nEOF");
        assert_eq!(line.matches('\n').count(), 1);
        assert!(line.ends_with(" </dev/tty\n"));
        assert!(line.starts_with("__tp_begin 7 3; eval -- $'cat \\x3c\\x3c\\x27EOF"));
        let quoted = &line[line.find("$'").unwrap() + 2..line.rfind('\'').unwrap()];
        for special in ['\'', '"', '$', '\n', '<', '`', ';', '&', '|'] {
            assert!(!quoted.contains(special), "{special:?} in {quoted}");
        }
    }

    #[test]
    fn messages_are_parsed_whole() {
        let mut buf =
            b"H\x005\x003\x009\x005.3.9(1)-release\x00R\x001\x00148\x00/tmp\x001 2\x00X\x00kill 1"
                .to_vec();
        let got = messages(&mut buf);
        assert_eq!(got.len(), 2);
        assert_eq!(
            got[1],
            Message::Report(Report {
                seq: 1,
                status: 148,
                pwd: PathBuf::from("/tmp"),
                stopped: Some(Stopped {
                    current: true,
                    jobs: vec![2]
                }),
            })
        );
        // The hook is incomplete until its NUL.
        buf.push(0);
        assert_eq!(messages(&mut buf), [Message::Hook("kill 1".into())]);
        assert!(buf.is_empty());
    }

    #[test]
    fn a_report_without_a_stop_has_no_jobs() {
        let mut buf = b"R\x002\x000\x00/\x00\x00".to_vec();
        let got = messages(&mut buf);
        assert!(matches!(&got[0], Message::Report(r) if r.stopped.is_none()));
    }

    #[test]
    fn foreign_bytes_are_skipped() {
        let mut buf = b"junk\x00R\x001\x000\x00/\x00\x00".to_vec();
        assert_eq!(messages(&mut buf).len(), 1);
    }

    #[test]
    fn versions_are_compared_by_major_and_minor() {
        let v = |major, minor| BashVersion {
            major,
            minor,
            patch: 0,
            full: String::new(),
        };
        assert!(!v(5, 0).supported() && !v(3, 2).supported());
        assert!(v(5, 1).supported() && v(5, 3).tested());
        assert!(v(6, 0).supported() && !v(5, 4).tested());
    }
}
