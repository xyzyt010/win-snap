# win-snap

Minimal **screenshot + local OCR/VLM** widget for Linux, written in **Rust + Slint** and rendered with **Skia** (software rasterizer). Press **Super+Shift+S**, click one of the four capture options, and win-snap captures it, reads the text with a fully local OCR/VLM engine, copies the text to your clipboard and shows it right in the widget's scrollable clipboard canvas.

![win-snap](docs/screenshot.png)

▶ **[Watch the 16-second how-to video](docs/how-to.mp4)**

[![win-snap how-to video](docs/how-to-poster.png)](docs/how-to.mp4)

## Features

- **Squircle-edged, grey-only widget** (456×584, same palette and Lucide vector icons as win-clip-history; icon strokes scale with size). No logo icon chrome.
- **Main view is only the clipboard canvas and four capture options**:
  - a large **scrollable text canvas** showing the clipboard text (scroll with the wheel, by dragging, or with the scrollbar) — including the text just copied by OCR;
  - **Whole screen**, **Select area**, **Select window**, **Monitor**: clicking one **executes immediately**, there is no second "Take screenshot" step (`Monitor` is enabled on multi-monitor setups);
  - three-dot menu opens Settings, **X** hides the widget. No hint or shortcut text cluttering the sheet.
- **Copy text directly** (on by default, toggle in Settings): every capture goes straight to the active local engine, the extracted text is copied to the clipboard and appears in the canvas with a brief confirmation. Turn it off to open the editor instead.
- **One-time welcome screen**: on first launch a short setup screen explains the shortcut, capture options, local engines and pasting; **Get started** dismisses it for good.
- **Three 100% local OCR/VLM engines** (same models as the OmniSuite OCR Studio on `pdf.yellod.dpdns.org`), downloaded on demand with progress and SHA-256 verification:

| Engine | Model | First-use download | Runtime |
| --- | --- | --- | --- |
| **Tess Full** | Tesseract 5 · Full eng (`full/eng.traineddata`) | ~11 MB | system `tesseract` (bundled in AppImage) |
| **Mirage** | Cactus Mirage 51.3M VLM (`mirage.cact`, 2-bit) | ~22 MB + 0.9 MB runtime | Cactus `libcactus.so` (loaded with `dlopen`) |
| **VisionPsy2 490M** | `qvac/VisionPsy2-490M-GGUF` (Q4_K_M + Q8 mmproj) | ~358 MB + 22 MB runtime | pinned llama.cpp b11938 `llama-server` on localhost |

  Model downloads go to `~/.local/share/win-snap/`; nothing is uploaded anywhere. VisionPsy2's local server starts on demand and stops after 150 s idle.
- **Settings** (three-dot menu; the **top-left chevron** returns to the main section): engine cards with Download / progress / Remove, **Copy text directly**, **Include pointer**, **Capture delay** (0/2/5/10 s), save folder, PNG/JPEG format, **Autosave to folder**, **Copy to clipboard when saving**, **Launch on startup**, and **Quit**.
- **Editor** (when Copy text directly is off): preview with drag-to-crop + **Undo**, **Copy** image, **Save**, and a local **Copy text** panel with the three engines and a scrollable result.
- **Capture modes** modelled on Linux Mint's `cinnamon-screenshot`: whole screen, select area (fullscreen dim overlay with live size chip), select window (hover highlight + title), monitor under cursor, active window via `--window`, delay, include pointer (XFixes cursor compositing).
- **Super+Shift+S** global hotkey on X11 (registered via xfconf on Xfce, gsettings on GNOME, passive root grab otherwise). On Wayland bind `win-snap --toggle`.
- **CLI** compatible with `cinnamon-screenshot` flags plus `--ocr` / `--engine`, and a single-instance daemon (`--toggle`, `--settings`, `--quit`).

## How to use

1. **Open win-snap** — press `Super + Shift + S` (or bind `win-snap --toggle` on Wayland). On first launch the one-time welcome screen appears; click **Get started**.
2. **Pick what to capture** — click *Whole screen*, *Select area*, *Select window* or *Monitor*; the action starts immediately:
   - *Whole screen* / *Monitor* capture at once (honouring the optional delay).
   - *Select area* dims the screen; drag a rectangle and release.
   - *Select window* dims the screen; hover to highlight a window and click it.
3. **The text is copied locally** — with *Copy text directly* on (default), the selected engine runs on your device (downloading its model on first use), the text lands on your clipboard and is shown in the widget's clipboard canvas. With the setting off, the capture opens the editor where you can crop, copy/save the image and press *Copy text*.
4. **Paste anywhere** — Ctrl+V (or middle-click) in any application.
5. **Tune it in Settings** — open the three-dot menu: select the active engine (Tess Full, Mirage, VisionPsy2), toggle Copy text directly / Include pointer, pick a capture delay or change saving/autostart options. The top-left chevron goes back to the main section.

## Screens

| First-run setup | Settings | Editor |
| --- | --- | --- |
| <img src="docs/onboarding.png" width="230" alt="win-snap welcome screen" /> | <img src="docs/settings.png" width="230" alt="win-snap settings" /> | <img src="docs/editor.png" width="230" alt="win-snap editor" /> |

Window picker overlay: [docs/select-window.png](docs/select-window.png)

## Install

Prebuilt assets are published on the [Releases](https://github.com/xyzyt010/win-snap/releases) page for **x86_64** and **aarch64** (`SHA256SUMS` included). Binaries are built against glibc 2.35 (Debian 12+, Ubuntu 22.04+, Linux Mint 21+, Fedora 36+, Arch, Gentoo).

### Debian / Ubuntu / Linux Mint (`.deb`)

```bash
sudo apt install ./win-snap_0.2.1_amd64.deb     # or _arm64.deb
```

Installs `/usr/bin/win-snap`, desktop entry, icon, `/etc/xdg/autostart/win-snap.desktop` and depends on `tesseract-ocr` (needed by the Tess Full engine). A background daemon starts at login and binds `Super+Shift+S` on X11. Start it now with `win-snap --toggle` or log out/in.

### Fedora / RHEL / openSUSE (`.rpm`)

```bash
sudo dnf install ./win-snap-0.2.1-1.x86_64.rpm   # or .aarch64.rpm
# openSUSE: sudo zypper install ./win-snap-0.2.1-1.x86_64.rpm
```

### Arch Linux / Arch Linux ARM (`.pkg.tar.zst`)

```bash
sudo pacman -U ./win-snap-0.2.1-1-x86_64.pkg.tar.zst   # or -aarch64
```

A `PKGBUILD` is available in `packaging/arch/PKGBUILD` for building from source or with `makepkg`.

### Gentoo (`.gpkg.tar` + ebuild)

The release ships a GLEP 78 binary package for each architecture (`win-snap-0.2.1-amd64.gpkg.tar`, `win-snap-0.2.1-arm64.gpkg.tar`) and the ebuild is in `packaging/gentoo/win-snap-0.2.1.ebuild`:

```bash
# Add a local overlay with app-misc/win-snap/win-snap-0.2.1.ebuild, then:
sudo mkdir -p /var/cache/binpkgs/app-misc
sudo cp win-snap-0.2.1-amd64.gpkg.tar /var/cache/binpkgs/app-misc/win-snap-0.2.1.gpkg.tar
sudo emerge --usepkgonly app-misc/win-snap
```

Or build from source with `packaging/gentoo/win-snap-0.2.1.ebuild` (uses `cargo.eclass`). Tess Full support uses `app-text/tesseract`.

### Any Linux distro (`.AppImage`)

```bash
chmod +x win-snap-0.2.1-x86_64.AppImage           # or -aarch64.AppImage
./win-snap-0.2.1-x86_64.AppImage --toggle
```

The AppImage bundles the binary, its non-glibc libraries and the Tesseract engine, so no packages are required. For login autostart, point `~/.config/autostart/win-snap.desktop` at the AppImage (the Settings toggle does this automatically when run from the AppImage).

### Tarball / from source

```bash
tar -xzf win-snap-0.2.1-linux-$(uname -m).tar.gz
cd win-snap-0.2.1-linux-$(uname -m)
install -m 0755 win-snap ~/.local/bin/
```

Or build and install from a checkout (installs binary, desktop entry, icon, autostart and starts the daemon):

```bash
./install.sh               # NO_AUTOSTART=1 ./install.sh to skip login autostart
```

Build dependencies (Ubuntu/Debian names): `build-essential pkg-config libx11-dev libx11-xcb-dev libxcb1-dev libxcb-render0-dev libxcb-shape0-dev libxcb-randr0-dev libxkbcommon-dev libfontconfig1-dev libwayland-dev libegl1-mesa-dev libgl1-mesa-dev libxi-dev tesseract-ocr`.

## Usage

- **Super+Shift+S** toggles the widget on X11 (Xfce shortcut via xfconf, or root-window grabs including lock/NumLock variants). On Wayland bind `win-snap --toggle` to Super+Shift+S in your desktop's keyboard settings. The command and the app-menu entry talk to the daemon of the display they run on, so multiple sessions (e.g. local Xfce `:0` and KasmVNC `:1`) do not interfere.
- **Main view**: the clipboard text canvas + four capture actions; clicking an action captures immediately. Drag the header to move the widget; **Esc** hides it; **X** hides it; the three-dot menu opens Settings.
- **Settings**: top-left chevron returns to the previous view (main or editor); **Esc** does the same. Scroll with the wheel.
- **Overlay**: drag to select an area, or hover and click a window; **Esc** or right-click cancels.
- **Editor**: drag on the preview to select a crop, **Crop**, **Undo**, **Copy** (image), **Save**, **Copy text** (OCR/VLM). **Esc/chevron** returns to the main section.
- Screenshots are saved as `Screenshot YYYY-MM-DD HH-MM-SS.png|jpg` in the configured folder (default `~/Pictures`).

### Command line

```
win-snap                      Start the background daemon (Super+Shift+S hotkey)
win-snap --toggle             Show / hide the widget (bind this on Wayland)
win-snap --settings           Open the settings sheet
win-snap --quit               Stop the daemon

-a, --area                    Grab a selected area (interactive drag)
    --select-window           Pick a window to grab (click)
-w, --window                  Grab the active window
-s, --screen, --fullscreen    Grab the whole screen (all monitors)
-m, --monitor N               Grab monitor N (0-based)
-d, --delay SECONDS           Delay before grabbing
-p, --include-pointer         Include the mouse pointer
-i, --interactive             Open the capture sheet instead of grabbing at once
-c, --clipboard               Copy the image (or OCR text) to the clipboard
-f, --file PATH               Save straight to PATH instead of opening the editor

-o, --ocr                     Run OCR on the capture and copy the text directly
-e, --engine ID               tess-accurate | mirage | visionpsy2-490m
```

Capture commands sent to a running daemon wait until they finish, so scripts can rely on the file/clipboard being ready:

```bash
# click a window, OCR it with Mirage, put the text on the clipboard
win-snap --select-window --ocr --engine mirage --clipboard

# grab the active window to a file after 2 seconds
win-snap --window --delay 2 --file ~/shot.png
```

## Settings

Click the three-dot menu in the main header:

- **OCR / VLM engines** — click a card to make it the active engine; **Download** fetches and verifies the model/runtime (progress bar shown); the trash icon removes it. The Tess Full card shows the detected `tesseract` version.
- **Copy text directly** — when on (default), a capture is OCR'd and copied to the clipboard without opening the editor. When off, captures open the editor.
- **Include pointer** — draw the mouse cursor into captures.
- **Capture delay** — 0 s, 2 s, 5 s or 10 s.
- **Save folder** — editable path (defaults to your XDG Pictures folder).
- **Default format** — PNG or JPEG.
- **Autosave to folder** — capture saves directly and returns to the main view with a confirmation toast (no editor).
- **Copy to clipboard when saving** — also place the image on the clipboard when saving/autosaving.
- **Launch on startup** — writes/removes `~/.config/autostart/win-snap.desktop` (masking a system-wide entry when disabled) so the background daemon starts at login (takes effect on the next login; the hotkey and app-menu launcher then work in that session).
- **Quit win-snap** — stops the daemon and the local VisionPsy2 server.

## Files

- Settings: `~/.local/share/win-snap/settings.json`
- Models/runtimes: `~/.local/share/win-snap/models/` and `runtime/`
- Cache/logs: `~/.cache/win-snap/` (`llama-server.log`)
- Control socket: `$XDG_RUNTIME_DIR/win-snap-d<display>.sock` (e.g. `win-snap-d0.sock`; one daemon/socket per X display so a local session and a VNC session can coexist)

## Architecture

- `src/ui/app.slint` — all UI in Slint: squircle main sheet (clipboard text canvas + four capture actions), first-run welcome screen, editor (crop + OCR panel), settings (engines + capture + saving/behavior), fullscreen selection overlay, toasts.
- `src/ui/icons.slint` — vector Lucide `Path` icons generated by `scripts/gen_icons.py` (stroke scales with `icon-size`).
- `src/capture.rs` — X11 screen/monitor/window capture with `x11rb` (`GetImage`), EWMH window list/frame extents, pointer compositing via XFixes, fullscreen overlay helpers.
- `src/hotkey.rs` — X11 `Super+Shift+S` key grab.
- `src/clipboard.rs` — text/PNG image clipboard writes and text reads via a long-lived arboard handle (X11 + Wayland data-control), with `xclip`/`xsel`/`wl-clipboard` fallbacks.
- `src/ocr/` — engine registry, verified streaming downloads, Tesseract CLI runner, Mirage Cactus FFI (`libloading`), VisionPsy2 llama.cpp supervisor + OpenAI-compatible client.
- `src/main.rs` — daemon, single-instance JSON socket, CLI (synchronous capture commands), capture/overlay/editor flows, OCR job queue, first-run onboarding flag, settings/autostart.
- `scripts/gen_icons.py` — regenerates `src/ui/icons.slint` from `assets/icons/*.svg`.

## Packaging

`packaging/build-release.sh` builds every artifact for the current architecture: `.deb`, `.rpm`, Arch `.pkg.tar.zst`, Gentoo `.gpkg.tar`, `.AppImage`, `.tar.gz` and `SHA256SUMS`. GitHub Actions builds them on `ubuntu:22.04` containers for both x86_64 and aarch64 and publishes the release on `v*` tags.

## Wayland notes

The capture overlay, global hotkey and window picker currently use X11 (`x11rb`). On Wayland sessions, bind `win-snap --toggle` to Super+Shift+S in your desktop's shortcut settings and launch with `WINIT_UNIX_BACKEND=x11` under XWayland, or use the CLI flags; native xdg-desktop-portal capture is not wired yet. Clipboard text/image reads and writes use arboard's Wayland data-control backend when available.

## Credits & licenses

win-snap is MIT licensed. Bundled/downloaded components keep their own licenses: Tesseract (Apache-2.0), Mirage & Cactus runtime (Apache-2.0, Cactus Compute), VisionPsy2 490M (Apache-2.0, Tether AI Research / QVAC), llama.cpp (MIT), Slint (GPL-3.0 / commercial; Skia BSD-3-Clause), Lucide icons (ISC).
