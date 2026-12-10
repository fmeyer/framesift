//! Command-line entry point. See the library crate for the frame selection logic.
//!
//! ## Assumptions
//! - **Image Format**: The program processes only PNG images. It does not perform format
//!   conversion or resizing.
//! - **Frame Extraction**: Frames are expected to be extracted from videos using the following
//!   FFmpeg command: `ffmpeg -i video.mp4 -vf "fps=1" output_%04d.png`. This ensures
//!   consistent image sizes and formats, simplifying processing.

use std::fs;
use std::path::PathBuf;

use clap::Parser;
use screenshotter::frames::{DirectoryFrames, Frame, FrameError};
use screenshotter::scan::collect_png_files;
use screenshotter::select::{Decision, Selector};
use screenshotter::{Result, ScreenshotterError};

#[derive(Parser, Debug)]
#[command(author, version, about, long_about = None)]
struct Args {
    /// Input Directory to source images from
    #[arg(short, long)]
    input: PathBuf,

    /// Output Directory that will contain unique images
    #[arg(short, long)]
    output: PathBuf,

    /// MSE threshold for determining uniqueness
    #[arg(short, long, default_value_t = 499.0)]
    threshold: f64,

    /// Number of threads decoding frames, at least 1 (default: CPU cores)
    #[arg(short, long, value_parser = parse_workers)]
    workers: Option<usize>,

    /// Show progress information
    #[arg(short, long)]
    progress: bool,
}

/// Parses `--workers`, rejecting zero: with no workers nothing would ever be processed.
fn parse_workers(value: &str) -> std::result::Result<usize, String> {
    match value.parse::<usize>() {
        Ok(0) => Err("must be at least 1".to_string()),
        Ok(n) => Ok(n),
        Err(e) => Err(e.to_string()),
    }
}

/// Counters reported at the end of a run.
#[derive(Debug, Default)]
struct Stats {
    processed: usize,
    kept: usize,
    failed: usize,
}

fn main() -> Result<()> {
    let args = Args::parse();

    if !args.input.is_dir() {
        return Err(ScreenshotterError::InvalidInput(format!(
            "Input directory '{}' does not exist",
            args.input.display()
        )));
    }
    fs::create_dir_all(&args.output)?;

    // Compare canonical forms so that `-i frames -o frames/../frames/unique` is still
    // recognised as nested.
    let input_dir = args.input.canonicalize()?;
    let output_dir = args.output.canonicalize()?;
    if input_dir == output_dir {
        return Err(ScreenshotterError::InvalidInput(
            "Output directory must differ from the input directory".to_string(),
        ));
    }

    println!("Scanning for PNG files in '{}'...", args.input.display());
    let paths = collect_png_files(&input_dir, Some(&output_dir))?;
    if paths.is_empty() {
        return Err(ScreenshotterError::InvalidInput(
            "No PNG files found in input directory".to_string(),
        ));
    }
    let total = paths.len();
    println!("Found {total} PNG files");

    let workers = args.workers.unwrap_or_else(|| {
        std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get)
    });
    println!("Decoding with {workers} worker threads");
    println!("Using MSE threshold: {}", args.threshold);

    let frames = DirectoryFrames::new(&input_dir, paths, workers);
    let stats = select_frames(frames, total, &args)?;

    if stats.failed > 0 {
        eprintln!(
            "Warning: {} frame(s) could not be read and were skipped",
            stats.failed
        );
    }
    println!(
        "Processing complete! Copied {} unique frames to '{}'",
        stats.kept,
        args.output.display()
    );
    Ok(())
}

/// Runs every frame through the selector in order and copies the unique ones to the
/// output directory, at the same path relative to it as in the input directory.
/// Unreadable frames are reported and skipped.
fn select_frames(
    frames: impl Iterator<Item = std::result::Result<Frame, FrameError>>,
    total: usize,
    args: &Args,
) -> Result<Stats> {
    let mut selector = Selector::new(args.threshold);
    let mut stats = Stats::default();

    for frame in frames {
        stats.processed += 1;
        match frame {
            Err(err) => {
                stats.failed += 1;
                eprintln!("Skipping unreadable frame {err}");
            }
            Ok(frame) => {
                if let Decision::Keep { mse } = selector.consider(frame.image) {
                    let destination = args.output.join(&frame.name);
                    if let Some(parent) = destination.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    fs::copy(&frame.origin, &destination)?;
                    stats.kept += 1;
                    if args.progress {
                        println!("Copied: {} ({})", frame.name.display(), describe(mse));
                    }
                }
            }
        }

        if args.progress && stats.processed % 10 == 0 {
            println!(
                "Processed {}/{} frames ({:.1}%)",
                stats.processed,
                total,
                stats.processed as f64 / total as f64 * 100.0
            );
        }
    }
    Ok(stats)
}

fn describe(mse: Option<f64>) -> String {
    match mse {
        Some(value) => format!("MSE: {value:.2}"),
        None => "first frame or dimensions changed".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_workers_is_rejected() {
        let err = Args::try_parse_from(["screenshotter", "-i", "in", "-o", "out", "-w", "0"])
            .unwrap_err();
        assert_eq!(err.kind(), clap::error::ErrorKind::ValueValidation);
    }

    #[test]
    fn positive_workers_are_accepted() {
        let args =
            Args::try_parse_from(["screenshotter", "-i", "in", "-o", "out", "-w", "3"]).unwrap();
        assert_eq!(args.workers, Some(3));
    }
}
