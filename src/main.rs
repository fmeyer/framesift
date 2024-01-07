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

use std::error::Error;
use image::{GenericImageView, RgbaImage, DynamicImage};
use walkdir::{WalkDir};
use std::path::{Path, PathBuf};
use std::fs;
use clap::Parser;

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

fn main() -> Result<(), Box<dyn Error>>{
    let args = Args::parse() as Args;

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

    image_paths.sort();
    let mut previous_image: Option<DynamicImage> = None;

    for path in image_paths {
        print!("{:?} -> ", path);
        let img = image::open(&path)?;
        let img_dimensions = img.dimensions();

        let blank_image = RgbaImage::new(img_dimensions.0, img_dimensions.1);

        let diff = if let Some(prev) = &previous_image {
            mse(&prev.to_rgba8(), &img.to_rgba8())
        } else {
            mse(&blank_image, &img.to_rgba8())
        };

        println!("{}", diff);

        if diff > threshold {
            let output_path = output_dir.join(path.file_name().unwrap());
            fs::copy(path, output_path)?;
        }

        previous_image = Some(img);
    }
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
fn mse(img1: &RgbaImage, img2: &RgbaImage) -> f64 {
    img1.pixels().zip(img2.pixels())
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
        .sum::<f64>() / (img1.width() * img1.height()) as f64
}
