//! Discovery of input frames on disk.

use std::path::{Path, PathBuf};

use walkdir::WalkDir;

use crate::error::Result;

/// Recursively collects every `.png` file (case-insensitive) under `input_dir`,
/// sorted by path so that zero-padded frame numbers come out in order.
pub fn collect_png_files(input_dir: &Path) -> Result<Vec<PathBuf>> {
    let mut image_paths = Vec::new();

    for entry in WalkDir::new(input_dir) {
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

        let found = collect_png_files(dir.path()).unwrap();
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
}
