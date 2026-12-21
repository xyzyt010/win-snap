//! Persistent settings, XDG paths and login autostart handling.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const APP_ID: &str = "win-snap";

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct AppSettings {
    /// 0 = whole screen, 1 = area, 2 = window, 3 = monitor under pointer
    #[serde(default)]
    pub mode: i32,
    /// When true, a capture is sent straight to OCR and the text is copied to
    /// the clipboard and shown in the main canvas without an extra click.
    #[serde(default = "default_true")]
    pub ocr_mode: bool,
    /// Selected OCR/VLM engine id.
    #[serde(default = "default_engine")]
    pub engine: String,
    #[serde(default)]
    pub include_pointer: bool,
    /// Capture delay in seconds (0, 2, 5 or 10).
    #[serde(default)]
    pub delay: i32,
    #[serde(default = "default_save_dir")]
    pub save_dir: String,
    /// "png" or "jpg"
    #[serde(default = "default_format")]
    pub format: String,
    /// Save straight to save_dir after a capture, without showing the editor.
    #[serde(default)]
    pub autosave: bool,
    /// Also copy the image to the clipboard when saving.
    #[serde(default = "default_true")]
    pub copy_on_save: bool,
    /// Set once the first-run welcome screen has been completed.
    #[serde(default)]
    pub onboarded: bool,
}

fn default_engine() -> String {
    "tess-accurate".to_string()
}
fn default_format() -> String {
    "png".to_string()
}
fn default_true() -> bool {
    true
}
fn default_save_dir() -> String {
    pictures_dir().to_string_lossy().into_owned()
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            mode: 0,
            ocr_mode: true,
            engine: default_engine(),
            include_pointer: false,
            delay: 0,
            save_dir: default_save_dir(),
            format: default_format(),
            autosave: false,
            copy_on_save: true,
            onboarded: false,
        }
    }
}

pub fn home_dir() -> PathBuf {
    std::env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
}

fn xdg_dir(var: &str, fallback: &str) -> PathBuf {
    if let Ok(v) = std::env::var(var) {
        if !v.trim().is_empty() {
            return PathBuf::from(v);
        }
    }
    home_dir().join(fallback)
}

pub fn data_dir() -> PathBuf {
    xdg_dir("XDG_DATA_HOME", ".local/share").join(APP_ID)
}

pub fn cache_dir() -> PathBuf {
    xdg_dir("XDG_CACHE_HOME", ".cache").join(APP_ID)
}

pub fn config_home() -> PathBuf {
    xdg_dir("XDG_CONFIG_HOME", ".config")
}

/// Stable per-display key for the control socket. Several sessions of the
/// same user can share `XDG_RUNTIME_DIR` (e.g. a local Xfce session on `:0`
/// and a VNC/KasmVNC session on `:1`); without the display in the socket
/// name the later daemon would steal the path and hotkeys/launchers in the
/// other session would toggle the wrong desktop.
fn socket_session_key(display: Option<&str>, wayland: Option<&str>) -> String {
    if let Some(disp) = display.map(str::trim).filter(|s| !s.is_empty()) {
        let (host, rest) = match disp.rsplit_once(':') {
            Some((h, r)) => (h.trim_start_matches("unix"), r),
            None => ("", disp),
        };
        let num: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        let num = if num.is_empty() { "0" } else { num.as_str() };
        if host.is_empty() {
            return format!("d{num}");
        }
        let clean: String = host
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        return format!("d{clean}_{num}");
    }
    if let Some(w) = wayland.map(str::trim).filter(|s| !s.is_empty()) {
        let clean: String = w
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        if !clean.is_empty() {
            return format!("w{clean}");
        }
    }
    "default".to_string()
}

pub fn runtime_sock() -> PathBuf {
    let dir = match std::env::var("XDG_RUNTIME_DIR") {
        Ok(v) if !v.trim().is_empty() => PathBuf::from(v),
        _ => cache_dir(),
    };
    let display = std::env::var("DISPLAY").ok();
    let wayland = std::env::var("WAYLAND_DISPLAY").ok();
    let key = socket_session_key(display.as_deref(), wayland.as_deref());
    dir.join(format!("{APP_ID}-{key}.sock"))
}

pub fn models_dir() -> PathBuf {
    data_dir().join("models")
}

pub fn runtime_dir() -> PathBuf {
    data_dir().join("runtime")
}

/// Read `XDG_PICTURES_DIR` from ~/.config/user-dirs.dirs, else `~/Pictures`.
pub fn pictures_dir() -> PathBuf {
    let cfg = config_home().join("user-dirs.dirs");
    if let Ok(text) = std::fs::read_to_string(&cfg) {
        for line in text.lines() {
            let line = line.trim();
            if let Some(rest) = line.strip_prefix("XDG_PICTURES_DIR=") {
                let val = rest.trim().trim_matches('"');
                if let Some(p) = val.strip_prefix("$HOME") {
                    return home_dir().join(p.trim_start_matches('/'));
                }
                if val.starts_with('/') {
                    return PathBuf::from(val);
                }
            }
        }
    }
    home_dir().join("Pictures")
}

pub fn settings_path() -> PathBuf {
    data_dir().join("settings.json")
}

pub fn load_settings() -> AppSettings {
    let mut s: AppSettings = std::fs::read_to_string(settings_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    if s.save_dir.trim().is_empty() || !Path::new(&s.save_dir).is_dir() {
        // Keep a user-chosen directory that may not exist yet (we create it
        // on save), but fall back if the saved value is empty or invalid.
        if s.save_dir.trim().is_empty() {
            s.save_dir = default_save_dir();
        }
    }
    if s.format != "jpg" && s.format != "png" {
        s.format = "png".into();
    }
    // Engines removed in v0.2 (e.g. the old "tess-fast") fall back to the
    // default Tesseract Full engine.
    if !crate::ocr::ENGINES.iter().any(|e| e.id == s.engine) {
        s.engine = default_engine();
    }
    s
}

pub fn save_settings(s: &AppSettings) {
    let _ = std::fs::create_dir_all(data_dir());
    if let Ok(json) = serde_json::to_string_pretty(s) {
        let _ = std::fs::write(settings_path(), json);
    }
}

// ---------------------------------------------------------------------------
// Login autostart
// ---------------------------------------------------------------------------

pub fn user_autostart_path() -> PathBuf {
    config_home().join("autostart/win-snap.desktop")
}

const SYSTEM_AUTOSTART: &str = "/etc/xdg/autostart/win-snap.desktop";

fn desktop_entry_hidden(path: &Path) -> bool {
    std::fs::read_to_string(path)
        .map(|s| {
            s.lines()
                .any(|l| l.trim().eq_ignore_ascii_case("Hidden=true"))
        })
        .unwrap_or(false)
}

/// Whether the app launches at login. A user override in
/// ~/.config/autostart wins over a system-wide autostart entry.
pub fn autostart_enabled() -> bool {
    let user = user_autostart_path();
    if user.exists() {
        !desktop_entry_hidden(&user)
    } else {
        Path::new(SYSTEM_AUTOSTART).exists()
    }
}

fn autostart_exec_path() -> String {
    if let Ok(appimage) = std::env::var("APPIMAGE") {
        if !appimage.trim().is_empty() {
            return appimage;
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(s) = exe.to_str() {
            return s.to_string();
        }
    }
    "win-snap".to_string()
}

fn desktop_exec_quote(path: &str) -> String {
    if path
        .chars()
        .any(|c| c.is_whitespace() || "\"'\\><~|&;$*?#()`".contains(c))
    {
        format!("\"{}\"", path.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        path.to_string()
    }
}

pub fn set_autostart(enabled: bool) {
    let path = user_autostart_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let system = Path::new(SYSTEM_AUTOSTART).exists();
    if enabled {
        let exec = desktop_exec_quote(&autostart_exec_path());
        let content = format!(
            "[Desktop Entry]\n\
             Type=Application\n\
             Version=1.0\n\
             Name=win-snap\n\
             GenericName=Screenshot & OCR\n\
             Comment=Minimal screenshot widget with local OCR/VLM text copy\n\
             Exec={exec}\n\
             Icon=win-snap\n\
             Terminal=false\n\
             Categories=Utility;Graphics;\n\
             Keywords=screenshot;snip;capture;ocr;vlm;copy;text;\n\
             StartupNotify=false\n\
             X-GNOME-Autostart-enabled=true\n"
        );
        let _ = std::fs::write(&path, content);
    } else if system {
        let exec = desktop_exec_quote(&autostart_exec_path());
        let content = format!(
            "[Desktop Entry]\n\
             Type=Application\n\
             Name=win-snap\n\
             Exec={exec}\n\
             Hidden=true\n\
             X-GNOME-Autostart-enabled=false\n"
        );
        let _ = std::fs::write(&path, content);
    } else {
        let _ = std::fs::remove_file(&path);
    }
}

/// "Screenshot 2026-12-20 05-31-02.png" inside `dir`, avoiding collisions.
pub fn build_filename(dir: &Path, ext: &str) -> PathBuf {
    let now = chrono::Local::now();
    let base = format!("Screenshot {}", now.format("%Y-%m-%d %H-%M-%S"));
    let mut p = dir.join(format!("{base}.{ext}"));
    let mut n = 1;
    while p.exists() {
        p = dir.join(format!("{base}-{n}.{ext}"));
        n += 1;
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_settings_are_valid() {
        let s = AppSettings::default();
        assert_eq!(s.engine, "tess-accurate");
        assert_eq!(s.format, "png");
        assert!(s.ocr_mode);
        assert!(s.copy_on_save);
        assert!(!s.onboarded);
    }

    #[test]
    fn socket_key_is_per_display() {
        assert_eq!(socket_session_key(Some(":0"), None), "d0");
        assert_eq!(socket_session_key(Some(":0.0"), None), "d0");
        assert_eq!(socket_session_key(Some(":1.0"), None), "d1");
        assert_eq!(socket_session_key(Some("unix:1.0"), None), "d1");
        assert_eq!(socket_session_key(Some("localhost:10.0"), None), "dlocalhost_10");
        assert_eq!(socket_session_key(None, Some("wayland-0")), "wwayland-0");
        assert_eq!(socket_session_key(None, None), "default");
    }

    #[test]
    fn filename_has_timestamp_and_ext() {
        let dir = std::env::temp_dir();
        let p = build_filename(&dir, "jpg");
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.starts_with("Screenshot "));
        assert!(name.ends_with(".jpg"));
    }
}
