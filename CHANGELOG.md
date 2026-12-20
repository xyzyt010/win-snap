# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.2.0] - 2026-12-20

### Added

- **Squircle window shape** — the widget is drawn on a 456×584 superellipse
  (r=28, n=4.5) on a transparent X11 window so desktop corners show through.
- **Scrollable clipboard text canvas** on the main view: shows the current
  clipboard text (or freshly OCR'd text), scrolls with the mouse wheel, drag
  or a custom scrollbar.
- **One-time first-run welcome/setup screen** explaining the shortcut, the
  four capture actions, local OCR engines and pasting; remembered with
  `onboarded` in `settings.json`.
- **How-to video** (`docs/how-to.mp4`), poster, and refreshed screenshots
  (`docs/screenshot.png`, `onboarding.png`, `settings.png`, `editor.png`,
  `select-window.png`).

### Changed

- **Main view simplified** to the clipboard text canvas + four capture
  options (Whole screen, Select area, Select window, Monitor). Clicking an
  option executes the capture immediately — the big "Take screenshot" button
  and mode selection state are gone.
- **Settings**: top-left chevron arrow now leaves Settings and returns to the
  main section; the hero logo/hotkey card was removed. OCR engine selection,
  **Copy text directly**, **Include pointer** and **Capture delay** now live in
  Settings (with saving/behavior and Quit). Escape also goes back.
- **Direct text copy** now stays on the main view: capture → local OCR →
  text copied to the clipboard → shown in the clipboard canvas with a
  confirmation toast (previously it opened the editor). `Copy text directly`
  is on by default for new installations.
- Removed the white in-app logo/sparkle icon everywhere (header, settings
  hero, window icon); the app icon is now a grey-only capture frame.
- Removed extra chrome text such as `Super+Shift+S` / `Win+Shift+S` from the
  main view, settings and desktop entry name.
- Window picker ignores the synthetic pointer position for the first 220 ms
  after the fullscreen overlay opens, preventing a stale hover highlight.

### Removed

- **Tess Fast engine** (`tess-fast`, Tesseract LSTM `best_int`): removed from
  the engine registry, UI chips/cards, downloads, CLI/`--engine` list and
  docs. Existing settings pointing at `tess-fast` automatically fall back to
  **Tess Full** (`tess-accurate`).

### Fixed

- Clipboard text updates now refresh the main canvas height/scrollbar
  correctly (the text element is no longer inside a Flickable, whose implicit
  height calculation stayed at the placeholder size).
- Editor OCR result panel scrolls long results with wheel/drag and a
  scrollbar.

## [0.1.0] - 2026-12-20

### Added

- **Screenshot widget** (`win-snap`) in Rust + Slint with the Skia software
  renderer, grey-only UI matching win-clip-history.
- **Super+Shift+S** global hotkey on X11 plus `--toggle` for Wayland/DE
  shortcuts; single-instance daemon with JSON socket control.
- **Capture modes** (Linux Mint `cinnamon-screenshot` style): whole screen,
  select area (fullscreen dimmed overlay with live size), select window
  (hover highlight + title, click to capture), monitor under cursor, active
  window, delay (0/2/5/10 s), include pointer (XFixes cursor compositing).
- **Editor**: preview, drag-to-crop with Undo, Copy image, Save (PNG/JPEG),
  Copy text panel showing extracted text.
- **Copy text directly** mode: capture (e.g. click a window) → local OCR/VLM →
  text copied straight to the clipboard.
- **Four local OCR/VLM engines**, downloaded on demand with progress and
  SHA-256 verification:
  - Tesseract 5 · LSTM fast (`best_int` traineddata, ~2.9 MB)
  - Tesseract 5 · Full eng (`full` traineddata, ~11 MB)
  - Mirage 51.3M VLM on the Cactus native runtime (`mirage.cact`, ~22 MB)
  - VisionPsy2 490M VLM via pinned llama.cpp b11938 + `qvac/VisionPsy2-490M-GGUF`
    (Q4_K_M + Q8 mmproj, ~358 MB), lazily served on localhost and stopped after
    150 s idle.
- **Settings sheet** (three-dot menu): engine cards (download/progress/remove,
  active selection), save folder, PNG/JPEG format, autosave to folder, copy
  when saving, launch on startup (autostart entry), Quit.
- **CLI** compatible with `cinnamon-screenshot` flags plus `--ocr`/`--engine`,
  synchronous when sent to a running daemon.
- **Packaging**: native `.deb`, `.rpm`, Arch `.pkg.tar.zst` + PKGBUILD, Gentoo
  `.gpkg.tar` + ebuild, `.AppImage` (bundles Tesseract), `.tar.gz`, and a
  multi-arch (x86_64 + aarch64) GitHub release workflow.
- **Lucide vector icon set** generated into Slint `Path`s with stroke width
  scaling with icon size, and a new clipboard-frame + sparkle app logo.
