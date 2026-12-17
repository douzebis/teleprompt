// SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
//
// SPDX-License-Identifier: MIT

//! The command line (docs/specs/0001-teleprompt.md S1): the options, the
//! completion script and the man page, all from one clap parser.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use clap::{Args, CommandFactory, FromArgMatches, Parser, ValueEnum};
use clap_mangen::roff::{bold, roman, Roff};

/// The environment variables teleprompt reads: `--help` lists them after
/// the options, the man page in its ENVIRONMENT section.
pub const ENVIRONMENT: &[(&str, &str)] = &[
    (
        "TELEPROMPT_BASH",
        "The Bash to run (default: bash on PATH).",
    ),
    ("TELEPROMPT_GRAPHICS", "As --graphics."),
    (
        "TELEPROMPT_COMPLETE",
        "bash, zsh or fish: print that shell's completion script.",
    ),
    (
        "TELEPROMPT_GEN_MAN",
        "A directory: write the man page there.",
    ),
];

/// The exit statuses (S1): after the options, and in EXIT STATUS.
pub const EXIT_STATUS: &[(&str, &str)] = &[
    (
        "0",
        "The presenter quit; --check or --rehearse found nothing wrong.",
    ),
    (
        "1",
        "teleprompt couldn't start; --check or --rehearse found a problem.",
    ),
    ("2", "A usage error."),
];

fn after_help() -> String {
    let list = |title: &str, items: &[(&str, &str)]| {
        let width = items.iter().map(|(name, _)| name.len()).max().unwrap_or(0);
        let lines: Vec<String> = items
            .iter()
            .map(|(name, text)| format!("  {name:width$}  {text}"))
            .collect();
        format!("{title}:\n{}", lines.join("\n"))
    };
    format!(
        "{}\n\n{}",
        list("Environment", ENVIRONMENT),
        list("Exit status", EXIT_STATUS)
    )
}

/// The parser, with the text after the options.
pub fn command() -> clap::Command {
    Cli::command().after_help(after_help())
}

/// Parses the process's arguments; on an error, or --help or --version,
/// prints and exits (status 2 for a usage error).
pub fn parse() -> Cli {
    match Cli::from_arg_matches(&command().get_matches()) {
        Ok(cli) => cli,
        Err(e) => e.exit(),
    }
}

#[derive(Debug, Clone, Parser)]
#[command(
    name = "teleprompt",
    version,
    // Ours instead (S4): teleprompt's version, then the Bash it would run.
    disable_version_flag = true,
    about = "A scripted demo shell: step through your commands, edit them on the fly, run them for real"
)]
pub struct Cli {
    /// The script (deck) to present.
    #[arg(
        value_name = "SCRIPT",
        required_unless_present_any = ["doctor", "version", "tutorial", "show_beats"],
        conflicts_with_all = ["doctor", "tutorial", "show_beats"],
        value_hint = clap::ValueHint::FilePath
    )]
    pub script: Option<PathBuf>,

    #[command(flatten)]
    pub mode: Mode,

    // S10.
    /// Seconds a command may run under --rehearse.
    #[arg(long, value_name = "SECS", requires = "rehearse")]
    pub timeout: Option<u64>,

    /// A Bash file sourced into the session before the first command
    /// (default: the script's sibling STEM.init).
    #[arg(long, value_name = "FILE", value_hint = clap::ValueHint::FilePath)]
    pub init: Option<PathBuf>,

    /// Source no init file.
    #[arg(long, conflicts_with = "init")]
    pub no_init: bool,

    /// Make a failing init file fatal.
    #[arg(long, conflicts_with = "no_init")]
    pub strict_init: bool,

    /// The splash shown before the first command (default: the script's
    /// sibling STEM.splash*).
    #[arg(long, value_name = "FILE", value_hint = clap::ValueHint::FilePath)]
    pub splash: Option<PathBuf>,

    /// A command whose output is the splash.
    #[arg(long, value_name = "COMMAND", conflicts_with = "splash")]
    pub splash_cmd: Option<String>,

    /// Show no splash.
    #[arg(long, conflicts_with_all = ["splash", "splash_cmd"])]
    pub no_splash: bool,

    /// Start at command N (1-based), without running the commands before it.
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u64).range(1..))]
    pub start: Option<u64>,

    /// The prompt shown before each command.
    #[arg(long, value_name = "TEMPLATE")]
    pub prompt: Option<String>,

    /// How to show images, instead of probing the terminal.
    #[arg(long, value_enum, value_name = "KIND", env = "TELEPROMPT_GRAPHICS")]
    pub graphics: Option<Graphics>,

    // D11.
    /// Colors: auto (unless NO_COLOR is set or TERM is dumb), always, never.
    #[arg(long, value_enum, value_name = "WHEN", default_value = "auto")]
    pub color: ColorChoice,

    // Spec 0003.
    /// Hints that follow the session: a beat file (protolens's format).
    #[arg(long, value_name = "FILE", value_hint = clap::ValueHint::FilePath)]
    pub beats: Option<PathBuf>,

    /// Where beats are shown: auto (a tmux pane beside teleprompt when
    /// inside tmux, else above the prompt), never (above the prompt).
    #[arg(long, value_enum, value_name = "WHERE", default_value = "auto")]
    pub beats_pane: BeatsPane,

    /// The current beat written to FILE, and shown nowhere else (for a
    /// stage that draws its own pane, as the README's demo does).
    #[arg(long, value_name = "FILE", hide = true)]
    pub beats_out: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum BeatsPane {
    Auto,
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ColorChoice {
    Auto,
    Always,
    Never,
}

impl ColorChoice {
    /// Whether to color (D11): `auto` colors unless `NO_COLOR` is set to
    /// anything but empty, or `TERM` is `dumb`.
    pub fn resolve(
        self,
        no_color: Option<&std::ffi::OsStr>,
        term: Option<&std::ffi::OsStr>,
    ) -> bool {
        match self {
            ColorChoice::Always => true,
            ColorChoice::Never => false,
            ColorChoice::Auto => {
                no_color.is_none_or(|v| v.is_empty()) && term.is_none_or(|t| t != "dumb")
            }
        }
    }
}

/// What teleprompt does: present the script (none of these), or one of
/// these.
#[derive(Debug, Clone, Args)]
#[group(multiple = false)]
pub struct Mode {
    // S10.
    /// Check the script without running it.
    #[arg(long)]
    pub check: bool,

    // S10.
    /// Run every command unattended, reporting failures.
    #[arg(long)]
    pub rehearse: bool,

    // S9.
    /// Report what this terminal supports.
    #[arg(long)]
    pub doctor: bool,

    /// Print the version, and the Bash teleprompt would run.
    #[arg(short = 'V', long, exclusive = true)]
    pub version: bool,

    // Spec 0003 S6.
    /// The tutorial: a deck and its beats, built in, run in a temporary
    /// directory.
    #[arg(long)]
    pub tutorial: bool,

    /// The beats pane itself (spec 0003 S5): shows the beat FILE holds,
    /// redrawn when it changes. Started by teleprompt in tmux.
    #[arg(long, value_name = "FILE", hide = true)]
    pub show_beats: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Graphics {
    Kitty,
    Iterm,
    Sixel,
    Blocks,
    None,
}

/// `TELEPROMPT_COMPLETE=SHELL`: prints the completion script, or, when the
/// script calls back, the candidates; then exits. Otherwise returns.
pub fn complete_if_requested() {
    clap_complete::CompleteEnv::with_factory(command)
        .var("TELEPROMPT_COMPLETE")
        .complete();
}

/// `TELEPROMPT_GEN_MAN=DIR`: the man page's value, if set.
pub fn man_dir_requested() -> Option<OsString> {
    std::env::var_os("TELEPROMPT_GEN_MAN")
}

/// What `--version` prints (S4): teleprompt's version, then the Bash it
/// would run, as Bash itself reports it, or why there is none.
pub fn version_text() -> String {
    use crate::session::{self, ProbeError};
    let bash = session::Options::new().bash;
    let line = match session::probe(&bash, session::HANDSHAKE_TIMEOUT) {
        Ok((path, v)) => {
            let note = if !v.supported() {
                format!(
                    ", too old: teleprompt needs {}.{} or later",
                    session::OLDEST.0,
                    session::OLDEST.1
                )
            } else if !v.tested() {
                ", newer than teleprompt was tested with".to_string()
            } else {
                String::new()
            };
            format!(
                "bash {}.{}.{} ({}){note}",
                v.major,
                v.minor,
                v.patch,
                path.display()
            )
        }
        Err(ProbeError::NotFound) => format!("bash: {} not found", bash.to_string_lossy()),
        Err(ProbeError::NotBash(path)) => format!("bash: {} is not Bash", path.display()),
    };
    format!("teleprompt {}\n{line}\n", env!("CARGO_PKG_VERSION"))
}

/// Writes `teleprompt.1` into `dir`: clap_mangen's sections, with
/// ENVIRONMENT and EXIT STATUS as man pages have them (the text after the
/// options would be an EXTRA section of reflowed lines).
pub fn write_man_page(dir: &Path) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let man = clap_mangen::Man::new(Cli::command());
    let mut page = Vec::new();
    man.render_title(&mut page)?;
    man.render_name_section(&mut page)?;
    man.render_synopsis_section(&mut page)?;
    man.render_description_section(&mut page)?;
    man.render_options_section(&mut page)?;
    let mut roff = Roff::new();
    for (title, items) in [("ENVIRONMENT", ENVIRONMENT), ("EXIT STATUS", EXIT_STATUS)] {
        roff.control("SH", [title]);
        for (name, text) in items {
            roff.control("TP", []);
            roff.text([bold(*name)]);
            roff.text([roman(*text)]);
        }
    }
    roff.to_writer(&mut page)?;
    man.render_version_section(&mut page)?;
    std::fs::write(dir.join("teleprompt.1"), page)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        let matches = command()
            .try_get_matches_from(std::iter::once("teleprompt").chain(args.iter().copied()))?;
        Cli::from_arg_matches(&matches)
    }

    #[test]
    fn the_parser_is_consistent() {
        command().debug_assert();
    }

    #[test]
    fn a_script_is_presented() {
        let cli = parse(&["deck.sh", "--start", "3", "--graphics", "sixel"]).unwrap();
        assert_eq!(cli.script, Some(PathBuf::from("deck.sh")));
        assert_eq!(cli.start, Some(3));
        assert_eq!(cli.graphics, Some(Graphics::Sixel));
        assert!(!cli.mode.check && !cli.mode.rehearse && !cli.mode.doctor);
    }

    #[test]
    fn doctor_takes_no_script_and_the_others_need_one() {
        assert!(parse(&["--doctor"]).is_ok());
        assert!(parse(&["--doctor", "deck.sh"]).is_err());
        assert!(parse(&[]).is_err());
        assert!(parse(&["--check"]).is_err());
    }

    #[test]
    fn modes_exclude_each_other() {
        assert!(parse(&["--check", "--rehearse", "deck.sh"]).is_err());
        assert!(parse(&["--check", "--doctor"]).is_err());
    }

    #[test]
    fn timeout_needs_rehearse() {
        assert!(parse(&["--timeout", "5", "deck.sh"]).is_err());
        let cli = parse(&["--rehearse", "--timeout", "5", "deck.sh"]).unwrap();
        assert_eq!(cli.timeout, Some(5));
    }

    #[test]
    fn contradictory_options_are_refused() {
        assert!(parse(&["--init", "a", "--no-init", "deck.sh"]).is_err());
        assert!(parse(&["--strict-init", "--no-init", "deck.sh"]).is_err());
        assert!(parse(&["--splash", "a", "--splash-cmd", "b", "deck.sh"]).is_err());
        assert!(parse(&["--splash", "a", "--no-splash", "deck.sh"]).is_err());
        assert!(parse(&["--splash-cmd", "b", "--no-splash", "deck.sh"]).is_err());
    }

    #[test]
    fn version_stands_alone() {
        assert!(parse(&["--version"]).unwrap().mode.version);
        assert!(parse(&["-V"]).unwrap().mode.version);
        assert!(parse(&["--version", "deck.sh"]).is_err());
        assert!(parse(&["--version", "--doctor"]).is_err());
    }

    #[test]
    fn color_follows_no_color_and_dumb_terminals() {
        use std::ffi::OsStr;
        let xterm = Some(OsStr::new("xterm"));
        assert!(ColorChoice::Auto.resolve(None, xterm));
        assert!(ColorChoice::Auto.resolve(Some(OsStr::new("")), xterm));
        assert!(!ColorChoice::Auto.resolve(Some(OsStr::new("1")), xterm));
        assert!(!ColorChoice::Auto.resolve(None, Some(OsStr::new("dumb"))));
        assert!(ColorChoice::Always.resolve(Some(OsStr::new("1")), xterm));
        assert!(!ColorChoice::Never.resolve(None, xterm));
        assert_eq!(
            parse(&["--color", "never", "deck.sh"]).unwrap().color,
            ColorChoice::Never
        );
    }

    #[test]
    fn the_tutorial_and_the_pane_take_no_script() {
        assert!(parse(&["--tutorial"]).unwrap().mode.tutorial);
        assert!(parse(&["--show-beats", "f"])
            .unwrap()
            .mode
            .show_beats
            .is_some());
        assert!(parse(&["--tutorial", "deck.sh"]).is_err());
        assert!(parse(&["--tutorial", "--check"]).is_err());
        let cli = parse(&["--beats", "b.yaml", "--beats-pane", "never", "deck.sh"]).unwrap();
        assert_eq!(cli.beats_pane, BeatsPane::Never);
    }

    #[test]
    fn start_is_one_based() {
        assert!(parse(&["--start", "0", "deck.sh"]).is_err());
        assert!(parse(&["--start", "1", "deck.sh"]).is_ok());
    }

    #[test]
    fn help_lists_the_environment_and_exit_statuses() {
        let help = command().render_help().to_string();
        assert!(help.contains("Environment:\n  TELEPROMPT_BASH "), "{help}");
        assert!(
            help.contains("Exit status:\n  0  The presenter quit"),
            "{help}"
        );
        assert!(!help.contains("(S"), "{help}");
    }

    #[test]
    fn a_usage_error_exits_2() {
        assert_eq!(parse(&["--bogus", "deck.sh"]).unwrap_err().exit_code(), 2);
    }

    #[test]
    fn the_man_page_is_written() {
        let dir = std::env::temp_dir().join(format!("teleprompt-man-{}", std::process::id()));
        write_man_page(&dir).unwrap();
        let page = std::fs::read_to_string(dir.join("teleprompt.1")).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(page.contains(".TH teleprompt 1"), "{page}");
        assert!(page.contains(".SH ENVIRONMENT"), "{page}");
        assert!(page.contains(".SH \"EXIT STATUS\""), "{page}");
        assert!(page.contains("TELEPROMPT_BASH"), "{page}");
        assert!(!page.contains("EXTRA"), "{page}");
    }
}
