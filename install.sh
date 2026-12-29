#!/usr/bin/env bash
# Build and install tubedrop for the current user. Works on any Linux; the bar
# widget is installed only when an Omarchy shell is present.
#
#   ./install.sh [--prefix DIR] [--no-plugin] [--no-bar] [--no-desktop]
#
# Environment: PREFIX (default ~/.local), XDG_DATA_HOME, XDG_CONFIG_HOME.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PREFIX="${PREFIX:-$HOME/.local}"
DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
CONFIG_HOME="${XDG_CONFIG_HOME:-$HOME/.config}"
want_plugin=1
want_desktop=1
want_bar=1

while [ $# -gt 0 ]; do
  case "$1" in
    --prefix) [ $# -ge 2 ] || { echo "--prefix needs a directory" >&2; exit 2; }; PREFIX="$2"; shift 2 ;;
    --no-plugin) want_plugin=0; shift ;;
    --no-bar) want_bar=0; shift ;;
    --no-desktop) want_desktop=0; shift ;;
    -h|--help) sed -n '2,8p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "unknown option: $1" >&2; exit 2 ;;
  esac
done

case "$PREFIX" in /*) ;; *) echo "--prefix must be an absolute path" >&2; exit 2 ;; esac
BIN_DIR="$PREFIX/bin"
PLUGIN_ID="devinblack001.tubedrop"
PLUGIN_DIR="$CONFIG_HOME/omarchy/plugins/$PLUGIN_ID"
DESKTOP_FILE="$DATA_HOME/applications/tubedrop.desktop"
ICON_FILE="$DATA_HOME/icons/hicolor/scalable/apps/tubedrop.svg"
MANIFEST="$DATA_HOME/tubedrop/install-manifest"

# ---- package manager hints (never installs anything itself) ----
pm=""
if [ -r /etc/os-release ]; then
  # shellcheck disable=SC1091
  . /etc/os-release
  case " ${ID:-} ${ID_LIKE:-} " in
    *" arch "*) pm=pacman ;;
    *" debian "*|*" ubuntu "*) pm=apt ;;
    *" fedora "*|*" rhel "*) pm=dnf ;;
    *" suse "*|*" opensuse "*) pm=zypper ;;
  esac
fi

hint() { # hint <what> <pacman-pkg> <apt-pkg> <dnf-pkg> <zypper-pkg>
  case "$pm" in
    pacman) echo "    sudo pacman -S $2" ;;
    apt) echo "    sudo apt install $3" ;;
    dnf) echo "    sudo dnf install $4" ;;
    zypper) echo "    sudo zypper install $5" ;;
    *) echo "    install '$1' with your package manager" ;;
  esac
}

if ! command -v cargo >/dev/null 2>&1; then
  echo "cargo (the Rust toolchain) is required to build tubedrop. Install it first:" >&2
  hint rust rust cargo cargo cargo >&2
  echo "  or see https://rustup.rs" >&2
  exit 1
fi

missing=0
if ! command -v yt-dlp >/dev/null 2>&1; then
  echo "warning: yt-dlp is not installed; tubedrop needs it to download:"; hint yt-dlp yt-dlp yt-dlp yt-dlp yt-dlp; missing=1
fi
if ! command -v ffmpeg >/dev/null 2>&1; then
  echo "warning: ffmpeg is not installed; most videos need it to merge audio and video:"; hint ffmpeg ffmpeg ffmpeg ffmpeg ffmpeg; missing=1
fi
command -v curl >/dev/null 2>&1 || { echo "note: curl is missing, so thumbnails are skipped (titles still work):"; hint curl curl curl curl curl; }
if ! command -v wl-paste >/dev/null 2>&1 && ! command -v xclip >/dev/null 2>&1 && ! command -v xsel >/dev/null 2>&1; then
  echo "note: no clipboard tool found; the 'v' key needs wl-clipboard, xclip or xsel (pasting into the window always works)."
fi
[ "$missing" -eq 0 ] || echo "(continuing; install the above before downloading)"

# ---- build and install ----
echo "Building tubedrop..."
(cd "$here" && cargo build --release --locked)

install -Dm755 "$here/target/release/tubedrop" "$BIN_DIR/tubedrop"
installed=("file:$BIN_DIR/tubedrop")
echo "Installed $BIN_DIR/tubedrop"

case ":$PATH:" in *":$BIN_DIR:"*) ;; *) echo "note: $BIN_DIR is not on your PATH; add it to run 'tubedrop' directly." ;; esac

if [ "$want_desktop" -eq 1 ]; then
  install -Dm644 "$here/assets/tubedrop.svg" "$ICON_FILE"
  installed+=("file:$ICON_FILE")
  mkdir -p "$(dirname "$DESKTOP_FILE")"
  cat >"$DESKTOP_FILE" <<DESKTOP
[Desktop Entry]
Type=Application
Name=tubedrop
GenericName=YouTube downloader
Comment=TUI YouTube downloader with concurrent downloads and playlists
Exec="$BIN_DIR/tubedrop"
Icon=tubedrop
Terminal=true
Categories=Network;FileTransfer;
DESKTOP
  installed+=("file:$DESKTOP_FILE")
  echo "Installed the launcher entry $DESKTOP_FILE and its icon"
  # Refresh the desktop caches when the tools exist; the app menu then lists tubedrop.
  command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$(dirname "$DESKTOP_FILE")" >/dev/null 2>&1 || true
  command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -q -t "$DATA_HOME/icons/hicolor" >/dev/null 2>&1 || true
fi

if [ "$want_plugin" -eq 1 ]; then
  if [ -d "$CONFIG_HOME/omarchy" ] || command -v omarchy >/dev/null 2>&1; then
    # Replace only a previous copy of this plugin, never another plugin.
    if [ -e "$PLUGIN_DIR" ]; then
      if grep -q "\"id\": \"$PLUGIN_ID\"" "$PLUGIN_DIR/manifest.json" 2>/dev/null; then
        rm -rf -- "$PLUGIN_DIR"
      else
        echo "error: $PLUGIN_DIR exists and is not this plugin; leaving it alone" >&2
        exit 1
      fi
    fi
    mkdir -p "$PLUGIN_DIR/bin"
    cp -a "$here/plugin/$PLUGIN_ID/." "$PLUGIN_DIR/"
    ln -sfn "$BIN_DIR/tubedrop" "$PLUGIN_DIR/bin/tubedrop"
    installed+=("dir:$PLUGIN_DIR")
    echo "Installed the bar widget in $PLUGIN_DIR"
    if command -v omarchy-shell >/dev/null 2>&1; then omarchy-shell shell reloadPlugins >/dev/null 2>&1 || true; fi
    if [ "$want_bar" -eq 1 ] && command -v omarchy >/dev/null 2>&1; then
      # The shell needs a moment to notice a freshly copied plugin, so retry briefly.
      enabled=0
      for _ in 1 2 3 4 5 6 7 8; do
        if omarchy plugin enable "$PLUGIN_ID" >/dev/null 2>&1 && omarchy bar put "$PLUGIN_ID" --section right >/dev/null 2>&1; then enabled=1; break; fi
        sleep 1
      done
      if [ "$enabled" -eq 1 ]; then
        echo "Enabled the widget and put it on the right side of the bar."
      else
        echo "note: could not enable the widget yet; run: omarchy plugin enable $PLUGIN_ID && omarchy bar put $PLUGIN_ID --section right"
      fi
    else
      echo "Put it on the bar with:  omarchy plugin enable $PLUGIN_ID && omarchy bar put $PLUGIN_ID --section right"
    fi
  else
    echo "No Omarchy shell found; skipping the bar widget (the TUI works everywhere)."
  fi
fi

mkdir -p "$(dirname "$MANIFEST")"
printf '%s\n' "${installed[@]}" >"$MANIFEST"
echo
echo "Status:"
"$BIN_DIR/tubedrop" doctor || true
echo
echo "Done. Open tubedrop from your app menu, or run: tubedrop"
