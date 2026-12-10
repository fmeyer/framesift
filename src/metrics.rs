//! Image difference metrics.

use image::RgbaImage;

/// Calculates the Mean Squared Error (MSE) between two images of equal size.
///
/// The MSE is the mean, over all pixels, of the squared R, G and B differences averaged
/// across the three channels. Alpha is ignored. Values range from `0.0` (identical) to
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
pub fn mse(lhs: &RgbaImage, rhs: &RgbaImage) -> f64 {
    debug_assert_eq!(lhs.dimensions(), rhs.dimensions());
    let num_pixels = f64::from(lhs.width()) * f64::from(lhs.height());

    let sum: f64 = lhs
        .pixels()
        .zip(rhs.pixels())
        .map(|(p1, p2)| {
            let r_diff = f64::from(p2[0]) - f64::from(p1[0]);
            let g_diff = f64::from(p2[1]) - f64::from(p1[1]);
            let b_diff = f64::from(p2[2]) - f64::from(p1[2]);

            (r_diff * r_diff + g_diff * g_diff + b_diff * b_diff) / 3.0
        })
        .sum();

    sum / num_pixels
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn solid(rgba: [u8; 4]) -> RgbaImage {
        RgbaImage::from_pixel(4, 4, Rgba(rgba))
    }

    #[test]
    fn identical_images_have_zero_error() {
        let img = solid([12, 34, 56, 255]);
        assert_eq!(mse(&img, &img), 0.0);
    }

    #[test]
    fn black_versus_white_is_the_maximum() {
        assert_eq!(
            mse(&solid([0, 0, 0, 255]), &solid([255, 255, 255, 255])),
            65025.0
        );
    }

    #[test]
    fn single_channel_difference_is_averaged_over_channels() {
        // Only red differs by 30: 30^2 / 3 = 300 per pixel.
        assert_eq!(mse(&solid([0, 0, 0, 255]), &solid([30, 0, 0, 255])), 300.0);
    }

    #[test]
    fn alpha_is_ignored() {
        assert_eq!(mse(&solid([9, 9, 9, 0]), &solid([9, 9, 9, 255])), 0.0);
    }

    #[test]
    fn error_is_symmetric_and_averaged_over_pixels() {
        let a = solid([0, 0, 0, 255]);
        let mut b = a.clone();
        b.put_pixel(0, 0, Rgba([255, 255, 255, 255])); // 1 of 16 pixels changed
        assert_eq!(mse(&a, &b), 65025.0 / 16.0);
        assert_eq!(mse(&a, &b), mse(&b, &a));
    }
}
