#!/usr/bin/env bash
# Build and install win-snap for the current user (no root required).
# Usage: ./install.sh [--no-build]
#   NO_AUTOSTART=1 ./install.sh   # do not enable login autostart
set -euo pipefail
cd "$(dirname "$0")"

if [[ "${1:-}" != "--no-build" ]]; then
  echo "==> building release binary"
  cargo build --release --locked
fi

echo "==> installing binary to ~/.local/bin"
mkdir -p "$HOME/.local/bin"
install -m 0755 target/release/win-snap "$HOME/.local/bin/win-snap"

BIN_PATH="$HOME/.local/bin/win-snap"
BIND_CMD="$BIN_PATH --toggle"

echo "==> installing desktop entry"
mkdir -p "$HOME/.local/share/applications"
sed "s|^Exec=.*|Exec=$BIND_CMD|" win-snap.desktop \
  > "$HOME/.local/share/applications/win-snap.desktop"
chmod 0644 "$HOME/.local/share/applications/win-snap.desktop"

echo "==> installing app icon"
mkdir -p "$HOME/.local/share/icons/hicolor/scalable/apps"
install -m 0644 packaging/win-snap.svg \
  "$HOME/.local/share/icons/hicolor/scalable/apps/win-snap.svg"

if [[ "${NO_AUTOSTART:-0}" != "1" ]]; then
  echo "==> enabling login autostart"
  mkdir -p "$HOME/.config/autostart"
  sed "s|^Exec=.*|Exec=$BIN_PATH|" win-snap.desktop \
    > "$HOME/.config/autostart/win-snap.desktop"
fi

# Xfce (Linux Mint Xfce) owns Super+key grabs via xfsettingsd, so a direct
# X11 passive grab of Super+Shift+S cannot fire there. Register the shortcut
# through Xfce's own keyboard-shortcut system instead (guarded so an existing
# binding is never overwritten).
if command -v xfconf-query >/dev/null 2>&1; then
  existing="$(xfconf-query -c xfce4-keyboard-shortcuts -p '/commands/custom/<Super><Shift>s' 2>/dev/null || true)"
  if [[ -z "$existing" ]]; then
    echo "==> binding Super+Shift+S via xfconf (xfce4-keyboard-shortcuts)"
    xfconf-query -c xfce4-keyboard-shortcuts -p '/commands/custom/<Super><Shift>s' \
      -n -t string -s "$BIND_CMD" || \
      echo "    (could not set xfconf binding; bind Super+Shift+S manually — see README)"
  elif [[ "$existing" == *win-snap* && "$existing" != "$BIND_CMD" ]]; then
    echo "==> updating Super+Shift+S xfconf binding: $existing -> $BIND_CMD"
    xfconf-query -c xfce4-keyboard-shortcuts -p '/commands/custom/<Super><Shift>s' \
      -s "$BIND_CMD" || true
  else
    echo "==> Super+Shift+S already bound (xfconf): $existing (leaving as-is)"
  fi
fi

# GNOME: register a custom keybinding via gsettings when running on GNOME.
if command -v gsettings >/dev/null 2>&1 && \
   { [[ "${XDG_CURRENT_DESKTOP:-}" == *GNOME* ]] || [[ -n "${GNOME_DESKTOP_SESSION_ID:-}" ]]; }; then
  schema="org.gnome.settings-daemon.plugins.media-keys"
  kb_path="/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/win-snap/"
  if gsettings list-schemas 2>/dev/null | grep -qx "$schema"; then
    current="$(gsettings get "$schema" custom-keybindings 2>/dev/null || echo '@as []')"
    case "$current" in
      *win-snap*)
        echo "==> Super+Shift+S custom keybinding already registered (GNOME)"
        ;;
      *)
        echo "==> binding Super+Shift+S via gsettings (GNOME)"
        inner="${current#\[}"; inner="${inner%\]}"
        if [[ -z "$inner" || "$inner" == "@as "* ]]; then
          new_list="['$kb_path']"
        else
          new_list="[$inner, '$kb_path']"
        fi
        gsettings set "$schema" custom-keybindings "$new_list" 2>/dev/null || true
        gsettings set "$schema.custom-keybinding:$kb_path" binding '<Super><Shift>s' 2>/dev/null || true
        gsettings set "$schema.custom-keybinding:$kb_path" command "$BIND_CMD" 2>/dev/null || true
        gsettings set "$schema.custom-keybinding:$kb_path" name 'Screenshot & OCR (win-snap)' 2>/dev/null || true
      ;;
    esac
  fi
fi

if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -q -t "$HOME/.local/share/icons/hicolor" 2>/dev/null || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database -q "$HOME/.local/share/applications" 2>/dev/null || true
fi

# Restart a running daemon so it picks up the new binary.
if "$HOME/.local/bin/win-snap" --quit >/dev/null 2>&1; then
  sleep 0.4
fi
nohup "$HOME/.local/bin/win-snap" >/dev/null 2>&1 &
sleep 0.6

cat <<'EOF'

win-snap installed.

  • Press Super+Shift+S to open the capture sheet (grabbed globally on X11).
  • On Wayland, bind `win-snap --toggle` in your desktop's keyboard shortcuts.
  • First run shows a short welcome screen; click Get started.
  • Click a capture option — Whole screen, Select area, Select window or
    Monitor — to capture and copy the text straight to your clipboard.
  • Click the three-dot menu for Settings: OCR/VLM engines (Tesseract Full,
    Mirage, VisionPsy2 490M — models download on first use), copy-text mode,
    pointer/delay, save folder/format, autosave, launch on startup and Quit.
  • Tesseract models need the tesseract engine: install `tesseract-ocr`
    (Debian/Ubuntu/Mint), `tesseract` (Arch/Fedora/openSUSE) or
    `app-text/tesseract` (Gentoo).

Settings & models live in ~/.local/share/win-snap/
Screenshots are saved to ~/Pictures by default.
EOF
