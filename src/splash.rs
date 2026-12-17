// SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
//
// SPDX-License-Identifier: MIT

//! The splash (docs/specs/0001-teleprompt.md S8): shown once, on a
//! cleared screen, before the first prompt. Files are drawn by teleprompt
//! (text, ANSI art, images); a command draws anything. It never stops the
//! demo: what can't be shown is a one-line warning.

use std::path::{Path, PathBuf};

use crate::picture::{self, Target};

/// Where the splash comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    File(PathBuf),
    /// Run in the session, after the init file.
    Command(String),
}

/// The splash, if any: `--splash-cmd`, `--splash`, else the sibling (S8).
pub fn source(
    no_splash: bool,
    command: Option<&str>,
    file: Option<&Path>,
    sibling: Option<&Path>,
) -> Option<Source> {
    if no_splash {
        return None;
    }
    if let Some(c) = command {
        return Some(Source::Command(c.to_string()));
    }
    file.or(sibling).map(|p| Source::File(p.to_path_buf()))
}

/// What a file is, by its extension: text (`.splash`, `.txt`, anything
/// else), ANSI art (`.ans`), or an image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Text,
    Ansi,
    Image,
}

fn kind(path: &Path) -> Kind {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("ans") => Kind::Ansi,
        Some("png" | "jpg" | "jpeg" | "gif" | "svg") => Kind::Image,
        _ => Kind::Text,
    }
}

/// `text` without its escape sequences (ANSI art when colors are off).
pub fn strip_escapes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            out.push(c);
            continue;
        }
        match chars.next() {
            // CSI: parameters, then a final byte.
            Some('[') => {
                for n in chars.by_ref() {
                    if ('@'..='~').contains(&n) {
                        break;
                    }
                }
            }
            // OSC: up to BEL or ST.
            Some(']') => {
                while let Some(n) = chars.next() {
                    if n == '\x07' || (n == '\x1b' && chars.peek() == Some(&'\\')) {
                        if n == '\x1b' {
                            chars.next();
                        }
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// The bytes that show the file `path` (S8), from the top of a cleared
/// screen; or why it can't be shown.
pub fn render_file(path: &Path, target: &Target, color: bool) -> Result<Vec<u8>, String> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    match kind(path) {
        Kind::Image => {
            let image = picture::load(path)?;
            picture::render(&image, &name, target)
        }
        Kind::Text | Kind::Ansi => {
            let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
            let text = String::from_utf8_lossy(&bytes);
            let text = if kind(path) == Kind::Ansi && !color {
                strip_escapes(&text)
            } else {
                text.into_owned()
            };
            // Printed as is; the terminal is in its own mode, so a newline
            // is a newline.
            let mut out = text.into_bytes();
            if !out.ends_with(b"\n") {
                out.push(b'\n');
            }
            Ok(out)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::Graphics;

    #[test]
    fn the_source_follows_the_options() {
        let sibling = Path::new("talk.splash.png");
        assert_eq!(source(true, Some("figlet hi"), None, Some(sibling)), None);
        assert_eq!(
            source(false, Some("figlet hi"), None, Some(sibling)),
            Some(Source::Command("figlet hi".into()))
        );
        assert_eq!(
            source(false, None, Some(Path::new("logo.png")), Some(sibling)),
            Some(Source::File("logo.png".into()))
        );
        assert_eq!(
            source(false, None, None, Some(sibling)),
            Some(Source::File(sibling.into()))
        );
        assert_eq!(source(false, None, None, None), None);
    }

    #[test]
    fn escapes_are_stripped() {
        assert_eq!(
            strip_escapes("\x1b[1;31mred\x1b[0m \x1b]8;;http://x\x1b\\link\x1b]8;;\x07"),
            "red link"
        );
    }

    #[test]
    fn files_are_shown_by_kind() {
        let dir = std::env::temp_dir().join(format!("teleprompt-splash-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let target = Target {
            graphics: Graphics::None,
            screen: (24, 80),
            cell: None,
            truecolor: false,
        };
        let text = dir.join("t.splash");
        std::fs::write(&text, "My talk").unwrap();
        assert_eq!(render_file(&text, &target, true).unwrap(), b"My talk\n");
        let ans = dir.join("t.splash.ans");
        std::fs::write(&ans, "\x1b[31mred\x1b[0m\n").unwrap();
        assert_eq!(
            render_file(&ans, &target, true).unwrap(),
            b"\x1b[31mred\x1b[0m\n"
        );
        assert_eq!(render_file(&ans, &target, false).unwrap(), b"red\n");
        let broken = dir.join("t.splash.png");
        std::fs::write(&broken, "not a png").unwrap();
        assert!(render_file(&broken, &target, true).is_err());
        assert!(render_file(&dir.join("missing.txt"), &target, true).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
