//! Error type shared by every module of the crate.

use std::error::Error;
use std::fmt;

/// Every failure the tool can report.
#[derive(Debug)]
pub enum ScreenshotterError {
    IoError(std::io::Error),
    ImageError(image::ImageError),
    WalkdirError(walkdir::Error),
    InvalidInput(String),
    Ffmpeg(String),
}

impl fmt::Display for ScreenshotterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ScreenshotterError::IoError(e) => write!(f, "IO error: {e}"),
            ScreenshotterError::ImageError(e) => write!(f, "Image error: {e}"),
            ScreenshotterError::WalkdirError(e) => write!(f, "Directory traversal error: {e}"),
            ScreenshotterError::InvalidInput(msg) => write!(f, "Invalid input: {msg}"),
            ScreenshotterError::Ffmpeg(msg) => write!(f, "FFmpeg error: {msg}"),
        }
    }
}

impl Error for ScreenshotterError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            ScreenshotterError::IoError(e) => Some(e),
            ScreenshotterError::ImageError(e) => Some(e),
            ScreenshotterError::WalkdirError(e) => Some(e),
            ScreenshotterError::InvalidInput(_) | ScreenshotterError::Ffmpeg(_) => None,
        }
    }
}

impl From<std::io::Error> for ScreenshotterError {
    fn from(error: std::io::Error) -> Self {
        ScreenshotterError::IoError(error)
    }
}

impl From<image::ImageError> for ScreenshotterError {
    fn from(error: image::ImageError) -> Self {
        ScreenshotterError::ImageError(error)
    }
}

impl From<walkdir::Error> for ScreenshotterError {
    fn from(error: walkdir::Error) -> Self {
        ScreenshotterError::WalkdirError(error)
    }
}

pub type Result<T> = std::result::Result<T, ScreenshotterError>;
