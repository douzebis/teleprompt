// SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
//
// SPDX-License-Identifier: MIT

//! teleprompt: a scripted demo shell (docs/specs/0001-teleprompt.md).
//!
//! A stub until the specification is implemented: it says so and exits.

fn main() {
    eprintln!(
        "teleprompt {}: not implemented yet (docs/specs/0001-teleprompt.md)",
        env!("CARGO_PKG_VERSION")
    );
    std::process::exit(2);
}
