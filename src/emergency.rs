// SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
//
// SPDX-License-Identifier: MIT

//! The emergency stop (docs/specs/0001-teleprompt.md, S5 and D10).
//!
//! Bash can lose a Ctrl-C typed in the microseconds after it forks a
//! command, and since Bash 5.3 it can be left owning the terminal while it
//! waits for that command: every further Ctrl-C then goes to Bash, which
//! ignores it. The relay watches the Ctrl-Cs it passes to the session; on
//! the third within [`WINDOW`], if Bash owns the terminal, it offers to stop
//! the process groups the current step created.
//!
//! This module holds the parts that don't depend on the relay: the
//! [`Trigger`], [`foreground_group`], the [`StepGroups`] record, and
//! [`stop`].

use std::collections::BTreeSet;
use std::io;
use std::os::fd::{AsRawFd, BorrowedFd};
use std::thread::sleep;
use std::time::{Duration, Instant};

use libc::pid_t;

/// How many Ctrl-Cs fire the trigger.
pub const PRESSES: usize = 3;

/// The time within which they must be typed.
pub const WINDOW: Duration = Duration::from_secs(2);

/// How long the step's groups get to end after SIGINT, before SIGKILL.
pub const GRACE: Duration = Duration::from_secs(1);

/// How often [`stop`] checks whether the step's groups are gone.
const POLL: Duration = Duration::from_millis(20);

/// Counts the Ctrl-Cs relayed during a step.
#[derive(Debug, Default)]
pub struct Trigger {
    presses: Vec<Instant>,
}

impl Trigger {
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a Ctrl-C typed at `now`. True when it is the [`PRESSES`]th
    /// within less than [`WINDOW`]; the count then starts over.
    pub fn press(&mut self, now: Instant) -> bool {
        self.presses
            .retain(|&t| now.saturating_duration_since(t) < WINDOW);
        self.presses.push(now);
        if self.presses.len() >= PRESSES {
            self.presses.clear();
            true
        } else {
            false
        }
    }

    /// Forgets earlier presses (a new step starts).
    pub fn reset(&mut self) {
        self.presses.clear();
    }
}

/// The foreground process group of the terminal whose pseudo-terminal
/// master is `master`. Bash owns the terminal when this is its own group.
pub fn foreground_group(master: BorrowedFd<'_>) -> io::Result<pid_t> {
    // SAFETY: tcgetpgrp only reads the terminal's state; the fd is valid
    // for the borrow.
    let pgrp = unsafe { libc::tcgetpgrp(master.as_raw_fd()) };
    if pgrp < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(pgrp)
    }
}

/// The process groups of session `sid`, but the session leader's own.
///
/// A process that exits while the list is read is skipped. Zombies count
/// until their parent reaps them (Bash reaps its children promptly).
pub fn session_groups(sid: pid_t) -> io::Result<BTreeSet<pid_t>> {
    let mut groups = BTreeSet::new();
    for pid in all_pids()? {
        // SAFETY: getsid and getpgid only query the process table. Either
        // fails (-1) if the process is gone or not visible to us; it is
        // then not one of the session's.
        let (s, g) = unsafe { (libc::getsid(pid), libc::getpgid(pid)) };
        if s == sid && g > 0 && g != sid {
            groups.insert(g);
        }
    }
    Ok(groups)
}

/// The process groups present in a session when a step starts.
#[derive(Debug, Clone)]
pub struct StepGroups {
    sid: pid_t,
    before: BTreeSet<pid_t>,
}

impl StepGroups {
    /// Records the groups of session `sid` (Bash's pid: it leads it).
    pub fn record(sid: pid_t) -> io::Result<Self> {
        Ok(Self {
            sid,
            before: session_groups(sid)?,
        })
    }

    /// The groups present now and absent from the record: the step's.
    ///
    /// If a group ends during the step and its id is reused by a group the
    /// step creates, that group looks old and is left out: the error is on
    /// the safe side.
    pub fn created(&self) -> io::Result<BTreeSet<pid_t>> {
        let now = session_groups(self.sid)?;
        Ok(now.difference(&self.before).copied().collect())
    }
}

/// What [`stop`] did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Stopped {
    /// The groups sent SIGINT.
    pub interrupted: BTreeSet<pid_t>,
    /// The groups still present after the grace period, sent SIGKILL.
    pub killed: BTreeSet<pid_t>,
}

/// Stops the step's process groups: SIGINT, then SIGKILL to those still
/// present after `grace`. The step's groups are read again before each
/// signal, so a group created meanwhile is included.
///
/// A group id is signaled only while it is listed in the session, so
/// another session's group can be signaled only if the id is reused in the
/// microseconds between reading the list and sending the signal, which
/// takes the system's whole pid space to wrap around.
pub fn stop(step: &StepGroups, grace: Duration) -> io::Result<Stopped> {
    let mut done = Stopped {
        interrupted: step.created()?,
        ..Stopped::default()
    };
    for &g in &done.interrupted {
        signal_group(g, libc::SIGINT)?;
    }
    let deadline = Instant::now() + grace;
    loop {
        let left = step.created()?;
        if left.is_empty() {
            return Ok(done);
        }
        if Instant::now() >= deadline {
            for &g in &left {
                signal_group(g, libc::SIGKILL)?;
            }
            done.killed = left;
            return Ok(done);
        }
        sleep(POLL);
    }
}

/// One line describing a group, by its leader: "1234 sleep 100".
pub fn describe(pgid: pid_t) -> String {
    match leader_command(pgid) {
        Some(command) if !command.is_empty() => format!("{pgid} {command}"),
        _ => format!("{pgid} (leader exited)"),
    }
}

/// Sends `sig` to group `pgid`; a group already gone is not an error.
fn signal_group(pgid: pid_t, sig: libc::c_int) -> io::Result<()> {
    // SAFETY: killpg sends a signal; pgid is positive (session_groups
    // only lists positive ids), so it never means "our own group".
    if unsafe { libc::killpg(pgid, sig) } == 0 {
        return Ok(());
    }
    let err = io::Error::last_os_error();
    if err.raw_os_error() == Some(libc::ESRCH) {
        Ok(())
    } else {
        Err(err)
    }
}

#[cfg(target_os = "linux")]
fn all_pids() -> io::Result<Vec<pid_t>> {
    let mut pids = Vec::new();
    for entry in std::fs::read_dir("/proc")? {
        if let Some(pid) = entry?.file_name().to_str().and_then(|n| n.parse().ok()) {
            pids.push(pid);
        }
    }
    Ok(pids)
}

#[cfg(target_os = "macos")]
fn all_pids() -> io::Result<Vec<pid_t>> {
    // proc_listallpids returns the number of pids; asked with no buffer, how
    // many there are now. Room is left for processes started meanwhile.
    // SAFETY: a null buffer of size 0 only asks for the count.
    let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    if count < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut pids: Vec<pid_t> = vec![0; count as usize + 256];
    let bytes = libc::c_int::try_from(pids.len() * std::mem::size_of::<pid_t>())
        .map_err(|_| io::Error::other("too many processes"))?;
    // SAFETY: the buffer holds `bytes` bytes of pid_t.
    let n = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
    if n < 0 {
        return Err(io::Error::last_os_error());
    }
    pids.truncate((n as usize).min(pids.len()));
    Ok(pids)
}

#[cfg(target_os = "linux")]
fn leader_command(pid: pid_t) -> Option<String> {
    let raw = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let words: Vec<String> = raw
        .split(|&b| b == 0)
        .filter(|w| !w.is_empty())
        .map(|w| String::from_utf8_lossy(w).into_owned())
        .collect();
    Some(words.join(" "))
}

#[cfg(target_os = "macos")]
fn leader_command(pid: pid_t) -> Option<String> {
    // The executable's path: macOS keeps a process's arguments private.
    let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the buffer holds buf.len() bytes.
    let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    if n <= 0 {
        return None;
    }
    buf.truncate(n as usize);
    Some(String::from_utf8_lossy(&buf).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_presses_within_the_window_fire() {
        let t0 = Instant::now();
        let mut trigger = Trigger::new();
        assert!(!trigger.press(t0));
        assert!(!trigger.press(t0 + Duration::from_millis(500)));
        assert!(trigger.press(t0 + Duration::from_millis(1900)));
    }

    #[test]
    fn presses_spread_over_the_window_dont() {
        let t0 = Instant::now();
        let mut trigger = Trigger::new();
        assert!(!trigger.press(t0));
        assert!(!trigger.press(t0 + Duration::from_millis(1500)));
        // The first press is now 2 s old: only two remain in the window.
        assert!(!trigger.press(t0 + WINDOW));
        assert!(trigger.press(t0 + WINDOW + Duration::from_millis(100)));
    }

    #[test]
    fn the_count_starts_over_after_firing_and_on_reset() {
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let mut trigger = Trigger::new();
        assert!(!trigger.press(t0));
        assert!(!trigger.press(t0 + ms(10)));
        assert!(trigger.press(t0 + ms(20)));
        assert!(!trigger.press(t0 + ms(30)));
        trigger.reset();
        assert!(!trigger.press(t0 + ms(40)));
        assert!(!trigger.press(t0 + ms(50)));
        assert!(trigger.press(t0 + ms(60)));
    }
}
