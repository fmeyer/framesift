//! Discovery of input frames on disk.

use std::path::{Component, Path, PathBuf};

use walkdir::WalkDir;

use crate::error::Result;

/// Recursively collects every `.png` file (case-insensitive) under `input_dir`, including
/// symlinks to files, sorted by path so that zero-padded frame numbers come out in order.
///
/// The directory `exclude` and everything below it are skipped, so an output directory
/// nested inside the input does not feed earlier results back in. It is compared by path,
/// so pass both directories in the same form (e.g. both canonicalized).
pub fn collect_png_files(input_dir: &Path, exclude: Option<&Path>) -> Result<Vec<PathBuf>> {
    let mut image_paths = Vec::new();

    let entries = WalkDir::new(input_dir)
        .into_iter()
        .filter_entry(|entry| Some(entry.path()) != exclude);
    for entry in entries {
        let entry = entry?;
        // `is_file` follows symlinks: a link to a PNG counts, a folder named `x.png` does not.
        if is_png(entry.path()) && entry.path().is_file() {
            image_paths.push(entry.into_path());
        }
    }

    image_paths.sort();
    Ok(image_paths)
}

/// Canonical form of `path`, which need not exist yet. The nearest existing ancestor is
/// canonicalized and the remaining components are appended with `.` and `..` resolved
/// lexically; components that do not exist cannot be symlinks, so the result is exact.
pub fn resolve_path(path: &Path) -> std::io::Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    for ancestor in absolute.ancestors() {
        let Ok(mut resolved) = ancestor.canonicalize() else {
            continue;
        };
        let rest = absolute.strip_prefix(ancestor).unwrap_or(Path::new(""));
        for component in rest.components() {
            match component {
                Component::ParentDir => {
                    resolved.pop();
                }
                Component::CurDir => {}
                other => resolved.push(other),
            }
        }
        return Ok(resolved);
    }
    Ok(absolute)
}

fn is_png(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn finds_png_files_case_insensitively_and_sorts_them() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("sub")).unwrap();
        for name in ["b.png", "a.PNG", "notes.txt", "sub/c.png"] {
            fs::write(dir.path().join(name), b"").unwrap();
        }

        let found = collect_png_files(dir.path(), None).unwrap();
        let names: Vec<_> = found
            .iter()
            .map(|p| p.strip_prefix(dir.path()).unwrap().to_path_buf())
            .collect();
        assert_eq!(
            names,
            [
                PathBuf::from("a.PNG"),
                PathBuf::from("b.png"),
                PathBuf::from("sub/c.png")
            ]
        );
    }

    #[test]
    fn skips_the_excluded_directory() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out");
        fs::create_dir(&out).unwrap();
        fs::write(dir.path().join("a.png"), b"").unwrap();
        fs::write(out.join("a.png"), b"").unwrap();

        let found = collect_png_files(dir.path(), Some(&out)).unwrap();
        assert_eq!(found, [dir.path().join("a.png")]);
    }

    #[test]
    fn resolves_existing_paths_canonically() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fs::create_dir(root.join("a")).unwrap();
        assert_eq!(
            resolve_path(&root.join("a/./../a")).unwrap(),
            root.join("a")
        );
    }

    #[test]
    fn resolves_paths_that_do_not_exist_yet() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fs::create_dir(root.join("frames")).unwrap();
        assert_eq!(
            resolve_path(&root.join("missing/../frames/./unique")).unwrap(),
            root.join("frames/unique")
        );
    }

    #[test]
    fn ignores_directories_named_like_pngs() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("x.png")).unwrap();
        fs::write(dir.path().join("x.png/a.png"), b"").unwrap();

        let found = collect_png_files(dir.path(), None).unwrap();
        assert_eq!(found, [dir.path().join("x.png/a.png")]);
    }

    #[cfg(unix)]
    #[test]
    fn includes_symlinks_to_png_files() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("real.png"), b"").unwrap();
        std::os::unix::fs::symlink(dir.path().join("real.png"), dir.path().join("link.png"))
            .unwrap();

        let found = collect_png_files(dir.path(), None).unwrap();
        assert_eq!(
            found,
            [dir.path().join("link.png"), dir.path().join("real.png")]
        );
    }
}
