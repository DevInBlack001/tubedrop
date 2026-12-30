# tubedrop

A terminal YouTube downloader that runs many downloads at once, handles whole playlists, and shows them in your Omarchy bar. Paste a link, see its name and thumbnail, press Enter. Paste another while the first one is still going.

![Link preview with thumbnail](assets/preview.png)

## Features

- **Paste to preview.** A pasted link shows the video's name and a thumbnail. If the thumbnail cannot be fetched, the name is still shown and nothing breaks.
- **Quality and file type.** Pick best, 1080p, 720p, 480p or audio only, and save as MP4, MKV or WebM (or MP3, M4A or Opus for audio). The default is MP4 with H.264 and AAC, which plays everywhere. Your last choice is remembered.
- **Playlists with a checklist.** Paste a playlist link, untick what you do not want, or type a range such as `37-` to take everything from item 37 onward.
- **Many downloads at once.** Paste, start, paste, start. All of them download together (default 4 at a time, the rest wait their turn).
- **Keeps going when you close it.** A small background daemon owns the queue. Quit the interface and the downloads continue; the queue is saved and resumes after a restart.
- **You choose where files go.** Defaults to your XDG download folder (`~/Downloads`). Change it any time, and optionally browse with [fim](https://github.com/DevInBlack001/tui-file-manager).
- **Bar widget.** An Omarchy shell widget shows the active count and lists up to 10 downloads.

![Playlist checklist with range selection](assets/playlist.png)

![Concurrent downloads](assets/jobs.png)

## Requirements

| Needed for | Package | Notes |
|---|---|---|
| Downloading | `yt-dlp` | required |
| Merging audio and video | `ffmpeg` | required for most videos |
| Building | `cargo` (Rust) | build time only |
| Thumbnails | `curl` | optional; without it only the title is shown |
| `v` key (paste clipboard) | `wl-clipboard`, `xclip` or `xsel` | optional; pasting into the window always works |
| Folder browsing | `fim` 0.9.0 or newer | optional |
| Bar widget | Omarchy shell | optional |

tubedrop runs on any Linux: Arch and its derivatives (Omarchy, EndeavourOS, Manjaro, CachyOS), Debian and Ubuntu, Fedora, openSUSE and others. The Omarchy extras (live theme colors, clipboard-history suggestions, the bar widget) are used when present and skipped otherwise. External tools are looked up through environment overrides, then standard locations, then the absolute entries of `$PATH`.

## Install

```sh
git clone https://github.com/DevInBlack001/tubedrop
cd tubedrop
./install.sh
```

`install.sh` builds the release binary, installs it to `~/.local/bin`, adds an app-menu entry with an icon, and, when an Omarchy shell is detected, installs the bar widget, enables it and puts it on the bar. It ends with a status report (the same as `tubedrop doctor`). It prints the right package command for your distribution if something is missing. Options: `--prefix DIR`, `--no-plugin`, `--no-bar`, `--no-desktop`.

```sh
./update.sh              # git pull, then reinstall (the daemon is restarted, the queue is kept)
./uninstall.sh           # remove what install.sh added; add --purge to drop config and saved queue
```

Check what is installed and whether the widget is enabled at any time with `tubedrop doctor`. To place the widget by hand: `omarchy plugin enable devinblack001.tubedrop && omarchy bar put devinblack001.tubedrop --section right`.

## Usage

Run `tubedrop`, then paste a YouTube link anywhere in the window (or press `n` to type one, `v` to use the clipboard, `s` to pick from your clipboard history).

| Key | Action |
|---|---|
| paste | read a link and show its preview |
| `n` / `v` / `s` | type a link / use the clipboard / pick from clipboard history |
| `j` `k` | move in the jobs list |
| `space` | pause or resume the selected download |
| `c` / `x` | cancel / clear every finished download from the list |
| `del` or `backspace` | remove the selected finished download from the list (the file stays) |
| `D` | delete the selected completed download's file from disk, after a `y` to confirm |
| `r` / `R` | retry the selected failed download / retry every failed download |
| `o` | open the download folder in your file manager (`xdg-open`) |
| `d` | choose the download folder |
| `?` / `q` | help / quit (downloads keep running) |

In the preview, `enter` downloads, `f` (or `tab`) cycles the quality, `c` cycles the file type, `d` changes the folder, and for a video opened from a playlist `l` loads the whole playlist.

In a playlist: `space` toggles, `a` all, `n` none, `i` invert, `r` range, `f` quality, `c` file type, `enter` downloads the selection, `d` changes the folder. The quality and type apply to the whole selection.

In the folder prompt: type a path (`~/` works), `tab` cycles common places, `ctrl+f` browses with fim. A folder that does not exist yet is created.

Command line:

```sh
tubedrop add URL [DIR] [--quality best|1080|720|480|audio] [--type mp4|mkv|webm|mp3|m4a|opus]
                           # queue one video without the interface
tubedrop status [--json]   # what the bar widget reads
tubedrop stop              # save the queue and stop the daemon
tubedrop doctor            # tools, daemon and bar widget status
```

## Configuration

`~/.config/tubedrop/config.json` (created on first change):

```json
{ "concurrency": 4, "default_dest": null, "last_dest": null, "format": { "quality": "Best", "container": "Mp4" } }
```

Environment overrides: `TUBEDROP_SOCKET`, `TUBEDROP_STATE_DIR`, `TUBEDROP_CONFIG_DIR`, `TUBEDROP_THEME_FILE`, `TUBEDROP_CLIPBOARD_HISTORY`, `TUBEDROP_YT_DLP`, `TUBEDROP_CURL` (tool paths), and for the widget `TUBEDROP_BIN` and `TUBEDROP_TERMINAL`.

## Omarchy bar widget

![Bar widget with 23 active downloads](assets/bar.png)

The widget polls `tubedrop status --json` (every 2 seconds while something downloads or the popup is open, every 15 seconds otherwise). It never starts the daemon. Left click opens a popup with up to 10 downloads; right click opens the interface. All text from the daemon is shown as plain text and bounded.

## Security

- Every pasted link is validated against YouTube hosts and a strict id alphabet before it reaches a subprocess; links follow `--` so they can never be read as options.
- No shell is ever used. Subprocesses get argument lists and resolved absolute paths.
- The daemon socket is mode 0600 in your runtime directory and also checks the peer's user id. Requests are size-limited.
- State, config and theme files are read with a size cap and without following symlinks; the saved queue is re-validated when loaded.
- `yt-dlp` output, thumbnails and clipboard text are bounded, stripped of control and bidirectional characters, and drawn as plain text. Thumbnails come only from `i.ytimg.com` and are decoded with size limits.
- The clipboard history is only scanned when you press `s`, and only YouTube links are kept from it.
- Network access is limited to `yt-dlp` and thumbnail downloads.

## Development

```sh
cargo test                         # unit and TUI tests
node plugin/tests/model.test.js    # plugin data handling
omarchy plugin validate plugin/devinblack001.tubedrop
```

## License

MIT. Copyright (c) 2026 DevInBlack001.
