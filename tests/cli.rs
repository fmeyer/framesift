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
    let mut command = Command::new(env!("CARGO_BIN_EXE_framesift"));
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
fn nested_output_is_recognised_through_relative_and_dot_dot_paths() {
    let dir = tempfile::tempdir().unwrap();
    write_frame(&dir.path().join("frames/f_0.png"), 0);
    write_frame(&dir.path().join("frames/f_1.png"), 255);

    for _ in 0..2 {
        let result = Command::new(env!("CARGO_BIN_EXE_framesift"))
            .current_dir(dir.path())
            .args(["-i", "frames", "-o", "frames/../frames/unique"])
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        let stdout = String::from_utf8_lossy(&result.stdout);
        assert!(stdout.contains("Found 2 PNG files"), "{stdout}");
    }
    assert_eq!(
        pngs(&dir.path().join("frames/unique")),
        [PathBuf::from("f_0.png"), PathBuf::from("f_1.png")]
    );
}

/// A white slide with a blue box and `dots` red dots along a line: one animation step.
fn write_animation_step(path: &Path, dots: u32) {
    let mut img = RgbImage::from_pixel(320, 180, Rgb([255, 255, 255]));
    for y in 50..130 {
        for x in 20..100 {
            img.put_pixel(x, y, Rgb([170, 200, 240]));
        }
    }
    for d in 0..dots {
        for y in 85..95 {
            for x in (115 + d * 20)..(125 + d * 20) {
                img.put_pixel(x, y, Rgb([240, 70, 50]));
            }
        }
    }
    img.save(path).unwrap();
}

#[test]
fn gif_folds_an_animated_slide_and_keeps_a_lone_frame_as_png() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in");
    fs::create_dir(&input).unwrap();
    for dots in 1..=3 {
        write_animation_step(&input.join(format!("f_{dots}.png")), dots);
    }
    write_frame(&input.join("f_4.png"), 0); // a cut to a different (black) frame
    let output = dir.path().join("out");

    let result = Command::new(env!("CARGO_BIN_EXE_framesift"))
        .arg("-i")
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .arg("--gif")
        // Each step adds one small dot (MSE about 44): use MSE with a low threshold so every
        // step is kept and the test exercises folding, not frame selection.
        .args(["--metric", "mse", "--threshold=30"])
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    let files: Vec<_> = fs::read_dir(&output)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    assert_eq!(files, ["f_1.gif", "f_4.png"]);
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert!(
        stdout.contains("1 GIF(s) holding 3 frames, 1 single image(s)"),
        "{stdout}"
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
fn an_input_without_frames_leaves_no_output_directory() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("empty");
    fs::create_dir(&input).unwrap();
    let output = dir.path().join("out");

    let result = run(&[&input, &output]);
    assert!(!result.status.success());
    assert!(!output.exists());
}

#[test]
fn output_equal_to_input_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    write_frame(&dir.path().join("f_0.png"), 0);

    let result = run(&[dir.path(), dir.path()]);
    assert!(!result.status.success());
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        stderr.contains("Error: Invalid input: Output directory must differ"),
        "{stderr}"
    );
}

/// Whether the video tests can run. They skip when FFmpeg is missing, unless
/// `FRAMESIFT_REQUIRE_FFMPEG` is set (as in CI), where a missing FFmpeg is a failure.
fn ffmpeg_available() -> bool {
    if ffmpeg_sidecar::command::ffmpeg_is_installed() {
        return true;
    }
    assert!(
        std::env::var_os("FRAMESIFT_REQUIRE_FFMPEG").is_none(),
        "ffmpeg is not installed but FRAMESIFT_REQUIRE_FFMPEG is set"
    );
    eprintln!("skipping: ffmpeg is not installed");
    false
}

/// Writes a lossless clip: 3 s of black, then 3 s of white, at 10 fps.
/// Returns `None` (and the test should skip) when FFmpeg is not available.
fn write_black_then_white_clip(path: &Path) -> Option<()> {
    if !ffmpeg_available() {
        return None;
    }
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-y"])
        .args(["-f", "lavfi", "-i", "color=c=black:s=32x32:r=10:d=3"])
        .args(["-f", "lavfi", "-i", "color=c=white:s=32x32:r=10:d=3"])
        .args(["-filter_complex", "[0][1]concat=n=2:v=1", "-c:v", "ffv1"])
        // `file:` so FFmpeg does not read a colon in the name as a protocol.
        .arg(format!("file:{}", path.display()))
        .status()
        .unwrap();
    assert!(status.success());
    Some(())
}

#[test]
fn a_video_is_decoded_directly_and_scene_changes_are_saved() {
    let dir = tempfile::tempdir().unwrap();
    let video = dir.path().join("clip.mkv");
    let Some(()) = write_black_then_white_clip(&video) else {
        return;
    };
    let output = dir.path().join("out");

    let result = run(&[&video, &output]);
    assert!(result.status.success(), "{result:?}");
    assert_eq!(
        pngs(&output),
        [
            PathBuf::from("clip_00h00m00s000.png"),
            PathBuf::from("clip_00h00m03s000.png")
        ]
    );
    let first = image::open(output.join("clip_00h00m00s000.png"))
        .unwrap()
        .into_rgb8();
    let second = image::open(output.join("clip_00h00m03s000.png"))
        .unwrap()
        .into_rgb8();
    assert!(
        first.pixels().all(|p| p.0.iter().all(|&c| c < 8)),
        "first frame is black"
    );
    assert!(
        second.pixels().all(|p| p.0.iter().all(|&c| c > 247)),
        "second frame is white"
    );
}

#[cfg(unix)] // colons are not allowed in Windows file names
#[test]
fn a_relative_video_name_containing_a_colon_is_read_as_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let Some(()) = write_black_then_white_clip(&dir.path().join("talk:1.mkv")) else {
        return;
    };

    let result = Command::new(env!("CARGO_BIN_EXE_framesift"))
        .current_dir(dir.path())
        .args(["-i", "talk:1.mkv", "-o", "out"])
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    assert_eq!(pngs(&dir.path().join("out")).len(), 2);
}

#[test]
fn a_truncated_video_is_processed_with_a_warning() {
    let dir = tempfile::tempdir().unwrap();
    let full = dir.path().join("full.mkv");
    let Some(()) = write_black_then_white_clip(&full) else {
        return;
    };
    // Keep the first half, as a download in progress would: the header still says 6 s.
    let bytes = fs::read(&full).unwrap();
    let partial = dir.path().join("partial.mkv");
    fs::write(&partial, &bytes[..bytes.len() / 2]).unwrap();

    let result = run(&[&partial, &dir.path().join("out")]);
    assert!(result.status.success(), "{result:?}");
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        stderr.contains("but the video reports a length of 0:00:06"),
        "{stderr}"
    );
}

/// Runs framesift with `-i -`, writing `bytes` into its standard input through a pipe, as
/// `yt-dlp -o - URL | framesift -i -` would.
fn run_piped(bytes: Vec<u8>, output: &Path) -> Output {
    use std::io::Write;
    use std::process::Stdio;

    let mut child = Command::new(env!("CARGO_BIN_EXE_framesift"))
        .args(["-i", "-", "-o"])
        .arg(output)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    // Write from another thread: framesift reads while the bytes are still arriving.
    // A write error means framesift stopped reading early; its exit status reports why.
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(&bytes);
    });
    let result = child.wait_with_output().unwrap();
    writer.join().unwrap();
    result
}

#[test]
fn a_video_piped_into_stdin_is_decoded() {
    let dir = tempfile::tempdir().unwrap();
    let video = dir.path().join("clip.mkv");
    let Some(()) = write_black_then_white_clip(&video) else {
        return;
    };
    let output = dir.path().join("out");

    let result = run_piped(fs::read(&video).unwrap(), &output);
    assert!(result.status.success(), "{result:?}");
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert!(stdout.contains("Decoding standard input"), "{stdout}");
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(!stderr.contains("Warning"), "{stderr}");
    assert_eq!(
        pngs(&output),
        [
            PathBuf::from("stdin_00h00m00s000.png"),
            PathBuf::from("stdin_00h00m03s000.png")
        ]
    );
}

#[test]
fn a_piped_video_that_stops_early_keeps_its_frames_with_a_warning() {
    let dir = tempfile::tempdir().unwrap();
    let video = dir.path().join("clip.mkv");
    let Some(()) = write_black_then_white_clip(&video) else {
        return;
    };
    // A download that fails halfway: the stream simply ends.
    let mut bytes = fs::read(&video).unwrap();
    bytes.truncate(bytes.len() / 2);
    let output = dir.path().join("out");

    let result = run_piped(bytes, &output);
    assert!(result.status.success(), "{result:?}");
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        stderr.contains("but the video reports a length of 0:00:06"),
        "{stderr}"
    );
    assert_eq!(pngs(&output), [PathBuf::from("stdin_00h00m00s000.png")]);
}

#[test]
fn an_empty_pipe_fails_without_creating_output() {
    if !ffmpeg_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("out");

    let result = run_piped(Vec::new(), &output);
    assert!(!result.status.success(), "{result:?}");
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(stderr.contains("ffmpeg failed"), "{stderr}");
    assert!(!output.exists());
}

#[test]
fn a_complete_video_has_no_warning() {
    let dir = tempfile::tempdir().unwrap();
    let video = dir.path().join("clip.mkv");
    let Some(()) = write_black_then_white_clip(&video) else {
        return;
    };

    let result = run(&[&video, &dir.path().join("out")]);
    assert!(result.status.success(), "{result:?}");
    assert!(!String::from_utf8_lossy(&result.stderr).contains("Warning"));
}

#[test]
fn only_diagrams_skips_camera_like_frames() {
    if !ffmpeg_available() {
        return;
    }
    // 3 s of a noisy grey "desk", then 3 s of a white slide with two boxes and a line.
    let dir = tempfile::tempdir().unwrap();
    let video = dir.path().join("mixed.mkv");
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-y"])
        .args(["-f", "lavfi", "-i", "color=c=0x707070:s=320x180:r=10:d=3"])
        .args(["-f", "lavfi", "-i", "color=c=white:s=320x180:r=10:d=3"])
        .args([
            "-filter_complex",
            "[0]noise=alls=25:allf=t,format=yuv444p[cam];\
             [1]drawbox=x=20:y=40:w=80:h=60:c=0xF5CDC8:t=fill,\
             drawbox=x=200:y=40:w=80:h=100:c=0xB4DCFA:t=fill,\
             drawbox=x=100:y=70:w=100:h=3:c=black:t=fill,format=yuv444p[slide];\
             [cam][slide]concat=n=2:v=1",
        ])
        .args(["-c:v", "ffv1"])
        .arg(format!("file:{}", video.display()))
        .status()
        .unwrap();
    assert!(status.success());

    let all = dir.path().join("all");
    assert!(run(&[&video, &all]).status.success());
    let unfiltered = pngs(&all);
    assert!(
        unfiltered.contains(&PathBuf::from("mixed_00h00m00s000.png")),
        "without the flag the camera-like frame is kept: {unfiltered:?}"
    );

    let diagrams = dir.path().join("diagrams");
    let result = Command::new(env!("CARGO_BIN_EXE_framesift"))
        .arg("-i")
        .arg(&video)
        .arg("-o")
        .arg(&diagrams)
        .arg("--only-diagrams")
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    assert_eq!(pngs(&diagrams), [PathBuf::from("mixed_00h00m03s000.png")]);
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert!(
        stdout.contains("Skipped 3 frame(s) that do not look like diagrams"),
        "{stdout}"
    );
}

#[test]
fn a_file_that_is_not_a_video_fails_with_ffmpegs_error() {
    if !ffmpeg_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let bogus = dir.path().join("notes.mp4");
    fs::write(&bogus, b"this is not a video").unwrap();

    let output = dir.path().join("out");
    let result = run(&[&bogus, &output]);
    assert!(!result.status.success());
    assert!(!output.exists(), "no output directory is left behind");
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        stderr.contains("Error: FFmpeg error: ffmpeg failed"),
        "{stderr}"
    );
    // FFmpeg's own explanation is passed on.
    assert!(stderr.contains("Invalid data found"), "{stderr}");
}
