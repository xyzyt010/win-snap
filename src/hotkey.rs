//! Super+Shift+S global hotkey (X11) — invokes a callback on press.
//!
//! Wayland compositors don't allow clients to grab global keys; there the
//! user binds `win-snap --toggle` in the desktop's keyboard settings (or
//! runs the daemon from a session autostart that desktop already hooks).

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt, GrabMode, Keycode, ModMask, Window as XWindow};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;

pub fn spawn_hotkey<F>(on_hotkey: F)
where
    F: Fn() + Send + 'static,
{
    std::thread::spawn(move || {
        let (conn, screen_num) = match RustConnection::connect(None) {
            Ok(v) => v,
            Err(e) => {
                eprintln!(
                    "win-snap: no X11 connection for the Super+Shift+S hotkey ({e:?}); \
                     bind `win-snap --toggle` in your desktop's shortcut settings."
                );
                return;
            }
        };
        let setup = conn.setup();
        let root: XWindow = setup.roots[screen_num].root;
        // XK_s = 0x73, XK_S = 0x53
        let keycode = find_keycode(&conn, &[0x73, 0x53]).unwrap_or(39); // evdev 's' fallback
        let debug = std::env::var_os("WIN_SNAP_DEBUG_HOTKEY").is_some();
        if debug {
            eprintln!("win-snap: Super+Shift+S keycode={keycode}, grabbing on root window");
        }

        let base = ModMask::M4 | ModMask::SHIFT;
        let combos = [
            base,
            base | ModMask::LOCK,
            base | ModMask::M2,
            base | ModMask::M2 | ModMask::LOCK,
        ];
        let mut grabbed_any = false;
        for mods in combos {
            match conn.grab_key(false, root, mods, keycode, GrabMode::ASYNC, GrabMode::ASYNC) {
                Ok(cookie) => match cookie.check() {
                    Ok(_) => grabbed_any = true,
                    Err(e) => {
                        if debug {
                            eprintln!("win-snap: direct Super+Shift+S grab {mods:?} unavailable: {e:?}");
                        }
                    }
                },
                Err(e) => {
                    if debug {
                        eprintln!("win-snap: Super+Shift+S grab_key error: {e:?}");
                    }
                }
            }
        }
        let _ = conn.flush();
        if !grabbed_any {
            eprintln!(
                "win-snap: direct Super+Shift+S grab unavailable (desktop shortcut or \
                 another app owns the key); `win-snap --toggle` still works."
            );
        } else {
            eprintln!("win-snap: grabbed Super+Shift+S on X11 root window");
        }
        loop {
            match conn.wait_for_event() {
                Ok(Event::KeyPress(ev)) => {
                    if std::env::var_os("WIN_SNAP_DEBUG_HOTKEY").is_some() {
                        eprintln!(
                            "win-snap: hotkey KeyPress detail={} state={:?}",
                            ev.detail, ev.state
                        );
                    }
                    if ev.detail == keycode
                        && ev.state.contains(ModMask::M4)
                        && ev.state.contains(ModMask::SHIFT)
                    {
                        on_hotkey();
                    }
                }
                Ok(_) => {}
                Err(e) => {
                    eprintln!("win-snap: X11 hotkey error ({e:?}); hotkey thread exiting");
                    break;
                }
            }
        }
    });
}

fn find_keycode(conn: &RustConnection, keysyms: &[u32]) -> Option<Keycode> {
    let setup = conn.setup();
    let first = setup.min_keycode;
    let count = setup.max_keycode.saturating_sub(first).saturating_add(1);
    let reply = conn.get_keyboard_mapping(first, count).ok()?.reply().ok()?;
    let per = reply.keysyms_per_keycode as usize;
    if per == 0 {
        return None;
    }
    for (idx, chunk) in reply.keysyms.chunks(per).enumerate() {
        if chunk.iter().any(|k| keysyms.contains(k)) {
            return Some(first + idx as u8);
        }
    }
    None
}
