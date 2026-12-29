#!/usr/bin/env bash
# Remove what install.sh installed. Config and the saved queue are kept unless
# you pass --purge.
set -euo pipefail

PREFIX="${PREFIX:-$HOME/.local}"
DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
CONFIG_HOME="${XDG_CONFIG_HOME:-$HOME/.config}"
STATE_HOME="${XDG_STATE_HOME:-$HOME/.local/state}"
MANIFEST="$DATA_HOME/tubedrop/install-manifest"
purge=0

while [ $# -gt 0 ]; do
  case "$1" in
    --prefix) [ $# -ge 2 ] || { echo "--prefix needs a directory" >&2; exit 2; }; PREFIX="$2"; shift 2 ;;
    --purge) purge=1; shift ;;
    -h|--help) sed -n '2,4p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "unknown option: $1" >&2; exit 2 ;;
  esac
done

# Stop the daemon first (it saves its queue and exits).
if [ -x "$PREFIX/bin/tubedrop" ]; then "$PREFIX/bin/tubedrop" stop >/dev/null 2>&1 || true; fi

# Only ever remove paths with these exact names, however they were recorded.
safe_name() {
  case "$(basename -- "$1")" in
    tubedrop|tubedrop.desktop|tubedrop.svg|devinblack001.tubedrop) return 0 ;;
    *) return 1 ;;
  esac
}

# Take the widget off the bar before its files go.
command -v omarchy >/dev/null 2>&1 && omarchy plugin disable devinblack001.tubedrop >/dev/null 2>&1 || true

entries=()
if [ -r "$MANIFEST" ]; then
  while IFS= read -r line; do entries+=("$line"); done <"$MANIFEST"
else
  echo "No install manifest; using the default locations."
  entries=("file:$PREFIX/bin/tubedrop" "file:$DATA_HOME/applications/tubedrop.desktop" "file:$DATA_HOME/icons/hicolor/scalable/apps/tubedrop.svg" "dir:$CONFIG_HOME/omarchy/plugins/devinblack001.tubedrop")
fi

for e in "${entries[@]}"; do
  kind="${e%%:*}"; path="${e#*:}"
  case "$path" in /*) ;; *) echo "skipping non-absolute entry: $path" >&2; continue ;; esac
  safe_name "$path" || { echo "skipping unexpected entry: $path" >&2; continue; }
  if [ "$kind" = dir ] && [ -d "$path" ]; then
    # Only a directory that is this plugin.
    if grep -q '"id": "devinblack001.tubedrop"' "$path/manifest.json" 2>/dev/null; then rm -rf -- "$path"; echo "Removed $path"; else echo "left $path (not this plugin)"; fi
  elif [ "$kind" = file ] && { [ -e "$path" ] || [ -L "$path" ]; }; then
    rm -f -- "$path"; echo "Removed $path"
  fi
done
rm -f -- "$MANIFEST"
rmdir "$(dirname "$MANIFEST")" 2>/dev/null || true

if command -v omarchy-shell >/dev/null 2>&1; then omarchy-shell shell reloadPlugins >/dev/null 2>&1 || true; fi

if [ "$purge" -eq 1 ]; then
  rm -rf -- "$CONFIG_HOME/tubedrop" "$STATE_HOME/tubedrop"
  echo "Removed config and saved queue."
else
  echo "Kept your config and saved queue (use --purge to remove them)."
fi
echo "tubedrop is uninstalled."
