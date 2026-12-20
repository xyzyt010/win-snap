//! Mirage 51.3M VLM on the Cactus native engine.
//!
//! The engine shared library (`libcactus.so`, from the tiny manylinux wheel)
//! and `mirage.cact` weights are downloaded into the app data directory on
//! first use, then driven through the 13-function C API with `libloading`.

use super::download::{download_file, file_size};
use crate::settings::{cache_dir, models_dir, runtime_dir};
use image::RgbaImage;
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int};
use std::path::PathBuf;
use std::sync::Mutex;

pub const WEIGHTS_URL: &str = "https://huggingface.co/Cactus-Compute/mirage/resolve/main/mirage.cact";
pub const WEIGHTS_SIZE: u64 = 21_611_043;
const WEIGHTS_SHA256: &str = "4249a0f7515272ff76b9414bec17d7e7daf84b15b66c7fb4f17fce1e66f9f237";

const WHEEL_X64: &str = "https://huggingface.co/Cactus-Compute/cactus/resolve/main/releases/4.0.0/python/cactus_runtime-4.0.0-py3-none-manylinux2014_x86_64.whl";
const WHEEL_X64_SIZE: u64 = 854_907;
const WHEEL_X64_SHA256: &str = "6b6f1c75acf8eb35c465bfd1f845351448c33804933c806d3406e2be35a40e01";
const WHEEL_ARM64: &str = "https://huggingface.co/Cactus-Compute/cactus/resolve/main/releases/4.0.0/python/cactus_runtime-4.0.0-py3-none-manylinux2014_aarch64.whl";
const WHEEL_ARM64_SIZE: u64 = 821_557;
const WHEEL_ARM64_SHA256: &str = "4125d3630028409a11ba460af9561e2dc2010d777e0ff7413528f6c5dd43a67e";

pub fn weights_path() -> PathBuf {
    models_dir().join("mirage").join("mirage.cact")
}

pub fn lib_path() -> PathBuf {
    runtime_dir().join("cactus").join("libcactus.so")
}

pub fn model_present() -> bool {
    file_size(&weights_path()) == WEIGHTS_SIZE && file_size(&lib_path()) > 400_000
}

fn wheel_for_arch() -> Result<(&'static str, u64, &'static str), String> {
    match std::env::consts::ARCH {
        "x86_64" => Ok((WHEEL_X64, WHEEL_X64_SIZE, WHEEL_X64_SHA256)),
        "aarch64" => Ok((WHEEL_ARM64, WHEEL_ARM64_SIZE, WHEEL_ARM64_SHA256)),
        other => Err(format!("Mirage runtime is not available for {other}")),
    }
}

pub fn install(progress: &mut dyn FnMut(f32, String)) -> Result<(), String> {
    let (url, size, sha) = wheel_for_arch()?;
    let cache = cache_dir();
    std::fs::create_dir_all(&cache).map_err(|e| format!("mkdir cache: {e}"))?;
    let whl = cache.join("cactus_runtime.whl");
    // Wheel is ~0.85 MB of the ~22.5 MB total download.
    let wheel_share = size as f32 / (size + WEIGHTS_SIZE) as f32;
    let mut last_pct = -1i32;
    let emit = |p: f32, msg: &str, last: &mut i32, progress: &mut dyn FnMut(f32, String)| {
        let pct = (p * 100.0) as i32;
        if pct != *last {
            *last = pct;
            progress(p, format!("{msg} ({pct}%)"));
        }
    };
    download_file(url, &whl, Some(size), Some(sha), &mut |got, total| {
        let total = total.unwrap_or(size).max(1);
        let p = (got as f32 / total as f32) * wheel_share;
        emit(p, "Downloading Cactus runtime", &mut last_pct, progress);
    })?;

    progress(0.02, "Installing Cactus runtime…".into());
    extract_so(&whl, &lib_path())?;
    let _ = std::fs::remove_file(&whl);

    let dest = weights_path();
    let base = wheel_share;
    download_file(WEIGHTS_URL, &dest, Some(WEIGHTS_SIZE), Some(WEIGHTS_SHA256), &mut |got, total| {
        let total = total.unwrap_or(WEIGHTS_SIZE).max(1);
        let p = base + (got as f32 / total as f32) * (1.0 - base);
        emit(p, "Downloading Mirage weights", &mut last_pct, progress);
    })?;
    progress(1.0, "Ready".into());
    Ok(())
}

fn extract_so(whl: &std::path::Path, out: &std::path::Path) -> Result<(), String> {
    let f = std::fs::File::open(whl).map_err(|e| format!("open wheel: {e}"))?;
    let mut zip = zip::ZipArchive::new(f).map_err(|e| format!("read wheel: {e}"))?;
    let mut found = None;
    for i in 0..zip.len() {
        let name = zip
            .by_index(i)
            .map_err(|e| format!("zip entry: {e}"))?
            .name()
            .to_string();
        if name.ends_with("libcactus.so") {
            found = Some(name);
            break;
        }
    }
    let name = found.ok_or_else(|| "libcactus.so not found in Cactus wheel".to_string())?;
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir runtime: {e}"))?;
    }
    let tmp = out.with_extension("so.part");
    let mut entry = zip.by_name(&name).map_err(|e| format!("zip open: {e}"))?;
    let mut w = std::io::BufWriter::new(std::fs::File::create(&tmp).map_err(|e| format!("create so: {e}"))?);
    std::io::copy(&mut entry, &mut w).map_err(|e| format!("extract so: {e}"))?;
    use std::io::Write as _;
    w.flush().ok();
    drop(w);
    if file_size(&tmp) < 400_000 {
        let _ = std::fs::remove_file(&tmp);
        return Err("extracted libcactus.so is too small".into());
    }
    std::fs::rename(&tmp, out).map_err(|e| format!("rename so: {e}"))?;
    Ok(())
}

pub fn remove() {
    let _ = std::fs::remove_dir_all(models_dir().join("mirage"));
    let _ = std::fs::remove_dir_all(runtime_dir().join("cactus"));
}

// ---------------------------------------------------------------------------
// Cactus engine FFI
// ---------------------------------------------------------------------------

type LoadFn = unsafe extern "C" fn(*const u8, u64) -> c_int;
type DescribeFn = unsafe extern "C" fn(
    *const u8,
    c_int,
    c_int,
    *const c_char,
    *const c_char,
    *const c_char,
    *mut c_char,
    c_int,
) -> c_int;
type LastErrorFn = unsafe extern "C" fn() -> *const c_char;
type ModelsFn = unsafe extern "C" fn() -> c_int;

struct CactusEngine {
    _lib: libloading::Library,
    describe: DescribeFn,
    last_error: LastErrorFn,
    #[allow(dead_code)]
    models: ModelsFn,
}

unsafe impl Send for CactusEngine {}

static ENGINE: Mutex<Option<CactusEngine>> = Mutex::new(None);

fn last_error_str(f: LastErrorFn) -> String {
    unsafe {
        let p = f();
        if p.is_null() {
            "unknown Cactus error".into()
        } else {
            let s = CStr::from_ptr(p).to_string_lossy().trim().to_string();
            if s.is_empty() {
                "unknown Cactus error".into()
            } else {
                s
            }
        }
    }
}

fn with_engine<T>(f: impl FnOnce(&mut CactusEngine) -> Result<T, String>) -> Result<T, String> {
    let mut guard = ENGINE.lock().map_err(|_| "Mirage engine lock poisoned".to_string())?;
    if guard.is_none() {
        if !model_present() {
            return Err("Mirage model is not downloaded".into());
        }
        let lib = unsafe { libloading::Library::new(lib_path()) }
            .map_err(|e| format!("load libcactus.so: {e}"))?;
        unsafe {
            let load: LoadFn = *lib
                .get::<LoadFn>(b"cactus_load\0")
                .map_err(|e| format!("cactus_load symbol: {e}"))?;
            let describe: DescribeFn = *lib
                .get::<DescribeFn>(b"cactus_describe\0")
                .map_err(|e| format!("cactus_describe symbol: {e}"))?;
            let last_error: LastErrorFn = *lib
                .get::<LastErrorFn>(b"cactus_last_error\0")
                .map_err(|e| format!("cactus_last_error symbol: {e}"))?;
            let models: ModelsFn = *lib
                .get::<ModelsFn>(b"cactus_models\0")
                .map_err(|e| format!("cactus_models symbol: {e}"))?;
            let weights = std::fs::read(weights_path()).map_err(|e| format!("read mirage.cact: {e}"))?;
            let rc = load(weights.as_ptr(), weights.len() as u64);
            drop(weights);
            if rc != 0 {
                return Err(format!("cactus_load failed: {}", last_error_str(last_error)));
            }
            *guard = Some(CactusEngine {
                _lib: lib,
                describe,
                last_error,
                models,
            });
        }
    }
    let engine = guard.as_mut().unwrap();
    // Cactus is one global, non-thread-safe runtime per process.
    f(engine)
}

#[allow(dead_code)]
pub fn loaded_models() -> Result<i32, String> {
    with_engine(|e| Ok(unsafe { (e.models)() }))
}

pub fn run(img: &RgbaImage) -> Result<String, String> {
    let (w, h) = img.dimensions();
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    for px in img.pixels() {
        rgb.extend_from_slice(&px.0[..3]);
    }
    let opts = CString::new(r#"{"sections":["text"],"max_text_lines":160}"#).unwrap();
    let lang = CString::new("en").unwrap();
    let mut out = vec![0u8; 4 * 1024 * 1024];
    with_engine(|e| {
        let rc = unsafe {
            (e.describe)(
                rgb.as_ptr(),
                w as c_int,
                h as c_int,
                opts.as_ptr(),
                lang.as_ptr(),
                std::ptr::null(),
                out.as_mut_ptr() as *mut c_char,
                out.len() as c_int,
            )
        };
        if rc < 0 {
            return Err(format!("Mirage failed: {}", last_error_str(e.last_error)));
        }
        let nul = out.iter().position(|&b| b == 0).unwrap_or(out.len());
        let json = String::from_utf8_lossy(&out[..nul]).into_owned();
        if !json.trim_start().starts_with('{') {
            return Err("Mirage returned an empty result".into());
        }
        Ok(parse_mirage_json(&json))
    })
}

#[derive(serde::Deserialize)]
struct MirageOut {
    #[serde(default)]
    text: Vec<MirageLine>,
}

#[derive(serde::Deserialize, Clone)]
struct MirageLine {
    #[serde(default)]
    string: String,
    #[serde(default)]
    bbox: Vec<f64>,
    #[serde(default)]
    #[allow(dead_code)]
    score: f64,
}

fn norm(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn bbox_area(b: &[f64; 4]) -> f64 {
    ((b[2] - b[0]).max(0.0)) * ((b[3] - b[1]).max(0.0))
}

fn bbox_intersect(a: &[f64; 4], b: &[f64; 4]) -> f64 {
    let x0 = a[0].max(b[0]);
    let y0 = a[1].max(b[1]);
    let x1 = a[2].min(b[2]);
    let y1 = a[3].min(b[3]);
    ((x1 - x0).max(0.0)) * ((y1 - y0).max(0.0))
}

/// Mirrors OmniSuite's `miragePageResult`: trim, drop fragments contained in
/// a larger line (Mirage sometimes repeats a trailing "2026."), then sort in
/// reading order (top-to-bottom, left-to-right within a line).
pub fn parse_mirage_json(json: &str) -> String {
    let Ok(parsed) = serde_json::from_str::<MirageOut>(json) else {
        return String::new();
    };
    let mut lines: Vec<(String, [f64; 4])> = parsed
        .text
        .into_iter()
        .filter(|l| !l.string.trim().is_empty() && l.bbox.len() == 4)
        .map(|l| {
            (
                l.string.trim().to_string(),
                [l.bbox[0], l.bbox[1], l.bbox[2], l.bbox[3]],
            )
        })
        .collect();
    let keep: Vec<bool> = lines
        .iter()
        .enumerate()
        .map(|(i, (s, b))| {
            let ln = norm(s);
            if ln.is_empty() {
                return false;
            }
            !lines.iter().enumerate().any(|(j, (other, ob))| {
                if i == j {
                    return false;
                }
                let on = norm(other);
                if on == ln || !on.contains(&ln) || on.len() <= ln.len() {
                    return false;
                }
                bbox_intersect(b, ob) > bbox_area(b) * 0.25
            })
        })
        .collect();
    let mut lines: Vec<(String, [f64; 4])> = lines
        .drain(..)
        .zip(keep)
        .filter_map(|(l, k)| if k { Some(l) } else { None })
        .collect();
    lines.sort_by(|a, b| {
        let ah = (a.1[3] - a.1[1]).max(0.0);
        let bh = (b.1[3] - b.1[1]).max(0.0);
        let tol = ah.min(bh) * 0.5;
        if (a.1[1] - b.1[1]).abs() > tol {
            a.1[1].partial_cmp(&b.1[1]).unwrap_or(std::cmp::Ordering::Equal)
        } else {
            a.1[0].partial_cmp(&b.1[0]).unwrap_or(std::cmp::Ordering::Equal)
        }
    });
    lines
        .into_iter()
        .map(|(s, _)| s)
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_dedupes_mirage_output() {
        let json = r#"{
            "scene":{"background":"white"},
            "text":[
              {"string":"Quarterly Invoice","bbox":[44,96,478,217],"score":0.75},
              {"string":"Total amount due: $1,249.50 before March 15, 2026","bbox":[53,374,742,447],"score":0.67},
              {"string":"2026","bbox":[668,377,746,441],"score":0.37},
              {"string":"Contact billing at pay@acme-corp.example for questions.","bbox":[47,476,812,544],"score":0.72}
            ]}"#;
        let text = parse_mirage_json(json);
        assert_eq!(
            text,
            "Quarterly Invoice\nTotal amount due: $1,249.50 before March 15, 2026\nContact billing at pay@acme-corp.example for questions."
        );
    }

    #[test]
    fn empty_result_is_empty_string() {
        assert_eq!(parse_mirage_json("{}"), "");
    }
}
