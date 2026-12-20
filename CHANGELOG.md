# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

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
