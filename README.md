# win-snap

Minimal **screenshot + local OCR/VLM** widget for Linux, written in **Rust + Slint** and rendered with **Skia** (software rasterizer). Press **Super+Shift+S** to open it, capture the whole screen, a dragged area, a clicked window or a monitor — then crop/undo, copy/save the image, or run a fully local OCR / VLM engine to copy the text straight to your clipboard.

![win-snap](docs/screenshot.png)

## Features

- **Super+Shift+S** global hotkey on X11 (on Wayland bind `win-snap --toggle` in your desktop's shortcut settings).
- **Capture modes** modelled on Linux Mint's `cinnamon-screenshot`:
  - **Whole screen** (all monitors)
  - **Select area** (drag on a dimmed full-screen overlay with live size readout)
  - **Select window** (hover highlight + title, click to capture)
  - **Monitor** under the cursor (multi-monitor setups)
  - **Active window** via `--window`, **delay** (0/2/5/10 s), **include pointer**.
- **Editor**: preview with drag-to-crop + **Undo**, **Copy** image, **Save** (PNG/JPEG), and a local **Copy text** panel with the extracted result.
- **Copy text directly**: flip one switch and the next capture (e.g. click a window) is OCR'd instantly and the text is placed on your clipboard — no extra clicks.
- **Four 100% local OCR/VLM engines** (same models as the OmniSuite OCR Studio on `pdf.yellod.dpdns.org`), downloaded on demand with progress and SHA-256 verification:

| Engine | Model | First-use download | Runtime |
| --- | --- | --- | --- |
| **Tess Fast** | Tesseract 5 · LSTM fast (`best_int/eng.traineddata`) | ~2.9 MB | system `tesseract` (bundled in AppImage) |
| **Tess Full** | Tesseract 5 · Full eng (`full/eng.traineddata`) | ~11 MB | system `tesseract` (bundled in AppImage) |
| **Mirage** | Cactus Mirage 51.3M VLM (`mirage.cact`, 2-bit) | ~22 MB + 0.9 MB runtime | Cactus `libcactus.so` (loaded with `dlopen`) |
| **VisionPsy2 490M** | `qvac/VisionPsy2-490M-GGUF` (Q4_K_M + Q8 mmproj) | ~358 MB + 22 MB runtime | pinned llama.cpp b11938 `llama-server` on localhost |

  Model downloads go to `~/.local/share/win-snap/`; nothing is uploaded anywhere. VisionPsy2's local server is started on demand and stops after 150 s idle.
- **Settings sheet** (three-dot menu): engine cards with Download / progress / Remove, save folder, PNG/JPEG format, **Autosave to folder**, **Copy to clipboard when saving**, **Launch on startup** (autostart entry), and **Quit**.
- **Grey-only minimal UI**, same palette and Lucide vector icon set as the other apps, with stroke widths that scale with icon size.
- **CLI** compatible with `cinnamon-screenshot` flags plus `--ocr` / `--engine`, and a single-instance daemon (`--toggle`, `--settings`, `--quit`).

## Engines: how “copy text directly” works

1. Pick an engine in the capture sheet (Tess Fast, Tess Full, Mirage, VisionPsy2) or in the editor.
2. Toggle **Copy text directly** in the capture sheet.
3. Choose **Select window** (or any other mode) and press **Take screenshot**.
4. Click a window. win-snap captures it, downloads the engine model on first use (with progress), runs the OCR/VLM locally, and puts the extracted text on the clipboard. The editor shows the capture and the extracted text so you can review or re-run with another engine.

Without the toggle, capture normally and press **Copy text** in the editor at any time.

## Install

Prebuilt assets are published on the [Releases](https://github.com/xyzyt010/win-snap/releases) page for **x86_64** and **aarch64** (`SHA256SUMS` included). Binaries are built against glibc 2.35 (Debian 12+, Ubuntu 22.04+, Linux Mint 21+, Fedora 36+, Arch, Gentoo).

### Debian / Ubuntu / Linux Mint (`.deb`)

```bash
sudo apt install ./win-snap_0.1.0_amd64.deb     # or _arm64.deb
```

Installs `/usr/bin/win-snap`, desktop entry, icon, `/etc/xdg/autostart/win-snap.desktop` and depends on `tesseract-ocr`. A background daemon starts at login and grabs `Super+Shift+S` on X11. Start it now with `win-snap --toggle` or log out/in.

### Fedora / RHEL / openSUSE (`.rpm`)

```bash
sudo dnf install ./win-snap-0.1.0-1.x86_64.rpm   # or .aarch64.rpm
# openSUSE: sudo zypper install ./win-snap-0.1.0-1.x86_64.rpm
```

### Arch Linux / Arch Linux ARM (`.pkg.tar.zst`)

```bash
sudo pacman -U ./win-snap-0.1.0-1-x86_64.pkg.tar.zst   # or -aarch64
```

A `PKGBUILD` is available in `packaging/arch/PKGBUILD` for building from source or with `makepkg`.

### Gentoo (`.gpkg.tar` + ebuild)

The release ships a GLEP 78 binary package for each architecture
(`win-snap-0.1.0-amd64.gpkg.tar`, `win-snap-0.1.0-arm64.gpkg.tar`) and the ebuild is in `packaging/gentoo/`:

```bash
# Add a local overlay with app-misc/win-snap/win-snap-0.1.0.ebuild, then:
sudo mkdir -p /var/cache/binpkgs/app-misc
sudo cp win-snap-0.1.0-amd64.gpkg.tar /var/cache/binpkgs/app-misc/win-snap-0.1.0.gpkg.tar
sudo emerge --usepkgonly app-misc/win-snap
```

Or build from source with `packaging/gentoo/win-snap-0.1.0.ebuild` (uses `cargo.eclass`). Tesseract support uses `app-text/tesseract`.

### Any Linux distro (`.AppImage`)

```bash
chmod +x win-snap-0.1.0-x86_64.AppImage           # or -aarch64.AppImage
./win-snap-0.1.0-x86_64.AppImage --toggle
```

The AppImage bundles the binary, its non-glibc libraries and the Tesseract engine, so no packages are required. For login autostart, point `~/.config/autostart/win-snap.desktop` at the AppImage (the Settings toggle does this automatically when run from the AppImage).

### Tarball / from source

```bash
tar -xzf win-snap-0.1.0-linux-$(uname -m).tar.gz
cd win-snap-0.1.0-linux-$(uname -m)
install -m 0755 win-snap ~/.local/bin/
```

Or build and install from a checkout (installs binary, desktop entry, icon, autostart and starts the daemon):

```bash
./install.sh               # NO_AUTOSTART=1 ./install.sh to skip login autostart
```

Build dependencies (Ubuntu/Debian names): `build-essential pkg-config libx11-dev libx11-xcb-dev libxcb1-dev libxcb-render0-dev libxcb-shape0-dev libxcb-randr0-dev libxkbcommon-dev libfontconfig1-dev libwayland-dev libegl1-mesa-dev libgl1-mesa-dev libxi-dev tesseract-ocr`.

## Usage

- **Super+Shift+S** toggles the capture sheet on X11 (grabbed on the root window; lock/NumLock variants included). On Wayland bind `win-snap --toggle` to Super+Shift+S in your desktop's keyboard settings.
- **Enter** takes a screenshot with the selected mode; **Esc** cancels/closes.
- In the overlay: drag to select an area, or hover and click a window; **Esc** or right-click cancels.
- In the editor: drag on the preview to select a crop, **Crop**, **Undo**, **Copy** (image), **Save**, **Copy text** (OCR/VLM). **Esc/back** returns to the capture sheet.
- Screenshots are saved as `Screenshot YYYY-MM-DD HH-MM-SS.png|jpg` in the configured folder (default `~/Pictures`).

### Command line

```
win-snap                      Start the background daemon (Super+Shift+S hotkey)
win-snap --toggle             Show / hide the capture sheet (bind this on Wayland)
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
-e, --engine ID               tess-fast | tess-accurate | mirage | visionpsy2-490m
```

Capture commands sent to a running daemon wait until they finish, so scripts can rely on the file/clipboard being ready:

```bash
# click a window, OCR it with Mirage, put the text on the clipboard
win-snap --select-window --ocr --engine mirage --clipboard

# grab the active window to a file after 2 seconds
win-snap --window --delay 2 --file ~/shot.png
```

## Settings

Click the three-dot menu in the header:

- **OCR / VLM engines** — click a card to make it the active engine; **Download** fetches and verifies the model/runtime (progress bar shown); the trash icon removes it. Tesseract cards show the detected `tesseract` engine version.
- **Save folder** — editable path (defaults to your XDG Pictures folder).
- **Default format** — PNG or JPEG.
- **Autosave to folder** — capture saves directly and returns to the sheet with a confirmation toast (no editor).
- **Copy to clipboard when saving** — also place the image on the clipboard when saving/autosaving.
- **Launch on startup** — writes/removes `~/.config/autostart/win-snap.desktop` (masking a system-wide entry when disabled).
- **Quit win-snap** — stops the daemon and the local VisionPsy2 server.

## Files

- Settings: `~/.local/share/win-snap/settings.json`
- Models/runtimes: `~/.local/share/win-snap/models/` and `runtime/`
- Cache/logs: `~/.cache/win-snap/` (`llama-server.log`)
- Control socket: `$XDG_RUNTIME_DIR/win-snap.sock`

## Architecture

- `src/ui/app.slint` — all UI in Slint: capture sheet, editor (crop + OCR panel), settings (scrollable model manager), fullscreen selection overlay, toasts.
- `src/ui/icons.slint` — vector Lucide `Path` icons generated by `scripts/gen_icons.py` (stroke scales with `icon-size`).
- `src/capture.rs` — X11 screen/monitor/window capture with `x11rb` (`GetImage`), EWMH window list/frame extents, pointer compositing via XFixes, fullscreen overlay helpers.
- `src/hotkey.rs` — X11 `Super+Shift+S` key grab.
- `src/clipboard.rs` — text + PNG image clipboard via a long-lived arboard handle (X11 + Wayland data-control), with `xclip`/`wl-copy` fallbacks.
- `src/ocr/` — engine registry, verified streaming downloads, Tesseract CLI runner, Mirage Cactus FFI (`libloading`), VisionPsy2 llama.cpp supervisor + OpenAI-compatible client.
- `src/main.rs` — daemon, single-instance JSON socket, CLI (synchronous capture commands), capture/overlay/editor flows, OCR job queue, settings/autostart.

## Packaging

`packaging/build-release.sh` builds every artifact for the current architecture: `.deb`, `.rpm`, Arch `.pkg.tar.zst`, Gentoo `.gpkg.tar`, `.AppImage`, `.tar.gz` and `SHA256SUMS`. GitHub Actions builds them on `ubuntu-22.04` containers for both x86_64 and aarch64 and publishes the release on `v*` tags.

## Wayland notes

The capture overlay, global hotkey and window picker currently use X11 (`x11rb`). On Wayland sessions, bind `win-snap --toggle` to Super+Shift+S in your desktop's shortcut settings and launch with `WINIT_UNIX_BACKEND=x11` under XWayland, or use the CLI flags; native xdg-desktop-portal capture is not wired yet. Clipboard text/image writes use arboard's Wayland data-control backend when available.

## Credits & licenses

win-snap is MIT licensed. Bundled/downloaded components keep their own licenses: Tesseract (Apache-2.0), Mirage & Cactus runtime (Apache-2.0, Cactus Compute), VisionPsy2 490M (Apache-2.0, Tether AI Research / QVAC), llama.cpp (MIT), Slint (GPL-3.0 / commercial; Skia BSD-3-Clause), Lucide icons (ISC).
