//! Local OCR / VLM engine registry and dispatch.
//!
//! Four fully on-device engines, matching the OmniSuite OCR Studio lineup:
//!   1. Tesseract 5 · LSTM fast (eng)      — 2.9 MB traineddata
//!   2. Tesseract 5 · Full eng             — 11 MB traineddata
//!   3. Mirage · Cactus 51.3M VLM          — 22 MB weights + Cactus runtime
//!   4. VisionPsy2 490M · llama.cpp VLM    — 358 MB GGUF + llama.cpp runtime

pub mod download;
pub mod mirage;
pub mod tesseract;
pub mod visionpsy2;

use image::RgbaImage;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    TessFast,
    TessFull,
    Mirage,
    VisionPsy2,
}

pub struct EngineDef {
    pub id: &'static str,
    pub label: &'static str,
    pub short: &'static str,
    pub size_label: &'static str,
    pub desc: &'static str,
    pub kind: Kind,
    /// Approximate first-use download size in MB (for progress weight).
    #[allow(dead_code)]
    pub download_mb: f32,
}

pub const ENGINES: [EngineDef; 4] = [
    EngineDef {
        id: "tess-fast",
        label: "Tesseract 5 · LSTM fast (eng)",
        short: "Tess Fast",
        size_label: "~2.9 MB",
        desc: "Integer-quantized LSTM. Fastest pass for clean screenshots.",
        kind: Kind::TessFast,
        download_mb: 2.9,
    },
    EngineDef {
        id: "tess-accurate",
        label: "Tesseract 5 · Full eng (legacy + LSTM)",
        short: "Tess Full",
        size_label: "~11 MB",
        desc: "Complete English model. Most robust on noisy or small text.",
        kind: Kind::TessFull,
        download_mb: 11.0,
    },
    EngineDef {
        id: "mirage",
        label: "Mirage · 22 MB on-device VLM",
        short: "Mirage",
        size_label: "~22 MB",
        desc: "51.3M-parameter VLM on the Cactus engine. Reads text, scenes and objects in one pass.",
        kind: Kind::Mirage,
        download_mb: 22.5,
    },
    EngineDef {
        id: "visionpsy2-490m",
        label: "VisionPsy2 490M · local VLM",
        short: "VisionPsy2",
        size_label: "~358 MB",
        desc: "Qwen3.5-derived 490M VLM via llama.cpp. Best on dense pages and tables.",
        kind: Kind::VisionPsy2,
        download_mb: 380.0,
    },
];

pub fn index_of(id: &str) -> usize {
    ENGINES.iter().position(|e| e.id == id).unwrap_or(0)
}

pub fn model_present(idx: usize) -> bool {
    match ENGINES.get(idx).map(|e| e.kind) {
        Some(Kind::TessFast) => tesseract::model_present(true),
        Some(Kind::TessFull) => tesseract::model_present(false),
        Some(Kind::Mirage) => mirage::model_present(),
        Some(Kind::VisionPsy2) => visionpsy2::model_present(),
        None => false,
    }
}

/// Human status line for the engine card in Settings.
pub fn detail_text(idx: usize) -> String {
    let Some(e) = ENGINES.get(idx) else {
        return String::new();
    };
    match e.kind {
        Kind::TessFast | Kind::TessFull => {
            if !model_present(idx) {
                "Not downloaded".into()
            } else if let Some(ver) = tesseract::binary_version() {
                format!("Model ready · tesseract {ver}")
            } else {
                "Model ready · tesseract binary missing (install tesseract-ocr)".into()
            }
        }
        Kind::Mirage => {
            if model_present(idx) {
                "Downloaded · Cactus engine + 22 MB weights".into()
            } else {
                "Not downloaded · Cactus runtime + weights".into()
            }
        }
        Kind::VisionPsy2 => {
            if model_present(idx) {
                "Downloaded · llama.cpp runtime + GGUF ready".into()
            } else {
                "Not downloaded · llama.cpp + 358 MB weights".into()
            }
        }
    }
}

pub fn install(idx: usize, progress: &mut dyn FnMut(f32, String)) -> Result<(), String> {
    let e = ENGINES.get(idx).ok_or_else(|| "unknown engine".to_string())?;
    match e.kind {
        Kind::TessFast => tesseract::install(true, progress),
        Kind::TessFull => tesseract::install(false, progress),
        Kind::Mirage => mirage::install(progress),
        Kind::VisionPsy2 => visionpsy2::install(progress),
    }
}

pub fn remove(idx: usize) {
    match ENGINES.get(idx).map(|e| e.kind) {
        Some(Kind::TessFast) => tesseract::remove(true),
        Some(Kind::TessFull) => tesseract::remove(false),
        Some(Kind::Mirage) => mirage::remove(),
        Some(Kind::VisionPsy2) => visionpsy2::remove(),
        None => {}
    }
}

/// Run engine `idx` on an RGBA screenshot. Blocking; meant for a worker thread.
pub fn run(
    idx: usize,
    img: &RgbaImage,
    progress: &mut dyn FnMut(String),
) -> Result<String, String> {
    let e = ENGINES.get(idx).ok_or_else(|| "unknown engine".to_string())?;
    if !model_present(idx) {
        return Err(format!("{} is not downloaded yet", e.short));
    }
    match e.kind {
        Kind::TessFast => {
            progress("Reading with Tesseract 5 · LSTM fast…".into());
            tesseract::run(true, img)
        }
        Kind::TessFull => {
            progress("Reading with Tesseract 5 · Full eng…".into());
            tesseract::run(false, img)
        }
        Kind::Mirage => {
            progress("Reading with Mirage…".into());
            mirage::run(img)
        }
        Kind::VisionPsy2 => visionpsy2::run(img, progress),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_matches_vm_models() {
        let ids: Vec<&str> = ENGINES.iter().map(|e| e.id).collect();
        assert_eq!(ids, ["tess-fast", "tess-accurate", "mirage", "visionpsy2-490m"]);
        assert_eq!(index_of("mirage"), 2);
        assert_eq!(index_of("nope"), 0);
    }
}
