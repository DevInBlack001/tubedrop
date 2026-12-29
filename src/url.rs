//! YouTube URL validation. Every pasted string is untrusted: it is bounded,
//! must be http(s) on an allowlisted host, and ids are restricted to a safe
//! alphabet before they reach any subprocess.

use url::Url;

pub const MAX_URL_LEN: usize = 2048;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum YtTarget {
    /// A single video, with the playlist it was opened from, if any.
    Video { id: String, list: Option<String> },
    Playlist { id: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UrlError {
    Empty,
    TooLong,
    NotUrl,
    BadScheme,
    NotYoutube,
    NoId,
    BadId,
}

impl std::fmt::Display for UrlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            UrlError::Empty => "nothing to download",
            UrlError::TooLong => "link is too long",
            UrlError::NotUrl => "not a link",
            UrlError::BadScheme => "only http and https links are supported",
            UrlError::NotYoutube => "not a YouTube link",
            UrlError::NoId => "no video or playlist id in the link",
            UrlError::BadId => "the video or playlist id is malformed",
        })
    }
}

fn valid_id(s: &str, min: usize) -> bool {
    s.len() >= min && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

pub fn parse_youtube(input: &str) -> Result<YtTarget, UrlError> {
    let input = input.trim();
    if input.is_empty() {
        return Err(UrlError::Empty);
    }
    if input.len() > MAX_URL_LEN {
        return Err(UrlError::TooLong);
    }
    let url = Url::parse(input).map_err(|_| UrlError::NotUrl)?;
    if url.scheme() != "http" && url.scheme() != "https" {
        return Err(UrlError::BadScheme);
    }
    let host = url.host_str().unwrap_or("").to_ascii_lowercase();
    let query = |k: &str| url.query_pairs().find(|(a, _)| a == k).map(|(_, v)| v.into_owned());
    let (video, list) = match host.as_str() {
        "youtu.be" => (url.path_segments().and_then(|mut s| s.next()).filter(|s| !s.is_empty()).map(str::to_owned), query("list")),
        "youtube.com" | "www.youtube.com" | "m.youtube.com" | "music.youtube.com" => {
            let path = url.path();
            let v = if path == "/watch" {
                query("v")
            } else if let Some(rest) = path.strip_prefix("/shorts/").or_else(|| path.strip_prefix("/live/")) {
                Some(rest.split('/').next().unwrap_or("").to_owned()).filter(|s| !s.is_empty())
            } else {
                None
            };
            (v, query("list"))
        }
        _ => return Err(UrlError::NotYoutube),
    };
    if let Some(l) = &list {
        if !valid_id(l, 2) {
            return Err(UrlError::BadId);
        }
    }
    match (video, list) {
        (Some(id), list) => {
            if !valid_id(&id, 6) {
                return Err(UrlError::BadId);
            }
            Ok(YtTarget::Video { id, list })
        }
        (None, Some(id)) if url.path() == "/playlist" => Ok(YtTarget::Playlist { id }),
        _ => Err(UrlError::NoId),
    }
}

impl YtTarget {
    pub fn canonical(&self) -> String {
        match self {
            YtTarget::Video { id, .. } => format!("https://www.youtube.com/watch?v={id}"),
            YtTarget::Playlist { id } => format!("https://www.youtube.com/playlist?list={id}"),
        }
    }
}

/// Canonical URL for a video id taken from a playlist listing.
pub fn video_url(id: &str) -> Option<String> {
    valid_id(id, 6).then(|| format!("https://www.youtube.com/watch?v={id}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_watch_url_and_strips_tracking_params() {
        let t = parse_youtube("https://www.youtube.com/watch?v=dQw4w9WgXcQ&pp=0gcJCfMIAYcqIYzv").unwrap();
        assert_eq!(t, YtTarget::Video { id: "dQw4w9WgXcQ".into(), list: None });
        assert_eq!(t.canonical(), "https://www.youtube.com/watch?v=dQw4w9WgXcQ");
    }

    #[test]
    fn accepts_youtu_be() {
        let t = parse_youtube("https://youtu.be/dQw4w9WgXcQ?si=abc").unwrap();
        assert_eq!(t, YtTarget::Video { id: "dQw4w9WgXcQ".into(), list: None });
    }

    #[test]
    fn accepts_playlist_url_with_tracking() {
        let t = parse_youtube("https://youtube.com/playlist?list=PLabcdefghij_k-l&si=XyZ").unwrap();
        assert_eq!(t, YtTarget::Playlist { id: "PLabcdefghij_k-l".into() });
        assert_eq!(t.canonical(), "https://www.youtube.com/playlist?list=PLabcdefghij_k-l");
    }

    #[test]
    fn watch_with_list_keeps_both() {
        let t = parse_youtube("https://www.youtube.com/watch?v=dQw4w9WgXcQ&list=PLabcdefghij").unwrap();
        assert_eq!(t, YtTarget::Video { id: "dQw4w9WgXcQ".into(), list: Some("PLabcdefghij".into()) });
    }

    #[test]
    fn rejects_other_hosts() {
        assert_eq!(parse_youtube("https://github.com/example/repo.git"), Err(UrlError::NotYoutube));
        assert_eq!(parse_youtube("https://youtube.com.evil.example/watch?v=dQw4w9WgXcQ"), Err(UrlError::NotYoutube));
    }

    #[test]
    fn rejects_non_http_schemes() {
        assert_eq!(parse_youtube("file:///etc/passwd"), Err(UrlError::BadScheme));
        assert_eq!(parse_youtube("ftp://www.youtube.com/watch?v=dQw4w9WgXcQ"), Err(UrlError::BadScheme));
    }

    #[test]
    fn rejects_ids_with_shell_metacharacters() {
        assert_eq!(parse_youtube("https://www.youtube.com/watch?v=a;rm%20-rf%20~"), Err(UrlError::BadId));
        assert_eq!(parse_youtube("https://www.youtube.com/watch?v=--exec%20x"), Err(UrlError::BadId));
    }

    #[test]
    fn rejects_overlong_input_and_empty() {
        let long = format!("https://www.youtube.com/watch?v={}", "a".repeat(3000));
        assert_eq!(parse_youtube(&long), Err(UrlError::TooLong));
        assert_eq!(parse_youtube("   "), Err(UrlError::Empty));
        assert_eq!(parse_youtube("not a url"), Err(UrlError::NotUrl));
    }

    #[test]
    fn rejects_channel_pages_without_ids() {
        assert_eq!(parse_youtube("https://www.youtube.com/@someone"), Err(UrlError::NoId));
    }
}
