//! Link preview and playlist listing through `yt-dlp`. All output is
//! untrusted: it is size-capped, titles are clipped and stripped of control
//! characters, and ids must pass the same alphabet check as pasted URLs.

use crate::url::{video_url, YtTarget};
use serde::Deserialize;
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::process::Command;

pub const MAX_OUTPUT: usize = 8 * 1024 * 1024;
pub const MAX_TITLE: usize = 300;
pub const MAX_ENTRIES: usize = 5000;
pub const FETCH_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub title: String,
    pub available: bool,
    pub index: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Meta {
    pub title: String,
    pub thumbnail: Option<String>,
    /// Empty for a single video; one row per playlist item otherwise.
    pub entries: Vec<Entry>,
    pub is_playlist: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum MetaError {
    Tooling(String),
    TooLarge,
    Timeout,
    Parse,
}

impl std::fmt::Display for MetaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MetaError::Tooling(m) => write!(f, "{m}"),
            MetaError::TooLarge => f.write_str("the reply was too large"),
            MetaError::Timeout => f.write_str("timed out reading the link"),
            MetaError::Parse => f.write_str("could not understand the reply"),
        }
    }
}

/// Control characters plus the invisible direction and spacing marks that can
/// make text render differently from what it says (bidi overrides, zero-width).
pub fn is_unsafe_char(c: char) -> bool {
    c.is_control() || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
}

pub fn clean_title(s: &str) -> String {
    let s: String = s.chars().filter(|c| !is_unsafe_char(*c)).collect();
    let s = s.trim();
    if s.chars().count() <= MAX_TITLE {
        s.to_owned()
    } else {
        let mut o: String = s.chars().take(MAX_TITLE).collect();
        o.push('\u{2026}');
        o
    }
}

#[derive(Deserialize)]
struct RawEntry {
    id: Option<String>,
    title: Option<String>,
    availability: Option<String>,
}

#[derive(Deserialize)]
struct Raw {
    id: Option<String>,
    title: Option<String>,
    thumbnail: Option<String>,
    #[serde(rename = "_type")]
    kind: Option<String>,
    entries: Option<Vec<Option<RawEntry>>>,
}

pub fn parse(json: &[u8]) -> Result<Meta, MetaError> {
    if json.len() > MAX_OUTPUT {
        return Err(MetaError::TooLarge);
    }
    let raw: Raw = serde_json::from_slice(json).map_err(|_| MetaError::Parse)?;
    let title = clean_title(raw.title.as_deref().unwrap_or(""));
    let is_playlist = raw.kind.as_deref() == Some("playlist") || raw.entries.is_some();
    if is_playlist {
        let mut entries = Vec::new();
        for (i, e) in raw.entries.unwrap_or_default().into_iter().enumerate().take(MAX_ENTRIES) {
            let Some(e) = e else { continue };
            let Some(id) = e.id.filter(|id| video_url(id).is_some()) else { continue };
            let t = clean_title(e.title.as_deref().unwrap_or(""));
            let unavailable = matches!(e.availability.as_deref(), Some("needs_auth") | Some("private") | Some("premium_only") | Some("subscriber_only"))
                || t == "[Private video]"
                || t == "[Deleted video]";
            entries.push(Entry { id, title: t, available: !unavailable, index: i + 1 });
        }
        let thumb = entries.first().and_then(|e| thumb_for(&e.id));
        Ok(Meta { title, thumbnail: thumb, entries, is_playlist: true })
    } else {
        let id = raw.id.filter(|id| video_url(id).is_some()).ok_or(MetaError::Parse)?;
        // yt-dlp's own thumbnail is often WebP (decoded in the TUI); the stable JPEG is the fallback.
        let thumbnail = raw.thumbnail.filter(|t| thumbnail_ok(t)).or_else(|| thumb_for(&id));
        Ok(Meta { title, thumbnail, entries: Vec::new(), is_playlist: false })
    }
}

fn thumbnail_ok(u: &str) -> bool {
    u.len() <= 512 && u.starts_with("https://i.ytimg.com/")
}

/// The stable YouTube thumbnail URL for a video id.
pub fn thumb_for(id: &str) -> Option<String> {
    video_url(id).map(|_| format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"))
}

fn is_executable(p: &std::path::Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false)
}

pub fn find_tool(name: &str) -> Option<std::path::PathBuf> {
    let var = format!("TUBEDROP_{}", name.to_ascii_uppercase().replace('-', "_"));
    if let Some(p) = std::env::var_os(&var) {
        let p = std::path::PathBuf::from(p);
        if p.is_absolute() && p.is_file() {
            return Some(p);
        }
    }
    let mut dirs: Vec<std::path::PathBuf> = ["/usr/bin", "/usr/local/bin", "/bin"].iter().map(std::path::PathBuf::from).collect();
    if let Some(h) = crate::paths::home() {
        dirs.push(h.join(".local/bin"));
        dirs.push(h.join(".cargo/bin"));
    }
    // Other layouts (NixOS, Homebrew on Linux, /opt): use the absolute entries of $PATH.
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path).filter(|d| d.is_absolute()));
    }
    dirs.into_iter().map(|d| d.join(name)).find(|p| is_executable(p))
}

pub async fn fetch(target: &YtTarget) -> Result<Meta, MetaError> {
    let ytdlp = find_tool("yt-dlp").ok_or_else(|| MetaError::Tooling("yt-dlp is not installed".into()))?;
    let mut cmd = Command::new(ytdlp);
    cmd.arg("--no-warnings");
    match target {
        YtTarget::Playlist { .. } => {
            cmd.args(["--flat-playlist", "-J"]);
        }
        YtTarget::Video { .. } => {
            cmd.args(["--no-playlist", "--skip-download", "--print", "%(.{id,title,thumbnail})j"]);
        }
    }
    cmd.arg("--").arg(target.canonical());
    cmd.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).stdin(std::process::Stdio::null()).kill_on_drop(true);
    let mut child = cmd.spawn().map_err(|e| MetaError::Tooling(format!("cannot start yt-dlp: {e}")))?;
    let mut out = child.stdout.take().ok_or(MetaError::Parse)?;
    let read = async {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 65536];
        loop {
            let n = out.read(&mut chunk).await.map_err(|_| MetaError::Parse)?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
            if buf.len() > MAX_OUTPUT {
                return Err(MetaError::TooLarge);
            }
        }
        Ok(buf)
    };
    let buf = match tokio::time::timeout(FETCH_TIMEOUT, read).await {
        Ok(r) => r?,
        Err(_) => return Err(MetaError::Timeout),
    };
    let _ = child.wait().await;
    parse(&buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIDEO: &[u8] = include_bytes!("../tests/fixtures/video.json");
    const PLAYLIST: &[u8] = include_bytes!("../tests/fixtures/playlist.json");

    #[test]
    fn parses_single_video_title() {
        let m = parse(VIDEO).unwrap();
        assert!(!m.is_playlist);
        assert_eq!(m.title, "Example Video Title (Official)");
        assert_eq!(m.thumbnail.as_deref(), Some("https://i.ytimg.com/vi_webp/dQw4w9WgXcQ/maxresdefault.webp"));
    }

    #[test]
    fn parses_playlist_entries_in_order() {
        let m = parse(PLAYLIST).unwrap();
        assert!(m.is_playlist);
        assert_eq!(m.entries.len(), 6);
        assert_eq!(m.entries[0].index, 1);
        assert_eq!(m.entries[3].index, 4);
        assert!(m.entries[0].title.starts_with("Example video"));
    }

    #[test]
    fn marks_private_entries_unavailable() {
        let m = parse(PLAYLIST).unwrap();
        assert!(m.entries[0].available);
        assert!(!m.entries[4].available);
        assert!(!m.entries[5].available);
    }

    #[test]
    fn clips_long_titles_and_strips_controls() {
        let long = format!(r#"{{"id":"dQw4w9WgXcQ","title":"{}\u001b[31mx"}}"#, "a".repeat(900));
        let m = parse(long.as_bytes()).unwrap();
        assert!(m.title.chars().count() <= MAX_TITLE + 1);
        assert!(!m.title.contains('\u{1b}'));
    }

    #[test]
    fn strips_bidi_overrides_and_zero_width_characters() {
        assert_eq!(clean_title("a\u{202E}b\u{200B}c\u{2066}d\u{FEFF}"), "abcd");
    }

    #[test]
    fn rejects_oversized_output() {
        let big = vec![b' '; MAX_OUTPUT + 1];
        assert_eq!(parse(&big), Err(MetaError::TooLarge));
    }

    #[test]
    fn drops_entries_with_malformed_ids_and_foreign_thumbnails() {
        let j = br#"{"_type":"playlist","title":"p","entries":[{"id":"a;b","title":"x"},null,{"id":"dQw4w9WgXcQ","title":"ok"}]}"#;
        let m = parse(j).unwrap();
        assert_eq!(m.entries.len(), 1);
        assert_eq!(m.entries[0].id, "dQw4w9WgXcQ");
        let v = br#"{"id":"dQw4w9WgXcQ","title":"t","thumbnail":"http://evil.example/x.jpg"}"#;
        assert_eq!(parse(v).unwrap().thumbnail.as_deref(), Some("https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg"));
    }

    /// Live check, run with `TUBEDROP_LIVE_URL=<link> cargo test live -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore]
    async fn live_fetch() {
        let url = std::env::var("TUBEDROP_LIVE_URL").expect("set TUBEDROP_LIVE_URL");
        let t = crate::url::parse_youtube(&url).unwrap();
        let m = fetch(&t).await.unwrap();
        println!("{} | playlist={} | entries={} | thumb={:?}", m.title, m.is_playlist, m.entries.len(), m.thumbnail);
        assert!(!m.title.is_empty());
    }
}
