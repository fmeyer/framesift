//! Selects visually unique frames from a video, or from a directory of PNG frames. Each frame is compared with the last frame kept using the Mean Squared Error
//! (MSE); frames whose difference exceeds a threshold are kept. The first frame is always kept.

pub mod classify;
pub mod error;
pub mod fold;
pub mod frames;
pub mod metrics;
pub mod scan;
pub mod select;
pub mod video;

pub use error::{Result, ScreenshotterError};
