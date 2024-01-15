//! A robust program that iterates over a directory of PNG images, typically frames extracted from a video,
//! and selects unique images. It employs the Mean Squared Error (MSE) algorithm to compute the
//! difference between each image and its predecessor. The selection of unique images is based on
//! this difference exceeding a specified threshold.
//!
//! ## Assumptions
//! - **Image Format**: The program processes only PNG images. It does not perform format conversion
//!   or resizing.
//! - **Frame Extraction**: Frames are expected to be extracted from videos using the following FFmpeg
//!   command: `ffmpeg -i video.mp4 -vf "fps=1" output_%04d.png`. This ensures consistent image sizes
//!   and formats, simplifying processing.
//! - **Initial Frame Comparison**: The first image is compared against a blank (white) image. This is
//!   based on the assumption that most videos start with a black screen, and thus the initial frame
//!   should significantly differ from a white image.
//!

use clap::Parser;
use image::{DynamicImage, RgbaImage};
use std::error::Error;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use walkdir::WalkDir;

#[derive(Debug)]
enum ScreenshotterError {
    IoError(std::io::Error),
    ImageError(image::ImageError),
    WalkdirError(walkdir::Error),
    InvalidInput(String),
}

impl fmt::Display for ScreenshotterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ScreenshotterError::IoError(e) => write!(f, "IO error: {}", e),
            ScreenshotterError::ImageError(e) => write!(f, "Image error: {}", e),
            ScreenshotterError::WalkdirError(e) => write!(f, "Directory traversal error: {}", e),
            ScreenshotterError::InvalidInput(msg) => write!(f, "Invalid input: {}", msg),
        }
    }
}

impl Error for ScreenshotterError {}

impl From<std::io::Error> for ScreenshotterError {
    fn from(error: std::io::Error) -> Self {
        ScreenshotterError::IoError(error)
    }
}

impl From<image::ImageError> for ScreenshotterError {
    fn from(error: image::ImageError) -> Self {
        ScreenshotterError::ImageError(error)
    }
}

impl From<walkdir::Error> for ScreenshotterError {
    fn from(error: walkdir::Error) -> Self {
        ScreenshotterError::WalkdirError(error)
    }
}

type Result<T> = std::result::Result<T, ScreenshotterError>;

#[derive(Parser, Debug)]
#[command(author, version, about, long_about = None)]
struct Args {
    /// Input Directory to source images from
    #[arg(short, long)]
    input: String,

    /// Output Directory that will contain unique images
    #[arg(short, long)]
    output: String,

    /// MSE threshold for determining uniqueness
    #[arg(short, long, default_value_t = 499.0)]
    threshold: f64,

    /// Number of worker threads (default: CPU cores)
    #[arg(short, long)]
    workers: Option<usize>,

    /// Show progress information
    #[arg(short, long)]
    progress: bool,
}

struct WorkItem {
    prev_path: PathBuf,
    curr_path: PathBuf,
    index: usize,
}

struct ProcessingResult {
    index: usize,
    curr_path: PathBuf,
    mse_value: f64,
    should_copy: bool,
}

fn main() -> Result<()> {
    let args = Args::parse();

    // Validate input directory
    let input_dir = Path::new(&args.input);
    if !input_dir.exists() {
        return Err(ScreenshotterError::InvalidInput(format!(
            "Input directory '{}' does not exist",
            args.input
        )));
    }

    let output_dir = Path::new(&args.output);

    // Create output directory
    fs::create_dir_all(output_dir)?;

    println!("Scanning for PNG files in '{}'...", args.input);
    let image_paths = collect_png_files(input_dir)?;

    if image_paths.is_empty() {
        return Err(ScreenshotterError::InvalidInput(
            "No PNG files found in input directory".to_string(),
        ));
    }

    println!("Found {} PNG files", image_paths.len());

    if image_paths.len() < 2 {
        println!("Need at least 2 images for comparison");
        return Ok(());
    }

    // Determine number of worker threads
    let num_workers = args.workers.unwrap_or_else(|| {
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
    });

    println!("Processing with {} worker threads", num_workers);
    println!("Using MSE threshold: {}", args.threshold);

    // Process images
    let results = process_images(&image_paths, args.threshold, num_workers, args.progress)?;

    // Copy unique frames
    let mut copied_count = 0;
    for result in results {
        if result.should_copy {
            let output_path = output_dir.join(result.curr_path.file_name().unwrap());
            fs::copy(&result.curr_path, &output_path)?;
            copied_count += 1;

            if args.progress {
                println!(
                    "Copied: {} (MSE: {:.2})",
                    result.curr_path.file_name().unwrap().to_string_lossy(),
                    result.mse_value
                );
            }
        }
    }

    println!(
        "Processing complete! Copied {} unique frames to '{}'",
        copied_count, args.output
    );
    Ok(())
}

fn collect_png_files(input_dir: &Path) -> Result<Vec<PathBuf>> {
    let mut image_paths = Vec::new();

    for entry in WalkDir::new(input_dir) {
        let entry = entry?;
        if let Some(extension) = entry.path().extension() {
            if extension.to_string_lossy().to_lowercase() == "png" {
                image_paths.push(entry.into_path());
            }
        }
    }

    // Sort paths to ensure chronological processing
    image_paths.sort();
    Ok(image_paths)
}

fn process_images(
    image_paths: &[PathBuf],
    threshold: f64,
    num_workers: usize,
    show_progress: bool,
) -> Result<Vec<ProcessingResult>> {
    let (work_sender, work_receiver) = mpsc::channel::<WorkItem>();
    let (result_sender, result_receiver) = mpsc::channel::<ProcessingResult>();

    let work_receiver = Arc::new(Mutex::new(work_receiver));
    let total_pairs = image_paths.len() - 1;

    // Start worker threads
    let mut handles = Vec::new();
    for worker_id in 0..num_workers {
        let work_receiver = Arc::clone(&work_receiver);
        let result_sender = result_sender.clone();

        let handle = thread::spawn(move || {
            worker_thread(worker_id, work_receiver, result_sender, threshold);
        });
        handles.push(handle);
    }

    // Send work items
    for i in 0..image_paths.len() - 1 {
        let work_item = WorkItem {
            prev_path: image_paths[i].clone(),
            curr_path: image_paths[i + 1].clone(),
            index: i,
        };
        work_sender.send(work_item).unwrap();
    }

    // Close work channel
    drop(work_sender);

    // Collect results
    let mut results = Vec::with_capacity(total_pairs);
    let mut processed = 0;

    for result in result_receiver {
        results.push(result);
        processed += 1;

        if show_progress && processed % 10 == 0 {
            println!(
                "Processed {}/{} pairs ({:.1}%)",
                processed,
                total_pairs,
                (processed as f64 / total_pairs as f64) * 100.0
            );
        }

        if processed == total_pairs {
            break;
        }
    }

    // Wait for all workers to complete
    for handle in handles {
        handle.join().unwrap();
    }

    // Sort results by index to maintain order
    results.sort_by_key(|r| r.index);

    if show_progress {
        println!(
            "Processing complete: {}/{} pairs processed",
            processed, total_pairs
        );
    }

    Ok(results)
}

fn worker_thread(
    _worker_id: usize,
    work_receiver: Arc<Mutex<Receiver<WorkItem>>>,
    result_sender: Sender<ProcessingResult>,
    threshold: f64,
) {
    loop {
        let work_item = {
            let receiver = work_receiver.lock().unwrap();
            receiver.recv()
        };

        match work_item {
            Ok(item) => {
                match process_image_pair(&item, threshold) {
                    Ok(result) => {
                        if result_sender.send(result).is_err() {
                            break; // Main thread has dropped the receiver
                        }
                    }
                    Err(e) => {
                        eprintln!(
                            "Error processing pair {:?} -> {:?}: {}",
                            item.prev_path, item.curr_path, e
                        );
                        // Continue processing other pairs
                    }
                }
            }
            Err(_) => break, // No more work
        }
    }
}

fn process_image_pair(item: &WorkItem, threshold: f64) -> Result<ProcessingResult> {
    let prev_img = load_and_validate_image(&item.prev_path)?;
    let curr_img = load_and_validate_image(&item.curr_path)?;

    // Convert to RGBA for consistent processing
    let prev_rgba = prev_img.to_rgba8();
    let curr_rgba = curr_img.to_rgba8();

    // Ensure images have the same dimensions
    if prev_rgba.dimensions() != curr_rgba.dimensions() {
        return Err(ScreenshotterError::InvalidInput(format!(
            "Image dimensions mismatch: {:?} vs {:?}",
            prev_rgba.dimensions(),
            curr_rgba.dimensions()
        )));
    }

    let mse_value = mse(&prev_rgba, &curr_rgba);
    let should_copy = mse_value > threshold;

    Ok(ProcessingResult {
        index: item.index,
        curr_path: item.curr_path.clone(),
        mse_value,
        should_copy,
    })
}

fn load_and_validate_image(path: &Path) -> Result<DynamicImage> {
    let img = image::open(path)?;

    // Basic validation
    if img.width() == 0 || img.height() == 0 {
        return Err(ScreenshotterError::InvalidInput(format!(
            "Invalid image dimensions: {}x{}",
            img.width(),
            img.height()
        )));
    }

    Ok(img)
}

/// Calculates the Mean Squared Error (MSE) between two images.
///
/// The MSE is computed by averaging the squared intensity differences of corresponding pixels
/// between the two images. A lower MSE value indicates higher similarity between the images.
///
/// # Limitations:
/// - **Perceptual Similarity**: The MSE metric may not always align with human perception of
///   image similarity. For instance, two images with minor but widespread differences might
///   result in a high MSE, even though they appear similar to the human eye.
/// - **False Positives During Transitions**: In scenarios like fade-in and fade-out effects in videos,
///   the gradual change in pixel intensities can lead to high MSE values. This can trigger false positives
///   in detecting image uniqueness, as the content of the image might not be significantly different.
/// - **Pixel Intensity Distance**: A large Euclidean distance between pixel intensities does not
///   necessarily imply a substantial difference in the image content. Variations in lighting,
///   color grading, or compression artifacts can affect MSE without major content changes.
fn mse(lhs: &RgbaImage, rhs: &RgbaImage) -> f64 {
    let num_pixels = (lhs.width() * lhs.height()) as f64;

    let sum: f64 = lhs
        .pixels()
        .zip(rhs.pixels())
        .map(|(p1, p2)| {
            let r_diff = p2[0] as f64 - p1[0] as f64;
            let g_diff = p2[1] as f64 - p1[1] as f64;
            let b_diff = p2[2] as f64 - p1[2] as f64;

            (r_diff * r_diff + g_diff * g_diff + b_diff * b_diff) / 3.0
        })
        .sum();

    sum / num_pixels
}
