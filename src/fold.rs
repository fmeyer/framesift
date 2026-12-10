//! Folding the kept frames of one animated slide into a single GIF.
//!
//! A slide that builds up step by step (boxes appearing, packets moving along a line) yields
//! a run of kept frames that share most of their drawn content. Consecutive kept frames are
//! grouped while that content persists; a group of two or more frames is written as one
//! looping GIF, and a frame on its own is saved as usual.

use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use image::codecs::gif::{GifEncoder, Repeat};
use image::imageops::{self, FilterType};
use image::{Delay, DynamicImage, RgbImage, RgbaImage};

use crate::classify::{content_persistence, Thumbnail};
use crate::error::Result;
use crate::frames::Frame;

/// A kept frame continues the current group when at least this share of the previous kept
/// frame's drawn content is unchanged in it. Calibrated on an hour-long video: animation
/// steps scored 0.3 to 1.0, cuts between different slides mostly below 0.3.
const MIN_PERSISTENCE: f64 = 0.3;
/// For video, a kept frame more than this many seconds after the previous one starts a new
/// group, so a slide shown again after a cutaway is not merged with its first showing.
const MAX_GAP_SECONDS: f64 = 10.0;
/// GIFs are scaled down to this width; full-resolution GIFs are unwieldy.
const GIF_MAX_WIDTH: u32 = 1280;
/// How long each step is shown, and how long the last step is held before looping.
const STEP_DELAY_MS: u32 = 1000;
const LAST_STEP_DELAY_MS: u32 = 3000;
/// GIF palette quantisation speed, 1 (best, very slow) to 30; 10 is the gif crate's default.
const GIF_SPEED: i32 = 10;

/// What was written once all frames have been folded.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct FoldStats {
    pub pngs: usize,
    pub gifs: usize,
    pub frames_in_gifs: usize,
}

/// Receives kept frames in order and writes them as GIFs or single images.
pub struct Folder {
    output: PathBuf,
    open: Option<Group>,
    stats: FoldStats,
}

/// The group the most recent kept frame belongs to.
struct Group {
    /// Thumbnail and time of the most recent frame, which the next frame is compared with.
    thumbnail: Thumbnail,
    time: Option<f64>,
    state: State,
}

enum State {
    /// One frame so far, kept at full size in case it stays a single image.
    Single(Frame),
    /// A GIF being written. The newest step is held back so that, when the group ends, it
    /// can be written with the longer final delay.
    Animation {
        encoder: GifEncoder<BufWriter<File>>,
        held: RgbaImage,
        frames: usize,
    },
}

impl Folder {
    pub fn new(output: &Path) -> Self {
        Self {
            output: output.to_path_buf(),
            open: None,
            stats: FoldStats::default(),
        }
    }

    /// Adds the next kept frame, extending the open group or closing it and starting anew.
    pub fn keep(&mut self, frame: Frame) -> Result<()> {
        let thumbnail = Thumbnail::of(&frame.image);
        let time = frame.time;
        let group = match self.open.take() {
            Some(group) if group.continues_with(&thumbnail, time) => group,
            other => {
                if let Some(group) = other {
                    self.close(group)?;
                }
                self.open = Some(Group {
                    thumbnail,
                    time,
                    state: State::Single(frame),
                });
                return Ok(());
            }
        };

        let state = match group.state {
            State::Single(first) => {
                let path = self.output.join(first.name.with_extension("gif"));
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                let mut encoder =
                    GifEncoder::new_with_speed(BufWriter::new(File::create(&path)?), GIF_SPEED);
                encoder.set_repeat(Repeat::Infinite)?;
                encoder.encode_frame(gif_frame(shrink(&first.image), STEP_DELAY_MS))?;
                State::Animation {
                    encoder,
                    held: shrink(&frame.image),
                    frames: 2,
                }
            }
            State::Animation {
                mut encoder,
                held,
                frames,
            } => {
                encoder.encode_frame(gif_frame(held, STEP_DELAY_MS))?;
                State::Animation {
                    encoder,
                    held: shrink(&frame.image),
                    frames: frames + 1,
                }
            }
        };
        self.open = Some(Group {
            thumbnail,
            time,
            state,
        });
        Ok(())
    }

    /// Closes the last group and reports what was written.
    pub fn finish(mut self) -> Result<FoldStats> {
        if let Some(group) = self.open.take() {
            self.close(group)?;
        }
        Ok(self.stats)
    }

    fn close(&mut self, group: Group) -> Result<()> {
        match group.state {
            State::Single(frame) => {
                frame.save(&self.output)?;
                self.stats.pngs += 1;
            }
            State::Animation {
                mut encoder,
                held,
                frames,
            } => {
                encoder.encode_frame(gif_frame(held, LAST_STEP_DELAY_MS))?;
                // Dropping the encoder writes the GIF trailer.
                drop(encoder);
                self.stats.gifs += 1;
                self.stats.frames_in_gifs += frames;
            }
        }
        Ok(())
    }
}

impl Group {
    fn continues_with(&self, next: &Thumbnail, time: Option<f64>) -> bool {
        let close_in_time = match (self.time, time) {
            (Some(previous), Some(now)) => now - previous <= MAX_GAP_SECONDS,
            _ => true,
        };
        close_in_time && content_persistence(&self.thumbnail, next) >= MIN_PERSISTENCE
    }
}

/// Scales `image` down to at most [`GIF_MAX_WIDTH`] wide and adds an alpha channel.
fn shrink(image: &RgbImage) -> RgbaImage {
    let rgba = DynamicImage::ImageRgb8(image.clone()).into_rgba8();
    if image.width() <= GIF_MAX_WIDTH {
        return rgba;
    }
    let height = (u64::from(image.height()) * u64::from(GIF_MAX_WIDTH) / u64::from(image.width()))
        .max(1) as u32;
    imageops::resize(&rgba, GIF_MAX_WIDTH, height, FilterType::Triangle)
}

fn gif_frame(image: RgbaImage, delay_ms: u32) -> image::Frame {
    image::Frame::from_parts(image, 0, 0, Delay::from_numer_denom_ms(delay_ms, 1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::codecs::gif::GifDecoder;
    use image::{AnimationDecoder, Rgb};
    use std::io::BufReader;

    /// A white slide with a box, plus `dots` red dots along a line: one animation step.
    fn step(dots: u32) -> RgbImage {
        let mut img = RgbImage::from_pixel(640, 360, Rgb([255, 255, 255]));
        for y in 100..260 {
            for x in 40..200 {
                img.put_pixel(x, y, Rgb([170, 200, 240]));
            }
        }
        for d in 0..dots {
            for y in 170..190 {
                for x in (230 + d * 40)..(250 + d * 40) {
                    img.put_pixel(x, y, Rgb([240, 70, 50]));
                }
            }
        }
        img
    }

    /// A different slide: a green box on the other side.
    fn other_slide() -> RgbImage {
        let mut img = RgbImage::from_pixel(640, 360, Rgb([255, 255, 255]));
        for y in 50..300 {
            for x in 380..600 {
                img.put_pixel(x, y, Rgb([200, 230, 200]));
            }
        }
        img
    }

    fn frame(name: &str, time: Option<f64>, image: RgbImage) -> Frame {
        Frame {
            name: PathBuf::from(name),
            origin: None,
            time,
            image,
        }
    }

    fn gif_frame_count(path: &Path) -> usize {
        let decoder = GifDecoder::new(BufReader::new(File::open(path).unwrap())).unwrap();
        decoder.into_frames().count()
    }

    #[test]
    fn an_animation_becomes_one_gif_and_a_lone_slide_stays_a_png() {
        let dir = tempfile::tempdir().unwrap();
        let mut folder = Folder::new(dir.path());
        for (i, dots) in [1, 2, 3].into_iter().enumerate() {
            folder
                .keep(frame(&format!("a_{i}.png"), Some(i as f64), step(dots)))
                .unwrap();
        }
        folder
            .keep(frame("b.png", Some(3.0), other_slide()))
            .unwrap();
        let stats = folder.finish().unwrap();

        assert_eq!(
            stats,
            FoldStats {
                pngs: 1,
                gifs: 1,
                frames_in_gifs: 3
            }
        );
        assert_eq!(gif_frame_count(&dir.path().join("a_0.gif")), 3);
        assert!(dir.path().join("b.png").exists());
        assert!(!dir.path().join("a_0.png").exists());
    }

    #[test]
    fn a_long_gap_starts_a_new_group() {
        let dir = tempfile::tempdir().unwrap();
        let mut folder = Folder::new(dir.path());
        folder.keep(frame("a.png", Some(0.0), step(1))).unwrap();
        folder.keep(frame("b.png", Some(60.0), step(2))).unwrap();
        let stats = folder.finish().unwrap();
        assert_eq!(stats.pngs, 2);
        assert_eq!(stats.gifs, 0);
    }

    #[test]
    fn large_frames_are_scaled_down_for_the_gif() {
        let big = RgbImage::from_pixel(3840, 2160, Rgb([255, 255, 255]));
        assert_eq!(shrink(&big).dimensions(), (1280, 720));
        assert_eq!(shrink(&step(1)).dimensions(), (640, 360));
    }
}
