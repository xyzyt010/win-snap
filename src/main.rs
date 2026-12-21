mod capture;
mod clipboard;
mod hotkey;
mod ocr;
mod settings;

use capture::{Rect, WinInfo};
use image::{imageops, RgbaImage};
use ocr::ENGINES;
use serde::{Deserialize, Serialize};
use settings::AppSettings;
use slint::{ComponentHandle, ModelRc, SharedPixelBuffer, VecModel, Weak};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

slint::include_modules!();

const WIN_W: f32 = 456.0;
const WIN_H: f32 = 584.0;
const DELAYS: [i32; 4] = [0, 2, 5, 10];

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

struct EngineUi {
    status: i32, // 0 missing, 1 downloading, 2 ready, 3 error
    progress: f32,
    detail: String,
}

struct OverlayState {
    mode: i32, // 1 area, 2 window
    #[allow(dead_code)]
    full: RgbaImage,
    screen_w: u32,
    screen_h: u32,
    rect: Option<Rect>,
    windows: Vec<WinInfo>,
    hover: Option<usize>,
    dragging: bool,
    start: (f32, f32),
    direct_ocr: bool,
    opened: std::time::Instant,
}

#[derive(Clone)]
struct CaptureRequest {
    mode: i32, // 0 screen, 1 area, 2 select-window, 3 monitor, 4 active window
    monitor: Option<usize>,
    direct_ocr: bool,
    image_clipboard: bool,
    file: Option<String>,
    delay: i32,
    include_pointer: bool,
    engine: usize,
    from_home: bool,
    hide_after: bool,
    autosave: bool,
    copy_on_save: bool,
    save_dir: String,
    format: String,
}

struct AppState {
    settings: AppSettings,
    engines: Vec<EngineUi>,
    current: Option<RgbaImage>,
    undo: Vec<RgbaImage>,
    source: String,
    ocr_busy: bool,
    ocr_text: String,
    clip_text: String,
    ocr_seq: u64,
    settings_return_view: i32,
    overlay: Option<OverlayState>,
    pending: Option<CaptureRequest>,
    capture_busy: bool,
}

static STATE: OnceLock<Mutex<AppState>> = OnceLock::new();
static UI_WEAK: OnceLock<Weak<MainWindow>> = OnceLock::new();
static LAST_POS: Mutex<Option<slint::PhysicalPosition>> = Mutex::new(None);
static MOVE_DRAG: Mutex<Option<(i32, i32, i32, i32)>> = Mutex::new(None);
static DONE_WAITERS: Mutex<Vec<std::sync::mpsc::Sender<()>>> = Mutex::new(Vec::new());
static EXIT_AFTER_DONE: AtomicBool = AtomicBool::new(false);

fn register_done_waiter() -> std::sync::mpsc::Receiver<()> {
    let (tx, rx) = std::sync::mpsc::channel();
    if let Ok(mut g) = DONE_WAITERS.lock() {
        g.push(tx);
    }
    rx
}

/// Wake CLI clients waiting for a capture to finish; exit a one-shot CLI
/// process that had to start the daemon itself.
fn notify_done() {
    if let Ok(mut g) = DONE_WAITERS.lock() {
        for tx in g.drain(..) {
            let _ = tx.send(());
        }
    }
    if EXIT_AFTER_DONE.swap(false, Ordering::SeqCst) {
        let _ = slint::quit_event_loop();
    }
}

fn state() -> std::sync::MutexGuard<'static, AppState> {
    STATE
        .get()
        .expect("state not initialised")
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn ui_weak() -> Weak<MainWindow> {
    UI_WEAK.get().expect("ui not initialised").clone()
}

fn invoke_ui(f: impl FnOnce(&MainWindow) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = ui_weak().upgrade() {
            f(&ui);
        }
    });
}

fn init_engine_ui() -> Vec<EngineUi> {
    (0..ENGINES.len())
        .map(|i| {
            let present = ocr::model_present(i);
            EngineUi {
                status: if present { 2 } else { 0 },
                progress: if present { 1.0 } else { 0.0 },
                detail: ocr::detail_text(i),
            }
        })
        .collect()
}

fn engine_idx(st: &AppState) -> usize {
    ocr::index_of(&st.settings.engine)
}

fn short_line(s: &str, max: usize) -> String {
    let first = s.lines().next().unwrap_or(s).trim();
    if first.chars().count() <= max {
        first.to_string()
    } else {
        let mut t: String = first.chars().take(max.saturating_sub(1)).collect();
        t.push('…');
        t
    }
}

fn truncate_title(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(max.saturating_sub(1)).collect();
        t.push('…');
        t
    }
}

// ---------------------------------------------------------------------------
// UI sync helpers (main thread)
// ---------------------------------------------------------------------------

fn slint_image(img: &RgbaImage) -> slint::Image {
    let buffer = SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
        img.as_raw(),
        img.width(),
        img.height(),
    );
    slint::Image::from_rgba8(buffer)
}

fn push_engines(ui: &MainWindow, st: &AppState) {
    let items: Vec<EngineItem> = ENGINES
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let u = &st.engines[i];
            EngineItem {
                label: e.label.into(),
                short: e.short.into(),
                size_label: e.size_label.into(),
                desc: e.desc.into(),
                status: u.status,
                progress: u.progress,
                pct_text: format!("{}%", (u.progress.clamp(0.0, 1.0) * 100.0).floor() as i32)
                    .into(),
                present: u.status == 2,
                detail: u.detail.clone().into(),
            }
        })
        .collect();
    ui.set_engines(ModelRc::new(VecModel::from(items)));
    ui.set_engine_index(engine_idx(st) as i32);
}

fn sync_settings_to_ui(ui: &MainWindow, st: &AppState) {
    let s = &st.settings;
    ui.set_ocr_mode(s.ocr_mode);
    ui.set_include_pointer(s.include_pointer);
    ui.set_delay_index(DELAYS.iter().position(|d| *d == s.delay).unwrap_or(0) as i32);
    ui.set_autostart_enabled(settings::autostart_enabled());
    ui.set_autosave(s.autosave);
    ui.set_copy_on_save(s.copy_on_save);
    ui.set_format_index(if s.format == "jpg" { 1 } else { 0 });
    if ui.get_save_dir().as_str() != s.save_dir {
        ui.set_save_dir(s.save_dir.clone().into());
    }
}

fn reset_sel(ui: &MainWindow) {
    ui.set_dragging(false);
    ui.set_sel_active(false);
    ui.set_sel_x(0.0);
    ui.set_sel_y(0.0);
    ui.set_sel_w(0.0);
    ui.set_sel_h(0.0);
}

fn reset_ocr_ui(ui: &MainWindow) {
    ui.set_ocr_state(0);
    ui.set_ocr_status("".into());
    ui.set_ocr_text("".into());
    ui.set_ocr_scroll_y(0.0);
}

fn sync_editor(ui: &MainWindow, st: &AppState) {
    match &st.current {
        Some(img) => {
            ui.set_preview(slint_image(img));
            ui.set_img_w(img.width() as i32);
            ui.set_img_h(img.height() as i32);
            ui.set_editor_meta(
                format!("{} · {}×{} px", st.source, img.width(), img.height()).into(),
            );
        }
        None => {
            ui.set_img_w(0);
            ui.set_img_h(0);
            ui.set_editor_meta("".into());
        }
    }
    ui.set_can_undo(!st.undo.is_empty());
    reset_sel(ui);
}

fn set_toast(ui: &MainWindow, msg: impl Into<String>, error: bool) {
    let msg: String = msg.into();
    ui.set_toast(msg.clone().into());
    ui.set_toast_error(error);
    let weak = ui.as_weak();
    slint::Timer::single_shot(
        Duration::from_millis(if error { 4200 } else { 2600 }),
        move || {
            if let Some(ui) = weak.upgrade() {
                if ui.get_toast().as_str() == msg {
                    ui.set_toast("".into());
                }
            }
        },
    );
}

// ---------------------------------------------------------------------------
// Window placement / focus
// ---------------------------------------------------------------------------

fn save_position(ui: &MainWindow) {
    if ui.get_view() != 3 && ui.window().is_visible() {
        if let Ok(mut g) = LAST_POS.lock() {
            *g = Some(ui.window().position());
        }
    }
}

fn restore_position(ui: &MainWindow) {
    if let Ok(g) = LAST_POS.lock() {
        if let Some(pos) = *g {
            ui.window().set_position(pos);
            return;
        }
    }
    if let Ok(x) = capture::X11::connect() {
        let px = ((x.width as i32 - WIN_W as i32) / 2).max(0);
        let py = ((x.height as i32 - WIN_H as i32) / 2).max(0);
        ui.window().set_position(slint::PhysicalPosition::new(px, py));
    }
}

fn ensure_focus(ui: &MainWindow, attempts_left: u32, restore_pos: bool) {
    if capture::focus_window(&ui.window()) {
        // The window is mapped and managed now; re-assert always-on-top so
        // the WM keeps it above other windows when focus changes later.
        capture::raise_above(ui.window());
        if restore_pos {
            restore_position(ui);
        }
        ui.invoke_request_focus();
        return;
    }
    if attempts_left == 0 {
        return;
    }
    let weak = ui.as_weak();
    slint::Timer::single_shot(Duration::from_millis(15), move || {
        if let Some(ui) = weak.upgrade() {
            if ui.window().is_visible() {
                ensure_focus(&ui, attempts_left - 1, restore_pos);
            }
        }
    });
}

/// Show the main sheet (home/editor/settings) at 456x584.
fn show_sheet_ui(ui: &MainWindow, view: i32) {
    if std::env::var_os("WIN_SNAP_DEBUG_FOCUS").is_some() {
        eprintln!("win-snap: show_sheet_ui view={view} visible_before={} mapped={:?}", ui.window().is_visible(), capture::window_mapped(ui.window()));
    }
    ui.hide().ok();
    ui.set_win_w(WIN_W);
    ui.set_win_h(WIN_H);
    ui.set_view(view);
    if let Err(e) = ui.show() {
        eprintln!("win-snap: show() failed: {e:?}");
    }
    if std::env::var_os("WIN_SNAP_DEBUG_FOCUS").is_some() {
        eprintln!("win-snap: after show() is_visible={} mapped={:?}", ui.window().is_visible(), capture::window_mapped(ui.window()));
    }
    capture::raise_above(ui.window());
    restore_position(ui);
    ui.invoke_request_focus();
    ensure_focus(ui, 30, true);
    // Re-assert focus once the WM/winit has finished mapping the window.
    let weak = ui.as_weak();
    slint::Timer::single_shot(Duration::from_millis(220), move || {
        if let Some(ui) = weak.upgrade() {
            if ui.window().is_visible() && ui.get_view() != 3 {
                // Re-assert always-on-top once xfwm4/other WMs have finished
                // mapping the window (the first raise_above() can run before
                // the window is managed and be dropped by the WM).
                capture::raise_above(ui.window());
                if capture::focus_window(&ui.window()) {
                    restore_position(&ui);
                    ui.invoke_request_focus();
                }
            }
        }
    });
}

fn hide_to_daemon(ui: &MainWindow) {
    {
        let mut st = state();
        if st.overlay.is_some() {
            st.overlay = None;
            ui.set_win_w(WIN_W);
            ui.set_win_h(WIN_H);
            capture::make_fullscreen(ui.window(), false, 0, 0);
        }
        st.current = None;
        st.undo.clear();
        st.pending = None;
        st.capture_busy = false;
        st.ocr_busy = false;
        st.ocr_seq = st.ocr_seq.wrapping_add(1);
        st.ocr_text.clear();
        st.clip_text.clear();
        st.settings_return_view = 0;
    }
    save_position(ui);
    ui.hide().ok();
    ui.set_view(0);
    ui.set_win_w(WIN_W);
    ui.set_win_h(WIN_H);
    ui.set_busy(false);
    ui.set_status_line("".into());
    ui.set_toast("".into());
    ui.set_clip_text("".into());
    ui.set_clip_scroll_y(0.0);
    reset_sel(ui);
    reset_ocr_ui(ui);
    ui.set_img_w(0);
    ui.set_img_h(0);
    ui.set_editor_meta("".into());
    ui.set_can_undo(false);
    ui.set_overlay_image(slint::Image::default());
}

fn open_home(ui: &MainWindow) {
    let onboarded;
    let clip;
    {
        let mut st = state();
        st.current = None;
        st.undo.clear();
        st.pending = None;
        st.capture_busy = false;
        st.ocr_busy = false;
        st.ocr_seq = st.ocr_seq.wrapping_add(1);
        st.overlay = None;
        st.settings_return_view = 0;
        st.ocr_text.clear();
        st.clip_text = clipboard::get_text().unwrap_or_default();
        onboarded = st.settings.onboarded;
        clip = st.clip_text.clone();
        sync_settings_to_ui(ui, &st);
        push_engines(ui, &st);
    }
    ui.set_busy(false);
    ui.set_status_line("".into());
    ui.set_toast("".into());
    ui.set_clip_text(clip.into());
    ui.set_clip_scroll_y(0.0);
    reset_sel(ui);
    reset_ocr_ui(ui);
    ui.set_img_w(0);
    ui.set_img_h(0);
    ui.set_can_undo(false);
    show_sheet_ui(ui, if onboarded { 0 } else { 4 });
}

fn open_settings(ui: &MainWindow, return_view: i32) {
    {
        let mut st = state();
        st.settings_return_view = return_view;
        sync_settings_to_ui(ui, &st);
        push_engines(ui, &st);
    }
    if !ui.window().is_visible() {
        show_sheet_ui(ui, 2);
    } else {
        ui.set_view(2);
        ui.invoke_request_focus();
    }
}

// ---------------------------------------------------------------------------
// Capture workers
// ---------------------------------------------------------------------------

enum CaptureKind {
    Screen,
    Monitor(Option<usize>),
    ActiveWindow,
    Rect(Rect, String),
}

fn begin_capture_request(ui: &MainWindow, req: CaptureRequest) {
    {
        let mut st = state();
        if st.capture_busy || st.ocr_busy {
            return;
        }
        st.pending = Some(req.clone());
        st.capture_busy = true;
    }
    ui.set_busy(true);
    ui.set_status_line("".into());

    match req.mode {
        1 | 2 => {
            open_overlay(ui, req.mode, req);
        }
        0 => {
            ui.hide().ok();
            spawn_capture_worker(CaptureKind::Screen, req);
        }
        3 => {
            ui.hide().ok();
            spawn_capture_worker(CaptureKind::Monitor(req.monitor), req);
        }
        4 => {
            ui.hide().ok();
            spawn_capture_worker(CaptureKind::ActiveWindow, req);
        }
        _ => {
            let mut st = state();
            st.capture_busy = false;
            st.pending = None;
            ui.set_busy(false);
        }
    }
}

fn spawn_capture_worker(kind: CaptureKind, req: CaptureRequest) {
    std::thread::spawn(move || {
        // Let the sheet/overlay unmap, then honour the delay.
        std::thread::sleep(Duration::from_millis((req.delay.max(0) as u64) * 1000 + 140));
        let res: Result<(RgbaImage, String), String> = (|| match &kind {
            CaptureKind::Screen => {
                let img = capture::capture_screen(req.include_pointer)?;
                Ok((img, "Whole screen".to_string()))
            }
            CaptureKind::Monitor(idx) => {
                let mons = capture::monitor_rects();
                let chosen = if let Some(i) = idx {
                    mons.get(*i).cloned()
                } else {
                    let p = capture::pointer_pos();
                    p.and_then(|(px, py)| {
                        mons.iter()
                            .find(|m| m.rect.contains(px, py))
                            .cloned()
                    })
                    .or_else(|| mons.first().cloned())
                };
                let Some(m) = chosen else {
                    return Err("No monitor found".into());
                };
                let img = capture::capture_rect_after(m.rect, req.include_pointer, 0)?;
                Ok((img, format!("Monitor · {}", m.name)))
            }
            CaptureKind::ActiveWindow => {
                let win = capture::active_window().ok_or("No active window found")?;
                let img = capture::capture_rect_after(win.rect, req.include_pointer, 0)?;
                Ok((img, format!("Window · {}", truncate_title(&win.title, 36))))
            }
            CaptureKind::Rect(rect, label) => {
                let img = capture::capture_rect_after(*rect, req.include_pointer, 0)?;
                Ok((img, label.clone()))
            }
        })();
        invoke_ui(move |ui| {
            {
                let mut st = state();
                st.capture_busy = false;
            }
            ui.set_busy(false);
            match res {
                Ok((img, source)) => complete_capture(&ui, img, source, req),
                Err(e) => {
                    eprintln!("win-snap: capture failed: {e}");
                    let mut st = state();
                    st.pending = None;
                    if req.from_home {
                        st.current = None;
                        drop(st);
                        show_sheet_ui(&ui, 0);
                        set_toast(&ui, short_line(&e, 70), true);
                    } else {
                        drop(st);
                        ui.hide().ok();
                        ui.set_view(0);
                    }
                    notify_done();
                }
            }
        });
    });
}

fn complete_capture(ui: &MainWindow, img: RgbaImage, source: String, req: CaptureRequest) {
    // A) CLI --file: save straight to the given path.
    if let Some(file) = req.file.clone() {
        match save_image_to_path(&img, Path::new(&file)) {
            Ok(_) => {
                if req.copy_image_cli() {
                    clipboard::set_image(&img);
                }
                if req.direct_ocr {
                    store_capture(ui, img, source);
                    start_ocr_job(ui, req.engine, true, req.from_home, false);
                } else {
                    finish_hidden_or_home(
                        ui,
                        &req,
                        format!("Saved · {}", Path::new(&file).file_name().and_then(|s| s.to_str()).unwrap_or("screenshot")),
                        false,
                    );
                }
            }
            Err(e) => {
                finish_hidden_or_home(ui, &req, format!("Save failed: {}", short_line(&e, 60)), true);
            }
        }
        return;
    }

    // B) CLI --clipboard without OCR: copy image and finish.
    if req.image_clipboard && !req.direct_ocr {
        if clipboard::set_image(&img) {
            finish_hidden_or_home(ui, &req, "Image copied to clipboard", false);
        } else {
            finish_hidden_or_home(ui, &req, "Could not write image to the clipboard", true);
        }
        return;
    }

    // C) Autosave (settings) without OCR: save and finish, no editor.
    if req.autosave && !req.direct_ocr {
        match save_image_to_dir(&img, &req.save_dir, &req.format) {
            Ok(path) => {
                let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("screenshot").to_string();
                let mut msg = format!("Saved · {name}");
                if req.copy_on_save && clipboard::set_image(&img) {
                    msg = format!("Saved & copied · {name}");
                }
                finish_hidden_or_home(ui, &req, msg, false);
            }
            Err(e) => {
                finish_hidden_or_home(ui, &req, format!("Save failed: {}", short_line(&e, 60)), true);
            }
        }
        return;
    }

    // D) Direct OCR from the main sheet: stay on the main clipboard canvas;
    // the extracted text is copied and shown there as soon as it is ready.
    if req.from_home && req.direct_ocr {
        if req.autosave {
            let _ = save_image_to_dir(&img, &req.save_dir, &req.format);
        }
        store_capture(ui, img, source);
        reset_ocr_ui(ui);
        // Bring the main sheet back (it was hidden while capturing or while
        // the selection overlay was up) and show the OCR activity pill.
        show_sheet_ui(ui, 0);
        start_ocr_job(ui, req.engine, req.hide_after, req.from_home, true);
        return;
    }

    // E) Editor (with optional direct OCR that copies the text on completion).
    if req.autosave && req.direct_ocr {
        let _ = save_image_to_dir(&img, &req.save_dir, &req.format);
    }
    store_capture(ui, img, source);
    reset_ocr_ui(ui);
    {
        let st = state();
        sync_editor(ui, &st);
    }
    show_sheet_ui(ui, 1);
    if req.direct_ocr {
        start_ocr_job(ui, req.engine, req.hide_after, req.from_home, false);
    } else {
        notify_done();
    }
}

impl CaptureRequest {
    fn copy_image_cli(&self) -> bool {
        self.image_clipboard || self.copy_on_save && !self.from_home
    }
}

fn store_capture(ui: &MainWindow, img: RgbaImage, source: String) {
    let mut st = state();
    st.current = Some(img);
    st.undo.clear();
    st.source = source;
    st.ocr_text.clear();
    st.ocr_busy = false;
    st.ocr_seq = st.ocr_seq.wrapping_add(1);
    let _ = ui;
}

fn finish_hidden_or_home(ui: &MainWindow, req: &CaptureRequest, msg: impl Into<String>, error: bool) {
    let msg: String = msg.into();
    {
        let mut st = state();
        st.pending = None;
    }
    if req.hide_after || !req.from_home {
        hide_to_daemon(ui);
    } else {
        // Return to home sheet with a confirmation toast.
        let clip = clipboard::get_text().unwrap_or_default();
        {
            let mut st = state();
            st.current = None;
            st.undo.clear();
            st.ocr_busy = false;
            st.ocr_seq = st.ocr_seq.wrapping_add(1);
            st.clip_text = clip.clone();
            drop(st);
        }
        ui.set_busy(false);
        ui.set_view(0);
        ui.set_status_line("".into());
        ui.set_clip_text(clip.into());
        ui.set_clip_scroll_y(0.0);
        reset_sel(ui);
        reset_ocr_ui(ui);
        ui.set_img_w(0);
        ui.set_img_h(0);
        ui.set_can_undo(false);
        show_sheet_ui(ui, 0);
        set_toast(ui, msg, error);
    }
    notify_done();
}

// ---------------------------------------------------------------------------
// OCR job
// ---------------------------------------------------------------------------

fn start_ocr_job(
    ui: &MainWindow,
    engine_idx: usize,
    hide_after: bool,
    from_home: bool,
    home_surface: bool,
) {
    let (img, seq) = {
        let mut st = state();
        if st.ocr_busy {
            return;
        }
        let Some(img) = st.current.clone() else {
            return;
        };
        st.ocr_busy = true;
        st.ocr_seq = st.ocr_seq.wrapping_add(1);
        st.ocr_text.clear();
        (img, st.ocr_seq)
    };
    if home_surface {
        ui.set_busy(true);
        ui.set_status_line("Preparing…".into());
    } else if ui.get_view() == 1 {
        ui.set_ocr_state(1);
        ui.set_ocr_status("Preparing…".into());
        ui.set_ocr_text("".into());
        ui.set_ocr_scroll_y(0.0);
    }
    std::thread::spawn(move || {
        let result: Result<String, String> = (|| {
            if !ocr::model_present(engine_idx) {
                let r = ocr::install(engine_idx, &mut |p, msg| {
                    {
                        let mut st = state();
                        if st.engines[engine_idx].status != 1 {
                            st.engines[engine_idx].status = 1;
                        }
                        st.engines[engine_idx].progress = p;
                        st.engines[engine_idx].detail = msg.clone();
                    }
                    let msg2 = msg;
                    invoke_ui(move |ui| {
                        {
                            let st = state();
                            push_engines(&ui, &st);
                        }
                        if home_surface {
                            ui.set_status_line(msg2.into());
                        } else if ui.get_view() == 1 {
                            ui.set_ocr_status(msg2.into());
                        }
                    });
                });
                match &r {
                    Ok(_) if ocr::model_present(engine_idx) => {
                        let mut st = state();
                        st.engines[engine_idx].status = 2;
                        st.engines[engine_idx].progress = 1.0;
                        st.engines[engine_idx].detail = ocr::detail_text(engine_idx);
                    }
                    Ok(_) => {
                        let mut st = state();
                        st.engines[engine_idx].status = 3;
                        st.engines[engine_idx].progress = 0.0;
                        st.engines[engine_idx].detail = "Download finished but model files are incomplete".into();
                    }
                    Err(e) => {
                        let mut st = state();
                        st.engines[engine_idx].status = 3;
                        st.engines[engine_idx].progress = 0.0;
                        st.engines[engine_idx].detail = e.clone();
                    }
                }
                invoke_ui(|ui| {
                    let st = state();
                    push_engines(&ui, &st);
                });
                r?;
            }
            ocr::run(engine_idx, &img, &mut |msg| {
                invoke_ui(move |ui| {
                    if home_surface {
                        ui.set_status_line(msg.into());
                    } else if ui.get_view() == 1 {
                        ui.set_ocr_status(msg.into());
                    }
                });
            })
        })();

        invoke_ui(move |ui| {
            {
                let st = state();
                if st.ocr_seq != seq {
                    return;
                }
            }
            let ok_text = result.as_ref().ok().cloned().unwrap_or_default();
            if home_surface {
                let short = ENGINES[engine_idx].short;
                match &result {
                    Ok(t) if !t.trim().is_empty() => {
                        {
                            let mut st = state();
                            st.ocr_busy = false;
                            st.ocr_text = t.clone();
                            st.clip_text = t.clone();
                            st.pending = None;
                        }
                        let copied = clipboard::set_text(t);
                        ui.set_clip_text(t.clone().into());
                        ui.set_clip_scroll_y(0.0);
                        ui.set_busy(false);
                        ui.set_status_line("".into());
                        if copied {
                            let msg = format!("Text copied to clipboard · {short}");
                            eprintln!("win-snap: {msg}");
                            set_toast(&ui, msg, false);
                        } else {
                            set_toast(&ui, "Could not write to the clipboard", true);
                        }
                    }
                    Ok(_) => {
                        {
                            let mut st = state();
                            st.ocr_busy = false;
                            st.pending = None;
                            st.ocr_text = "No readable text was found in the capture.".into();
                        }
                        ui.set_busy(false);
                        ui.set_status_line("".into());
                        set_toast(&ui, "No text found in the capture", true);
                    }
                    Err(e) => {
                        let e = e.clone();
                        {
                            let mut st = state();
                            st.ocr_busy = false;
                            st.pending = None;
                            st.ocr_text = e.clone();
                        }
                        eprintln!("win-snap: OCR failed: {e}");
                        ui.set_busy(false);
                        ui.set_status_line("".into());
                        set_toast(&ui, format!("OCR failed: {}", short_line(&e, 60)), true);
                    }
                }
                notify_done();
                return;
            }
            match &result {
                Ok(_) if !ok_text.trim().is_empty() => {
                    {
                        let mut st = state();
                        st.ocr_busy = false;
                        st.ocr_text = ok_text.clone();
                    }
                    let copied = clipboard::set_text(&ok_text);
                    let short = ENGINES[engine_idx].short;
                    if ui.get_view() == 1 {
                        ui.set_ocr_state(2);
                        ui.set_ocr_text(ok_text.clone().into());
                        ui.set_ocr_status(
                            if copied {
                                format!("Copied to clipboard · {short}")
                            } else {
                                "Could not write to clipboard".into()
                            }
                            .into(),
                        );
                    }
                    if copied {
                        let msg = format!("Text copied to clipboard · {short}");
                        eprintln!("win-snap: {msg}");
                        if !hide_after {
                            set_toast(&ui, msg, false);
                        }
                    } else if !hide_after {
                        set_toast(&ui, "Could not write to the clipboard", true);
                    }
                    if hide_after {
                        hide_to_daemon(&ui);
                    }
                }
                Ok(_) => {
                    {
                        let mut st = state();
                        st.ocr_busy = false;
                        st.ocr_text = "No readable text was found in the capture.".into();
                    }
                    if ui.get_view() == 1 {
                        ui.set_ocr_state(3);
                        ui.set_ocr_status("No text found".into());
                        ui.set_ocr_text("No readable text was found in the capture.".into());
                    }
                    if hide_after {
                        hide_to_daemon(&ui);
                    } else {
                        set_toast(&ui, "No text found in the capture", true);
                        let _ = from_home;
                    }
                }
                Err(e) => {
                    let e = e.clone();
                    {
                        let mut st = state();
                        st.ocr_busy = false;
                        st.ocr_text = e.clone();
                    }
                    eprintln!("win-snap: OCR failed: {e}");
                    if ui.get_view() == 1 {
                        ui.set_ocr_state(3);
                        ui.set_ocr_status("Copy text failed".into());
                        ui.set_ocr_text(e.clone().into());
                    }
                    if hide_after {
                        hide_to_daemon(&ui);
                    } else {
                        set_toast(&ui, format!("OCR failed: {}", short_line(&e, 60)), true);
                    }
                }
            }
            notify_done();
        });
    });
}

// ---------------------------------------------------------------------------
// Saving
// ---------------------------------------------------------------------------

fn encode_image(img: &RgbaImage, ext: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    if ext.eq_ignore_ascii_case("jpg") || ext.eq_ignore_ascii_case("jpeg") {
        let rgb = image::DynamicImage::ImageRgba8(img.clone()).to_rgb8();
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92);
        enc.encode_image(&image::DynamicImage::ImageRgb8(rgb))
            .map_err(|e| format!("jpeg encode: {e}"))?;
    } else {
        image::DynamicImage::ImageRgba8(img.clone())
            .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .map_err(|e| format!("png encode: {e}"))?;
    }
    Ok(out)
}

fn save_image_to_path(img: &RgbaImage, path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| format!("mkdir: {e}"))?;
        }
    }
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("png")
        .to_lowercase();
    let bytes = encode_image(img, &ext)?;
    std::fs::write(path, bytes).map_err(|e| format!("write {}: {e}", path.display()))
}

fn save_image_to_dir(img: &RgbaImage, dir: &str, format: &str) -> Result<PathBuf, String> {
    let dir = if dir.trim().is_empty() {
        settings::pictures_dir()
    } else {
        PathBuf::from(dir.trim())
    };
    std::fs::create_dir_all(&dir).map_err(|e| format!("mkdir {}: {e}", dir.display()))?;
    let ext = if format == "jpg" { "jpg" } else { "png" };
    let path = settings::build_filename(&dir, ext);
    save_image_to_path(img, &path)?;
    Ok(path)
}

// ---------------------------------------------------------------------------
// Overlay (area / window picker)
// ---------------------------------------------------------------------------

fn open_overlay(ui: &MainWindow, mode: i32, req: CaptureRequest) {
    ui.hide().ok();
    let weak = ui.as_weak();
    slint::Timer::single_shot(Duration::from_millis(150), move || {
        let Some(ui) = weak.upgrade() else { return };
        let res = (|| -> Result<(capture::X11, RgbaImage, Vec<WinInfo>), String> {
            let x = capture::X11::connect()?;
            let full = x.capture_root(false)?;
            let wins = if mode == 2 { x.list_windows() } else { vec![] };
            Ok((x, full, wins))
        })();
        match res {
            Ok((x, full, wins)) => {
                let (w, h) = (x.width, x.height);
                {
                    let mut st = state();
                    st.overlay = Some(OverlayState {
                        mode,
                        full: full.clone(),
                        screen_w: w,
                        screen_h: h,
                        rect: None,
                        windows: wins,
                        hover: None,
                        dragging: false,
                        start: (0.0, 0.0),
                        direct_ocr: req.direct_ocr,
                        opened: std::time::Instant::now(),
                    });
                }
                ui.set_win_w(0.0);
                ui.set_win_h(0.0);
                ui.set_win_w(w as f32);
                ui.set_win_h(h as f32);
                ui.set_overlay_image(slint_image(&full));
                ui.set_overlay_mode(mode);
                ui.set_overlay_has_hole(false);
                ui.set_overlay_selecting(false);
                ui.set_overlay_size("".into());
                ui.set_overlay_hint(overlay_base_hint(mode, req.direct_ocr).into());
                ui.set_view(3);
                ui.show().ok();
                ui.window()
                    .set_position(slint::PhysicalPosition::new(0, 0));
                capture::make_fullscreen(ui.window(), true, w, h);
                capture::raise_above(ui.window());
                ui.invoke_request_focus();
                ensure_focus(&ui, 10, false);
            }
            Err(e) => {
                {
                    let mut st = state();
                    st.capture_busy = false;
                    st.pending = None;
                    st.overlay = None;
                }
                ui.set_busy(false);
                leave_overlay_window(&ui);
                if req.from_home {
                    show_sheet_ui(&ui, 0);
                }
                set_toast(&ui, short_line(&e, 70), true);
                notify_done();
            }
        }
    });
}

fn overlay_base_hint(mode: i32, direct_ocr: bool) -> String {
    if mode == 1 {
        "Drag to select an area  ·  Esc or right-click to cancel".into()
    } else if direct_ocr {
        "Click a window to copy its text  ·  Esc or right-click to cancel".into()
    } else {
        "Click a window to capture  ·  Esc or right-click to cancel".into()
    }
}

fn leave_overlay_window(ui: &MainWindow) {
    ui.hide().ok();
    capture::make_fullscreen(ui.window(), false, 0, 0);
    ui.set_win_w(WIN_W);
    ui.set_win_h(WIN_H);
    ui.set_view(0);
    ui.set_overlay_image(slint::Image::default());
}

fn drag_rect(start: (f32, f32), cur: (f32, f32), sw: u32, sh: u32) -> Rect {
    let x0 = start.0.clamp(0.0, sw as f32);
    let y0 = start.1.clamp(0.0, sh as f32);
    let x1 = cur.0.clamp(0.0, sw as f32);
    let y1 = cur.1.clamp(0.0, sh as f32);
    let rx = x0.min(x1).round() as i32;
    let ry = y0.min(y1).round() as i32;
    let rw = (x1 - x0).abs().round() as u32;
    let rh = (y1 - y0).abs().round() as u32;
    Rect {
        x: rx,
        y: ry,
        w: rw.min(sw.saturating_sub(rx as u32)),
        h: rh.min(sh.saturating_sub(ry as u32)),
    }
}

fn apply_overlay_rect(ui: &MainWindow, rect: Rect, selecting: bool) {
    ui.set_hole_x(rect.x as f32);
    ui.set_hole_y(rect.y as f32);
    ui.set_hole_w(rect.w as f32);
    ui.set_hole_h(rect.h as f32);
    ui.set_overlay_has_hole(true);
    ui.set_overlay_selecting(selecting);
    if rect.w > 0 && rect.h > 0 {
        ui.set_overlay_size(format!("{} × {}", rect.w, rect.h).into());
    } else {
        ui.set_overlay_size("".into());
    }
}

fn overlay_moved(ui: &MainWindow, x: f32, y: f32) {
    let mut st = state();
    let Some(ov) = st.overlay.as_mut() else {
        return;
    };
    // The toolkit can deliver a synthetic pointer-move with coordinates
    // relative to the old 456x584 sheet right after the window is resized to
    // fullscreen; ignore those first moments so no random window is
    // highlighted until the pointer actually moves.
    if ov.opened.elapsed() < Duration::from_millis(220) {
        return;
    }
    if ov.mode == 1 {
        if !ov.dragging {
            return;
        }
        let rect = drag_rect(ov.start, (x, y), ov.screen_w, ov.screen_h);
        ov.rect = Some(rect);
        drop(st);
        apply_overlay_rect(ui, rect, true);
    } else {
        let idx = ov
            .windows
            .iter()
            .rposition(|w| w.rect.contains(x as i32, y as i32));
        if idx != ov.hover {
            ov.hover = idx;
            let rect = idx.map(|i| ov.windows[i].rect);
            let title = idx.map(|i| ov.windows[i].title.clone()).unwrap_or_default();
            ov.rect = rect;
            let direct = ov.direct_ocr;
            let mode = ov.mode;
            drop(st);
            match rect {
                Some(r) => {
                    apply_overlay_rect(ui, r, false);
                    let hint = format!(
                        "{} «{}»  ·  Esc cancels",
                        if direct { "Copy text from" } else { "Capture" },
                        truncate_title(&title, 42)
                    );
                    ui.set_overlay_hint(hint.into());
                }
                None => {
                    ui.set_overlay_has_hole(false);
                    ui.set_overlay_selecting(false);
                    ui.set_overlay_size("".into());
                    ui.set_overlay_hint(overlay_base_hint(mode, direct).into());
                }
            }
        }
    }
}

fn overlay_pressed(ui: &MainWindow, x: f32, y: f32) {
    let mut st = state();
    let Some(ov) = st.overlay.as_mut() else {
        return;
    };
    if ov.mode == 1 {
        ov.dragging = true;
        ov.start = (x, y);
        ov.rect = None;
        drop(st);
        ui.set_overlay_has_hole(false);
        ui.set_overlay_selecting(true);
        ui.set_overlay_size("".into());
    }
}

fn overlay_released(ui: &MainWindow, x: f32, y: f32) {
    let mut st = state();
    let Some(ov) = st.overlay.as_mut() else {
        return;
    };
    if ov.mode == 1 {
        if !ov.dragging {
            return;
        }
        ov.dragging = false;
        let rect = drag_rect(ov.start, (x, y), ov.screen_w, ov.screen_h);
        if rect.w >= 6 && rect.h >= 6 {
            ov.rect = Some(rect);
            drop(st);
            let label = "Area".to_string();
            finalize_overlay(ui, rect, label);
        } else {
            ov.rect = None;
            drop(st);
            ui.set_overlay_has_hole(false);
            ui.set_overlay_selecting(false);
            ui.set_overlay_size("".into());
        }
    } else {
        let hit = ov
            .windows
            .iter()
            .rev()
            .find(|w| w.rect.contains(x as i32, y as i32))
            .cloned();
        if let Some(w) = hit {
            let label = format!("Window · {}", truncate_title(&w.title, 36));
            drop(st);
            finalize_overlay(ui, w.rect, label);
        }
    }
}

fn finalize_overlay(ui: &MainWindow, rect: Rect, label: String) {
    let req = {
        let mut st = state();
        if st.overlay.take().is_none() {
            return;
        }
        st.pending.take()
    };
    leave_overlay_window(ui);
    let Some(req) = req else {
        let mut st = state();
        st.capture_busy = false;
        ui.set_busy(false);
        return;
    };
    spawn_capture_worker(CaptureKind::Rect(rect, label), req);
}

fn overlay_cancelled(ui: &MainWindow) {
    let (req, had_overlay) = {
        let mut st = state();
        let had = st.overlay.take().is_some();
        st.capture_busy = false;
        (st.pending.take(), had)
    };
    if !had_overlay {
        return;
    }
    leave_overlay_window(ui);
    ui.set_busy(false);
    let from_home = req.as_ref().map(|r| r.from_home).unwrap_or(true);
    if from_home {
        show_sheet_ui(ui, 0);
    }
    notify_done();
}

// ---------------------------------------------------------------------------
// Editor actions
// ---------------------------------------------------------------------------

fn crop_current(ui: &MainWindow, nx: f32, ny: f32, nw: f32, nh: f32) {
    if nw <= 0.0 || nh <= 0.0 {
        return;
    }
    let mut st = state();
    let Some(img) = st.current.clone() else {
        return;
    };
    let w = img.width() as f32;
    let h = img.height() as f32;
    let x = (nx.clamp(0.0, 1.0) * w).round().clamp(0.0, w - 1.0) as u32;
    let y = (ny.clamp(0.0, 1.0) * h).round().clamp(0.0, h - 1.0) as u32;
    let cw = (nw.clamp(0.0, 1.0) * w).round().max(1.0) as u32;
    let ch = (nh.clamp(0.0, 1.0) * h).round().max(1.0) as u32;
    let cw = cw.min(img.width() - x).max(2);
    let ch = ch.min(img.height() - y).max(2);
    let cropped = imageops::crop_imm(&img, x, y, cw, ch).to_image();
    st.undo.push(img);
    st.current = Some(cropped);
    st.ocr_text.clear();
    st.ocr_seq = st.ocr_seq.wrapping_add(1);
    drop(st);
    {
        let st = state();
        sync_editor(ui, &st);
    }
    reset_ocr_ui(ui);
}

fn undo_crop(ui: &MainWindow) {
    let mut st = state();
    let Some(prev) = st.undo.pop() else {
        return;
    };
    st.current = Some(prev);
    st.ocr_seq = st.ocr_seq.wrapping_add(1);
    drop(st);
    let st = state();
    sync_editor(ui, &st);
    reset_ocr_ui(ui);
}

// ---------------------------------------------------------------------------
// Engine actions
// ---------------------------------------------------------------------------

fn engine_action(ui: &MainWindow, idx: usize) {
    if idx >= ENGINES.len() {
        return;
    }
    let (status, present) = {
        let st = state();
        (st.engines[idx].status, st.engines[idx].status == 2)
    };
    if status == 1 {
        return;
    }
    if present {
        ocr::remove(idx);
        {
            let mut st = state();
            st.engines[idx].status = 0;
            st.engines[idx].progress = 0.0;
            st.engines[idx].detail = ocr::detail_text(idx);
            push_engines(ui, &st);
        }
        set_toast(ui, format!("{} model removed", ENGINES[idx].short), false);
        return;
    }
    {
        let mut st = state();
        st.engines[idx].status = 1;
        st.engines[idx].progress = 0.0;
        st.engines[idx].detail = "Starting download…".into();
        push_engines(ui, &st);
    }
    std::thread::spawn(move || {
        let res = ocr::install(idx, &mut |p, msg| {
            {
                let mut st = state();
                st.engines[idx].status = 1;
                st.engines[idx].progress = p;
                st.engines[idx].detail = msg.clone();
            }
            invoke_ui(move |ui| {
                let st = state();
                push_engines(&ui, &st);
            });
        });
        let (status, detail) = match res {
            Ok(_) if ocr::model_present(idx) => (2, ocr::detail_text(idx)),
            Ok(_) => (3, "Download finished but model files are incomplete".to_string()),
            Err(e) => (3, e),
        };
        {
            let mut st = state();
            st.engines[idx].status = status;
            st.engines[idx].progress = if status == 2 { 1.0 } else { 0.0 };
            st.engines[idx].detail = detail.clone();
        }
        invoke_ui(move |ui| {
            {
                let st = state();
                push_engines(&ui, &st);
            }
            if status == 3 {
                set_toast(&ui, format!("Download failed: {}", short_line(&detail, 56)), true);
            } else {
                set_toast(&ui, format!("{} is ready", ENGINES[idx].short), false);
            }
        });
    });
}

fn select_engine(ui: &MainWindow, idx: usize) {
    if idx >= ENGINES.len() {
        return;
    }
    {
        let mut st = state();
        st.settings.engine = ENGINES[idx].id.to_string();
        settings::save_settings(&st.settings);
        push_engines(ui, &st);
    }
}

// ---------------------------------------------------------------------------
// Commands (socket / hotkey / CLI)
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
struct DaemonCmd {
    action: String, // toggle / open / settings / capture / quit
    #[serde(default)]
    mode: Option<i32>, // 0 screen, 1 area, 2 select-window, 3 monitor, 4 active window
    #[serde(default)]
    monitor: Option<usize>,
    #[serde(default)]
    ocr: Option<bool>,
    #[serde(default)]
    engine: Option<String>,
    #[serde(default)]
    clipboard: bool,
    #[serde(default)]
    file: Option<String>,
    #[serde(default)]
    delay: Option<i32>,
    #[serde(default)]
    pointer: Option<bool>,
    #[serde(default)]
    interactive: bool,
    /// CLI clients wait for a "done" line after the capture completes.
    #[serde(default)]
    sync: bool,
}

fn handle_toggle(ui: &MainWindow) {
    let mapped = capture::window_mapped(ui.window()).unwrap_or_else(|| ui.window().is_visible());
    if std::env::var_os("WIN_SNAP_DEBUG_FOCUS").is_some() {
        eprintln!("win-snap: handle_toggle mapped={mapped} is_visible={}", ui.window().is_visible());
    }
    if mapped {
        hide_to_daemon(ui);
    } else {
        open_home(ui);
    }
}

fn build_cli_request(cmd: &DaemonCmd) -> CaptureRequest {
    let mut st = state();
    let direct_ocr = cmd.ocr.unwrap_or(false);
    if let Some(id) = &cmd.engine {
        st.settings.engine = ENGINES[ocr::index_of(id)].id.to_string();
        settings::save_settings(&st.settings);
    }
    let mode = cmd.mode.unwrap_or(0);
    CaptureRequest {
        mode,
        monitor: cmd.monitor,
        direct_ocr,
        image_clipboard: cmd.clipboard && !direct_ocr,
        file: cmd.file.clone(),
        delay: cmd.delay.unwrap_or(st.settings.delay),
        include_pointer: cmd.pointer.unwrap_or(st.settings.include_pointer),
        engine: engine_idx(&st),
        from_home: false,
        hide_after: direct_ocr || cmd.clipboard || cmd.file.is_some(),
        autosave: false,
        copy_on_save: st.settings.copy_on_save || cmd.clipboard,
        save_dir: st.settings.save_dir.clone(),
        format: st.settings.format.clone(),
    }
}

fn handle_daemon_cmd(ui: &MainWindow, cmd: DaemonCmd) {
    match cmd.action.as_str() {
        "toggle" => handle_toggle(ui),
        "open" => {
            if let Some(m) = cmd.mode {
                if (0..=3).contains(&m) {
                    let mut st = state();
                    if !(m == 3 && ui.get_monitor_count() <= 1) {
                        st.settings.mode = m;
                        settings::save_settings(&st.settings);
                    }
                }
            }
            {
                let st = state();
                sync_settings_to_ui(ui, &st);
            }
            open_home(ui);
        }
        "settings" => open_settings(ui, 0),
        "capture" => {
            if cmd.interactive {
                if let Some(m) = cmd.mode {
                    if (0..=3).contains(&m) {
                        let mut st = state();
                        st.settings.mode = m;
                        settings::save_settings(&st.settings);
                    }
                }
                open_home(ui);
            } else {
                if ui.window().is_visible() {
                    ui.hide().ok();
                }
                let req = build_cli_request(&cmd);
                // Reset any previous editor state before a CLI capture.
                {
                    let mut st = state();
                    st.overlay = None;
                    st.pending = None;
                    st.capture_busy = false;
                }
                ui.set_view(0);
                ui.set_win_w(WIN_W);
                ui.set_win_h(WIN_H);
                begin_capture_request(ui, req);
            }
        }
        "quit" => {
            settings_quit(ui);
        }
        _ => {}
    }
}

fn settings_quit(ui: &MainWindow) {
    let _ = ui;
    let _ = ocr::visionpsy2::stop_server();
    let _ = slint::quit_event_loop();
}

fn spawn_socket_listener(listener: UnixListener) {
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut line = String::new();
            let cloned = match stream.try_clone() {
                Ok(c) => c,
                Err(_) => continue,
            };
            if BufReader::new(cloned).read_line(&mut line).is_err() {
                continue;
            }
            let Ok(cmd) = serde_json::from_str::<DaemonCmd>(line.trim()) else {
                let _ = stream.write_all(b"err\n");
                continue;
            };
            let wait = if cmd.action == "capture" && !cmd.interactive && cmd.sync {
                Some(register_done_waiter())
            } else {
                None
            };
            let _ = stream.write_all(b"ok\n");
            let _ = stream.flush();
            let cmd_for_ui = cmd.clone();
            invoke_ui(move |ui| handle_daemon_cmd(&ui, cmd_for_ui));
            if let Some(rx) = wait {
                let reply = match rx.recv_timeout(Duration::from_secs(900)) {
                    Ok(_) => b"done\n".as_slice(),
                    Err(_) => b"timeout\n".as_slice(),
                };
                let _ = stream.write_all(reply);
                let _ = stream.flush();
            }
        }
    });
}

fn send_cmd_to_running(cmd: &DaemonCmd) -> bool {
    let sock = settings::runtime_sock();
    let Ok(mut stream) = UnixStream::connect(&sock) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(1500)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
    let Ok(line) = serde_json::to_string(cmd) else {
        return false;
    };
    if writeln!(stream, "{line}").is_err() {
        return false;
    }
    let _ = stream.flush();
    let mut resp = String::new();
    let mut reader = BufReader::new(stream);
    if !matches!(reader.read_line(&mut resp), Ok(n) if n > 0 && resp.trim() == "ok") {
        return false;
    }
    if cmd.action == "capture" && !cmd.interactive && cmd.sync {
        let _ = reader.get_ref().set_read_timeout(Some(Duration::from_secs(920)));
        let mut done = String::new();
        let ok = matches!(reader.read_line(&mut done), Ok(n) if n > 0 && done.trim() == "done");
        if !ok {
            eprintln!("win-snap: capture did not complete");
            std::process::exit(1);
        }
    }
    true
}

// ---------------------------------------------------------------------------
// CLI parsing
// ---------------------------------------------------------------------------

struct Cli {
    cmd: Option<DaemonCmd>,
    no_hotkey: bool,
    show_help: bool,
    show_version: bool,
}

fn parse_cli(args: &[String]) -> Result<Cli, String> {
    let mut action: Option<String> = None;
    let mut capture = false;
    let mut mode: Option<i32> = None;
    let mut monitor: Option<usize> = None;
    let mut ocr: Option<bool> = None;
    let mut engine: Option<String> = None;
    let mut clipboard = false;
    let mut file: Option<String> = None;
    let mut delay: Option<i32> = None;
    let mut pointer: Option<bool> = None;
    let mut interactive = false;
    let mut no_hotkey = false;
    let mut show_help = false;
    let mut show_version = false;

    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        let next = |i: &mut usize, name: &str| -> Result<String, String> {
            *i += 1;
            args.get(*i)
                .cloned()
                .ok_or_else(|| format!("{name} requires a value"))
        };
        match a {
            "-h" | "--help" => show_help = true,
            "-V" | "--version" => show_version = true,
            "--toggle" => action = Some("toggle".into()),
            "--open" | "--show" => action = Some("open".into()),
            "--settings" | "--preferences" => action = Some("settings".into()),
            "--quit" | "--exit" => action = Some("quit".into()),
            "--no-hotkey" => no_hotkey = true,
            "--capture" => capture = true,
            "-a" | "--area" => {
                capture = true;
                mode = Some(1);
            }
            "--select-window" => {
                capture = true;
                mode = Some(2);
            }
            "-w" | "--window" => {
                capture = true;
                mode = Some(4);
            }
            "-s" | "--screen" | "--fullscreen" => {
                capture = true;
                mode = Some(0);
            }
            "-m" | "--monitor" => {
                capture = true;
                mode = Some(3);
                let v = next(&mut i, "--monitor")?;
                monitor = Some(v.parse().map_err(|_| "--monitor expects a number".to_string())?);
            }
            "--ocr" | "--copy-text" => {
                ocr = Some(true);
            }
            "-e" | "--engine" => {
                let v = next(&mut i, "--engine")?;
                if !ENGINES.iter().any(|e| e.id == v) {
                    return Err(format!(
                        "unknown engine '{v}' (expected one of: tess-accurate, mirage, visionpsy2-490m)"
                    ));
                }
                engine = Some(v);
            }
            "-c" | "--clipboard" => clipboard = true,
            "-f" | "--file" => {
                file = Some(next(&mut i, "--file")?);
            }
            "-d" | "--delay" => {
                let v = next(&mut i, "--delay")?;
                delay = Some(v.parse().map_err(|_| "--delay expects seconds".to_string())?);
            }
            "-p" | "--include-pointer" | "--pointer" => pointer = Some(true),
            "-i" | "--interactive" => interactive = true,
            other => return Err(format!("unknown argument '{other}' (try --help)")),
        }
        i += 1;
    }

    let capture_invoked = capture
        || ocr.is_some()
        || clipboard
        || file.is_some()
        || engine.is_some()
        || delay.is_some()
        || pointer.is_some()
        || monitor.is_some();

    let cmd = if let Some(act) = action {
        Some(DaemonCmd {
            action: act,
            ..Default::default()
        })
    } else if interactive {
        Some(DaemonCmd {
            action: "capture".into(),
            mode,
            monitor,
            ocr,
            engine,
            clipboard,
            file,
            delay,
            pointer,
            interactive: true,
            sync: false,
        })
    } else if capture_invoked {
        Some(DaemonCmd {
            action: "capture".into(),
            mode: Some(mode.unwrap_or(0)),
            monitor,
            ocr: Some(ocr.unwrap_or(false)),
            engine,
            clipboard,
            file,
            delay,
            pointer,
            interactive: false,
            sync: true,
        })
    } else {
        None
    };

    Ok(Cli {
        cmd,
        no_hotkey,
        show_help,
        show_version,
    })
}

const HELP: &str = "\
win-snap — minimal screenshot widget with local OCR/VLM text copy

USAGE:
  win-snap                      Start the background daemon (Super+Shift+S hotkey)
  win-snap --toggle             Show / hide the capture sheet (bind this on Wayland)
  win-snap --settings           Open the settings sheet

CAPTURE (Linux Mint cinnamon-screenshot compatible flags):
  -a, --area                    Grab a selected area (interactive drag)
      --select-window           Pick a window to grab (click)
  -w, --window                  Grab the active window
  -s, --screen, --fullscreen    Grab the whole screen (all monitors)
  -m, --monitor N               Grab monitor N (0-based)
  -d, --delay SECONDS           Delay before grabbing
  -p, --include-pointer         Include the mouse pointer
  -i, --interactive             Open the capture sheet instead of grabbing at once
  -c, --clipboard               Copy the image to the clipboard when done
  -f, --file PATH               Save straight to PATH instead of opening the editor

OCR / VLM (100% local):
  -o, --ocr                     Run OCR on the capture and copy the text directly
  -e, --engine ID               tess-accurate | mirage | visionpsy2-490m

OTHER:
      --quit                    Stop the background daemon
      --no-hotkey               Do not grab Super+Shift+S on X11
  -V, --version                 Print version
  -h, --help                    Show this help
";

// ---------------------------------------------------------------------------
// main
// ---------------------------------------------------------------------------


/// Xfce's xfsettingsd takes an active grab whenever Super is pressed and
/// dispatches Super shortcuts itself, so a passive XGrabKey on root never
/// fires there. Register `<Super><Shift>s -> win-snap --toggle` through
/// xfconf (like our other widget does for its hotkey), guarded so an
/// existing user binding is never overwritten.
fn ensure_desktop_shortcut() -> bool {
    let is_xfce = std::env::var("XDG_CURRENT_DESKTOP")
        .map(|v| v.to_ascii_uppercase().contains("XFCE"))
        .unwrap_or(false)
        || std::process::Command::new("pgrep")
            .args(["-x", "xfce4-session"])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
    if !is_xfce {
        return false;
    }
    if std::process::Command::new("xfconf-query")
        .arg("--version")
        .output()
        .map(|o| !o.status.success())
        .unwrap_or(true)
    {
        return false;
    }
    let prop = "/commands/custom/<Super><Shift>s";
    let channel = "xfce4-keyboard-shortcuts";
    let exec = std::env::var("APPIMAGE")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .or_else(|| {
            std::env::current_exe()
                .ok()
                .map(|p| p.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "win-snap".to_string());
    let cmd = format!("{exec} --toggle");
    let existing = std::process::Command::new("xfconf-query")
        .args(["-c", channel, "-p", prop])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    if !existing.is_empty() {
        if existing.contains("win-snap") {
            if existing == cmd {
                eprintln!("win-snap: using Xfce keyboard shortcut <Super><Shift>s: {existing}");
                return true;
            }
            // Keep the binding pointing at the currently running binary
            // (e.g. after switching between ~/.local/bin, the .deb or an AppImage).
            let updated = std::process::Command::new("xfconf-query")
                .args(["-c", channel, "-p", prop, "-s", &cmd])
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if updated {
                eprintln!("win-snap: updated Xfce shortcut <Super><Shift>s -> {cmd}");
            } else {
                eprintln!("win-snap: using Xfce keyboard shortcut <Super><Shift>s: {existing}");
            }
            return true;
        }
        eprintln!("win-snap: Xfce shortcut <Super><Shift>s is already bound to: {existing}");
        return false;
    }
    let ok = std::process::Command::new("xfconf-query")
        .args(["-c", channel, "-p", prop, "-n", "-t", "string", "-s", &cmd])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if ok {
        eprintln!("win-snap: registered Super+Shift+S in Xfce keyboard shortcuts");
    } else {
        eprintln!("win-snap: could not register Xfce shortcut; bind `win-snap --toggle` manually");
    }
    ok
}

fn main() {
    // Match the 456x584 physical-pixel layout on X11: winit otherwise
    // scales the whole UI by Xft.dpi/96 (e.g. 1.104 at Xft.dpi=106), making
    // the sheet 505x645 and breaking 1:1 overlay/capture coordinates. Users
    // who explicitly want HiDPI scaling can still set WINIT_X11_SCALE_FACTOR.
    if std::env::var_os("WINIT_X11_SCALE_FACTOR").is_none()
        && std::env::var_os("WAYLAND_DISPLAY").is_none()
        && std::env::var_os("DISPLAY").is_some()
    {
        std::env::set_var("WINIT_X11_SCALE_FACTOR", "1");
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cli = match parse_cli(&args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("win-snap: {e}");
            std::process::exit(2);
        }
    };
    if cli.show_help {
        print!("{HELP}");
        return;
    }
    if cli.show_version {
        println!("win-snap {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    // Client path: forward to an already running daemon.
    if let Some(cmd) = &cli.cmd {
        if send_cmd_to_running(cmd) {
            return;
        }
        if cmd.action == "quit" {
            // No daemon running: nothing to stop.
            return;
        }
    }

    // Daemon startup: bind the control socket first (single instance).
    let sock = settings::runtime_sock();
    if let Some(parent) = sock.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let listener = match UnixListener::bind(&sock) {
        Ok(l) => l,
        Err(_) => {
            if let Some(cmd) = &cli.cmd {
                if send_cmd_to_running(cmd) {
                    return;
                }
            }
            let _ = std::fs::remove_file(&sock);
            match UnixListener::bind(&sock) {
                Ok(l) => l,
                Err(e) => {
                    eprintln!("win-snap: cannot bind control socket {sock:?}: {e}");
                    std::process::exit(1);
                }
            }
        }
    };

    let settings = settings::load_settings();
    let app = AppState {
        settings,
        engines: init_engine_ui(),
        current: None,
        undo: Vec::new(),
        source: String::new(),
        ocr_busy: false,
        ocr_text: String::new(),
        clip_text: String::new(),
        ocr_seq: 0,
        settings_return_view: 0,
        overlay: None,
        pending: None,
        capture_busy: false,
    };
    let _ = STATE.set(Mutex::new(app));

    let _ = slint::set_xdg_app_id("win-snap");

    let ui = MainWindow::new().expect("failed to create win-snap window");
    let _ = UI_WEAK.set(ui.as_weak());

    ui.set_version_label(env!("CARGO_PKG_VERSION").into());
    ui.set_manual_move(
        std::env::var_os("DISPLAY").is_some() && std::env::var_os("WAYLAND_DISPLAY").is_none(),
    );
    {
        let st = state();
        let mons = capture::monitor_rects().len().max(1);
        ui.set_monitor_count(mons as i32);
        sync_settings_to_ui(&ui, &st);
        push_engines(&ui, &st);
    }
    reset_sel(&ui);
    reset_ocr_ui(&ui);

    wire_ui(&ui);

    // Control socket listener.
    spawn_socket_listener(listener);

    // Initial CLI command (if we started as a client without a daemon).
    if let Some(cmd) = cli.cmd.clone() {
        let hides = cmd.action == "capture"
            && !cmd.interactive
            && (cmd.ocr == Some(true) || cmd.clipboard || cmd.file.is_some());
        EXIT_AFTER_DONE.store(hides, Ordering::SeqCst);
        let weak = ui.as_weak();
        slint::Timer::single_shot(Duration::from_millis(60), move || {
            if let Some(ui) = weak.upgrade() {
                handle_daemon_cmd(&ui, cmd);
            }
        });
    } else if !state().settings.onboarded {
        // First run: show the one-time welcome / setup screen.
        let weak = ui.as_weak();
        slint::Timer::single_shot(Duration::from_millis(120), move || {
            if let Some(ui) = weak.upgrade() {
                if !state().settings.onboarded {
                    open_home(&ui);
                }
            }
        });
    }

    // Super+Shift+S hotkey (X11 only). On Xfce also register the shortcut in
    // xfconf because xfsettingsd owns Super-key grabs there. Always attempt our
    // own root grab as well: if xfsettingsd already grabbed the combo the grab
    // fails harmlessly and its xfconf command (`win-snap --toggle`) drives this
    // daemon; if xfsettingsd has not picked the shortcut up yet (e.g. first-run
    // registration racing session startup) the direct grab works immediately.
    if !cli.no_hotkey && !capture::on_wayland() && std::env::var_os("DISPLAY").is_some() {
        let _ = ensure_desktop_shortcut();
        hotkey::spawn_hotkey(|| {
            invoke_ui(|ui| handle_toggle(&ui));
        });
    } else if capture::on_wayland() {
        eprintln!(
            "win-snap: Wayland session — bind `win-snap --toggle` in your desktop's keyboard shortcuts."
        );
    }

    eprintln!(
        "win-snap {} ready ({})",
        env!("CARGO_PKG_VERSION"),
        if capture::on_wayland() { "Wayland" } else { "X11" }
    );

    let loop_result = slint::run_event_loop_until_quit();
    // Keep the strong component handle alive until the event loop returns:
    // otherwise the compiler may drop it at its last use before the loop and
    // every Weak::upgrade() from callbacks/timers/wokers silently fails.
    drop(ui);
    let _ = loop_result;
    let _ = ocr::visionpsy2::stop_server();
    let _ = std::fs::remove_file(&sock);
}

// ---------------------------------------------------------------------------
// UI callback wiring
// ---------------------------------------------------------------------------

fn wire_ui(ui: &MainWindow) {
    let ui_weak = ui.as_weak();

    // Drag
    {
        let weak = ui_weak.clone();
        ui.on_drag_started(move || {
            if let Some(ui) = weak.upgrade() {
                if let Some((px, py)) = capture::pointer_pos() {
                    let pos = ui.window().position();
                    if let Ok(mut g) = MOVE_DRAG.lock() {
                        *g = Some((px, py, pos.x, pos.y));
                    }
                }
            }
        });
    }
    {
        let weak = ui_weak.clone();
        ui.on_drag_moved(move || {
            if let Some(ui) = weak.upgrade() {
                let start = MOVE_DRAG.lock().ok().and_then(|g| *g);
                if let Some((px0, py0, wx0, wy0)) = start {
                    if let Some((px, py)) = capture::pointer_pos() {
                        let next = slint::PhysicalPosition::new(wx0 + px - px0, wy0 + py - py0);
                        ui.window().set_position(next);
                        if let Ok(mut g) = LAST_POS.lock() {
                            *g = Some(next);
                        }
                    }
                }
            }
        });
    }

    // Close / hide
    {
        let weak = ui_weak.clone();
        ui.on_close_requested(move || {
            if let Some(ui) = weak.upgrade() {
                hide_to_daemon(&ui);
            }
        });
    }
    {
        let weak = ui_weak.clone();
        ui.on_back_requested(move || {
            if let Some(ui) = weak.upgrade() {
                {
                    let mut st = state();
                    st.current = None;
                    st.undo.clear();
                    st.ocr_seq = st.ocr_seq.wrapping_add(1);
                    st.ocr_busy = false;
                    st.ocr_text.clear();
                }
                let clip = clipboard::get_text().unwrap_or_default();
                {
                    let mut st = state();
                    st.clip_text = clip.clone();
                }
                ui.set_busy(false);
                ui.set_view(0);
                ui.set_status_line("".into());
                ui.set_clip_text(clip.into());
                ui.set_clip_scroll_y(0.0);
                reset_sel(&ui);
                reset_ocr_ui(&ui);
                ui.set_img_w(0);
                ui.set_img_h(0);
                ui.set_can_undo(false);
                ui.invoke_request_focus();
            }
        });
    }

    // Settings open / close
    {
        let weak = ui_weak.clone();
        ui.on_settings_opened(move || {
            if let Some(ui) = weak.upgrade() {
                let cur = ui.get_view();
                let back = if cur == 1 { 1 } else { 0 };
                open_settings(&ui, back);
            }
        });
    }
    {
        let weak = ui_weak.clone();
        ui.on_settings_closed(move || {
            if let Some(ui) = weak.upgrade() {
                let back = {
                    let st = state();
                    if st.settings_return_view == 0 && !st.settings.onboarded {
                        4
                    } else {
                        st.settings_return_view
                    }
                };
                ui.set_view(back);
                ui.invoke_request_focus();
            }
        });
    }

    // Home controls: clicking one of the four capture options executes it.
    {
        let weak = ui_weak.clone();
        ui.on_capture_requested(move |mode| {
            if let Some(ui) = weak.upgrade() {
                let m = mode.clamp(0, 3);
                let req = {
                    let mut st = state();
                    if st.capture_busy || st.ocr_busy {
                        return;
                    }
                    if m == 3 && ui.get_monitor_count() <= 1 {
                        return;
                    }
                    st.settings.mode = m;
                    settings::save_settings(&st.settings);
                    let s = &st.settings;
                    CaptureRequest {
                        mode: m,
                        monitor: None,
                        direct_ocr: s.ocr_mode,
                        image_clipboard: false,
                        file: None,
                        delay: s.delay,
                        include_pointer: s.include_pointer,
                        engine: engine_idx(&st),
                        from_home: true,
                        hide_after: false,
                        autosave: s.autosave,
                        copy_on_save: s.copy_on_save,
                        save_dir: s.save_dir.clone(),
                        format: s.format.clone(),
                    }
                };
                ui.set_status_line("".into());
                begin_capture_request(&ui, req);
            }
        });
    }
    {
        let weak = ui_weak.clone();
        ui.on_onboarding_done(move || {
            if let Some(ui) = weak.upgrade() {
                {
                    let mut st = state();
                    st.settings.onboarded = true;
                    settings::save_settings(&st.settings);
                }
                open_home(&ui);
            }
        });
    }
    {
        let weak = ui_weak.clone();
        ui.on_ocr_toggled(move |v| {
            if let Some(ui) = weak.upgrade() {
                {
                    let mut st = state();
                    st.settings.ocr_mode = v;
                    settings::save_settings(&st.settings);
                }
                ui.set_ocr_mode(v);
            }
        });
    }
    {
        let weak = ui_weak.clone();
        ui.on_pointer_toggled(move |v| {
            if let Some(ui) = weak.upgrade() {
                {
                    let mut st = state();
                    st.settings.include_pointer = v;
                    settings::save_settings(&st.settings);
                }
                ui.set_include_pointer(v);
            }
        });
    }
    {
        let weak = ui_weak.clone();
        ui.on_delay_selected(move |i| {
            if let Some(ui) = weak.upgrade() {
                let idx = i.clamp(0, 3) as usize;
                {
                    let mut st = state();
                    st.settings.delay = DELAYS[idx];
                    settings::save_settings(&st.settings);
                }
                ui.set_delay_index(idx as i32);
            }
        });
    }
    {
        let weak = ui_weak.clone();
        ui.on_engine_selected(move |i| {
            if let Some(ui) = weak.upgrade() {
                if i >= 0 && (i as usize) < ENGINES.len() {
                    select_engine(&ui, i as usize);
                }
            }
        });
    }
    {
        let weak = ui_weak.clone();
        ui.on_engine_action(move |i| {
            if let Some(ui) = weak.upgrade() {
                if i >= 0 && (i as usize) < ENGINES.len() {
                    engine_action(&ui, i as usize);
                }
            }
        });
    }

    // Settings controls
    {
        let weak = ui_weak.clone();
        ui.on_autostart_toggled(move |v| {
            if let Some(ui) = weak.upgrade() {
                settings::set_autostart(v);
                ui.set_autostart_enabled(settings::autostart_enabled());
            }
        });
    }
    {
        let weak = ui_weak.clone();
        ui.on_autosave_toggled(move |v| {
            if let Some(ui) = weak.upgrade() {
                let mut st = state();
                st.settings.autosave = v;
                settings::save_settings(&st.settings);
                ui.set_autosave(v);
            }
        });
    }
    {
        let weak = ui_weak.clone();
        ui.on_copy_on_save_toggled(move |v| {
            if let Some(ui) = weak.upgrade() {
                let mut st = state();
                st.settings.copy_on_save = v;
                settings::save_settings(&st.settings);
                ui.set_copy_on_save(v);
            }
        });
    }
    {
        let weak = ui_weak.clone();
        ui.on_format_selected(move |i| {
            if let Some(ui) = weak.upgrade() {
                let idx = i.clamp(0, 1);
                let mut st = state();
                st.settings.format = if idx == 1 { "jpg".into() } else { "png".into() };
                settings::save_settings(&st.settings);
                ui.set_format_index(idx);
            }
        });
    }
    {
        let weak = ui_weak.clone();
        ui.on_save_dir_changed(move |text| {
            if weak.upgrade().is_some() {
                let mut st = state();
                let v = text.to_string();
                if !v.trim().is_empty() && st.settings.save_dir != v {
                    st.settings.save_dir = v;
                    settings::save_settings(&st.settings);
                }
            }
        });
    }
    {
        let weak = ui_weak.clone();
        ui.on_quit_requested(move || {
            if let Some(ui) = weak.upgrade() {
                settings_quit(&ui);
            }
        });
    }

    // Editor actions
    {
        let weak = ui_weak.clone();
        ui.on_crop_requested(move |nx, ny, nw, nh| {
            if let Some(ui) = weak.upgrade() {
                crop_current(&ui, nx, ny, nw, nh);
            }
        });
    }
    {
        let weak = ui_weak.clone();
        ui.on_undo_requested(move || {
            if let Some(ui) = weak.upgrade() {
                undo_crop(&ui);
            }
        });
    }
    {
        let weak = ui_weak.clone();
        ui.on_copy_image_requested(move || {
            if let Some(ui) = weak.upgrade() {
                let img = state().current.clone();
                if let Some(img) = img {
                    if clipboard::set_image(&img) {
                        set_toast(&ui, "Image copied to clipboard", false);
                    } else {
                        set_toast(&ui, "Could not write image to the clipboard", true);
                    }
                }
            }
        });
    }
    {
        let weak = ui_weak.clone();
        ui.on_copy_text_requested(move || {
            if let Some(ui) = weak.upgrade() {
                let (idx, busy) = {
                    let st = state();
                    (engine_idx(&st), st.ocr_busy)
                };
                if !busy {
                    start_ocr_job(&ui, idx, false, true, false);
                }
            }
        });
    }
    {
        let weak = ui_weak.clone();
        ui.on_save_requested(move || {
            if let Some(ui) = weak.upgrade() {
                let (img, dir, format, copy) = {
                    let st = state();
                    (
                        st.current.clone(),
                        st.settings.save_dir.clone(),
                        st.settings.format.clone(),
                        st.settings.copy_on_save,
                    )
                };
                let Some(img) = img else { return };
                match save_image_to_dir(&img, &dir, &format) {
                    Ok(path) => {
                        let name = path
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("screenshot")
                            .to_string();
                        if copy && clipboard::set_image(&img) {
                            set_toast(&ui, format!("Saved & copied · {name}"), false);
                        } else {
                            set_toast(&ui, format!("Saved · {name}"), false);
                        }
                    }
                    Err(e) => {
                        set_toast(&ui, format!("Save failed: {}", short_line(&e, 56)), true);
                    }
                }
            }
        });
    }

    // Overlay callbacks
    {
        let weak = ui_weak.clone();
        ui.on_overlay_moved(move |x, y| {
            if let Some(ui) = weak.upgrade() {
                overlay_moved(&ui, x, y);
            }
        });
    }
    {
        let weak = ui_weak.clone();
        ui.on_overlay_pressed(move |x, y| {
            if let Some(ui) = weak.upgrade() {
                overlay_pressed(&ui, x, y);
            }
        });
    }
    {
        let weak = ui_weak.clone();
        ui.on_overlay_released(move |x, y| {
            if let Some(ui) = weak.upgrade() {
                overlay_released(&ui, x, y);
            }
        });
    }
    {
        let weak = ui_weak.clone();
        ui.on_overlay_cancelled(move || {
            if let Some(ui) = weak.upgrade() {
                overlay_cancelled(&ui);
            }
        });
    }
}
