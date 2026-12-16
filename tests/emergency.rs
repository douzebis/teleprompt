// SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
//
// SPDX-License-Identifier: MIT

//! The emergency stop's process handling, against real sessions and
//! process groups (docs/specs/0001-teleprompt.md, S5 and D10).
//!
//! The test process forks a session leader that creates process groups on
//! request. The forked children only make async-signal-safe calls (the test
//! harness is multithreaded) and never return into Rust code.

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsFd, FromRawFd, OwnedFd};
use std::time::{Duration, Instant};

use libc::pid_t;
use teleprompt::emergency::{foreground_group, session_groups, stop, StepGroups, Stopped};

/// A pipe, as (read end, write end).
fn pipe() -> (OwnedFd, OwnedFd) {
    let mut fds = [0; 2];
    // SAFETY: fds has room for the two descriptors.
    assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
    // SAFETY: pipe just created both; each is owned once.
    unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) }
}

/// In a forked child: creates a process group that pauses forever,
/// ignoring SIGINT if asked. Returns its pid (its group id).
///
/// The disposition is set here, before the fork, and inherited: set by the
/// new child itself, a SIGINT sent before it ran that far would kill it.
///
/// # Safety
/// Only async-signal-safe calls.
unsafe fn spawn_group(ignore_sigint: bool) -> pid_t {
    let previous = if ignore_sigint {
        Some(libc::signal(libc::SIGINT, libc::SIG_IGN))
    } else {
        None
    };
    let pid = libc::fork();
    if pid == 0 {
        libc::setpgid(0, 0);
        loop {
            libc::pause();
        }
    }
    if let Some(handler) = previous {
        libc::signal(libc::SIGINT, handler);
    }
    // Also in the parent, so the group exists before the pid is reported.
    libc::setpgid(pid, pid);
    pid
}

/// In a forked child: writes a pid to `fd`.
///
/// # Safety
/// Only async-signal-safe calls.
unsafe fn send_pid(fd: libc::c_int, pid: pid_t) {
    libc::write(
        fd,
        (&pid as *const pid_t).cast(),
        std::mem::size_of::<pid_t>(),
    );
}

/// In a forked child: waits for one byte on `fd`.
///
/// # Safety
/// Only async-signal-safe calls.
unsafe fn wait_byte(fd: libc::c_int) {
    let mut b = 0u8;
    libc::read(fd, (&mut b as *mut u8).cast(), 1);
}

/// In a forked child: reaps children as they end, then waits forever.
///
/// # Safety
/// Only async-signal-safe calls.
unsafe fn reap_forever() -> ! {
    loop {
        if libc::waitpid(-1, std::ptr::null_mut(), 0) < 0 {
            libc::pause();
        }
    }
}

fn read_pid(from: &mut File) -> pid_t {
    let mut buf = [0u8; std::mem::size_of::<pid_t>()];
    from.read_exact(&mut buf)
        .expect("a pid from the session leader");
    pid_t::from_ne_bytes(buf)
}

fn alive(pid: pid_t) -> bool {
    // SAFETY: signal 0 only checks that the process exists.
    unsafe { libc::kill(pid, 0) == 0 }
}

/// A test's session, killed when dropped, the test passing or panicking:
/// its groups, then its leader, reaped.
struct Session(pid_t);

impl Drop for Session {
    fn drop(&mut self) {
        let groups = session_groups(self.0).unwrap_or_default();
        // SAFETY: these are the test's own processes.
        unsafe {
            for g in groups {
                libc::killpg(g, libc::SIGKILL);
            }
            libc::kill(self.0, libc::SIGKILL);
            libc::waitpid(self.0, std::ptr::null_mut(), 0);
        }
    }
}

#[test]
fn stop_signals_only_the_groups_the_step_created() {
    let (ready_r, ready_w) = pipe();
    let (go_r, go_w) = pipe();
    let (rw, gr) = (
        std::os::fd::AsRawFd::as_raw_fd(&ready_w),
        std::os::fd::AsRawFd::as_raw_fd(&go_r),
    );
    // SAFETY: the child only makes async-signal-safe calls and never
    // returns (reap_forever).
    let leader = unsafe {
        let pid = libc::fork();
        if pid == 0 {
            libc::setsid();
            // A server started before the step.
            send_pid(rw, spawn_group(false));
            wait_byte(gr);
            // The step: one group that dies of SIGINT, one that ignores it.
            send_pid(rw, spawn_group(false));
            send_pid(rw, spawn_group(true));
            reap_forever();
        }
        pid
    };
    let _session = Session(leader);
    drop(ready_w);
    drop(go_r);
    let mut ready = File::from(ready_r);
    let mut go = File::from(go_w);

    let server = read_pid(&mut ready);
    let step = StepGroups::record(leader).expect("the session's groups");
    go.write_all(b"g").unwrap();
    let polite = read_pid(&mut ready);
    let stubborn = read_pid(&mut ready);

    let created = step.created().unwrap();
    assert_eq!(created, [polite, stubborn].into_iter().collect());

    let done = stop(&step, Duration::from_secs(2)).unwrap();
    assert_eq!(
        done,
        Stopped {
            interrupted: [polite, stubborn].into_iter().collect(),
            killed: [stubborn].into_iter().collect(),
        }
    );

    // The leader reaps them; then the step has no group left.
    let deadline = Instant::now() + Duration::from_secs(5);
    while !step.created().unwrap().is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(step.created().unwrap().is_empty());
    assert!(alive(server), "the server started before the step survives");
}

#[test]
fn foreground_group_follows_the_terminal() {
    let (mut master, mut slave) = (0, 0);
    // SAFETY: openpty fills in the two descriptors.
    let rc = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    assert_eq!(rc, 0, "openpty: {}", std::io::Error::last_os_error());
    // SAFETY: openpty just created both; each is owned once.
    let (master, slave) = unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
    let (ready_r, ready_w) = pipe();
    let (go_r, go_w) = pipe();
    let raw = std::os::fd::AsRawFd::as_raw_fd;
    let (sl, rw, gr) = (raw(&slave), raw(&ready_w), raw(&go_r));

    // SAFETY: the child only makes async-signal-safe calls and never
    // returns (reap_forever).
    let leader = unsafe {
        let pid = libc::fork();
        if pid == 0 {
            // A session leader taking the terminal: its group is the
            // foreground one, as Bash's is when it owns the terminal.
            libc::setsid();
            // `as _`: the request's type is ioctl's own, which differs
            // (c_ulong on Linux and macOS, while macOS's TIOCSCTTY is u32).
            libc::ioctl(sl, libc::TIOCSCTTY as _, 0);
            send_pid(rw, libc::getpid());
            wait_byte(gr);
            // A job taking the terminal, as a command does.
            let job = spawn_group(false);
            libc::tcsetpgrp(sl, job);
            send_pid(rw, job);
            reap_forever();
        }
        pid
    };
    drop(ready_w);
    let _session = Session(leader);
    drop(go_r);
    let mut ready = File::from(ready_r);
    let mut go = File::from(go_w);

    assert_eq!(read_pid(&mut ready), leader);
    assert_eq!(foreground_group(master.as_fd()).unwrap(), leader);
    go.write_all(b"g").unwrap();
    let job = read_pid(&mut ready);
    assert_eq!(foreground_group(master.as_fd()).unwrap(), job);
}
