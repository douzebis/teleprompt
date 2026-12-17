// SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
//
// SPDX-License-Identifier: MIT

//! Beats (docs/specs/0003-beats-and-the-tutorial.md): hints that follow
//! the session. A beat file, in protolens's format, lists steps, each with
//! its text and an `advance_when` list of predicates on teleprompt's state;
//! a step gives way to the next once its predicates hold.

use std::collections::BTreeSet;

use serde::Deserialize;

/// A predicate on teleprompt's state (0003 S2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Predicate {
    /// Command N is on the prompt.
    Command(usize),
    /// Command N has run, once at least.
    Ran(usize),
    /// Command N's last run reported a status other than 0.
    Failed(usize),
    /// Command N differs from its saved text.
    Edited(usize),
    /// The deck holds N commands.
    Count(usize),
    AtEnd(bool),
    /// A command typed at `(end)` has run.
    OffScript(bool),
    /// A search or a go-to is open.
    Searching(bool),
    Unsaved(bool),
    /// Holds when its list doesn't.
    Not(Vec<Predicate>),
}

/// One step: its text, and when it gives way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub text: String,
    /// All must hold; empty: only the keys move on (0003 S4).
    pub advance_when: Vec<Predicate>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Beats {
    pub title: Option<String>,
    pub steps: Vec<Step>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBeats {
    #[serde(default)]
    title: Option<String>,
    steps: Vec<RawStep>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawStep {
    text: String,
    #[serde(default)]
    advance_when: Vec<RawPredicate>,
}

/// One item of `advance_when`: serde tries each arm in order; each takes
/// exactly its key (protolens's way).
#[derive(Deserialize)]
#[serde(untagged)]
enum RawPredicate {
    Command { command: usize },
    Ran { ran: usize },
    Failed { failed: usize },
    Edited { edited: usize },
    Count { count: usize },
    AtEnd { at_end: bool },
    OffScript { off_script: bool },
    Searching { searching: bool },
    Unsaved { unsaved: bool },
    Not { not: Vec<RawPredicate> },
}

impl From<RawPredicate> for Predicate {
    fn from(raw: RawPredicate) -> Predicate {
        match raw {
            RawPredicate::Command { command } => Predicate::Command(command),
            RawPredicate::Ran { ran } => Predicate::Ran(ran),
            RawPredicate::Failed { failed } => Predicate::Failed(failed),
            RawPredicate::Edited { edited } => Predicate::Edited(edited),
            RawPredicate::Count { count } => Predicate::Count(count),
            RawPredicate::AtEnd { at_end } => Predicate::AtEnd(at_end),
            RawPredicate::OffScript { off_script } => Predicate::OffScript(off_script),
            RawPredicate::Searching { searching } => Predicate::Searching(searching),
            RawPredicate::Unsaved { unsaved } => Predicate::Unsaved(unsaved),
            RawPredicate::Not { not } => Predicate::Not(not.into_iter().map(Into::into).collect()),
        }
    }
}

/// Reads a beat file (0003 S1); an error names its line.
pub fn parse(text: &str) -> Result<Beats, String> {
    let raw: RawBeats = serde_norway::from_str(text).map_err(|e| match e.location() {
        Some(at) => format!("line {}: {e}", at.line()),
        None => e.to_string(),
    })?;
    if raw.steps.is_empty() {
        return Err("no steps".into());
    }
    Ok(Beats {
        title: raw.title,
        steps: raw
            .steps
            .into_iter()
            .map(|s| Step {
                text: s.text.trim_end().to_string(),
                advance_when: s.advance_when.into_iter().map(Into::into).collect(),
            })
            .collect(),
    })
}

/// The commands the predicates name: for `--check`, which says if one is
/// past the deck.
pub fn named_commands(beats: &Beats) -> BTreeSet<usize> {
    fn walk(p: &Predicate, out: &mut BTreeSet<usize>) {
        match p {
            Predicate::Command(n)
            | Predicate::Ran(n)
            | Predicate::Failed(n)
            | Predicate::Edited(n) => {
                out.insert(*n);
            }
            Predicate::Not(inner) => inner.iter().for_each(|q| walk(q, out)),
            _ => {}
        }
    }
    let mut out = BTreeSet::new();
    for step in &beats.steps {
        step.advance_when.iter().for_each(|p| walk(p, &mut out));
    }
    out
}

/// What the predicates read (0003 S2).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    /// The command on the prompt (1-based), `None` at `(end)`.
    pub command: Option<usize>,
    /// The commands that have run (1-based).
    pub ran: BTreeSet<usize>,
    /// The commands whose last run failed.
    pub failed: BTreeSet<usize>,
    /// The commands that differ from their saved text.
    pub edited: BTreeSet<usize>,
    pub count: usize,
    pub off_script: bool,
    pub searching: bool,
    pub unsaved: bool,
}

impl Predicate {
    pub fn holds(&self, s: &State) -> bool {
        match self {
            Predicate::Command(n) => s.command == Some(*n),
            Predicate::Ran(n) => s.ran.contains(n),
            Predicate::Failed(n) => s.failed.contains(n),
            Predicate::Edited(n) => s.edited.contains(n),
            Predicate::Count(n) => s.count == *n,
            Predicate::AtEnd(b) => s.command.is_none() == *b,
            Predicate::OffScript(b) => s.off_script == *b,
            Predicate::Searching(b) => s.searching == *b,
            Predicate::Unsaved(b) => s.unsaved == *b,
            Predicate::Not(inner) => !inner.iter().all(|p| p.holds(s)),
        }
    }
}

/// Which step is current, and when it moves (0003 S3, S4).
#[derive(Debug, Clone)]
pub struct Tracker {
    beats: Beats,
    current: usize,
}

impl Tracker {
    pub fn new(beats: Beats) -> Tracker {
        Tracker { beats, current: 0 }
    }

    pub fn title(&self) -> Option<&str> {
        self.beats.title.as_deref()
    }

    /// The current step's number (0-based) and text.
    pub fn current(&self) -> (usize, &str) {
        (self.current, &self.beats.steps[self.current].text)
    }

    pub fn len(&self) -> usize {
        self.beats.steps.len()
    }

    pub fn is_empty(&self) -> bool {
        self.beats.steps.is_empty()
    }

    /// Checks the state: while the current step's predicates hold (and it
    /// has some), the next becomes current; the last stays. Whether the
    /// step changed.
    pub fn check(&mut self, state: &State) -> bool {
        let before = self.current;
        while self.current + 1 < self.len() {
            let step = &self.beats.steps[self.current];
            if step.advance_when.is_empty() || !step.advance_when.iter().all(|p| p.holds(state)) {
                break;
            }
            self.current += 1;
        }
        self.current != before
    }

    /// Ctrl-] and Ctrl-\ (0003 S4): one step on or back. Whether it moved.
    pub fn step(&mut self, forward: bool) -> bool {
        let before = self.current;
        self.current = if forward {
            (self.current + 1).min(self.len() - 1)
        } else {
            self.current.saturating_sub(1)
        };
        self.current != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "title: The keys
steps:
  - text: |
      Press Enter.
    advance_when:
      - ran: 1
  - text: Press Up.
    advance_when:
      - command: 1
      - not:
          - edited: 1
  - text: The end.
";

    #[test]
    fn protolens_form_is_read() {
        let beats = parse(SAMPLE).unwrap();
        assert_eq!(beats.title.as_deref(), Some("The keys"));
        assert_eq!(beats.steps.len(), 3);
        assert_eq!(beats.steps[0].text, "Press Enter.");
        assert_eq!(beats.steps[0].advance_when, [Predicate::Ran(1)]);
        assert_eq!(
            beats.steps[1].advance_when,
            [
                Predicate::Command(1),
                Predicate::Not(vec![Predicate::Edited(1)])
            ]
        );
        assert!(beats.steps[2].advance_when.is_empty());
        assert_eq!(named_commands(&beats).into_iter().collect::<Vec<_>>(), [1]);
    }

    #[test]
    fn mistakes_are_refused_with_their_line() {
        let err = parse("steps:\n  - text: a\n    advance_when:\n      - runs: 1\n").unwrap_err();
        assert!(err.contains("line 4"), "{err}");
        assert!(parse("steps:\n  - text: a\n    speed: 3\n")
            .unwrap_err()
            .contains("line 3"));
        assert!(parse("title: x\nsteps: []\n")
            .unwrap_err()
            .contains("no steps"));
        assert!(parse("nonsense: 1\n").is_err());
    }

    #[test]
    fn predicates_read_the_state() {
        let mut s = State {
            command: Some(2),
            count: 5,
            ..State::default()
        };
        s.ran.insert(1);
        s.failed.insert(1);
        s.edited.insert(2);
        assert!(Predicate::Command(2).holds(&s));
        assert!(!Predicate::Command(1).holds(&s));
        assert!(Predicate::Ran(1).holds(&s) && !Predicate::Ran(2).holds(&s));
        assert!(Predicate::Failed(1).holds(&s));
        assert!(Predicate::Edited(2).holds(&s));
        assert!(Predicate::Count(5).holds(&s));
        assert!(Predicate::AtEnd(false).holds(&s));
        assert!(Predicate::Not(vec![Predicate::AtEnd(true)]).holds(&s));
        assert!(!Predicate::Not(vec![Predicate::Count(5), Predicate::Ran(1)]).holds(&s));
        s.command = None;
        assert!(Predicate::AtEnd(true).holds(&s));
        assert!(Predicate::Unsaved(false).holds(&s));
    }

    #[test]
    fn steps_give_way_when_done() {
        let mut t = Tracker::new(parse(SAMPLE).unwrap());
        let mut s = State {
            command: Some(2),
            count: 3,
            ..State::default()
        };
        assert!(!t.check(&s));
        assert_eq!(t.current().0, 0);
        s.ran.insert(1);
        assert!(t.check(&s));
        assert_eq!(t.current().0, 1);
        // Already done when it begins: it gives way at once.
        s.command = Some(1);
        let mut u = Tracker::new(parse(SAMPLE).unwrap());
        assert!(u.check(&s));
        assert_eq!(u.current().0, 2);
        // The last stays.
        assert!(!u.check(&s));
        assert!(!u.step(true));
        assert!(u.step(false));
        assert_eq!(u.current().0, 1);
    }
}
