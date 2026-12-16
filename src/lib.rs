// SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
//
// SPDX-License-Identifier: MIT

//! teleprompt's library: the parts of the program written so far
//! (docs/specs/0001-teleprompt.md). The binary parses its command line,
//! and does nothing else yet.

pub mod cli;
pub mod emergency;
pub mod lexer;
pub mod relay;
pub mod script;
pub mod session;
