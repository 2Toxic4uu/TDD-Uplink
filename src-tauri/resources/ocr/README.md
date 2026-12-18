# OCR models

PaddlePaddle's PP-OCRv6 Tiny text detection and recognition models in ONNX form, with their character dictionary. TDD Uplink bundles them so it never downloads models at runtime (it only talks to UEX and GitHub).

| File | SHA-256 |
| --- | --- |
| `pp-ocrv6_tiny_det.onnx` | `193bab7a04fca699a6c82e6abb5b81bdb28177f0abd4062552b04908dafb19f8` |
| `pp-ocrv6_tiny_rec.onnx` | `9ef676d6ed3c88256a2d92c640c44f25b0c40947e111b14b8be8f594091563e6` |
| `ppocrv6_tiny_dict.txt` | `c5cbe34ef40c29c4df07ed012bf96569cb69a2d2a01a07027e9f13cb832bd9cd` |

- Models: [PaddleOCR](https://github.com/PaddlePaddle/PaddleOCR) by PaddlePaddle, Apache License 2.0.
- ONNX conversion: the `oar-ocr` project's model registry ([greatv/oar-ocr on ModelScope](https://www.modelscope.cn/models/greatv/oar-ocr)), fetched on 2026-12-11.

Tiny was chosen over Small and Medium on 2026-12-11: on the 9 panels in `crates/core/tests/fixtures/scans/` it read as many prices once the parser's fixes apply (34 of 36 vs 35), 2.6× faster than Small (0.26 s per panel) and at a fifth of the size. See PLAN.md, Open questions.
