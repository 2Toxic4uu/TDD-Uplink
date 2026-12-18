//! Datarunner Scans: reading commodity rows from Terminal screenshots.

pub mod ocr;
pub mod panel;
pub mod parse;
pub mod pipeline;
pub mod rows;
pub mod watch;

pub use pipeline::{Observation, Scan, read_screenshot, resolve};

// Re-exported so the OCR crate and the app use the same image types.
pub use image;
