//! The OCR engine interface. The real engine (PP-OCRv6) lives in the
//! `uplink-ocr` crate; tests and the panel finder only need this trait.

use image::RgbImage;

/// One piece of text the engine found, with its box in image pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct TextBox {
    pub text: String,
    pub confidence: f32,
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

#[derive(Debug, thiserror::Error)]
#[error("OCR failed: {0}")]
pub struct OcrError(pub String);

pub trait Ocr: Send + Sync {
    fn read(&self, image: &RgbImage) -> Result<Vec<TextBox>, OcrError>;
}
