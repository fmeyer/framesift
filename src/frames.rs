//! Ordered, parallel decoding of frames from a directory of PNG files.

use std::collections::VecDeque;
use std::fmt;
use std::path::{Path, PathBuf};
use std::thread;

use image::RgbImage;

use crate::error::{Result, ScreenshotterError};

/// A decoded frame.
pub struct Frame {
    /// Path to write the frame to, relative to the output directory.
    pub name: PathBuf,
    /// File the frame was decoded from, copied verbatim when the frame is kept.
    /// `None` when the frame only exists in memory and must be encoded.
    pub origin: Option<PathBuf>,
    /// Position in the video, in seconds; `None` for frames read from files.
    pub time: Option<f64>,
    pub image: RgbImage,
}

impl Frame {
    /// Writes the frame under `output_dir` at its name, creating folders as needed.
    /// Frames read from files are copied verbatim; others are encoded as PNG.
    pub fn save(&self, output_dir: &Path) -> Result<()> {
        let destination = output_dir.join(&self.name);
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent)?;
        }
        match &self.origin {
            Some(origin) => {
                std::fs::copy(origin, &destination)?;
            }
            None => self.image.save(&destination)?,
        }
        Ok(())
    }
}

/// A frame that could not be decoded. Processing continues with the next frame.
#[derive(Debug)]
pub struct FrameError {
    pub name: PathBuf,
    pub error: ScreenshotterError,
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.name.display(), self.error)
    }
}

impl std::error::Error for FrameError {}

/// Iterates over PNG files in the given order, decoding up to `workers` files at a time
/// in parallel. Frames are yielded in input order, and each file is decoded exactly once.
/// At most `workers` decoded frames are held in memory.
pub struct DirectoryFrames {
    root: PathBuf,
    paths: std::vec::IntoIter<PathBuf>,
    workers: usize,
    ready: VecDeque<std::result::Result<Frame, FrameError>>,
}

impl DirectoryFrames {
    /// `paths` must live under `root`; `root` is stripped to build each frame's name.
    /// A `workers` value of zero is treated as one.
    pub fn new(root: &Path, paths: Vec<PathBuf>, workers: usize) -> Self {
        Self {
            root: root.to_path_buf(),
            paths: paths.into_iter(),
            workers: workers.max(1),
            ready: VecDeque::new(),
        }
    }

    fn decode_next_batch(&mut self) {
        let batch: Vec<PathBuf> = self.paths.by_ref().take(self.workers).collect();
        let root = &self.root;
        thread::scope(|scope| {
            let handles: Vec<_> = batch
                .iter()
                .map(|path| scope.spawn(move || decode(root, path)))
                .collect();
            for handle in handles {
                // decode() does not panic on bad input; a panic here is a bug worth surfacing.
                self.ready
                    .push_back(handle.join().expect("decoder thread panicked"));
            }
        });
    }
}

impl Iterator for DirectoryFrames {
    type Item = std::result::Result<Frame, FrameError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.ready.is_empty() {
            self.decode_next_batch();
        }
        self.ready.pop_front()
    }
}

fn decode(root: &Path, path: &Path) -> std::result::Result<Frame, FrameError> {
    let name = path.strip_prefix(root).unwrap_or(path).to_path_buf();
    match load_rgb(path) {
        Ok(image) => Ok(Frame {
            name,
            origin: Some(path.to_path_buf()),
            time: None,
            image,
        }),
        Err(error) => Err(FrameError { name, error }),
    }
}

fn load_rgb(path: &Path) -> Result<RgbImage> {
    let image = image::open(path)?.into_rgb8();
    if image.width() == 0 || image.height() == 0 {
        return Err(ScreenshotterError::InvalidInput(format!(
            "Invalid image dimensions: {}x{}",
            image.width(),
            image.height()
        )));
    }
    Ok(image)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;
    use std::fs;

    fn write_frames(dir: &Path, count: u8) -> Vec<PathBuf> {
        (0..count)
            .map(|i| {
                let path = dir.join(format!("f_{i:04}.png"));
                RgbImage::from_pixel(2, 2, Rgb([i, i, i]))
                    .save(&path)
                    .unwrap();
                path
            })
            .collect()
    }

    #[test]
    fn yields_every_frame_in_order_across_batches() {
        let dir = tempfile::tempdir().unwrap();
        let paths = write_frames(dir.path(), 7);

        let shades: Vec<u8> = DirectoryFrames::new(dir.path(), paths, 3)
            .map(|frame| frame.unwrap().image.get_pixel(0, 0)[0])
            .collect();
        assert_eq!(shades, [0, 1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn a_corrupt_frame_is_reported_in_place_and_iteration_continues() {
        let dir = tempfile::tempdir().unwrap();
        let paths = write_frames(dir.path(), 4);
        fs::write(&paths[1], b"not a png").unwrap();

        let results: Vec<_> = DirectoryFrames::new(dir.path(), paths, 2).collect();
        assert_eq!(results.len(), 4);
        assert!(results[0].is_ok());
        let err = results[1].as_ref().err().unwrap();
        assert_eq!(err.name, PathBuf::from("f_0001.png"));
        assert!(results[2].is_ok() && results[3].is_ok());
    }

    #[test]
    fn names_are_relative_to_the_root() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("sub")).unwrap();
        let path = dir.path().join("sub/a.png");
        RgbImage::new(1, 1).save(&path).unwrap();

        let frame = DirectoryFrames::new(dir.path(), vec![path.clone()], 1)
            .next()
            .unwrap()
            .unwrap();
        assert_eq!(frame.name, PathBuf::from("sub/a.png"));
        assert_eq!(frame.origin, Some(path));
    }
}
