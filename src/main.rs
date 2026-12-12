//! Command-line entry point. See the library crate for the frame selection logic.
//!
//! The input is either a video, decoded by FFmpeg (which must be installed) and sampled
//! at `--fps`, or a directory of PNG frames processed in path order. A video is read from a
//! file, or from standard input when the input is `-`, so a download can be piped in. Frames are compared
//! as-is: no resizing or colour conversion beyond RGB.

use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Parser;
use framesift::classify;
use framesift::fold::{FoldStats, Folder};
use framesift::frames::{DirectoryFrames, Frame, FrameError};
use framesift::scan::{collect_png_files, resolve_path};
use framesift::select::{Decision, Metric, Selector};
use framesift::video::VideoFrames;
use framesift::{FramesiftError, Result};

#[derive(Parser, Debug)]
#[command(author, version, about, long_about = None)]
struct Args {
    /// Video file, directory of PNG frames, or `-` to read a video from standard input
    /// (e.g. `yt-dlp -o - URL | framesift -i -`), to select unique frames from
    #[arg(short, long)]
    input: PathBuf,

    /// Output Directory that will contain unique images
    #[arg(short, long, default_value = "output")]
    output: PathBuf,

    /// How frames are compared: `combined` (changed area or SSIM, robust to contrast and
    /// noise) or `mse` (mean squared error, the original metric)
    #[arg(short, long, value_enum, default_value_t = MetricArg::Combined)]
    metric: MetricArg,

    /// How different a frame must be from the last kept one to be kept. For `combined`,
    /// 1.0 is the calibrated default and higher keeps fewer frames; for `mse` it is the MSE
    /// (default 499)
    #[arg(short, long, allow_negative_numbers = true)]
    threshold: Option<f64>,

    /// Frames per second to sample from a video, up to 1000 (ignored for directories)
    #[arg(short, long, default_value_t = 1.0, value_parser = parse_fps)]
    fps: f64,

    /// Number of threads decoding PNG frames, at least 1 (default: CPU cores).
    /// Ignored for videos, where FFmpeg manages its own threads
    #[arg(short, long, value_parser = parse_workers)]
    workers: Option<usize>,

    /// Keep only frames that look drawn (diagrams, slides, screen captures) rather than
    /// filmed; other frames are skipped before comparison
    #[arg(long)]
    only_diagrams: bool,

    /// Fold the kept frames of a slide that animates step by step into one looping GIF;
    /// frames that start nothing are saved as single images
    #[arg(long)]
    gif: bool,

    /// Show progress information
    #[arg(short, long, default_value_t = true)]
    progress: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
enum MetricArg {
    Combined,
    Mse,
}

impl Args {
    fn metric(&self) -> Metric {
        match self.metric {
            MetricArg::Combined => Metric::Combined,
            MetricArg::Mse => Metric::Mse,
        }
    }

    fn threshold(&self) -> f64 {
        self.threshold
            .unwrap_or_else(|| self.metric().default_threshold())
    }

    fn describe_metric(&self) -> String {
        let name = match self.metric {
            MetricArg::Combined => "combined (changed area or SSIM)",
            MetricArg::Mse => "MSE",
        };
        format!("Using {name} metric, threshold {}", self.threshold())
    }
}

/// Parses `--workers`, rejecting zero: with no workers nothing would ever be processed.
fn parse_workers(value: &str) -> std::result::Result<usize, String> {
    match value.parse::<usize>() {
        Ok(0) => Err("must be at least 1".to_string()),
        Ok(n) => Ok(n),
        Err(e) => Err(e.to_string()),
    }
}

/// Highest `--fps`: output names have millisecond resolution, so faster sampling would give
/// two frames the same name and one would overwrite the other.
const MAX_FPS: f64 = 1000.0;

/// Parses `--fps`, which must be positive and at most [`MAX_FPS`].
fn parse_fps(value: &str) -> std::result::Result<f64, String> {
    match value.parse::<f64>() {
        Ok(fps) if fps > 0.0 && fps <= MAX_FPS => Ok(fps),
        Ok(_) => Err(format!("must be greater than 0 and at most {MAX_FPS}")),
        Err(e) => Err(e.to_string()),
    }
}

/// Counters reported at the end of a run.
#[derive(Debug, Default)]
struct Stats {
    processed: usize,
    kept: usize,
    failed: usize,
    not_diagrams: usize,
    /// Set when `--gif` folded the kept frames.
    folded: Option<FoldStats>,
}

fn main() -> ExitCode {
    let args = Args::parse();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("Error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &Args) -> Result<()> {
    let stats = if args.input == Path::new(STDIN_INPUT) {
        run_video(args, VideoInput::Stdin)?
    } else if args.input.is_dir() {
        run_directory(args)?
    } else if args.input.is_file() {
        run_video(args, VideoInput::File(&args.input))?
    } else {
        return Err(FramesiftError::InvalidInput(format!(
            "Input '{}' does not exist",
            args.input.display()
        )));
    };

    if stats.not_diagrams > 0 {
        println!(
            "Skipped {} frame(s) that do not look like diagrams",
            stats.not_diagrams
        );
    }
    if stats.failed > 0 {
        eprintln!(
            "Warning: {} frame(s) could not be read and were skipped",
            stats.failed
        );
    }
    match stats.folded {
        Some(folded) => println!(
            "Processing complete! Kept {} unique frames in '{}': {} GIF(s) holding {} frames, \
             {} single image(s)",
            stats.kept,
            args.output.display(),
            folded.gifs,
            folded.frames_in_gifs,
            folded.pngs
        ),
        None => println!(
            "Processing complete! Saved {} unique frames to '{}'",
            stats.kept,
            args.output.display()
        ),
    }
    Ok(())
}

fn run_directory(args: &Args) -> Result<Stats> {
    // Compare canonical forms so that `-i frames -o frames/../frames/unique` is still
    // recognised as nested. The output directory is only created when a frame is saved.
    let input_dir = args.input.canonicalize()?;
    let output_dir = resolve_path(&args.output)?;
    if input_dir == output_dir {
        return Err(FramesiftError::InvalidInput(
            "Output directory must differ from the input directory".to_string(),
        ));
    }

    println!("Scanning for PNG files in '{}'...", args.input.display());
    let paths = collect_png_files(&input_dir, Some(&output_dir))?;
    if paths.is_empty() {
        return Err(FramesiftError::InvalidInput(
            "No PNG files found in input directory".to_string(),
        ));
    }
    let total = paths.len();
    println!("Found {total} PNG files");

    let workers = args.workers.unwrap_or_else(|| {
        std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get)
    });
    println!("Decoding with {workers} worker threads");
    println!("{}", args.describe_metric());

    let frames = DirectoryFrames::new(&input_dir, paths, workers);
    select_frames(frames, Some(total), args)
}

/// The `--input` value that reads a video from standard input.
const STDIN_INPUT: &str = "-";

/// Where a video comes from.
enum VideoInput<'a> {
    File(&'a Path),
    Stdin,
}

fn run_video(args: &Args, input: VideoInput<'_>) -> Result<Stats> {
    let source = match input {
        VideoInput::File(path) => format!("'{}'", path.display()),
        VideoInput::Stdin => {
            // FFmpeg would wait for a video to be typed in; there is nothing to wait for.
            if std::io::stdin().is_terminal() {
                return Err(FramesiftError::InvalidInput(
                    "'-i -' reads a video from standard input, but nothing is piped in; \
                     try e.g. `yt-dlp -f bv -o - URL | framesift -i -`"
                        .to_string(),
                ));
            }
            "standard input".to_string()
        }
    };
    println!("Decoding {source} with FFmpeg at {} fps", args.fps);
    println!("{}", args.describe_metric());

    // The output directory is only created when a frame is saved, so an unreadable
    // video does not leave an empty directory behind.
    let mut frames = match input {
        VideoInput::File(path) => VideoFrames::open(path, args.fps)?,
        VideoInput::Stdin => VideoFrames::open_stdin(args.fps)?,
    };
    let stats = select_frames(&mut frames, None, args)?;
    let completion = frames.finish()?;
    if let (Some(missing), Some(reported)) = (completion.missing_seconds(), completion.reported) {
        eprintln!(
            "Warning: frames stopped at {} but the video reports a length of {} \
             ({} missing); the file may be incomplete or damaged",
            clock(completion.decoded),
            clock(reported),
            clock(missing)
        );
    }
    Ok(stats)
}

/// Runs every frame through the selector in order and writes the unique ones to the
/// output directory under each frame's name. Frames read from files are copied verbatim;
/// frames decoded from a video are encoded as PNG. Unreadable frames are reported and
/// skipped.
fn select_frames(
    frames: impl Iterator<Item = std::result::Result<Frame, FrameError>>,
    total: Option<usize>,
    args: &Args,
) -> Result<Stats> {
    let mut selector = Selector::new(args.metric(), args.threshold());
    let mut stats = Stats::default();
    let mut folder = args.gif.then(|| Folder::new(&args.output));

    for frame in frames {
        stats.processed += 1;
        match frame {
            Err(err) => {
                stats.failed += 1;
                eprintln!("Skipping unreadable frame {err}");
            }
            Ok(frame) if args.only_diagrams && !classify::score(&frame.image).is_diagram() => {
                stats.not_diagrams += 1;
            }
            Ok(frame) => {
                if let Decision::Keep { score } = selector.consider(&frame.image) {
                    stats.kept += 1;
                    if args.progress {
                        println!("Kept: {} ({})", frame.name.display(), describe(score));
                    }
                    match folder.as_mut() {
                        Some(folder) => folder.keep(frame)?,
                        None => frame.save(&args.output)?,
                    }
                }
            }
        }

        if args.progress && stats.processed % 10 == 0 {
            match total {
                Some(total) => println!(
                    "Processed {}/{} frames ({:.1}%)",
                    stats.processed,
                    total,
                    stats.processed as f64 / total as f64 * 100.0
                ),
                None => println!("Processed {} frames", stats.processed),
            }
        }
    }
    if let Some(folder) = folder {
        stats.folded = Some(folder.finish()?);
    }
    Ok(stats)
}

/// Formats seconds as `H:MM:SS`.
fn clock(seconds: f64) -> String {
    let total = seconds.round() as u64;
    format!("{}:{:02}:{:02}", total / 3600, total / 60 % 60, total % 60)
}

fn describe(score: Option<f64>) -> String {
    match score {
        Some(value) => format!("score: {value:.2}"),
        None => "first frame or dimensions changed".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_workers_is_rejected() {
        let err =
            Args::try_parse_from(["framesift", "-i", "in", "-o", "out", "-w", "0"]).unwrap_err();
        assert_eq!(err.kind(), clap::error::ErrorKind::ValueValidation);
    }

    #[test]
    fn positive_workers_are_accepted() {
        let args = Args::try_parse_from(["framesift", "-i", "in", "-o", "out", "-w", "3"]).unwrap();
        assert_eq!(args.workers, Some(3));
    }

    #[test]
    fn clock_formats_hours_minutes_seconds() {
        assert_eq!(clock(0.0), "0:00:00");
        assert_eq!(clock(1795.6), "0:29:56");
        assert_eq!(clock(3619.6), "1:00:20");
    }

    #[test]
    fn fps_must_be_positive_and_at_most_1000() {
        assert_eq!(parse_fps("2.5"), Ok(2.5));
        assert_eq!(parse_fps("1000"), Ok(1000.0));
        for bad in ["0", "-1", "1000.5", "inf", "NaN", "abc"] {
            assert!(parse_fps(bad).is_err(), "{bad} should be rejected");
        }
    }

    #[test]
    fn the_threshold_default_depends_on_the_metric() {
        let parse = |extra: &[&str]| {
            let mut argv = vec!["framesift", "-i", "in", "-o", "out"];
            argv.extend_from_slice(extra);
            Args::try_parse_from(argv).unwrap()
        };
        assert_eq!(parse(&[]).metric(), Metric::Combined);
        assert_eq!(parse(&[]).threshold(), 1.0);
        assert_eq!(parse(&["--metric", "mse"]).threshold(), 499.0);
        assert_eq!(parse(&["--metric", "mse", "-t", "30"]).threshold(), 30.0);
        assert_eq!(parse(&["-t", "-1"]).threshold(), -1.0);
    }
}
