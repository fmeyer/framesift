//! A simple program that iterates over a directory of PNG images, typically frames extracted from a video,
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
use image::RgbaImage;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use threadpool::ThreadPool;
use walkdir::WalkDir;


#[derive(Parser, Debug)]
#[command(author, version, about, long_about = None)]
struct Args {
    /// Input Directory to source images from
    #[arg(short, long)]
    input: String,

    /// Output Directory that will contain unique images
    #[arg(short, long)]
    output: String,

    /// Default MES threshold
    #[arg(short, long, default_value_t = 499.0)]
    threshold: f64,
}

fn main() -> Result<(), Box<dyn Error>> {
    let args = Args::parse() as Args;

    let plain_output = args.output.clone();

    let input_dir = Path::new(&args.input);
    let output_dir = Path::new(&args.output);
    let threshold: f64 = args.threshold;

    // Create create output directory
    fs::create_dir_all(output_dir).unwrap();

    let mut image_paths: Vec<PathBuf> = Vec::new();
    for entry in WalkDir::new(input_dir) {
        let entry = entry.unwrap();
        if entry.path().extension().unwrap_or_default() == "png" {
            image_paths.push(entry.into_path());
        }
    }

    // it is crucial to sort the vector; otherwise, the images 
    // will be completely different from each other.
    image_paths.sort();

    let image_paths = Arc::new(image_paths);
    let threshold = Arc::new(threshold);
    let output_dir = Arc::new(plain_output);
    
    let num_cores = match std::thread::available_parallelism() {
        Ok(n) => n.get(),
        Err(_) => {
            eprintln!("Unable to determine the number of logical cores. Defaulting to 1.");
            1
        },
    };
  

    // limiting the number of threads to avoid reaching the open file limit.
    let pool = ThreadPool::new(num_cores);

    // Create thread pairs in a sliding window fashion
    for i in 0..image_paths.len() - 1 {
        let image_paths = Arc::clone(&image_paths);
        let lt = Arc::clone(&threshold);
        let output_dir = Arc::clone(&output_dir);
        pool.execute(move || {
            let x = &image_paths[i];
            let y = &image_paths[i + 1];

            let x_img = image::open(x.clone()).unwrap();
            let y_img = image::open(y.clone()).unwrap();

            let diff = mse(&x_img.to_rgba8(), &y_img.to_rgba8());

            if diff > *lt {
                let output_dir = Path::new(output_dir.as_ref());
                let output_path = output_dir.join(y.file_name().unwrap());
                fs::copy(x, output_path).unwrap();
            }
            println!("Pair: {:?} {:?}: {}", x, y, diff);
        });
    }

    pool.join();

    Ok(())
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
    let num_pixels = (rhs.width() * lhs.height()) as f64;

    lhs.pixels()
        .zip(rhs.pixels())
        .map(|(p1, p2)| {
            let r1 = p1[0] as f64;
            let g1 = p1[1] as f64;
            let b1 = p1[2] as f64;
            let r2 = p2[0] as f64;
            let g2 = p2[1] as f64;
            let b2 = p2[2] as f64;
            let r = r2 - r1;
            let g = g2 - g1;
            let b = b2 - b1;
            (r * r + g * g + b * b) / 3.0
        })
        .sum::<f64>()
        / num_pixels
}


