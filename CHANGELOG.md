# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [0.1.1] - 2026-12-29

### Added

- Retry: `r` retries the selected failed or cancelled download, `R` retries every failed download. The footer offers both when a failed download exists.

## [0.1.0] - 2026-12-29

### Added

- Terminal interface: paste a YouTube link to see its title and a thumbnail (WebP and JPEG), then download it.
- Playlists: paste a playlist link and tick what you want. `space` toggles, `a` selects all, `n` none, `i` inverts, and `r` takes a range such as `37-`, `-10` or `1,4,7-9`. Private and deleted entries are shown and cannot be selected.
- Concurrent downloads: paste, start, paste, start, and everything runs at once (default cap 4, configurable). Pause, resume, cancel, retry and clear from the jobs list, with progress, speed and ETA for each.
- Background daemon that owns the queue, so downloads keep running when the interface closes. The queue is saved and resumes after a restart; the daemon exits after 10 idle minutes.
- Download folder: defaults to the XDG download folder, can be changed per session with a path prompt and quick places, and optionally picked with fim 0.9.0 or newer (`ctrl+f`). The last folder is remembered.
- Clipboard helpers: `v` reads the system clipboard (`wl-paste`, `xclip` or `xsel`) and `s` offers YouTube links found in the Omarchy clipboard history.
- Omarchy shell bar widget (`devinblack001.tubedrop`) showing the active count, with a popup of up to 10 downloads.
- `tubedrop add`, `tubedrop status [--json]`, `tubedrop stop` and `tubedrop doctor` (tools, daemon, widget enabled and on the bar) commands.
- `install.sh`, `update.sh` and `uninstall.sh` for any Linux distribution. The installer adds an app-menu entry with an icon and, on Omarchy, enables the widget and places it on the bar.
- Colors follow the live Omarchy theme when present, with a built-in dark palette otherwise.
