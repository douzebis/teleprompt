// SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
//
// SPDX-License-Identifier: MIT

//! Ending without the presenter (docs/specs/0001-teleprompt.md S7): a
//! closed terminal (SIGHUP), a kill (SIGTERM), a panic.
//!
//! The main loop keeps a [`Rescue`] up to date (the script, the deck as
//! edited, the session's Bash and its exit hooks); a dedicated thread waits
//! for SIGHUP and SIGTERM (blocked in every other thread) and ends from it,
//! whatever the main loop is doing (it may be inside the line editor, which
//! retries a read a signal interrupted):
//!
//! - the unsaved changes written to `talk.sh.unsaved` beside the script;
//! - the terminal put back as found, nothing written to it;
//! - on a signal, the exit hooks run, each in a new `bash --noprofile
//!   --norc` in the last working directory (they are self-contained
//!   strings, S4), their output discarded; on a panic they don't run;
//! - the session hung up (SIGHUP), then SIGTERM after 3 seconds and
//!   SIGKILL after 2 more, as when quitting.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::script::{self, Script};

/// What an end without the presenter needs.
pub struct Rescue {
    pub script: PathBuf,
    pub shebang: Option<String>,
    /// The commands as last loaded or saved.
    pub file_commands: Vec<String>,
    /// The commands as edited now, the line being edited included; `None`
    /// if they can't be read now.
    pub deck: Box<dyn Fn() -> Option<Vec<String>> + Send>,
    /// The session's Bash: its pid (the session's id), its path.
    pub bash_pid: libc::pid_t,
    pub bash: PathBuf,
    pub hooks: Vec<String>,
    pub cwd: PathBuf,
    /// The terminal's settings as found.
    pub termios: Option<libc::termios>,
}

static RESCUE: OnceLock<Mutex<Option<Rescue>>> = OnceLock::new();

fn slot() -> &'static Mutex<Option<Rescue>> {
    RESCUE.get_or_init(|| Mutex::new(None))
}

/// Sets or updates what an end without the presenter needs.
pub fn update(f: impl FnOnce(&mut Option<Rescue>)) {
    let mut guard = slot().lock().unwrap_or_else(|e| e.into_inner());
    f(&mut guard);
}

/// `talk.sh.unsaved`, beside the script.
pub fn unsaved_path(script: &Path) -> PathBuf {
    let mut name = script.as_os_str().to_owned();
    name.push(".unsaved");
    PathBuf::from(name)
}

/// Writes the unsaved changes, if any, to `talk.sh.unsaved`; where.
fn write_unsaved(rescue: &Rescue) -> Option<PathBuf> {
    let commands = (rescue.deck)()?;
    if commands == rescue.file_commands {
        return None;
    }
    let content = script::render(&Script {
        shebang: rescue.shebang.clone(),
        commands: commands
            .into_iter()
            .map(|text| script::Command { text, line: 0 })
            .collect(),
    });
    let path = unsaved_path(&rescue.script);
    crate::save::write_atomically(&path, content.as_bytes()).ok()?;
    Some(path)
}

/// Hangs the session up: SIGHUP to its processes, as a closed terminal
/// would; then SIGTERM after 3 seconds, SIGKILL after 2 more.
fn hang_up(pid: libc::pid_t) {
    let signal_all = |signal| {
        if let Ok(groups) = crate::emergency::session_groups(pid) {
            for group in groups {
                // SAFETY: plain kill.
                unsafe { libc::kill(-group, signal) };
            }
        }
        // SAFETY: plain kill.
        unsafe { libc::kill(-pid, signal) };
    };
    signal_all(libc::SIGHUP);
    for (wait, signal) in [
        (Duration::from_secs(3), libc::SIGTERM),
        (Duration::from_secs(2), libc::SIGKILL),
    ] {
        let deadline = Instant::now() + wait;
        while Instant::now() < deadline {
            // SAFETY: kill with signal 0 only checks that the process exists.
            if unsafe { libc::kill(pid, 0) } != 0 {
                return;
            }
            let mut status = 0;
            // SAFETY: reaps Bash if it is our child and has ended.
            unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG) };
            std::thread::sleep(Duration::from_millis(20));
        }
        signal_all(signal);
    }
}

fn restore_terminal(rescue: &Rescue) {
    if let Some(termios) = &rescue.termios {
        // SAFETY: applies saved settings to standard input.
        unsafe { libc::tcsetattr(0, libc::TCSANOW, termios) };
    }
}

/// Ends teleprompt after `signal` (S7): unsaved changes written, the
/// terminal restored without writing to it, the exit hooks run, the
/// session hung up; exits with 128 + the signal's number.
pub fn end_on_signal(signal: libc::c_int) -> ! {
    let guard = slot().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(rescue) = guard.as_ref() {
        write_unsaved(rescue);
        restore_terminal(rescue);
        for hook in &rescue.hooks {
            let _ = Command::new(&rescue.bash)
                .args(["--noprofile", "--norc", "-c", hook])
                .current_dir(&rescue.cwd)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        hang_up(rescue.bash_pid);
    }
    std::process::exit(128 + signal);
}

/// Blocks SIGHUP and SIGTERM in this thread and those it starts, and
/// starts the thread that waits for them and ends teleprompt. Called
/// before any other thread starts. Processes started later get a mask of
/// their own (the session resets it).
pub fn watch_signals() -> std::io::Result<()> {
    // SAFETY: builds a signal set and blocks it in this thread.
    let set = unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGHUP);
        libc::sigaddset(&mut set, libc::SIGTERM);
        let rc = libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        if rc != 0 {
            return Err(std::io::Error::from_raw_os_error(rc));
        }
        set
    };
    std::thread::spawn(move || loop {
        let mut signal = 0;
        // SAFETY: waits for a signal of a valid, blocked set.
        if unsafe { libc::sigwait(&set, &mut signal) } == 0 {
            end_on_signal(signal);
        }
    });
    Ok(())
}

/// On a panic (S7): the terminal restored, the unsaved changes written,
/// the session hung up (the exit hooks don't run), then the panic's
/// message, and what was done.
pub fn on_panic() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let mut notes = Vec::new();
        {
            let guard = slot().lock().unwrap_or_else(|e| e.into_inner());
            if let Some(rescue) = guard.as_ref() {
                restore_terminal(rescue);
                if let Some(path) = write_unsaved(rescue) {
                    notes.push(format!("unsaved changes written to {}", path.display()));
                }
                hang_up(rescue.bash_pid);
                notes.push("the session was ended; its exit hooks didn't run".to_string());
            }
        }
        default(info);
        for note in notes {
            eprintln!("teleprompt: {note}");
        }
    }));
}

/// The message at start when `talk.sh.unsaved` exists (S7): it is never
/// loaded or merged.
pub fn leftover_note(script: &Path) -> Option<String> {
    let path = unsaved_path(script);
    let modified = std::fs::metadata(&path).ok()?.modified().ok()?;
    let secs = modified
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs() as libc::time_t;
    let when = local_time(secs).unwrap_or_else(|| format!("{secs}"));
    Some(format!(
        "{} exists (from {when}): unsaved changes from an earlier run; compare it with {}, then delete it",
        path.display(),
        script.display()
    ))
}

/// A time as `YYYY-MM-DD HH:MM`, local.
fn local_time(secs: libc::time_t) -> Option<String> {
    // SAFETY: localtime_r fills in a zeroed struct; strftime writes within
    // the buffer's length.
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&secs, &mut tm).is_null() {
            return None;
        }
        let mut buf = [0u8; 32];
        let n = libc::strftime(
            buf.as_mut_ptr().cast(),
            buf.len(),
            c"%Y-%m-%d %H:%M".as_ptr(),
            &tm,
        );
        (n > 0).then(|| String::from_utf8_lossy(&buf[..n]).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_unsaved_file_sits_beside_the_script() {
        assert_eq!(
            unsaved_path(Path::new("dir/talk.sh")),
            PathBuf::from("dir/talk.sh.unsaved")
        );
    }

    #[test]
    fn only_changes_are_written() {
        let dir = std::env::temp_dir().join(format!("teleprompt-rescue-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("talk.sh");
        let rescue = |deck: Vec<String>| Rescue {
            script: script.clone(),
            shebang: Some("#!/bin/bash".into()),
            file_commands: vec!["echo a".into()],
            deck: Box::new(move || Some(deck.clone())),
            bash_pid: 0,
            bash: PathBuf::from("bash"),
            hooks: vec![],
            cwd: dir.clone(),
            termios: None,
        };
        assert_eq!(write_unsaved(&rescue(vec!["echo a".into()])), None);
        let written = write_unsaved(&rescue(vec!["echo b".into()])).unwrap();
        assert_eq!(
            std::fs::read_to_string(&written).unwrap(),
            "#!/bin/bash\necho b\n"
        );
        assert!(leftover_note(&script)
            .unwrap()
            .contains("talk.sh.unsaved exists (from "));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
