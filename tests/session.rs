// SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
//
// SPDX-License-Identifier: MIT

//! The session contract (docs/specs/0001-teleprompt.md S4, items 1-9) and
//! the session's mechanics, on a real Bash in a real pseudo-terminal: the
//! Bash `TELEPROMPT_BASH` names, else `bash` on `PATH` (S12: run against
//! 5.1 and the current one).

use std::time::{Duration, Instant};

use teleprompt::emergency;
use teleprompt::session::{Event, Options, Outcome, Session, StartError};

const LIMIT: Duration = Duration::from_secs(10);

fn start() -> Session {
    start_with(Options::new())
}

fn start_with(mut options: Options) -> Session {
    options.env.push(("TELEPROMPT".into(), "1".into()));
    options.env.push(("TELEPROMPT_INDEX".into(), "0".into()));
    options.env.push(("TELEPROMPT_COUNT".into(), "9".into()));
    // Predictable messages.
    options.env.push(("LC_ALL".into(), "C".into()));
    Session::start(&options).unwrap_or_else(|e| panic!("session: {e}"))
}

/// What a step did: its outcome (None if Bash exited) and its output.
struct Ran {
    outcome: Option<Outcome>,
    out: String,
}

impl Ran {
    fn status(&self) -> i32 {
        match &self.outcome {
            Some(Outcome::Ran(r)) => r.status,
            other => panic!("not run: {other:?}, output {:?}", self.out),
        }
    }
}

/// Collects events until the step ends or Bash exits; `during` is called
/// with the output so far until it returns true (to send keys once).
fn wait(s: &mut Session, mut during: impl FnMut(&mut Session, &str) -> bool) -> Ran {
    let deadline = Instant::now() + LIMIT;
    let mut out = Vec::new();
    let mut done_keys = false;
    loop {
        let left = deadline
            .checked_duration_since(Instant::now())
            .unwrap_or_else(|| panic!("no report; output {:?}", String::from_utf8_lossy(&out)));
        match s
            .next_event(Some(left.min(Duration::from_millis(50))))
            .unwrap()
        {
            Some(Event::Output(b)) => out.extend(b),
            Some(Event::Step(o)) => {
                return Ran {
                    outcome: Some(o),
                    out: String::from_utf8_lossy(&out).into_owned(),
                }
            }
            Some(Event::Exited(_)) => {
                return Ran {
                    outcome: None,
                    out: String::from_utf8_lossy(&out).into_owned(),
                }
            }
            None => {}
        }
        if !done_keys {
            done_keys = during(s, &String::from_utf8_lossy(&out));
        }
    }
}

fn run(s: &mut Session, text: &str) -> Ran {
    s.send(1, text).unwrap();
    wait(s, |_, _| true)
}

/// Runs `text`; when `marker` shows, presses `key` until the step reports
/// (a first press can be lost to Bash's fork window, S4 item 7). After six
/// unanswered presses of Ctrl-C, Bash 5.3 may be stuck owning the terminal
/// (item 7's first bug): if the terminal's foreground group is Bash's own,
/// the emergency stop (D10) stops the groups the step created. Returns
/// whether it had to.
fn run_pressing(s: &mut Session, text: &str, marker: &str, key: &[u8]) -> (Ran, bool) {
    let groups = emergency::StepGroups::record(s.pid()).unwrap();
    s.send(1, text).unwrap();
    let (mut last, mut presses, mut rescued) = (None, 0, false);
    let ran = wait(s, |s, out| {
        if !out.contains(marker)
            || last.is_some_and(|t: Instant| t.elapsed() < Duration::from_millis(300))
        {
            return false;
        }
        if presses >= 6 && key == b"\x03" && !rescued {
            let foreground = emergency::foreground_group(s.master()).unwrap();
            assert_eq!(
                foreground,
                s.pid(),
                "no report, and the terminal isn't Bash's: {out:?}"
            );
            emergency::stop(&groups, emergency::GRACE).unwrap();
            rescued = true;
        } else {
            s.keys(key).unwrap();
            presses += 1;
        }
        last = Some(Instant::now());
        false
    });
    (ran, rescued)
}

fn exited(s: &mut Session) -> i32 {
    let deadline = Instant::now() + LIMIT;
    while Instant::now() < deadline {
        if let Some(status) = s.exited() {
            return status.code().unwrap_or(-1);
        }
        s.next_event(Some(Duration::from_millis(50))).unwrap();
    }
    panic!("Bash didn't exit");
}

#[test]
fn the_handshake_reports_bash_itself() {
    let s = start();
    assert!(s.version().supported(), "{:?}", s.version());
    assert!(s
        .version()
        .full
        .starts_with(&format!("{}.{}", s.version().major, s.version().minor)));
}

#[test]
fn state_carries_over() {
    let mut s = start();
    run(&mut s, "cd /tmp && x=5 && f() { echo f$1; }");
    let r = run(&mut s, "echo \"$PWD $x $(f 1)\"");
    assert!(r.out.contains("/tmp 5 f1"), "{}", r.out);
    assert!(
        matches!(&r.outcome, Some(Outcome::Ran(rep)) if rep.pwd == std::path::Path::new("/tmp"))
    );
}

#[test]
fn item_1_runs_at_the_top_level() {
    let mut s = start();
    let r = run(&mut s, "local y=1");
    assert_ne!(r.status(), 0);
    assert!(
        r.out.contains("can only be used in a function"),
        "{}",
        r.out
    );
    let r = run(&mut s, "declare z=7");
    assert_eq!(r.status(), 0);
    assert!(run(&mut s, "echo z=$z").out.contains("z=7"));
    // `break` and `return` fail as at a prompt, and the session survives.
    run(&mut s, "break");
    run(&mut s, "return");
    assert_eq!(run(&mut s, "true").status(), 0);
}

#[test]
fn item_2_standard_input_is_the_terminal() {
    let mut s = start();
    assert_eq!(run(&mut s, "[ -t 0 ]").status(), 0);
}

#[test]
fn item_2_a_command_reads_the_keyboard() {
    let mut s = start();
    s.send(1, "echo ASK; read -r answer; echo \"got $answer\"")
        .unwrap();
    let mut sent = false;
    let r = wait(&mut s, |s, out| {
        if out.contains("ASK") && !sent {
            s.keys(b"yes\r").unwrap();
            sent = true;
        }
        sent
    });
    assert!(r.out.contains("got yes"), "{}", r.out);
}

#[test]
fn item_3_the_previous_status_is_seen() {
    let mut s = start();
    assert_eq!(run(&mut s, "(exit 3)").status(), 3);
    assert!(run(&mut s, "echo status=$?").out.contains("status=3"));
}

#[test]
fn item_4_aliases_work_in_the_next_command() {
    let mut s = start();
    run(&mut s, "alias hi='echo hello-alias'");
    assert!(run(&mut s, "hi").out.contains("hello-alias"));
}

#[test]
fn item_5_history_expansion_is_off() {
    let mut s = start();
    assert!(run(&mut s, "echo Hello!").out.contains("Hello!"));
    assert!(run(&mut s, "echo !!").out.contains("!!"));
}

#[test]
fn item_6_an_incomplete_command_is_a_syntax_error() {
    let mut s = start();
    let r = run(&mut s, "for i in 1 2; do");
    assert_eq!(r.status(), 2, "{}", r.out);
    assert!(r.out.contains("syntax error"), "{}", r.out);
    assert_eq!(run(&mut s, "true").status(), 0);
}

#[test]
fn a_step_holds_any_text() {
    let mut s = start();
    let text = "cat <<'EOF'\n$HOME \"q\" 'x' `y` \\ ! # é\nEOF";
    let r = run(&mut s, text);
    assert!(r.out.contains("$HOME \"q\" 'x' `y` \\ ! # é"), "{}", r.out);
}

#[test]
fn item_7_ctrl_c_interrupts_a_program_and_a_loop() {
    let mut s = start();
    let (r, rescued) = run_pressing(&mut s, "echo RU''NNING; sleep 100", "RUNNING", b"\x03");
    assert_eq!(r.status(), 130);
    if rescued {
        eprintln!("Bash was stuck owning the terminal; the emergency stop recovered");
    }
    let (r, _) = run_pressing(
        &mut s,
        "echo LO''OPING; while :; do :; done",
        "LOOPING",
        b"\x03",
    );
    assert_eq!(r.status(), 130);
    assert_eq!(run(&mut s, "true").status(), 0);
}

#[test]
fn item_7_ctrl_z_stops_a_job_and_fg_resumes_it() {
    let mut s = start();
    let (r, _) = run_pressing(&mut s, "echo RU''NNING; sleep 100", "RUNNING", b"\x1a");
    let Some(Outcome::Ran(report)) = &r.outcome else {
        panic!("{:?}", r.outcome)
    };
    // 128 + SIGTSTP, whose number differs (20 on Linux, 18 on macOS).
    assert_eq!(report.status, 128 + libc::SIGTSTP);
    let stopped = report.stopped.as_ref().expect("the stopped jobs");
    assert_eq!(stopped.jobs, [1]);
    // A Ctrl-Z in Bash's fork window leaves the job stopped but not current
    // (S4 item 7): `fg` alone would fail, `fg %1` works, as S5's message
    // says. The test presses right at the fork, so both states come.
    let resume = if stopped.current {
        assert!(r.out.contains("Stopped"), "{}", r.out);
        "fg"
    } else {
        eprintln!("Bash's fork-window bug: the job isn't current; fg %1");
        "fg %1"
    };
    let (r, _) = run_pressing(&mut s, resume, "sleep 100", b"\x03");
    assert_eq!(r.status(), 130, "{}", r.out);
}

#[test]
fn item_8_exit_ends_the_session() {
    let mut s = start();
    s.send(1, "exit 3").unwrap();
    assert_eq!(exited(&mut s), 3);
}

#[test]
fn item_8_exec_ends_the_session() {
    let mut s = start();
    s.send(1, "exec true").unwrap();
    assert_eq!(exited(&mut s), 0);
}

#[test]
fn item_9_set_e_ends_the_session_at_a_failure() {
    let mut s = start();
    assert_eq!(run(&mut s, "set -e").status(), 0);
    assert_eq!(run(&mut s, "true").status(), 0);
    s.send(1, "false").unwrap();
    assert_eq!(exited(&mut s), 1);
}

#[test]
fn the_environment_says_where_it_runs() {
    let mut s = start();
    s.send(4, "echo \"$TELEPROMPT $TELEPROMPT_INDEX/$TELEPROMPT_COUNT\"; bash -c 'echo child=$TELEPROMPT_INDEX'").unwrap();
    let r = wait(&mut s, |_, _| true);
    assert!(r.out.contains("1 4/9"), "{}", r.out);
    assert!(r.out.contains("child=4"), "{}", r.out);
}

#[test]
fn exit_hooks_are_sent_when_registered() {
    let mut s = start();
    run(
        &mut s,
        "pid=1234; teleprompt_at_exit \"kill $pid\"; teleprompt_at_exit echo done",
    );
    assert_eq!(s.hooks(), ["kill 1234", "echo done"]);
}

#[test]
fn a_deck_cannot_turn_history_on_through_the_environment() {
    let mut options = Options::new();
    options
        .env
        .push(("SHELLOPTS".into(), "histexpand:errexit".into()));
    let mut s = start_with(options);
    assert!(run(&mut s, "echo Hi!").out.contains("Hi!"));
    assert_eq!(run(&mut s, "false").status(), 1);
    assert_eq!(run(&mut s, "true").status(), 0);
}

#[test]
fn a_program_that_is_not_bash_is_refused() {
    let mut options = Options::new();
    options.bash = "true".into();
    assert!(matches!(
        Session::start(&options),
        Err(StartError::NotBash { .. })
    ));
    options.bash = "teleprompt-no-such-program".into();
    assert!(matches!(
        Session::start(&options),
        Err(StartError::NotFound { .. })
    ));
}

#[test]
fn a_program_that_never_answers_is_refused_in_time() {
    let dir = std::env::temp_dir().join(format!("teleprompt-session-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let fake = dir.join("silent");
    std::fs::write(&fake, "#!/bin/sh\nexec sleep 30\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut options = Options::new();
    options.bash = fake.clone().into();
    options.handshake_timeout = Duration::from_millis(500);
    let started = Instant::now();
    // ETXTBSY: a child another test forked meanwhile holds the file just
    // written, until it execs; the test's own race, not teleprompt's.
    let err = loop {
        match Session::start(&options) {
            Err(StartError::Io(e)) if e.raw_os_error() == Some(libc::ETXTBSY) => {
                std::thread::sleep(Duration::from_millis(10));
            }
            other => break other.err().expect("refused"),
        }
    };
    assert!(matches!(err, StartError::NotBash { .. }), "{err}");
    assert!(
        err.to_string().contains("is not Bash 5.1 or later"),
        "{err}"
    );
    assert!(started.elapsed() < Duration::from_secs(3));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A Ctrl-C typed with Enter, as teleprompt sends it: the step, then the
/// key at once. Held until Bash has read the step's line, it interrupts the
/// step (130) or comes after it ended (0); it never cuts the line: no step
/// is discarded, no fragment of a line runs (it would fail as an unknown
/// command or a syntax error), and the session carries on. A completed
/// step's output may be missing: the terminal flushes its output queue
/// when it turns a Ctrl-C into SIGINT (POSIX, unless NOFLSH), as a real
/// terminal does.
#[test]
fn a_ctrl_c_typed_with_enter_never_cuts_the_line() {
    let mut s = start();
    let (mut interrupted, mut completed) = (0, 0);
    for i in 0..200 {
        s.send(1, &format!("echo MARK-{i}-")).unwrap();
        s.keys(b"\x03").unwrap();
        let r = wait(&mut s, |_, _| true);
        match r.outcome {
            Some(Outcome::Ran(ref report)) if report.status == 130 => interrupted += 1,
            Some(Outcome::Ran(ref report)) if report.status == 0 => completed += 1,
            ref other => panic!("step {i}: {other:?}, output {:?}", r.out),
        }
        for fragment in ["command not found", "syntax error", "unexpected"] {
            assert!(!r.out.contains(fragment), "step {i}: {:?}", r.out);
        }
        // The terminal handles a key asynchronously: until it has echoed
        // the ^C, its flush could still hit the next step's output (seen on
        // a CI runner). The echo marks it done.
        let mut out = r.out.clone();
        let deadline = Instant::now() + LIMIT;
        while !out.contains("^C") {
            assert!(Instant::now() < deadline, "step {i}: no ^C echoed: {out:?}");
            if let Some(Event::Output(b)) = s.next_event(Some(Duration::from_millis(20))).unwrap() {
                out.push_str(&String::from_utf8_lossy(&b));
            }
        }
        assert!(run(&mut s, "echo after").out.contains("after"));
    }
    eprintln!("interrupted {interrupted}, completed {completed}");
}
