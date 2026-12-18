//! PP-OCRv6 Tiny behind uplink-core's [`Ocr`] interface. Kept out of uplink-core
//! because ONNX Runtime is slow to build and core's tests should stay fast.

use std::path::Path;

use oar_ocr::core::config::OrtSessionConfig;
use oar_ocr::domain::tasks::TextDetectionConfig;
use oar_ocr::prelude::*;
use uplink_core::scan::image::RgbImage;
use uplink_core::scan::ocr::{Ocr, OcrError, TextBox};

pub const DETECTION_MODEL: &str = "pp-ocrv6_tiny_det.onnx";
pub const RECOGNITION_MODEL: &str = "pp-ocrv6_tiny_rec.onnx";
pub const DICTIONARY: &str = "ppocrv6_tiny_dict.txt";

pub struct PpOcr(OAROCR);

impl PpOcr {
    /// Loads the bundled models from `dir` (the app's `ocr` resource folder).
    /// `threads` caps ONNX Runtime's threads per model; `None` uses every core.
    pub fn load(dir: &Path, threads: Option<usize>) -> Result<Self, OcrError> {
        let mut session = OrtSessionConfig::new();
        session.intra_threads = threads;
        session.inter_threads = threads.map(|_| 1);
        let ocr = OAROCRBuilder::new(
            dir.join(DETECTION_MODEL),
            dir.join(RECOGNITION_MODEL),
            dir.join(DICTIONARY),
        )
        // PaddleOCR's published PP-OCRv6 Tiny detection settings (oar-ocr's preset is crate-private).
        .text_detection_config(TextDetectionConfig {
            score_threshold: 0.2,
            box_threshold: 0.4,
            unclip_ratio: 1.4,
            max_candidates: 3000,
            ..TextDetectionConfig::default()
        })
        .ort_session(session)
        .build()
        .map_err(|e| OcrError(e.to_string()))?;
        Ok(Self(ocr))
    }
}

impl Ocr for PpOcr {
    fn read(&self, image: &RgbImage) -> Result<Vec<TextBox>, OcrError> {
        let result = self
            .0
            .predict(vec![image.clone()])
            .map_err(|e| OcrError(e.to_string()))?;
        let Some(page) = result.into_iter().next() else {
            return Ok(Vec::new());
        };
        Ok(page
            .text_regions
            .iter()
            .filter_map(|r| {
                let (text, confidence) = r.text_with_confidence()?;
                let p = &r.bounding_box.points;
                let xs = p.iter().map(|q| q.x);
                let ys = p.iter().map(|q| q.y);
                Some(TextBox {
                    text: text.to_string(),
                    confidence,
                    x0: xs.clone().fold(f32::MAX, f32::min),
                    x1: xs.fold(f32::MIN, f32::max),
                    y0: ys.clone().fold(f32::MAX, f32::min),
                    y1: ys.fold(f32::MIN, f32::max),
                })
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    #[test]
    fn reads_a_real_panel_with_the_bundled_models() {
        let ocr = PpOcr::load(&root().join("src-tauri/resources/ocr"), None).unwrap();
        let img = uplink_core::scan::image::open(
            root().join("crates/core/tests/fixtures/scans/red-sell-etam.jpg"),
        )
        .unwrap()
        .to_rgb8();
        let boxes = ocr.read(&img).unwrap();
        let texts: Vec<&str> = boxes.iter().map(|b| b.text.as_str()).collect();
        assert!(texts.contains(&"Local Market Value"), "{texts:?}");
        assert!(texts.contains(&"Hephaestanite"), "{texts:?}");
        let tab = boxes
            .iter()
            .find(|b| b.text == "Local Market Value")
            .unwrap();
        assert!(tab.x0 < tab.x1 && tab.y0 < tab.y1 && tab.confidence > 0.5);
    }
}
