//! Image difference metrics.

use image::RgbImage;

/// Calculates the Mean Squared Error (MSE) between two images of equal size.
///
/// The MSE is the mean, over all pixels, of the squared R, G and B differences averaged
/// across the three channels. Values range from `0.0` (identical) to
/// `65025.0` (every channel differs by 255). The caller must ensure both images have the
/// same dimensions.
///
/// # Limitations
/// - **Perceptual Similarity**: The MSE metric may not always align with human perception of
///   image similarity. For instance, two images with minor but widespread differences might
///   result in a high MSE, even though they appear similar to the human eye.
/// - **False Positives During Transitions**: In scenarios like fade-in and fade-out effects in
///   videos, the gradual change in pixel intensities can lead to high MSE values. This can
///   trigger false positives in detecting image uniqueness, as the content of the image might
///   not be significantly different.
/// - **Pixel Intensity Distance**: A large Euclidean distance between pixel intensities does
///   not necessarily imply a substantial difference in the image content. Variations in
///   lighting, color grading, or compression artifacts can affect MSE without major content
///   changes.
pub fn mse(lhs: &RgbImage, rhs: &RgbImage) -> f64 {
    debug_assert_eq!(lhs.dimensions(), rhs.dimensions());
    let (lhs, rhs) = (lhs.as_raw(), rhs.as_raw());
    if lhs.is_empty() {
        return 0.0;
    }

    // Averaging per pixel over 3 channels and then over pixels is the same as averaging over
    // all channel values, so work on the raw bytes. Integer arithmetic is exact and lets the
    // compiler vectorise the loop. Each chunk's sum fits in a u32: 255^2 * CHUNK < 2^32.
    const CHUNK: usize = 32 * 1024;
    let sum: u64 = lhs
        .chunks(CHUNK)
        .zip(rhs.chunks(CHUNK))
        .map(|(a, b)| {
            let chunk_sum: u32 = a
                .iter()
                .zip(b)
                .map(|(&x, &y)| {
                    let d = u32::from(x.abs_diff(y));
                    d * d
                })
                .sum();
            u64::from(chunk_sum)
        })
        .sum();

    sum as f64 / lhs.len() as f64
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    fn solid(rgb: [u8; 3]) -> RgbImage {
        RgbImage::from_pixel(4, 4, Rgb(rgb))
    }

    #[test]
    fn identical_images_have_zero_error() {
        let img = solid([12, 34, 56]);
        assert_eq!(mse(&img, &img), 0.0);
    }

    #[test]
    fn black_versus_white_is_the_maximum() {
        assert_eq!(mse(&solid([0, 0, 0]), &solid([255, 255, 255])), 65025.0);
    }

    #[test]
    fn single_channel_difference_is_averaged_over_channels() {
        // Only red differs by 30: 30^2 / 3 = 300 per pixel.
        assert_eq!(mse(&solid([0, 0, 0]), &solid([30, 0, 0])), 300.0);
    }

    #[test]
    fn error_is_symmetric_and_averaged_over_pixels() {
        let a = solid([0, 0, 0]);
        let mut b = a.clone();
        b.put_pixel(0, 0, Rgb([255, 255, 255])); // 1 of 16 pixels changed
        assert_eq!(mse(&a, &b), 65025.0 / 16.0);
        assert_eq!(mse(&a, &b), mse(&b, &a));
    }

    #[test]
    fn matches_the_per_pixel_definition_across_chunks() {
        // 200x100 RGB is 60_000 bytes, spanning two chunks; use varied pixel values.
        let a = RgbImage::from_fn(200, 100, |x, y| {
            Rgb([(x * 7) as u8, (y * 13) as u8, (x ^ y) as u8])
        });
        let b = RgbImage::from_fn(200, 100, |x, y| {
            Rgb([(y * 5) as u8, (x * 3) as u8, (x + y) as u8])
        });

        let expected = a
            .pixels()
            .zip(b.pixels())
            .map(|(p, q)| {
                (0..3)
                    .map(|c| (f64::from(p[c]) - f64::from(q[c])).powi(2))
                    .sum::<f64>()
                    / 3.0
            })
            .sum::<f64>()
            / 20_000.0;
        assert!((mse(&a, &b) - expected).abs() < 1e-9);
    }

    #[test]
    fn worst_case_full_chunks_do_not_overflow() {
        let black = RgbImage::from_pixel(1000, 1000, Rgb([0, 0, 0]));
        let white = RgbImage::from_pixel(1000, 1000, Rgb([255, 255, 255]));
        assert_eq!(mse(&black, &white), 65025.0);
    }
}
