// SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
//
// SPDX-License-Identifier: MIT

//! Saving then loading gives back the same commands (docs/specs/
//! 0001-teleprompt.md S2, S12), on generated scripts: commands built from
//! the pieces that make saving hard (fences, continuing backslashes, `#!`,
//! blank lines, quotes and comments). And the other way: any file that
//! loads, saved, loads back the same.

use teleprompt::script::{parse, render, Command, Script};

/// A small deterministic generator (xorshift), so a failure reproduces.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

const PIECES: &[&str] = &[
    "echo a",
    "a",
    " ",
    "\t",
    "\n",
    "\n",
    "\\",
    "\\",
    "\\\n",
    "#",
    "# c",
    "#{",
    "#}",
    "#{{",
    "#}}",
    "#}}}",
    " #} ",
    "#!",
    "#!/bin/bash",
    "'",
    "\"",
    "$'",
    "<<EOF",
    "EOF",
    "$(a)",
    ";",
];

fn command(rng: &mut Rng) -> String {
    let mut text = String::new();
    for _ in 0..rng.below(8) {
        text.push_str(PIECES[rng.below(PIECES.len())]);
    }
    text
}

#[test]
fn saved_commands_load_back_the_same() {
    let mut rng = Rng(0x5eed_0f5c_4197_ab01);
    for case in 0..20_000 {
        let script = Script {
            shebang: (rng.below(4) == 0).then(|| "#!/usr/bin/env bash".to_string()),
            commands: (0..rng.below(6))
                .map(|_| Command {
                    text: command(&mut rng),
                    line: 0,
                })
                .collect(),
        };
        let saved = render(&script);
        let loaded = parse(saved.as_bytes())
            .unwrap_or_else(|e| panic!("case {case}: {e}\n{script:#?}\nsaved:\n{saved}"));
        let texts = |s: &Script| {
            s.commands
                .iter()
                .map(|c| c.text.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            (texts(&loaded), &loaded.shebang),
            (texts(&script), &script.shebang),
            "case {case}, saved:\n{saved}"
        );
    }
}

#[test]
fn loaded_files_save_and_load_back_the_same() {
    let mut rng = Rng(0xf11e_5a7e_d00d_0001);
    let mut loaded_files = 0;
    for case in 0..20_000 {
        let mut file = String::new();
        for _ in 0..rng.below(12) {
            file.push_str(PIECES[rng.below(PIECES.len())]);
        }
        let Ok(script) = parse(file.as_bytes()) else {
            continue;
        };
        loaded_files += 1;
        let saved = render(&script);
        let again = parse(saved.as_bytes())
            .unwrap_or_else(|e| panic!("case {case}: {e}\nfile:\n{file}\nsaved:\n{saved}"));
        let texts = |s: &Script| {
            s.commands
                .iter()
                .map(|c| c.text.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            (texts(&again), &again.shebang),
            (texts(&script), &script.shebang),
            "case {case}, file:\n{file}\nsaved:\n{saved}"
        );
    }
    assert!(loaded_files > 5_000, "only {loaded_files} files loaded");
}
