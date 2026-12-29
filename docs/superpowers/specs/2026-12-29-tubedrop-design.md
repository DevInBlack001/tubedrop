# tubedrop: TUI YouTube downloader and Omarchy shell plugin

Status: approved by the user on 2026-12-29.

## Intent

Paste a YouTube link into a terminal UI, see its title (and a thumbnail when one is available), and download it. Downloads run concurrently: paste, start, paste, start, and all of them proceed at once. A bar widget in the Omarchy shell shows the active downloads. Playlists can be pasted whole and the user selects which entries to keep.

## Goals

- Rust core and TUI, QML bar widget plugin (`devinblack001.tubedrop`).
- Link preview: title always, thumbnail best effort (never blocks or fails a download).
- Playlist checklist (toggle one, all, none) before queueing.
- Many concurrent jobs, with a configurable cap (default 4).
- FDM-style job list: progress, speed, ETA, pause, cancel, retry.
- Per-job destination, default `~/Downloads`, last choice remembered, selectable in the TUI.
- Optional handoff to Free Download Manager (detected by a real `freedownloadmanager` binary) or another manager; fall back to the built-in downloader.
- Bar widget shows the active count; its popup lists 5 to 10 jobs; click opens the TUI.
- "Open folder" launches fim if present, else the `xdg-open` default file manager.
- Offer YouTube links from the clipboard history as paste suggestions.
- Published on GitHub (author DevInBlack001) with README, CHANGELOG, LICENSE, 2 or 3 screenshots.

## Non-goals

- Sites other than what `yt-dlp` handles by default are not specially supported or tested.
- No account login or cookie management in v1.
- No built-in download engine; `yt-dlp` does the work.

## Anti-goals

- Downloads must not die when the TUI closes.
- No shell string building; no network calls other than through `yt-dlp` and thumbnail fetches.

## Constraints and findings

- `yt-dlp`, `ffmpeg`, `chafa`, `cargo` are installed.
- `/usr/bin/fdm` is the unrelated mail tool, not Free Download Manager. Detection must look for `freedownloadmanager`, never `fdm`.
- fim has no folder-pick mode; one is added to fim first (separate repo, separate release).
- Security checklist applies: bounded reads, validated URLs and ids, plain-text QML, argument-list subprocesses with resolved absolute paths, symlink rejection on state files.

## Approaches

1. Daemon plus clients (chosen): one Rust binary; a user daemon owns the queue and `yt-dlp` children; TUI and QML widget are clients over a Unix socket. Survives TUI exit; one source of truth.
2. TUI-only process plus state file: simpler, but downloads die with the TUI. Rejected.
3. QML-only UI: drops the requested TUI. Rejected.

## Design

- Crate `tubedrop` (ratatui, tokio, serde). Subcommands: `tubedrop` (TUI, starts the daemon if absent), `tubedrop daemon`, `tubedrop status --json` (used by the widget).
- Preview: `yt-dlp --flat-playlist -J <url>` bounded in size and time; thumbnail via `chafa` if fetchable.
- Daemon state is persisted to `$XDG_STATE_HOME/tubedrop/` so the queue survives restarts.
- Socket at `$XDG_RUNTIME_DIR/tubedrop.sock`, mode 0600.
- Folder picking uses fim's new pick mode when fim supports it; otherwise a built-in path prompt with bookmarks.
- Plugin id `devinblack001.tubedrop`, `bar-widget` kind, strings in `i18n/en.json`.

## Left to the builder

Key bindings, exact socket protocol, theme colors (follow the live Omarchy theme as fim does), config file format.
