//! Screen / window capture and X11 window helpers (x11rb, no external tools).

use image::{imageops, RgbaImage};
use std::time::Duration;
use x11rb::connection::Connection;
use x11rb::protocol::randr::ConnectionExt as RandrExt;
use x11rb::protocol::xfixes::ConnectionExt as XfixesExt;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ClientMessageData, ClientMessageEvent, ConfigureWindowAux,
    ConnectionExt as XprotoExt, EventMask, ImageFormat, InputFocus, MapState, StackMode,
    Window as XWindow,
};
use x11rb::rust_connection::RustConnection;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w as i32 && y < self.y + self.h as i32
    }
    pub fn right(&self) -> i32 {
        self.x + self.w as i32
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h as i32
    }
}

#[derive(Clone, Debug)]
pub struct Monitor {
    pub name: String,
    pub rect: Rect,
}

#[derive(Clone, Debug)]
pub struct WinInfo {
    #[allow(dead_code)]
    pub id: u32,
    pub title: String,
    pub rect: Rect,
}

pub fn on_wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some()
}

/// X11 backend only: `None` on Wayland.
pub struct X11 {
    pub conn: RustConnection,
    pub root: XWindow,
    pub width: u32,
    pub height: u32,
}

impl X11 {
    pub fn connect() -> Result<Self, String> {
        let (conn, screen_num) =
            RustConnection::connect(None).map_err(|e| format!("cannot connect to X11: {e:?}"))?;
        let screen = &conn.setup().roots[screen_num];
        let root = screen.root;
        let geom = conn
            .get_geometry(root)
            .map_err(|e| format!("get_geometry: {e:?}"))?
            .reply()
            .map_err(|e| format!("get_geometry reply: {e:?}"))?;
        Ok(Self {
            conn,
            root,
            width: geom.width as u32,
            height: geom.height as u32,
        })
    }

    fn atom(&self, name: &str) -> Option<Atom> {
        self.conn
            .intern_atom(false, name.as_bytes())
            .ok()?
            .reply()
            .ok()
            .map(|r| r.atom)
    }

    /// Grab the whole root window and convert it to RGBA8.
    fn grab_root(&self) -> Result<RgbaImage, String> {
        let reply = self
            .conn
            .get_image(
                ImageFormat::Z_PIXMAP,
                self.root,
                0,
                0,
                self.width as u16,
                self.height as u16,
                !0,
            )
            .map_err(|e| format!("get_image: {e:?}"))?
            .reply()
            .map_err(|e| format!("get_image reply: {e:?}"))?;
        let (w, h) = (self.width as usize, self.height as usize);
        let data = &reply.data;
        let mut rgba = vec![0u8; w * h * 4];
        // Standard X11 truecolour depth 24/32 is BGRX on little-endian.
        if data.len() >= w * h * 4 {
            for (i, px) in data.chunks_exact(4).take(w * h).enumerate() {
                rgba[i * 4] = px[2];
                rgba[i * 4 + 1] = px[1];
                rgba[i * 4 + 2] = px[0];
                rgba[i * 4 + 3] = 255;
            }
        } else if data.len() >= w * h * 3 {
            for (i, px) in data.chunks_exact(3).take(w * h).enumerate() {
                rgba[i * 4] = px[2];
                rgba[i * 4 + 1] = px[1];
                rgba[i * 4 + 2] = px[0];
                rgba[i * 4 + 3] = 255;
            }
        } else {
            return Err("unexpected root image size".into());
        }
        RgbaImage::from_raw(self.width, self.height, rgba)
            .ok_or_else(|| "cannot build root image".to_string())
    }

    /// Composite the X cursor image (Xfixes) onto `img`.
    fn draw_cursor(&self, img: &mut RgbaImage) {
        // XFixes rejects GetCursorImage with BadRequest until the client
        // has negotiated the extension version on this connection.
        let _ = self
            .conn
            .xfixes_query_version(5, 0)
            .map(|c| c.reply());
        let Ok(cookie) = self.conn.xfixes_get_cursor_image() else {
            return;
        };
        let Ok(reply) = cookie.reply() else {
            return;
        };
        let (cw, ch) = (reply.width as i32, reply.height as i32);
        if cw <= 0 || ch <= 0 || reply.cursor_image.len() < (cw * ch) as usize {
            return;
        }
        let ox = reply.x as i32 - reply.xhot as i32;
        let oy = reply.y as i32 - reply.yhot as i32;
        for cy in 0..ch {
            for cx in 0..cw {
                let p = reply.cursor_image[(cy * cw + cx) as usize];
                let a = ((p >> 24) & 0xff) as u32;
                if a == 0 {
                    continue;
                }
                let dx = ox + cx;
                let dy = oy + cy;
                if dx < 0 || dy < 0 || dx >= img.width() as i32 || dy >= img.height() as i32 {
                    continue;
                }
                let (sr, sg, sb) = ((p >> 16) & 0xff, (p >> 8) & 0xff, p & 0xff);
                let dst = img.get_pixel_mut(dx as u32, dy as u32);
                let blend = |s: u32, d: u8| -> u8 {
                    // XFixes cursor pixels are premultiplied ARGB.
                    ((s + (d as u32 * (255 - a)) / 255).min(255)) as u8
                };
                dst[0] = blend(sr, dst[0]);
                dst[1] = blend(sg, dst[1]);
                dst[2] = blend(sb, dst[2]);
                dst[3] = 255;
            }
        }
    }

    pub fn capture_root(&self, include_pointer: bool) -> Result<RgbaImage, String> {
        let mut img = self.grab_root()?;
        if include_pointer {
            self.draw_cursor(&mut img);
        }
        Ok(img)
    }

    pub fn monitors(&self) -> Vec<Monitor> {
        let mut out = Vec::new();
        if let Ok(cookie) = self.conn.randr_get_monitors(self.root, true) {
            if let Ok(reply) = cookie.reply() {
                for m in reply.monitors {
                    let name = self
                        .conn
                        .get_atom_name(m.name)
                        .ok()
                        .and_then(|c| c.reply().ok())
                        .map(|r| String::from_utf8_lossy(&r.name).into_owned())
                        .unwrap_or_else(|| "Monitor".into());
                    if m.width > 0 && m.height > 0 {
                        out.push(Monitor {
                            name,
                            rect: Rect {
                                x: m.x as i32,
                                y: m.y as i32,
                                w: m.width as u32,
                                h: m.height as u32,
                            },
                        });
                    }
                }
            }
        }
        if out.is_empty() {
            out.push(Monitor {
                name: "Screen".into(),
                rect: Rect {
                    x: 0,
                    y: 0,
                    w: self.width,
                    h: self.height,
                },
            });
        }
        out
    }

    pub fn pointer_pos(&self) -> Option<(i32, i32)> {
        let r = self.conn.query_pointer(self.root).ok()?.reply().ok()?;
        Some((r.root_x as i32, r.root_y as i32))
    }

    fn prop(&self, win: XWindow, atom: Atom, ty: Atom) -> Option<Vec<u8>> {
        let r = self
            .conn
            .get_property(false, win, atom, ty, 0, 4096)
            .ok()?
            .reply()
            .ok()?;
        if r.format == 0 {
            None
        } else {
            Some(r.value)
        }
    }

    fn prop_u32(&self, win: XWindow, atom: Atom) -> Vec<u32> {
        let Some(v) = self.prop(win, atom, AtomEnum::ANY.into()) else {
            return vec![];
        };
        v.chunks_exact(4)
            .map(|c| u32::from_ne_bytes([c[0], c[1], c[2], c[3]]))
            .collect()
    }

    fn title_of(&self, win: XWindow, net_wm_name: Option<Atom>) -> String {
        if let Some(a) = net_wm_name {
            if let Some(v) = self.prop(win, a, AtomEnum::ANY.into()) {
                let s = String::from_utf8_lossy(&v).trim().to_string();
                if !s.is_empty() {
                    return s;
                }
            }
        }
        if let Some(v) = self.prop(win, AtomEnum::WM_NAME.into(), AtomEnum::ANY.into()) {
            let s = String::from_utf8_lossy(&v).trim().to_string();
            if !s.is_empty() {
                return s;
            }
        }
        "Window".into()
    }

    fn rect_of_client(&self, win: XWindow, frame_extents: Option<Atom>) -> Option<Rect> {
        let geom = self.conn.get_geometry(win).ok()?.reply().ok()?;
        let tr = self
            .conn
            .translate_coordinates(win, self.root, 0, 0)
            .ok()?
            .reply()
            .ok()?;
        let mut left = 0i32;
        let mut right = 0i32;
        let mut top = 0i32;
        let mut bottom = 0i32;
        if let Some(a) = frame_extents {
            let ext = self.prop_u32(win, a);
            if ext.len() >= 4 {
                left = ext[0] as i32;
                right = ext[1] as i32;
                top = ext[2] as i32;
                bottom = ext[3] as i32;
            }
        }
        Some(Rect {
            x: tr.dst_x as i32 - left,
            y: tr.dst_y as i32 - top,
            w: geom.width as u32 + left as u32 + right as u32,
            h: geom.height as u32 + top as u32 + bottom as u32,
        })
    }

    fn viewable(&self, win: XWindow) -> bool {
        self.conn
            .get_window_attributes(win)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|a| a.map_state == MapState::VIEWABLE && !a.override_redirect)
            .unwrap_or(false)
    }

    /// Top-level application windows in stacking order (bottom first).
    pub fn list_windows(&self) -> Vec<WinInfo> {
        let net_client_list = self.atom("_NET_CLIENT_LIST_STACKING");
        let net_wm_name = self.atom("_NET_WM_NAME");
        let frame_extents = self.atom("_NET_FRAME_EXTENTS");
        let net_wm_pid = self.atom("_NET_WM_PID");
        let net_wm_type = self.atom("_NET_WM_WINDOW_TYPE");
        let skip_types: Vec<Atom> = [
            "_NET_WM_WINDOW_TYPE_DESKTOP",
            "_NET_WM_WINDOW_TYPE_DOCK",
            "_NET_WM_WINDOW_TYPE_NOTIFICATION",
            "_NET_WM_WINDOW_TYPE_TOOLTIP",
            "_NET_WM_WINDOW_TYPE_MENU",
            "_NET_WM_WINDOW_TYPE_DROPDOWN_MENU",
            "_NET_WM_WINDOW_TYPE_POPUP_MENU",
            "_NET_WM_WINDOW_TYPE_SPLASH",
        ]
        .iter()
        .filter_map(|n| self.atom(n))
        .collect();

        let mut ids: Vec<XWindow> = net_client_list
            .and_then(|a| self.prop(self.root, a, AtomEnum::WINDOW.into()))
            .map(|v| {
                v.chunks_exact(4)
                    .map(|c| u32::from_ne_bytes([c[0], c[1], c[2], c[3]]))
                    .collect()
            })
            .unwrap_or_default();
        if ids.is_empty() {
            // No EWMH window manager (e.g. bare Xvfb): use root children.
            if let Ok(cookie) = self.conn.query_tree(self.root) {
                if let Ok(reply) = cookie.reply() {
                    ids = reply.children;
                }
            }
        }

        let my_pid = std::process::id();
        let mut out = Vec::new();
        for id in ids {
            if !self.viewable(id) {
                continue;
            }
            if let Some(pid_atom) = net_wm_pid {
                let pid = self.prop_u32(id, pid_atom);
                if pid.first().copied() == Some(my_pid) {
                    continue;
                }
            }
            if let Some(t) = net_wm_type {
                let types = self.prop_u32(id, t);
                if types.iter().any(|ty| skip_types.contains(ty)) {
                    continue;
                }
            }
            let Some(rect) = self.rect_of_client(id, frame_extents) else {
                continue;
            };
            if rect.w < 24 || rect.h < 24 {
                continue;
            }
            // Clamp to the root window (frame extents may poke off-screen).
            let x0 = rect.x.max(0);
            let y0 = rect.y.max(0);
            let x1 = rect.right().min(self.width as i32);
            let y1 = rect.bottom().min(self.height as i32);
            if x1 - x0 < 16 || y1 - y0 < 16 {
                continue;
            }
            let rect = Rect {
                x: x0,
                y: y0,
                w: (x1 - x0) as u32,
                h: (y1 - y0) as u32,
            };
            out.push(WinInfo {
                id,
                title: self.title_of(id, net_wm_name),
                rect,
            });
        }
        out
    }

    /// The currently active window (or the focused top-level window).
    pub fn active_window(&self) -> Option<WinInfo> {
        let net_active = self.atom("_NET_ACTIVE_WINDOW");
        let net_wm_name = self.atom("_NET_WM_NAME");
        let frame_extents = self.atom("_NET_FRAME_EXTENTS");
        let mut win = net_active
            .and_then(|a| self.prop_u32(self.root, a).first().copied())
            .filter(|w| *w > 1 && self.viewable(*w));
        if win.is_none() {
            // Walk up from the input focus to the top-level child of root.
            let focus = self
                .conn
                .get_input_focus()
                .ok()
                .and_then(|c| c.reply().ok())
                .map(|r| r.focus)
                .unwrap_or(0);
            let mut cur = focus;
            for _ in 0..24 {
                if cur <= 1 || cur == self.root {
                    cur = 0;
                    break;
                }
                let parent = self
                    .conn
                    .query_tree(cur)
                    .ok()
                    .and_then(|c| c.reply().ok())
                    .map(|t| t.parent)
                    .unwrap_or(0);
                if parent == self.root {
                    break;
                }
                if parent == 0 || parent == cur {
                    cur = 0;
                    break;
                }
                cur = parent;
            }
            if cur > 1 {
                win = Some(cur);
            }
        }
        let win = win?;
        let rect = self.rect_of_client(win, frame_extents)?;
        Some(WinInfo {
            id: win,
            title: self.title_of(win, net_wm_name),
            rect,
        })
    }
}

/// Capture the screen (all monitors). Pointer is composited when asked.
pub fn capture_screen(include_pointer: bool) -> Result<RgbaImage, String> {
    let x = X11::connect()?;
    x.capture_root(include_pointer)
}

pub fn monitor_rects() -> Vec<Monitor> {
    X11::connect().map(|x| x.monitors()).unwrap_or_default()
}

pub fn pointer_pos() -> Option<(i32, i32)> {
    X11::connect().ok()?.pointer_pos()
}

#[allow(dead_code)]
pub fn list_windows() -> Vec<WinInfo> {
    X11::connect().map(|x| x.list_windows()).unwrap_or_default()
}

pub fn active_window() -> Option<WinInfo> {
    X11::connect().ok()?.active_window()
}

/// Grab a rectangle of the screen, waiting briefly for the WM to unmap our
/// overlay first.
pub fn capture_rect_after(rect: Rect, include_pointer: bool, wait_ms: u64) -> Result<RgbaImage, String> {
    if wait_ms > 0 {
        std::thread::sleep(Duration::from_millis(wait_ms));
    }
    let x = X11::connect()?;
    let full = x.capture_root(include_pointer)?;
    crop_clamped(&full, rect)
}

pub fn crop_clamped(img: &RgbaImage, r: Rect) -> Result<RgbaImage, String> {
    let x = r.x.max(0) as u32;
    let y = r.y.max(0) as u32;
    if x >= img.width() || y >= img.height() {
        return Err("selection is outside the screen".into());
    }
    let w = r.w.min(img.width() - x).max(1);
    let h = r.h.min(img.height() - y).max(1);
    Ok(imageops::crop_imm(img, x, y, w, h).to_image())
}

// ---------------------------------------------------------------------------
// Slint window helpers (X11)
// ---------------------------------------------------------------------------

fn slint_xid(window: &slint::Window) -> Option<XWindow> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let wh = window.window_handle();
    let handle = wh.window_handle().ok()?;
    match handle.as_raw() {
        RawWindowHandle::Xlib(x) => Some(x.window as u32),
        RawWindowHandle::Xcb(x) => Some(x.window.get()),
        _ => None,
    }
}

/// Make our window sticky above normal windows on X11 (Slint's
/// always-on-top isn't applied by every backend/WM).
pub fn raise_above(window: &slint::Window) {
    if on_wayland() {
        return;
    }
    let Some(xid) = slint_xid(window) else { return };
    let Ok(x) = X11::connect() else { return };
    let (Some(net_wm_state), Some(above)) = (x.atom("_NET_WM_STATE"), x.atom("_NET_WM_STATE_ABOVE"))
    else {
        return;
    };
    let ev = ClientMessageEvent::new(
        32,
        xid,
        net_wm_state,
        ClientMessageData::from([1u32, above, 0, 1, 0]),
    );
    let _ = x.conn.send_event(
        false,
        x.root,
        EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
        ev,
    );
    let _ = x
        .conn
        .configure_window(xid, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
    let _ = x.conn.flush();
}

pub fn window_mapped(window: &slint::Window) -> Option<bool> {
    if on_wayland() {
        return None;
    }
    let xid = slint_xid(window)?;
    let x = X11::connect().ok()?;
    let attrs = x.conn.get_window_attributes(xid).ok()?.reply().ok()?;
    Some(attrs.map_state == MapState::VIEWABLE)
}

pub fn focus_window(window: &slint::Window) -> bool {
    if on_wayland() {
        return false;
    }
    let Some(xid) = slint_xid(window) else { return false };
    let Ok(x) = X11::connect() else { return false };
    let Some(attrs) = x
        .conn
        .get_window_attributes(xid)
        .ok()
        .and_then(|c| c.reply().ok())
    else {
        return false;
    };
    if attrs.map_state != MapState::VIEWABLE {
        return false;
    }
    let ok = matches!(
        x.conn
            .set_input_focus(InputFocus::PARENT, xid, 0u32)
            .map(|c| c.check()),
        Ok(Ok(()))
    );
    let _ = x.conn.flush();
    if std::env::var_os("WIN_SNAP_DEBUG_FOCUS").is_some() {
        eprintln!("win-snap: focus xid={xid:#x} map={:?} ok={ok}", attrs.map_state);
    }
    ok
}

/// Fullscreen / placement on X11: move+resize directly and tell the WM it
/// is fullscreen so panels are covered.
pub fn make_fullscreen(window: &slint::Window, full: bool, w: u32, h: u32) {
    if on_wayland() {
        window.set_fullscreen(full);
        return;
    }
    let Some(xid) = slint_xid(window) else { return };
    let Ok(x) = X11::connect() else { return };
    if let Some(net_wm_state) = x.atom("_NET_WM_STATE") {
        if let Some(fs) = x.atom("_NET_WM_STATE_FULLSCREEN") {
            let ev = ClientMessageEvent::new(
                32,
                xid,
                net_wm_state,
                ClientMessageData::from([if full { 1u32 } else { 0u32 }, fs, 0, 1, 0]),
            );
            let _ = x.conn.send_event(
                false,
                x.root,
                EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                ev,
            );
        }
    }
    if full {
        let _ = x.conn.configure_window(
            xid,
            &ConfigureWindowAux::new()
                .x(0)
                .y(0)
                .width(w)
                .height(h)
                .stack_mode(StackMode::ABOVE),
        );
    }
    let _ = x.conn.flush();
}
