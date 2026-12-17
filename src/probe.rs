// SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
//
// SPDX-License-Identifier: MIT

//! What the terminal can do (docs/specs/0001-teleprompt.md S9), asked once,
//! at start. Every question is followed by a request for the device
//! attributes (DA1), which every terminal since the VT100 answers: an
//! answer that arrives before DA1's means yes; DA1's alone means no.
//! Nothing is decided by a short timeout: only a terminal that answers
//! nothing at all, not even DA1, is given up on, after 1 second.

use std::time::{Duration, Instant};

use crate::cli::Graphics;
use crate::relay::Terminal;

/// The questions: kitty's graphics query (a 1×1 image, `a=q`: answered,
/// never shown), the cell size in pixels (`CSI 16 t`), then DA1.
pub const QUESTIONS: &str = "\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\\x1b[16t\x1b[c";

/// How long a terminal that answers nothing is waited for.
pub const SILENCE: Duration = Duration::from_secs(1);

/// What the terminal answered.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Answers {
    /// kitty's graphics query answered OK, before DA1.
    pub kitty: bool,
    /// A cell's size in pixels (height, width), before DA1.
    pub cell: Option<(u16, u16)>,
    /// DA1's parameters, if it answered.
    pub da1: Option<Vec<u32>>,
    /// Bytes that were none of the answers: typed keys, kept.
    pub keys: Vec<u8>,
}

/// Reads the answers out of what the terminal sent; `None` while DA1's
/// answer hasn't come (everything after it is left for later).
pub fn parse(bytes: &[u8]) -> Option<Answers> {
    let mut answers = Answers::default();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == 0x1b {
            // APC: kitty's answer, ESC _ G ... ESC \.
            if bytes.get(i + 1) == Some(&b'_') {
                if let Some(end) = find(&bytes[i..], b"\x1b\\") {
                    let body = &bytes[i + 2..i + end];
                    if body.starts_with(b"G") && contains(body, b"i=31") && contains(body, b";OK") {
                        answers.kitty = true;
                    }
                    i += end + 2;
                    continue;
                }
                return None;
            }
            // CSI: a cell size (CSI 6 ; h ; w t) or DA1 (CSI ? … c).
            if bytes.get(i + 1) == Some(&b'[') {
                // Not complete yet: wait for more.
                let len = bytes[i + 2..]
                    .iter()
                    .position(|b| (0x40..=0x7e).contains(b))?;
                let params = &bytes[i + 2..i + 2 + len];
                let last = bytes[i + 2 + len];
                let end = i + 3 + len;
                match last {
                    b'c' if params.first() == Some(&b'?') => {
                        answers.da1 = Some(numbers(&params[1..]));
                        answers.keys.extend_from_slice(&bytes[end..]);
                        return Some(answers);
                    }
                    b't' if params.starts_with(b"6;") => {
                        if let [6, h, w] = numbers(params)[..] {
                            answers.cell = Some((h as u16, w as u16));
                        }
                    }
                    // Any other sequence: a key (an arrow…).
                    _ => answers.keys.extend_from_slice(&bytes[i..end]),
                }
                i = end;
                continue;
            }
        }
        answers.keys.push(bytes[i]);
        i += 1;
    }
    None
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    find(haystack, needle).is_some()
}

fn numbers(params: &[u8]) -> Vec<u32> {
    String::from_utf8_lossy(params)
        .split(';')
        .filter_map(|n| n.parse().ok())
        .collect()
}

/// The environment the decision reads.
#[derive(Debug, Clone, Default)]
pub struct Env {
    pub term: Option<String>,
    pub term_program: Option<String>,
    pub tmux: bool,
    pub colorterm: Option<String>,
    /// Colors at all (D11).
    pub color: bool,
}

impl Env {
    pub fn from_process(color: bool) -> Env {
        let var = |k| std::env::var(k).ok();
        Env {
            term: var("TERM"),
            term_program: var("TERM_PROGRAM"),
            tmux: std::env::var_os("TMUX").is_some(),
            colorterm: var("COLORTERM"),
            color,
        }
    }

    pub fn truecolor(&self) -> bool {
        matches!(self.colorterm.as_deref(), Some("truecolor" | "24bit"))
    }

    fn multiplexed(&self) -> bool {
        self.tmux
            || self
                .term
                .as_deref()
                .is_some_and(|t| t.starts_with("screen") || t.starts_with("tmux"))
    }
}

/// What S9 decided, and why (for `--doctor`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub graphics: Graphics,
    pub why: String,
    /// A cell's size in pixels (height, width), if known.
    pub cell: Option<(u16, u16)>,
}

/// Whether to ask the terminal at all: not with `TERM=dumb`, a choice
/// made (`--graphics`, `TELEPROMPT_GRAPHICS`), no colors, or tmux and
/// screen (half-blocks there).
pub fn without_asking(chosen: Option<Graphics>, env: &Env) -> Option<Decision> {
    let decided = |graphics, why: &str| {
        Some(Decision {
            graphics,
            why: why.into(),
            cell: None,
        })
    };
    if let Some(graphics) = chosen {
        return decided(graphics, "chosen (--graphics or TELEPROMPT_GRAPHICS)");
    }
    if env.term.as_deref() == Some("dumb") {
        return decided(Graphics::None, "TERM is dumb");
    }
    if !env.color {
        return decided(Graphics::None, "no colors (--color never, NO_COLOR)");
    }
    if env.multiplexed() {
        return decided(
            Graphics::Blocks,
            "tmux or screen: images through them aren't managed by them",
        );
    }
    None
}

/// The decision from the answers (S9's table), best first: kitty, iTerm2,
/// sixel, half-blocks; none if the terminal answered nothing.
pub fn decide(answers: Option<&Answers>, env: &Env) -> Decision {
    let Some(answers) = answers else {
        return Decision {
            graphics: Graphics::None,
            why: "the terminal answered nothing".into(),
            cell: None,
        };
    };
    let program = env.term_program.as_deref();
    let (graphics, why) = if answers.kitty {
        (
            Graphics::Kitty,
            "kitty's graphics query answered".to_string(),
        )
    } else if matches!(program, Some("iTerm.app" | "WezTerm")) {
        (
            Graphics::Iterm,
            format!("TERM_PROGRAM is {}", program.unwrap_or("")),
        )
    } else if answers.da1.as_ref().is_some_and(|p| p.contains(&4)) {
        (
            Graphics::Sixel,
            "the device attributes list sixel".to_string(),
        )
    } else {
        (
            Graphics::Blocks,
            "no image protocol: half-blocks".to_string(),
        )
    };
    Decision {
        graphics,
        why,
        cell: answers.cell,
    }
}

/// Asks the terminal (raw for the time of it); the answers, or `None` if
/// it answered nothing within [`SILENCE`]. Typed keys read meanwhile are
/// in the answers' `keys`; on silence, they are returned apart.
pub fn ask(term: &mut Terminal) -> std::io::Result<Result<Answers, Vec<u8>>> {
    term.raw()?;
    let result = (|| {
        term.write_out(QUESTIONS.as_bytes())?;
        let deadline = Instant::now() + SILENCE;
        let mut bytes = Vec::new();
        loop {
            if let Some(answers) = parse(&bytes) {
                return Ok(Ok(answers));
            }
            let now = Instant::now();
            if now >= deadline {
                return Ok(Err(bytes));
            }
            let mut buf = [0u8; 256];
            if let Some(n) = term.read_within(&mut buf, deadline - now)? {
                bytes.extend_from_slice(&buf[..n]);
            }
        }
    })();
    term.restore()?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn da1_alone_means_no() {
        let a = parse(b"\x1b[?62;22c").unwrap();
        assert_eq!(
            a,
            Answers {
                kitty: false,
                cell: None,
                da1: Some(vec![62, 22]),
                keys: vec![]
            }
        );
        assert_eq!(parse(b"\x1b[?62;22"), None);
    }

    #[test]
    fn answers_before_da1_mean_yes() {
        let a = parse(b"\x1b_Gi=31;OK\x1b\\\x1b[6;20;10t\x1b[?62;4;22c").unwrap();
        assert!(a.kitty);
        assert_eq!(a.cell, Some((20, 10)));
        assert_eq!(a.da1, Some(vec![62, 4, 22]));
        // A refusal is not a yes.
        assert!(!parse(b"\x1b_Gi=31;EINVAL\x1b\\\x1b[?1;2c").unwrap().kitty);
    }

    #[test]
    fn other_bytes_are_kept_as_keys() {
        let a = parse(b"ls\x1b[A\x1b[?1;2cmore").unwrap();
        assert_eq!(a.keys, b"ls\x1b[Amore");
    }

    #[test]
    fn the_decision_follows_the_table() {
        let env = Env {
            color: true,
            ..Env::default()
        };
        let answers = |kitty, da1: Vec<u32>| Answers {
            kitty,
            cell: None,
            da1: Some(da1),
            keys: vec![],
        };
        assert_eq!(
            decide(Some(&answers(true, vec![62, 4])), &env).graphics,
            Graphics::Kitty
        );
        assert_eq!(
            decide(Some(&answers(false, vec![62, 4])), &env).graphics,
            Graphics::Sixel
        );
        assert_eq!(
            decide(Some(&answers(false, vec![62])), &env).graphics,
            Graphics::Blocks
        );
        let iterm = Env {
            term_program: Some("iTerm.app".into()),
            ..env.clone()
        };
        assert_eq!(
            decide(Some(&answers(false, vec![62])), &iterm).graphics,
            Graphics::Iterm
        );
        assert_eq!(decide(None, &env).graphics, Graphics::None);
    }

    #[test]
    fn some_terminals_are_not_asked() {
        let env = Env {
            color: true,
            ..Env::default()
        };
        assert_eq!(without_asking(None, &env), None);
        assert_eq!(
            without_asking(Some(Graphics::Sixel), &env)
                .unwrap()
                .graphics,
            Graphics::Sixel
        );
        let dumb = Env {
            term: Some("dumb".into()),
            ..env.clone()
        };
        assert_eq!(
            without_asking(None, &dumb).unwrap().graphics,
            Graphics::None
        );
        let tmux = Env {
            tmux: true,
            ..env.clone()
        };
        assert_eq!(
            without_asking(None, &tmux).unwrap().graphics,
            Graphics::Blocks
        );
        let screen = Env {
            term: Some("screen-256color".into()),
            ..env.clone()
        };
        assert_eq!(
            without_asking(None, &screen).unwrap().graphics,
            Graphics::Blocks
        );
        let plain = Env {
            color: false,
            ..env
        };
        assert_eq!(
            without_asking(None, &plain).unwrap().graphics,
            Graphics::None
        );
    }
}
