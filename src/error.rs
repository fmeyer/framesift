//! Error type shared by every module of the crate.

use std::error::Error;
use std::fmt;

/// Every failure the tool can report.
#[derive(Debug)]
pub enum FramesiftError {
    IoError(std::io::Error),
    ImageError(image::ImageError),
    WalkdirError(walkdir::Error),
    InvalidInput(String),
    Ffmpeg(String),
}

impl fmt::Display for FramesiftError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FramesiftError::IoError(e) => write!(f, "IO error: {e}"),
            FramesiftError::ImageError(e) => write!(f, "Image error: {e}"),
            FramesiftError::WalkdirError(e) => write!(f, "Directory traversal error: {e}"),
            FramesiftError::InvalidInput(msg) => write!(f, "Invalid input: {msg}"),
            FramesiftError::Ffmpeg(msg) => write!(f, "FFmpeg error: {msg}"),
        }
    }
}

impl Error for FramesiftError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            FramesiftError::IoError(e) => Some(e),
            FramesiftError::ImageError(e) => Some(e),
            FramesiftError::WalkdirError(e) => Some(e),
            FramesiftError::InvalidInput(_) | FramesiftError::Ffmpeg(_) => None,
        }
    }
}

impl From<std::io::Error> for FramesiftError {
    fn from(error: std::io::Error) -> Self {
        FramesiftError::IoError(error)
    }
}

impl From<image::ImageError> for FramesiftError {
    fn from(error: image::ImageError) -> Self {
        FramesiftError::ImageError(error)
    }
}

impl From<walkdir::Error> for FramesiftError {
    fn from(error: walkdir::Error) -> Self {
        FramesiftError::WalkdirError(error)
    }
}

pub type Result<T> = std::result::Result<T, FramesiftError>;
