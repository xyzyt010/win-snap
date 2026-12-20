//! Tesseract 5 engine: traineddata models are downloaded into the app's data
//! directory; recognition uses the system `tesseract` binary (declared as a
//! dependency of our native packages, bundled in the AppImage).

use super::download::{download_file, file_size};
use crate::settings::{cache_dir, models_dir};
use flate2::read::GzDecoder;
use image::RgbaImage;
use std::io::{copy, Read};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

pub const URL_FAST: &str = "https://pdf.yellod.dpdns.org/vendor/tesseract/best_int/eng.traineddata.gz";
pub const URL_FULL: &str = "https://pdf.yellod.dpdns.org/vendor/tesseract/full/eng.traineddata.gz";
const FAST_GZ_SIZE: u64 = 2_952_873;
const FULL_GZ_SIZE: u64 = 10_923_060;
const FAST_DATA_MIN: u64 = 4_000_000;
const FULL_DATA_MIN: u64 = 16_000_000;

pub fn model_dir(fast: bool) -> PathBuf {
    models_dir().join(if fast { "tess-fast" } else { "tess-full" })
}

pub fn data_path(fast: bool) -> PathBuf {
    model_dir(fast).join("eng.traineddata")
}

pub fn model_present(fast: bool) -> bool {
    let min = if fast { FAST_DATA_MIN } else { FULL_DATA_MIN };
    file_size(&data_path(fast)) >= min
}

pub fn install(fast: bool, progress: &mut dyn FnMut(f32, String)) -> Result<(), String> {
    let dir = model_dir(fast);
    std::fs::create_dir_all(&dir).map_err(|e| format!("mkdir: {e}"))?;
    let target = data_path(fast);
    let tmp = target.with_extension("traineddata.part");
    let _ = std::fs::remove_file(&tmp);
    let (url, gz_size) = if fast {
        (URL_FAST, FAST_GZ_SIZE)
    } else {
        (URL_FULL, FULL_GZ_SIZE)
    };
    let gz_path = cache_dir().join(format!(
        "tess-{}.traineddata.gz",
        if fast { "fast" } else { "full" }
    ));
    let _ = std::fs::create_dir_all(cache_dir());
    let mut last_pct = -1i32;
    download_file(url, &gz_path, Some(gz_size), None, &mut |got, total| {
        let total = total.unwrap_or(gz_size).max(1);
        // Download counts for 85%, decompression for the last 15%.
        let pct = ((got as f64 / total as f64) * 0.85 * 100.0) as i32;
        if pct != last_pct {
            last_pct = pct;
            progress(pct as f32 / 100.0, format!("Downloading Tesseract ({pct}%)"));
        }
    })?;
    progress(0.9, "Installing Tesseract model…".into());
    let gz = std::fs::File::open(&gz_path).map_err(|e| format!("open gz: {e}"))?;
    let mut dec = GzDecoder::new(gz);
    let mut out = std::fs::File::create(&tmp).map_err(|e| format!("create model: {e}"))?;
    copy(&mut dec, &mut out).map_err(|e| format!("decompress: {e}"))?;
    drop(out);
    let _ = std::fs::remove_file(&gz_path);
    let min = if fast { FAST_DATA_MIN } else { FULL_DATA_MIN };
    if file_size(&tmp) < min {
        let _ = std::fs::remove_file(&tmp);
        return Err("downloaded Tesseract model is corrupt".into());
    }
    std::fs::rename(&tmp, &target).map_err(|e| format!("rename: {e}"))?;
    progress(1.0, "Ready".into());
    Ok(())
}

pub fn remove(fast: bool) {
    let _ = std::fs::remove_dir_all(model_dir(fast));
}

/// Locate the tesseract executable in PATH or usual absolute locations.
pub fn binary() -> Option<PathBuf> {
    if let Ok(path) = std::env::var("PATH") {
        for dir in path.split(':') {
            let p = Path::new(dir).join("tesseract");
            if is_executable(&p) {
                return Some(p);
            }
        }
    }
    for p in ["/usr/bin/tesseract", "/usr/local/bin/tesseract", "/bin/tesseract"] {
        let p = PathBuf::from(p);
        if is_executable(&p) {
            return Some(p);
        }
    }
    None
}

fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p)
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

pub fn binary_version() -> Option<String> {
    let bin = binary()?;
    let out = Command::new(bin).arg("--version").output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let first = text.lines().next().unwrap_or("").trim();
    // "tesseract 5.3.4" -> "5.3.4"
    Some(
        first
            .strip_prefix("tesseract ")
            .unwrap_or(first)
            .trim()
            .to_string(),
    )
}

pub fn run(fast: bool, img: &RgbaImage) -> Result<String, String> {
    if !model_present(fast) {
        return Err("Tesseract model is not downloaded".into());
    }
    let Some(bin) = binary() else {
        return Err(
            "Tesseract engine not found. Install the `tesseract-ocr` package \
             (Debian/Ubuntu/Mint) or `tesseract` (Arch/Fedora/Gentoo)."
                .into(),
        );
    };
    static SEQ: AtomicU64 = AtomicU64::new(0);
    std::fs::create_dir_all(cache_dir()).map_err(|e| format!("mkdir cache: {e}"))?;
    let png = cache_dir().join(format!(
        "ocr-{}-{}.png",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    {
        let rgb = image::DynamicImage::ImageRgba8(img.clone()).to_rgb8();
        rgb.save_with_format(&png, image::ImageFormat::Png)
            .map_err(|e| format!("write temp png: {e}"))?;
    }
    let out = Command::new(&bin)
        .arg(&png)
        .arg("stdout")
        .args(["-l", "eng", "--tessdata-dir"])
        .arg(model_dir(fast))
        .args(["--oem", "1", "--psm", "3"])
        .output();
    let _ = std::fs::remove_file(&png);
    let out = out.map_err(|e| format!("failed to run tesseract: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let tail: String = err.lines().rev().take(3).collect::<Vec<_>>().join(" ");
        return Err(format!("tesseract failed: {tail}"));
    }
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    // Trim trailing whitespace / form feeds Tesseract appends.
    while text.ends_with(['\n', '\r', '\x0c', ' ', '\t']) {
        text.pop();
    }
    Ok(text)
}

#[allow(dead_code)]
fn _assert_read(_: &dyn Read) {}
