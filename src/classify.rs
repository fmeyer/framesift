//! Telling drawn content (diagrams, slides) apart from camera footage.
//!
//! Drawn content sits on a background that is digitally flat: a large share of the frame
//! is exactly one colour, and most neighbouring pixels are identical. Camera footage, even
//! of an object on a plain desk, has lighting gradients and sensor noise, so neither holds.
//! Both measures are taken on a thumbnail, which makes them cheap and independent of the
//! video's resolution. The thresholds were calibrated on an hour-long video mixing camera
//! shots, diagrams and screen captures.

use image::imageops;
use image::RgbImage;

/// Width of the thumbnail the measures are taken on.
const THUMBNAIL_WIDTH: u32 = 320;
/// A channel within this many levels of the background colour counts as background.
const BACKGROUND_TOLERANCE: u8 = 3;
/// Neighbouring pixels within this many levels on every channel count as flat.
const FLAT_TOLERANCE: u8 = 1;
/// Minimum share of the frame that must be exact background.
const MIN_BACKGROUND: f64 = 0.4;
/// Minimum share of horizontally neighbouring pixel pairs that must be flat.
const MIN_FLATNESS: f64 = 0.85;

/// How "drawn" a frame looks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DiagramScore {
    /// Share of pixels within [`BACKGROUND_TOLERANCE`] of the dominant colour.
    pub background: f64,
    /// Share of horizontal neighbour pairs differing by at most [`FLAT_TOLERANCE`].
    pub flatness: f64,
}

impl DiagramScore {
    pub fn is_diagram(self) -> bool {
        self.background >= MIN_BACKGROUND && self.flatness >= MIN_FLATNESS
    }
}

/// Scores `image`; see the module documentation for what is measured.
pub fn score(image: &RgbImage) -> DiagramScore {
    let thumbnail;
    let image = if image.width() > THUMBNAIL_WIDTH {
        let height = (u64::from(image.height()) * u64::from(THUMBNAIL_WIDTH)
            / u64::from(image.width()))
        .max(1) as u32;
        // Area averaging, as the thresholds were calibrated with.
        thumbnail = imageops::thumbnail(image, THUMBNAIL_WIDTH, height);
        &thumbnail
    } else {
        image
    };

    let background = dominant_colour(image);
    let pixels = image.pixels().count().max(1);
    let on_background = image
        .pixels()
        .filter(|p| max_channel_diff(p.0, background) <= BACKGROUND_TOLERANCE)
        .count();

    let (mut pairs, mut flat) = (0usize, 0usize);
    for row in image.rows() {
        let row: Vec<[u8; 3]> = row.map(|p| p.0).collect();
        for pair in row.windows(2) {
            pairs += 1;
            if max_channel_diff(pair[0], pair[1]) <= FLAT_TOLERANCE {
                flat += 1;
            }
        }
    }

    DiagramScore {
        background: on_background as f64 / pixels as f64,
        flatness: if pairs == 0 {
            1.0
        } else {
            flat as f64 / pairs as f64
        },
    }
}

/// The most common colour, found by binning to 16 levels per channel and taking the
/// per-channel median of the fullest bin (so antialiasing does not shift it).
fn dominant_colour(image: &RgbImage) -> [u8; 3] {
    let bin = |p: [u8; 3]| {
        usize::from(p[0] >> 4) << 8 | usize::from(p[1] >> 4) << 4 | usize::from(p[2] >> 4)
    };
    let mut counts = vec![0usize; 4096];
    for p in image.pixels() {
        counts[bin(p.0)] += 1;
    }
    let fullest = (0..counts.len()).max_by_key(|&i| counts[i]).unwrap_or(0);

    let mut histograms = [[0usize; 256]; 3];
    for p in image.pixels().filter(|p| bin(p.0) == fullest) {
        for (channel, &value) in p.0.iter().enumerate() {
            histograms[channel][usize::from(value)] += 1;
        }
    }
    let half = counts[fullest].div_ceil(2);
    histograms.map(|histogram| {
        let mut seen = 0;
        let median = histogram.iter().position(|&n| {
            seen += n;
            seen >= half
        });
        median.unwrap_or(0) as u8
    })
}

fn max_channel_diff(a: [u8; 3], b: [u8; 3]) -> u8 {
    (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    /// A white slide with coloured boxes and connecting lines, like a typical diagram.
    fn diagram(width: u32, height: u32) -> RgbImage {
        let mut img = RgbImage::from_pixel(width, height, Rgb([255, 255, 255]));
        let fill = |img: &mut RgbImage, x0: u32, y0: u32, x1: u32, y1: u32, c: [u8; 3]| {
            for y in y0..y1 {
                for x in x0..x1 {
                    img.put_pixel(x, y, Rgb(c));
                }
            }
        };
        let (w, h) = (width, height);
        fill(&mut img, w / 20, h / 4, w / 4, h / 2, [245, 205, 200]);
        fill(
            &mut img,
            w / 20,
            3 * h / 5,
            w / 4,
            6 * h / 7,
            [180, 220, 250],
        );
        fill(
            &mut img,
            2 * w / 5,
            h / 4,
            3 * w / 5,
            6 * h / 7,
            [224, 224, 224],
        );
        fill(
            &mut img,
            w / 4,
            2 * h / 5,
            2 * w / 5,
            2 * h / 5 + 3,
            [0, 0, 0],
        );
        fill(&mut img, 3 * w / 5, h / 2, 9 * w / 10, h / 2 + 3, [0, 0, 0]);
        img
    }

    /// A grey desk with a lighting gradient and sensor noise, like a camera shot.
    fn camera_desk(width: u32, height: u32) -> RgbImage {
        let mut state = 12345u32;
        RgbImage::from_fn(width, height, |x, y| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let noise = (state >> 16) % 7;
            let v = (100 + x * 40 / width + y * 20 / height + noise) as u8;
            Rgb([v, v, v.saturating_add(3)])
        })
    }

    #[test]
    fn a_diagram_is_recognised() {
        let s = score(&diagram(1920, 1080));
        assert!(s.is_diagram(), "{s:?}");
    }

    #[test]
    fn a_dark_slide_is_recognised() {
        let mut img = RgbImage::from_pixel(640, 360, Rgb([20, 20, 24]));
        for x in 40..400 {
            img.put_pixel(x, 50, Rgb([230, 230, 230]));
        }
        assert!(score(&img).is_diagram());
    }

    #[test]
    fn a_camera_shot_of_a_plain_desk_is_rejected() {
        let s = score(&camera_desk(1920, 1080));
        assert!(!s.is_diagram(), "{s:?}");
    }

    #[test]
    fn small_and_degenerate_images_do_not_panic() {
        for (w, h) in [(1, 1), (2, 1), (1, 5), (4000, 1)] {
            score(&RgbImage::new(w, h));
        }
    }

    #[test]
    fn the_dominant_colour_ignores_antialiased_neighbours() {
        let mut img = RgbImage::from_pixel(10, 10, Rgb([250, 250, 250]));
        img.put_pixel(0, 0, Rgb([241, 241, 241])); // same 16-level bin, different value
        assert_eq!(dominant_colour(&img), [250, 250, 250]);
    }
}
