//! Selects visually unique frames from a sequence of images, typically frames extracted from
//! a video. Each frame is compared with its predecessor using the Mean Squared Error (MSE);
//! frames whose difference exceeds a threshold are considered unique.

pub mod error;
pub mod frames;
pub mod metrics;
pub mod scan;
pub mod select;

pub use error::{Result, ScreenshotterError};
