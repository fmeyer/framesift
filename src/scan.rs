//! Discovery of input frames on disk.

use std::path::{Path, PathBuf};

use walkdir::WalkDir;

use crate::error::Result;

/// Recursively collects every `.png` file (case-insensitive) under `input_dir`,
/// sorted by path so that zero-padded frame numbers come out in order.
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
        if is_png(entry.path()) {
            image_paths.push(entry.into_path());
        }
    }

    image_paths.sort();
    Ok(image_paths)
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
}
