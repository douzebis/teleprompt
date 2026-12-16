// SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
//
// SPDX-License-Identifier: MIT

//! Saving the script (docs/specs/0001-teleprompt.md S7): written to a
//! temporary file in the same directory, flushed to disk, then renamed over
//! the script, its permissions kept; a symbolic link is followed (the
//! target replaced, the link kept). Either the whole new file is there, or
//! the old one is, untouched.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// The file a save replaces: the script, or what its symbolic links lead to.
pub fn target(script: &Path) -> io::Result<PathBuf> {
    match fs::symlink_metadata(script) {
        Ok(m) if m.file_type().is_symlink() => fs::canonicalize(script),
        _ => Ok(script.to_path_buf()),
    }
}

/// Writes `content` to `path` (S7's save), atomically.
pub fn write_atomically(path: &Path, content: &[u8]) -> io::Result<()> {
    let target = target(path)?;
    let dir = match target.parent() {
        Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let name = target
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    let temp = dir.join(format!(
        ".{}.teleprompt-{}",
        name.to_string_lossy(),
        std::process::id()
    ));
    let result = (|| {
        let mut file = File::create(&temp)?;
        if let Ok(meta) = fs::metadata(&target) {
            file.set_permissions(meta.permissions())?;
        }
        file.write_all(content)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, &target)?;
        // The rename itself, on disk.
        File::open(&dir)?.sync_all()
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

/// A free name for a copy: `talk.edited.sh`, then `talk.edited-2.sh`, ...
pub fn copy_name(script: &Path) -> PathBuf {
    let stem = script
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = script
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let dir = script.parent().unwrap_or(Path::new(""));
    (1..)
        .map(|n| {
            let suffix = if n == 1 {
                String::new()
            } else {
                format!("-{n}")
            };
            dir.join(format!("{stem}.edited{suffix}{ext}"))
        })
        .find(|p| !p.exists())
        .expect("some name is free")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("teleprompt-save-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_save_replaces_the_file_and_keeps_its_permissions() {
        let dir = scratch("perms");
        let script = dir.join("talk.sh");
        fs::write(&script, "old\n").unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o750)).unwrap();
        write_atomically(&script, b"new\n").unwrap();
        assert_eq!(fs::read_to_string(&script).unwrap(), "new\n");
        assert_eq!(
            fs::metadata(&script).unwrap().permissions().mode() & 0o777,
            0o750
        );
        // No temporary file left.
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_link_is_followed_and_kept() {
        let dir = scratch("link");
        let real = dir.join("real.sh");
        let link = dir.join("talk.sh");
        fs::write(&real, "old\n").unwrap();
        std::os::unix::fs::symlink("real.sh", &link).unwrap();
        write_atomically(&link, b"new\n").unwrap();
        assert!(fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(fs::read_to_string(&real).unwrap(), "new\n");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn copies_get_a_free_name() {
        let dir = scratch("copy");
        let script = dir.join("talk.sh");
        assert_eq!(copy_name(&script), dir.join("talk.edited.sh"));
        fs::write(dir.join("talk.edited.sh"), "").unwrap();
        assert_eq!(copy_name(&script), dir.join("talk.edited-2.sh"));
        fs::remove_dir_all(&dir).unwrap();
    }
}
