//! Image difference metrics.

use image::{GrayImage, Luma, RgbImage};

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

/// A pixel counts as changed when any channel differs by more than this many levels, which
/// ignores compression noise.
const CHANGE_TOLERANCE: u8 = 24;

/// Share of pixels (0.0 to 1.0) that changed between two RGB images of equal size, a pixel
/// counting as changed when any channel differs by more than [`CHANGE_TOLERANCE`]. Unlike
/// MSE, a pale box and a black one covering the same area score the same.
pub fn changed_area(lhs: &RgbImage, rhs: &RgbImage) -> f64 {
    debug_assert_eq!(lhs.dimensions(), rhs.dimensions());
    let pixels = lhs.pixels().len();
    if pixels == 0 {
        return 0.0;
    }
    let changed = lhs
        .pixels()
        .zip(rhs.pixels())
        .filter(|(p, q)| (0..3).any(|c| p[c].abs_diff(q[c]) > CHANGE_TOLERANCE))
        .count();
    changed as f64 / pixels as f64
}

/// Side of the square window SSIM is computed over.
const SSIM_WINDOW: u32 = 7;

/// Grey-scale conversion as Pillow does it (ITU-R 601-2 luma, rounded integer arithmetic),
/// so that SSIM values match those the thresholds were calibrated with.
pub fn to_gray(image: &RgbImage) -> GrayImage {
    GrayImage::from_fn(image.width(), image.height(), |x, y| {
        let [r, g, b] = image.get_pixel(x, y).0;
        let luma =
            (u32::from(r) * 19595 + u32::from(g) * 38470 + u32::from(b) * 7471 + 0x8000) >> 16;
        Luma([luma as u8])
    })
}

/// Mean structural similarity (SSIM) of two grey images of equal size: 1.0 for identical
/// images, lower as luminance, contrast and structure diverge.
///
/// Matches `skimage.metrics.structural_similarity(a, b, data_range=255)` with its defaults:
/// a 7x7 uniform window, sample covariance, K1 = 0.01, K2 = 0.03, averaged over the windows
/// that lie fully inside the image. Images smaller than the window compare as 1.0 when
/// equal and 0.0 otherwise.
pub fn ssim(a: &GrayImage, b: &GrayImage) -> f64 {
    debug_assert_eq!(a.dimensions(), b.dimensions());
    let (w, h) = a.dimensions();
    if w < SSIM_WINDOW || h < SSIM_WINDOW {
        return if a == b { 1.0 } else { 0.0 };
    }

    // Summed-area tables of a, b, a^2, b^2 and ab, with a leading zero row and column, so
    // every window sum costs four lookups. Values stay exact in f64 for any real image.
    let stride = w as usize + 1;
    let mut table = vec![[0f64; 5]; stride * (h as usize + 1)];
    for y in 0..h as usize {
        let mut row = [0f64; 5];
        for x in 0..w as usize {
            let p = f64::from(a.get_pixel(x as u32, y as u32)[0]);
            let q = f64::from(b.get_pixel(x as u32, y as u32)[0]);
            for (acc, v) in row.iter_mut().zip([p, q, p * p, q * q, p * q]) {
                *acc += v;
            }
            let above = table[y * stride + x + 1];
            table[(y + 1) * stride + x + 1] = std::array::from_fn(|i| row[i] + above[i]);
        }
    }

    let n = f64::from(SSIM_WINDOW * SSIM_WINDOW);
    let cov_norm = n / (n - 1.0);
    let c1 = (0.01 * 255.0f64).powi(2);
    let c2 = (0.03 * 255.0f64).powi(2);
    let k = SSIM_WINDOW as usize;
    let (mut total, mut windows) = (0.0, 0usize);
    for y in 0..=(h as usize - k) {
        for x in 0..=(w as usize - k) {
            let at = |row: usize, col: usize| table[row * stride + col];
            let (br, tr, bl, tl) = (at(y + k, x + k), at(y, x + k), at(y + k, x), at(y, x));
            let mean = |i: usize| (br[i] - tr[i] - bl[i] + tl[i]) / n;
            let (ux, uy) = (mean(0), mean(1));
            let vx = cov_norm * (mean(2) - ux * ux);
            let vy = cov_norm * (mean(3) - uy * uy);
            let vxy = cov_norm * (mean(4) - ux * uy);
            total += ((2.0 * ux * uy + c1) * (2.0 * vxy + c2))
                / ((ux * ux + uy * uy + c1) * (vx + vy + c2));
            windows += 1;
        }
    }
    total / windows as f64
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

    /// The pattern used to compute the scikit-image reference values below.
    fn pattern() -> GrayImage {
        GrayImage::from_fn(40, 30, |x, y| Luma([((x * 7 + y * 13) % 256) as u8]))
    }

    fn assert_close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1e-9, "{actual} != {expected}");
    }

    // Expected values from skimage.metrics.structural_similarity(a, b, data_range=255).
    #[test]
    fn ssim_matches_scikit_image() {
        let a = pattern();
        let mut block = a.clone();
        for y in 5..15 {
            for x in 5..15 {
                block.put_pixel(x, y, Luma([255]));
            }
        }
        let shift = GrayImage::from_fn(40, 30, |x, y| {
            Luma([a.get_pixel(x, y)[0].saturating_add(20)])
        });
        let flat = |v| GrayImage::from_pixel(40, 30, Luma([v]));

        assert_close(ssim(&a, &block), 0.888107269206);
        assert_close(ssim(&a, &shift), 0.985037255540);
        assert_close(ssim(&flat(128), &flat(148)), 0.989554636465);
        assert_close(ssim(&a, &a), 1.0);
    }

    #[test]
    fn ssim_of_images_smaller_than_the_window() {
        let tiny = GrayImage::from_pixel(3, 3, Luma([10]));
        assert_eq!(ssim(&tiny, &tiny), 1.0);
        assert_eq!(ssim(&tiny, &GrayImage::new(3, 3)), 0.0);
    }

    // Expected values from Pillow's Image.convert("L").
    #[test]
    fn grey_conversion_matches_pillow() {
        let cases = [
            ([255, 0, 0], 76),
            ([0, 255, 0], 150),
            ([0, 0, 255], 29),
            ([180, 220, 250], 211),
            ([17, 99, 201], 86),
        ];
        for (rgb, expected) in cases {
            let grey = to_gray(&RgbImage::from_pixel(1, 1, Rgb(rgb)));
            assert_eq!(grey.get_pixel(0, 0)[0], expected, "{rgb:?}");
        }
    }

    #[test]
    fn changed_area_counts_pixels_past_the_tolerance_whatever_the_contrast() {
        let white = RgbImage::from_pixel(10, 10, Rgb([255, 255, 255]));
        let mut pale = white.clone();
        let mut black = white.clone();
        for x in 0..5 {
            for y in 0..10 {
                pale.put_pixel(x, y, Rgb([180, 220, 250]));
                black.put_pixel(x, y, Rgb([0, 0, 0]));
            }
        }
        assert_eq!(changed_area(&white, &pale), 0.5);
        assert_eq!(changed_area(&white, &black), 0.5);
    }

    #[test]
    fn changes_within_the_tolerance_are_ignored() {
        let a = RgbImage::from_pixel(4, 4, Rgb([100, 100, 100]));
        let noisy = RgbImage::from_pixel(4, 4, Rgb([124, 76, 100]));
        assert_eq!(changed_area(&a, &noisy), 0.0);
        let changed = RgbImage::from_pixel(4, 4, Rgb([125, 100, 100]));
        assert_eq!(changed_area(&a, &changed), 1.0);
        assert_eq!(
            changed_area(&RgbImage::new(0, 0), &RgbImage::new(0, 0)),
            0.0
        );
    }
}
