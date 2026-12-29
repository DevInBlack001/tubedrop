//! YouTube links found in the clipboard history, offered as suggestions. Only
//! text that passes `parse_youtube` is kept; the rest of the file is never
//! stored or shown.

use crate::url::{parse_youtube, YtTarget};

const MAX_HISTORY_BYTES: u64 = 4 * 1024 * 1024;
pub const MAX_SUGGESTIONS: usize = 20;

pub fn history_path() -> Option<std::path::PathBuf> {
    if let Some(p) = std::env::var_os("TUBEDROP_CLIPBOARD_HISTORY").map(std::path::PathBuf::from).filter(|p| p.is_absolute()) {
        return Some(p);
    }
    let base = std::env::var_os("XDG_STATE_HOME").map(std::path::PathBuf::from).filter(|p| p.is_absolute()).or_else(|| crate::paths::home().map(|h| h.join(".local/state")))?;
    Some(base.join("omarchy/clipboard-history.json"))
}

pub fn extract(text: &str) -> Vec<YtTarget> {
    let mut out: Vec<YtTarget> = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find("http") {
        let tail = &rest[i..];
        let end = tail.find(|c: char| c.is_whitespace() || c == '"' || c == '\\' || c == '<' || c == '>').unwrap_or(tail.len());
        if let Ok(t) = parse_youtube(&tail[..end]) {
            if !out.contains(&t) {
                out.push(t);
            }
        }
        rest = &tail[end.max(4)..];
        if out.len() >= MAX_SUGGESTIONS {
            break;
        }
    }
    out
}

pub fn suggestions() -> Vec<YtTarget> {
    history_path().and_then(|p| crate::paths::read_bounded(&p, MAX_HISTORY_BYTES).ok()).map(|t| extract(&t)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_youtube_links_without_duplicates() {
        let j = r#"[{"type":"text","text":"https://github.com/x/y.git"},{"type":"text","text":"https://www.youtube.com/watch?v=dQw4w9WgXcQ&pp=abc"},{"text":"https://youtu.be/dQw4w9WgXcQ"},{"text":"https://youtube.com/playlist?list=PLabcdefghij"},{"text":"secret password text"}]"#;
        let v = extract(j);
        assert_eq!(v.len(), 2);
        assert!(matches!(v[0], YtTarget::Video { .. }));
        assert!(matches!(v[1], YtTarget::Playlist { .. }));
    }

    #[test]
    fn caps_the_number_of_suggestions() {
        let many: String = (0..100).map(|i| format!("https://youtu.be/dQw4w9W{i:04} ")).collect();
        assert_eq!(extract(&many).len(), MAX_SUGGESTIONS);
    }
}
