//! What a download is saved as: a quality ceiling and a file type.
//!
//! The default is MP4 with H.264 video and AAC audio, which every common
//! player decodes. WebM (VP9/Opus) is available but never chosen unasked.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Quality {
    #[default]
    Best,
    P1080,
    P720,
    P480,
    Audio,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Container {
    #[default]
    Mp4,
    Mkv,
    Webm,
    Mp3,
    M4a,
    Opus,
}

impl Container {
    pub fn label(self) -> &'static str {
        match self {
            Container::Mp4 => "mp4",
            Container::Mkv => "mkv",
            Container::Webm => "webm",
            Container::Mp3 => "mp3",
            Container::M4a => "m4a",
            Container::Opus => "opus",
        }
    }
    pub fn is_audio(self) -> bool {
        matches!(self, Container::Mp3 | Container::M4a | Container::Opus)
    }
}

impl Quality {
    pub const ALL: [Quality; 5] = [Quality::Best, Quality::P1080, Quality::P720, Quality::P480, Quality::Audio];

    pub fn label(self) -> &'static str {
        match self {
            Quality::Best => "best",
            Quality::P1080 => "1080p",
            Quality::P720 => "720p",
            Quality::P480 => "480p",
            Quality::Audio => "audio only",
        }
    }
    fn height(self) -> Option<u32> {
        match self {
            Quality::P1080 => Some(1080),
            Quality::P720 => Some(720),
            Quality::P480 => Some(480),
            Quality::Best | Quality::Audio => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Format {
    pub quality: Quality,
    pub container: Container,
}

impl Format {
    /// Make the file type match the quality: audio only uses an audio type,
    /// everything else a video type. Requests from other clients pass through this.
    pub fn normalized(mut self) -> Format {
        match (self.quality == Quality::Audio, self.container.is_audio()) {
            (true, false) => self.container = Container::Mp3,
            (false, true) => self.container = Container::Mp4,
            _ => {}
        }
        self
    }

    pub fn next_quality(self) -> Format {
        let i = Quality::ALL.iter().position(|q| *q == self.quality).unwrap_or(0);
        Format { quality: Quality::ALL[(i + 1) % Quality::ALL.len()], ..self }.normalized()
    }

    pub fn next_container(self) -> Format {
        let list: &[Container] = if self.quality == Quality::Audio { &[Container::Mp3, Container::M4a, Container::Opus] } else { &[Container::Mp4, Container::Mkv, Container::Webm] };
        let i = list.iter().position(|c| *c == self.container).unwrap_or(0);
        Format { container: list[(i + 1) % list.len()], ..self }
    }

    pub fn label(self) -> String {
        format!("{} {}", self.quality.label(), self.container.label())
    }

    /// The yt-dlp arguments that select and package this format.
    pub fn args(self) -> Vec<String> {
        let f = self.normalized();
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        if f.quality == Quality::Audio {
            let sel = if f.container == Container::M4a { "ba[ext=m4a]/ba/b" } else { "ba/b" };
            let mut a = s(&["-f", sel, "-x", "--audio-format", f.container.label()]);
            if f.container == Container::Mp3 {
                a.extend(s(&["--audio-quality", "0"]));
            }
            return a;
        }
        let res = f.quality.height().map(|h| format!("res:{h}")).unwrap_or_else(|| "res".into());
        // MP4 puts the codec first so a high-resolution VP9 stream never wins over H.264.
        let (sort, merge) = match f.container {
            Container::Mp4 => (format!("vcodec:h264,{res},acodec:aac"), "mp4"),
            Container::Webm => (format!("{res},vcodec:vp9,acodec:opus"), "webm"),
            _ => (res, "mkv"),
        };
        let mut a = s(&["-f", "bv*+ba/b", "-S"]);
        a.push(sort);
        a.extend(s(&["--merge-output-format", merge]));
        if f.container != Container::Mkv {
            a.extend(s(&["--remux-video", merge]));
        }
        a
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_best_mp4_with_h264() {
        let a = Format::default().args();
        assert!(a.contains(&"mp4".to_string()));
        assert!(a.iter().any(|x| x.starts_with("vcodec:h264")));
    }

    #[test]
    fn height_caps_apply() {
        let a = Format { quality: Quality::P720, container: Container::Mkv }.args();
        assert!(a.contains(&"res:720".to_string()));
        assert!(a.contains(&"mkv".to_string()));
    }

    #[test]
    fn audio_uses_audio_container_and_extracts() {
        let a = Format { quality: Quality::Audio, container: Container::Mp4 }.args();
        assert!(a.contains(&"-x".to_string()));
        assert!(a.contains(&"mp3".to_string()));
        let m = Format { quality: Quality::Audio, container: Container::M4a }.args();
        assert!(m.contains(&"m4a".to_string()));
    }

    #[test]
    fn cycling_keeps_type_matching_quality() {
        let mut f = Format::default();
        for _ in 0..4 {
            f = f.next_quality();
        }
        assert_eq!(f.quality, Quality::Audio);
        assert!(f.container.is_audio());
        assert_eq!(f.next_quality().quality, Quality::Best);
        assert!(!f.next_quality().container.is_audio());
        assert_eq!(Format::default().next_container().container, Container::Mkv);
    }
}
