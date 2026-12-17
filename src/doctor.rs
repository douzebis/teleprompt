// SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
//
// SPDX-License-Identifier: MIT

//! `teleprompt --doctor` (docs/specs/0001-teleprompt.md S4, S9): what was
//! detected and why, the session's own handshake, a test image, the
//! colors; for a presenter checking the venue's machine.

use std::process::ExitCode;

use crate::cli::Cli;
use crate::picture;
use crate::probe;
use crate::relay::Terminal;
use crate::session::{self, Session};

pub fn run(cli: &Cli) -> ExitCode {
    let color = cli.color.resolve(
        std::env::var_os("NO_COLOR").as_deref(),
        std::env::var_os("TERM").as_deref(),
    );
    let var = |k: &str| std::env::var(k).unwrap_or_else(|_| "(not set)".into());
    println!("teleprompt {}", env!("CARGO_PKG_VERSION"));
    println!();
    println!("Terminal");
    println!(
        "  TERM={}  TERM_PROGRAM={}  COLORTERM={}",
        var("TERM"),
        var("TERM_PROGRAM"),
        var("COLORTERM")
    );
    println!(
        "  colors: {}",
        if color {
            "yes"
        } else {
            "no (--color never, NO_COLOR or TERM=dumb)"
        }
    );
    let env = probe::Env::from_process(color);
    println!(
        "  truecolor: {}",
        if env.truecolor() {
            "yes"
        } else {
            "no: half-blocks use 256 colors"
        }
    );

    let mut term = Terminal::new(0, 1).ok();
    let decision = match term.as_mut() {
        None => {
            println!(
                "  not a terminal: teleprompt can't present here (--check and --rehearse can)"
            );
            None
        }
        Some(term) => {
            let (decision, _) = crate::app::detect(term, cli.graphics, color);
            let size = term.size().map_or((0, 0), |s| (s.ws_row, s.ws_col));
            println!("  size: {} rows, {} columns", size.0, size.1);
            match decision.cell {
                Some((h, w)) => println!("  cell: {w}x{h} pixels"),
                None => println!("  cell: size in pixels unknown"),
            }
            println!("  images: {:?}, {}", decision.graphics, decision.why);
            Some(decision)
        }
    };

    println!();
    println!("Bash");
    let options = session::Options::new();
    match Session::start(&options) {
        Ok(mut s) => {
            let v = s.version().clone();
            let note = if v.tested() {
                ""
            } else {
                ", newer than teleprompt was tested with"
            };
            println!(
                "  {} ({}): Bash's own handshake{note}",
                v.full,
                s.bash().display()
            );
            let _ = s.end((
                std::time::Duration::from_secs(3),
                std::time::Duration::from_secs(2),
            ));
        }
        Err(e) => println!("  {e}"),
    }

    if let (Some(term), Some(decision)) = (term.as_ref(), decision) {
        println!();
        println!("A test image ({:?})", decision.graphics);
        let size = term.size().map_or((24, 80), |s| (s.ws_row, s.ws_col));
        let target = picture::Target {
            graphics: decision.graphics,
            screen: (size.0.min(12), size.1.min(60)),
            cell: decision.cell,
            truecolor: env.truecolor(),
        };
        match picture::render(&picture::test_image(), "test image", &target) {
            Ok(bytes) => {
                use std::io::Write;
                let mut out = std::io::stdout();
                let _ = out.write_all(&bytes);
                let _ = out.flush();
                println!();
            }
            Err(e) => println!("  can't show it: {e}"),
        }
    }

    if color {
        println!();
        println!("Colors");
        let swatch: String = (0..16)
            .map(|c| format!("\x1b[{}m {c:>2} ", if c < 8 { 40 + c } else { 92 + c }))
            .collect();
        println!("  {swatch}\x1b[0m");
        println!(
            "  {}",
            crate::editor::paint("for f in *.txt; do wc -l \"$f\" > \"$f.n\"  # count", false)
        );
    }
    ExitCode::SUCCESS
}
