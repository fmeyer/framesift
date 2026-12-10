//! The decision of which frames are unique.

use image::RgbImage;

use crate::metrics::mse;

/// The outcome for one frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Decision {
    /// The frame is unique. `mse` is `None` when there was nothing to measure against:
    /// the first frame, or a frame whose dimensions differ from the reference.
    Keep { mse: Option<f64> },
    /// The frame is not unique.
    Skip { mse: f64 },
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
    threshold: f64,
    reference: Option<RgbImage>,
}

impl Selector {
    pub fn new(threshold: f64) -> Self {
        Self {
            threshold,
            reference: None,
        }
    }

    /// Classifies `image`, the next frame of the sequence. The first frame is always kept;
    /// any later frame is kept when its MSE against the last kept frame is strictly greater
    /// than the threshold, or when its dimensions differ from that frame's. A kept frame
    /// becomes the new reference (a copy is kept; kept frames are rare).
    pub fn consider(&mut self, image: &RgbImage) -> Decision {
        let decision = match &self.reference {
            None => Decision::Keep { mse: None },
            Some(reference) if reference.dimensions() != image.dimensions() => {
                Decision::Keep { mse: None }
            }
            Some(reference) => {
                let error = mse(reference, image);
                if error > self.threshold {
                    Decision::Keep { mse: Some(error) }
                } else {
                    Decision::Skip { mse: error }
                }
            }
        };
        if decision.is_keep() {
            self.reference = Some(image.clone());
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
        let mut selector = Selector::new(threshold);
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
        let mut selector = Selector::new(499.0);
        selector.consider(&shade(0));
        assert_eq!(selector.consider(&shade(20)), Decision::Skip { mse: 400.0 });
        assert_eq!(selector.consider(&shade(0)), Decision::Skip { mse: 0.0 });
    }

    #[test]
    fn the_first_frame_is_always_kept() {
        let mut selector = Selector::new(f64::INFINITY);
        assert_eq!(selector.consider(&shade(0)), Decision::Keep { mse: None });
    }

    #[test]
    fn a_change_in_dimensions_is_kept_without_an_mse() {
        let mut selector = Selector::new(499.0);
        selector.consider(&shade(0));
        let decision = selector.consider(&RgbImage::new(3, 3));
        assert_eq!(decision, Decision::Keep { mse: None });
    }
}
