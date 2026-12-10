//! End-to-end tests that run the compiled binary against generated frames.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use image::{Rgb, RgbImage};

fn write_frame(path: &Path, shade: u8) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    RgbImage::from_pixel(8, 8, Rgb([shade; 3]))
        .save(path)
        .unwrap();
}

fn run(args: &[&Path]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_screenshotter"));
    for (flag, value) in ["-i", "-o"].iter().zip(args) {
        command.arg(flag).arg(value);
    }
    command.output().unwrap()
}

/// Every PNG under `dir`, relative to it, sorted.
fn pngs(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<_> = walkdir::WalkDir::new(dir)
        .into_iter()
        .map(|e| e.unwrap().into_path())
        .filter(|p| p.extension().is_some_and(|e| e == "png"))
        .map(|p| p.strip_prefix(dir).unwrap().to_path_buf())
        .collect();
    found.sort();
    found
}

#[test]
fn rerunning_with_output_inside_input_ignores_previous_output() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path();
    write_frame(&input.join("f_0.png"), 0);
    write_frame(&input.join("f_1.png"), 255);
    let output = input.join("unique");

    for _ in 0..2 {
        let result = run(&[input, &output]);
        assert!(result.status.success(), "{result:?}");
        let stdout = String::from_utf8_lossy(&result.stdout);
        assert!(stdout.contains("Found 2 PNG files"), "{stdout}");
    }
    assert_eq!(
        pngs(&output),
        [PathBuf::from("f_0.png"), PathBuf::from("f_1.png")]
    );
}

#[test]
fn files_with_the_same_name_in_different_folders_do_not_collide() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in");
    write_frame(&input.join("a/x.png"), 0);
    write_frame(&input.join("b/x.png"), 255);
    let output = dir.path().join("out");

    let result = run(&[&input, &output]);
    assert!(result.status.success(), "{result:?}");
    assert_eq!(
        pngs(&output),
        [PathBuf::from("a/x.png"), PathBuf::from("b/x.png")]
    );
}

#[test]
fn output_equal_to_input_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    write_frame(&dir.path().join("f_0.png"), 0);

    let result = run(&[dir.path(), dir.path()]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("must differ"));
}
