//! Clipboard writes (text + RGBA image) with a long-lived arboard handle
//! so the X11 selection keeps being served after the call returns.

use image::RgbaImage;
use std::borrow::Cow;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};

fn clipboard() -> &'static Mutex<Option<arboard::Clipboard>> {
    static CLIP: OnceLock<Mutex<Option<arboard::Clipboard>>> = OnceLock::new();
    CLIP.get_or_init(|| Mutex::new(arboard::Clipboard::new().ok()))
}

pub fn set_text(text: &str) -> bool {
    if let Ok(mut guard) = clipboard().lock() {
        if guard.is_none() {
            *guard = arboard::Clipboard::new().ok();
        }
        if let Some(cb) = guard.as_mut() {
            if cb.set_text(text.to_string()).is_ok() {
                return true;
            }
        }
    }
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        if run_set(&["wl-copy"], text.as_bytes()) {
            return true;
        }
    }
    run_set(&["xclip", "-selection", "clipboard", "-i"], text.as_bytes())
        || run_set(&["xsel", "--clipboard", "--input"], text.as_bytes())
}

/// Read plain text from the system clipboard. Returns `None` when the
/// clipboard is empty, holds a non-text payload, or cannot be read.
pub fn get_text() -> Option<String> {
    if let Ok(mut guard) = clipboard().lock() {
        if guard.is_none() {
            *guard = arboard::Clipboard::new().ok();
        }
        if let Some(cb) = guard.as_mut() {
            if let Ok(text) = cb.get_text() {
                if !text.trim().is_empty() {
                    return Some(text);
                }
            }
        }
    }
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        if let Some(text) = run_get("wl-paste", &["--no-newline"]) {
            return Some(text);
        }
    }
    run_get("xclip", &["-selection", "clipboard", "-o"])
        .or_else(|| run_get("xsel", &["--clipboard", "--output"]))
}

fn run_get(cmd: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(cmd)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    if text.trim().is_empty() {
        None
    } else {
        Some(text)
    }
}

pub fn set_image(img: &RgbaImage) -> bool {
    let data = arboard::ImageData {
        width: img.width() as usize,
        height: img.height() as usize,
        bytes: Cow::Borrowed(img.as_raw()),
    };
    if let Ok(mut guard) = clipboard().lock() {
        if guard.is_none() {
            *guard = arboard::Clipboard::new().ok();
        }
        if let Some(cb) = guard.as_mut() {
            if cb.set_image(data).is_ok() {
                return true;
            }
        }
    }
    // Fallbacks: wl-copy (Wayland) or xclip (X11) holding an image/png.
    let mut png = Vec::new();
    if image::DynamicImage::ImageRgba8(img.clone())
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .is_err()
    {
        return false;
    }
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        let ok = Command::new("wl-copy")
            .args(["--type", "image/png"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .and_then(|mut c| {
                if let Some(mut s) = c.stdin.take() {
                    let _ = s.write_all(&png);
                }
                c.wait()
            })
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            return true;
        }
    }
    let tmp = crate::settings::cache_dir().join(format!("clip-{}.png", std::process::id()));
    let _ = std::fs::create_dir_all(crate::settings::cache_dir());
    if std::fs::write(&tmp, &png).is_err() {
        return false;
    }
    let ok = Command::new("xclip")
        .args(["-selection", "clipboard", "-t", "image/png", "-i"])
        .arg(&tmp)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    let _ = std::fs::remove_file(&tmp);
    ok
}

fn run_set(cmd: &[&str], input: &[u8]) -> bool {
    Command::new(cmd[0])
        .args(&cmd[1..])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .and_then(|mut c| {
            if let Some(mut stdin) = c.stdin.take() {
                let _ = stdin.write_all(input);
            }
            c.wait()
        })
        .map(|s| s.success())
        .unwrap_or(false)
}
