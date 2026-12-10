//! The decision of which frames are unique.

use image::{imageops, GrayImage, RgbImage};

use crate::metrics::{changed_area, mse, ssim, to_gray};

/// How a frame is compared with the last kept frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Metric {
    /// Changed area or SSIM, whichever is further past its calibrated limit (see
    /// [`AREA_LIMIT`] and [`SSIM_LIMIT`]). Changed area catches pale boxes that SSIM barely
    /// sees; SSIM catches thin strokes that change few pixels. Neither is swayed by
    /// contrast the way MSE is. A threshold of 1.0 is the calibrated default.
    Combined,
    /// Mean squared error over the full frame; the default threshold is 499.
    Mse,
}

impl Metric {
    pub fn default_threshold(self) -> f64 {
        match self {
            Metric::Combined => 1.0,
            Metric::Mse => 499.0,
        }
    }
}

/// Width of the thumbnails the combined metric is computed on, as in its calibration.
const COMBINED_WIDTH: u32 = 480;
/// At a threshold of 1.0, the combined metric keeps a frame when more than this share of
/// pixels changed...
const AREA_LIMIT: f64 = 0.067;
/// ...or when 1 - SSIM exceeds this. Both were calibrated on an hour-long talk so that the
/// combination kept as many diagram frames as MSE at 499, and it caught every build step
/// that any single metric (MSE, SSIM, changed area, pHash) was judged to miss.
const SSIM_LIMIT: f64 = 0.1128;

/// The outcome for one frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Decision {
    /// The frame is unique. `score` is `None` when there was nothing to measure against:
    /// the first frame, or a frame whose dimensions differ from the reference.
    Keep { score: Option<f64> },
    /// The frame is not unique.
    Skip { score: f64 },
}

impl Decision {
    pub fn is_keep(self) -> bool {
        matches!(self, Decision::Keep { .. })
    }
}

/// Decides, frame by frame, whether each frame differs enough from the last frame kept.
///
/// Comparing against the last *kept* frame rather than the immediate predecessor means
/// gradual change (a slow pan, a long fade) accumulates until it crosses the threshold,
/// instead of going unnoticed because every individual step is small.
pub struct Selector {
    metric: Metric,
    threshold: f64,
    reference: Option<Reference>,
}

/// The last kept frame, in the form its metric compares.
enum Reference {
    Full(RgbImage),
    Prepared(Prepared),
}

impl Reference {
    fn dimensions(&self) -> (u32, u32) {
        match self {
            Reference::Full(image) => image.dimensions(),
            Reference::Prepared(prepared) => prepared.dimensions,
        }
    }
}

/// A frame reduced to what the combined metric compares: a thumbnail and its grey version.
struct Prepared {
    /// Dimensions of the original frame.
    dimensions: (u32, u32),
    rgb: RgbImage,
    gray: GrayImage,
}

impl Prepared {
    fn of(image: &RgbImage) -> Self {
        let rgb = if image.width() > COMBINED_WIDTH {
            let height = (u64::from(image.height()) * u64::from(COMBINED_WIDTH)
                / u64::from(image.width()))
            .max(1) as u32;
            // Area averaging, as in the calibration.
            imageops::thumbnail(image, COMBINED_WIDTH, height)
        } else {
            image.clone()
        };
        let gray = to_gray(&rgb);
        Self {
            dimensions: image.dimensions(),
            rgb,
            gray,
        }
    }
}

/// How far past its calibrated limit the further of the two measures is: above 1.0 means
/// changed area exceeds [`AREA_LIMIT`] or 1 - SSIM exceeds [`SSIM_LIMIT`].
fn combined_score(reference: &Prepared, candidate: &Prepared) -> f64 {
    let area = changed_area(&reference.rgb, &candidate.rgb) / AREA_LIMIT;
    let structure = (1.0 - ssim(&reference.gray, &candidate.gray)) / SSIM_LIMIT;
    area.max(structure)
}

impl Selector {
    pub fn new(metric: Metric, threshold: f64) -> Self {
        Self {
            metric,
            threshold,
            reference: None,
        }
    }

    /// Classifies `image`, the next frame of the sequence. The first frame is always kept;
    /// any later frame is kept when its score against the last kept frame is strictly
    /// greater than the threshold, or when its dimensions differ from that frame's. A kept
    /// frame becomes the new reference (a copy is kept; kept frames are rare).
    pub fn consider(&mut self, image: &RgbImage) -> Decision {
        let prepared = (self.metric == Metric::Combined).then(|| Prepared::of(image));
        let score = match (&self.reference, &prepared) {
            (Some(reference), _) if reference.dimensions() != image.dimensions() => None,
            (Some(Reference::Full(reference)), _) => Some(mse(reference, image)),
            (Some(Reference::Prepared(reference)), Some(candidate)) => {
                Some(combined_score(reference, candidate))
            }
            _ => None,
        };
        let decision = match score {
            Some(score) if score <= self.threshold => Decision::Skip { score },
            score => Decision::Keep { score },
        };
        if decision.is_keep() {
            self.reference = Some(match prepared {
                Some(prepared) => Reference::Prepared(prepared),
                None => Reference::Full(image.clone()),
            });
        }
        decision
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    fn shade(value: u8) -> RgbImage {
        RgbImage::from_pixel(2, 2, Rgb([value, value, value]))
    }

    fn run(threshold: f64, images: Vec<RgbImage>) -> Vec<bool> {
        let mut selector = Selector::new(Metric::Mse, threshold);
        images
            .into_iter()
            .map(|img| selector.consider(&img).is_keep())
            .collect()
    }

    #[test]
    fn keeps_frames_that_differ_from_the_last_kept_frame() {
        let kept = run(
            499.0,
            vec![shade(0), shade(0), shade(255), shade(255), shade(0)],
        );
        assert_eq!(kept, [true, false, true, false, true]);
    }

    #[test]
    fn threshold_is_strict() {
        // A difference of 30 on every channel gives an MSE of exactly 900.
        assert_eq!(run(900.0, vec![shade(0), shade(30)]), [true, false]);
        assert_eq!(run(899.9, vec![shade(0), shade(30)]), [true, true]);
    }

    #[test]
    fn gradual_change_accumulates_against_the_last_kept_frame() {
        // Each step is 20 per channel (MSE 400, under the threshold), but two steps from
        // the last kept frame make 40 (MSE 1600), so every second frame is kept.
        let ramp = (0..6).map(|i| shade(20 * i)).collect();
        assert_eq!(run(499.0, ramp), [true, false, true, false, true, false]);
    }

    #[test]
    fn a_skipped_frame_does_not_become_the_reference() {
        // The third frame is measured against the kept first frame (MSE 0),
        // not against the skipped second one (which would give MSE 400).
        let mut selector = Selector::new(Metric::Mse, 499.0);
        selector.consider(&shade(0));
        assert_eq!(
            selector.consider(&shade(20)),
            Decision::Skip { score: 400.0 }
        );
        assert_eq!(selector.consider(&shade(0)), Decision::Skip { score: 0.0 });
    }

    #[test]
    fn the_first_frame_is_always_kept() {
        for metric in [Metric::Mse, Metric::Combined] {
            let mut selector = Selector::new(metric, f64::INFINITY);
            assert_eq!(selector.consider(&shade(0)), Decision::Keep { score: None });
        }
    }

    #[test]
    fn a_change_in_dimensions_is_kept_without_a_score() {
        for metric in [Metric::Mse, Metric::Combined] {
            let mut selector = Selector::new(metric, 499.0);
            selector.consider(&shade(0));
            let decision = selector.consider(&RgbImage::new(3, 3));
            assert_eq!(decision, Decision::Keep { score: None });
        }
    }

    /// A white 960x540 slide with a blue box, like a diagram before a build step.
    fn slide() -> RgbImage {
        let mut img = RgbImage::from_pixel(960, 540, Rgb([255, 255, 255]));
        fill(&mut img, (60, 160), (300, 380), [170, 200, 240]);
        img
    }

    fn fill(img: &mut RgbImage, (x0, y0): (u32, u32), (x1, y1): (u32, u32), rgb: [u8; 3]) {
        for y in y0..y1 {
            for x in x0..x1 {
                img.put_pixel(x, y, image::Rgb(rgb));
            }
        }
    }

    fn combined(after: &RgbImage) -> Decision {
        let mut selector = Selector::new(Metric::Combined, 1.0);
        selector.consider(&slide());
        selector.consider(after)
    }

    #[test]
    fn combined_skips_an_unchanged_slide() {
        assert_eq!(combined(&slide()), Decision::Skip { score: 0.0 });
    }

    #[test]
    fn combined_keeps_a_pale_box_that_mse_would_miss() {
        // A pale fill over ~17% of the slide: an MSE of only ~390, under 499.
        let mut after = slide();
        fill(&mut after, (420, 100), (900, 400), [215, 235, 215]);
        assert!(mse(&slide(), &after) < 499.0);
        assert!(combined(&after).is_keep());
    }

    #[test]
    fn combined_keeps_a_thin_drawing_that_changes_few_pixels() {
        // A 2px-wide grid of lines over the empty half: few pixels, lots of structure.
        let mut after = slide();
        for i in 0..12 {
            fill(
                &mut after,
                (420 + i * 40, 60),
                (422 + i * 40, 480),
                [40, 90, 200],
            );
            fill(
                &mut after,
                (420, 60 + i * 35),
                (900, 62 + i * 35),
                [40, 90, 200],
            );
        }
        assert!(changed_area(&slide(), &after) < AREA_LIMIT);
        assert!(combined(&after).is_keep());
    }

    #[test]
    fn combined_skips_a_small_moving_dot() {
        let mut after = slide();
        fill(&mut after, (500, 260), (516, 276), [240, 70, 50]);
        assert!(!combined(&after).is_keep());
    }
}
