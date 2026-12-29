//! Best-effort thumbnails: fetched with `curl` from the fixed YouTube image
//! host, decoded in-process and drawn with half-block characters. Any failure
//! simply means no picture; the title is always enough.

use std::process::{Command, Stdio};

pub const THUMB_W: u16 = 42;
pub const THUMB_H: u16 = 12;
const MAX_BYTES: &str = "2000000";

#[derive(Debug, Clone, PartialEq)]
pub struct Thumb {
    pub w: u16,
    /// Row-major RGB, `w` by `2 * THUMB_H` pixels (two pixels per cell).
    pub px: Vec<[u8; 3]>,
}

pub fn allowed(url: &str) -> bool {
    url.len() <= 512 && url.starts_with("https://i.ytimg.com/") && !url.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// The JPEG that always exists for the video a thumbnail URL belongs to.
pub fn fallback_url(url: &str) -> Option<String> {
    let mut parts = url.strip_prefix("https://i.ytimg.com/")?.split('/');
    let (kind, id) = (parts.next()?, parts.next()?);
    if !kind.starts_with("vi") || id.len() < 6 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        return None;
    }
    Some(format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg")).filter(|u| u != url)
}

/// Fetch and decode a thumbnail; when that fails, try the stable JPEG.
pub fn fetch(url: &str) -> Option<Thumb> {
    fetch_one(url).or_else(|| fetch_one(&fallback_url(url)?))
}

fn fetch_one(url: &str) -> Option<Thumb> {
    if !allowed(url) {
        return None;
    }
    let curl = crate::meta::find_tool("curl")?;
    let out = Command::new(curl)
        .args(["--silent", "--fail", "--location", "--max-time", "10", "--max-filesize", MAX_BYTES, "--proto", "=https", "--proto-redir", "=https", "--"])
        .arg(url)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() || out.stdout.len() > 2_000_000 {
        return None;
    }
    decode(&out.stdout)
}

pub fn decode(bytes: &[u8]) -> Option<Thumb> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let img = reader.decode().ok()?;
    let small = image::imageops::resize(&img.to_rgb8(), THUMB_W as u32, THUMB_H as u32 * 2, image::imageops::FilterType::Triangle);
    Some(Thumb { w: THUMB_W, px: small.pixels().map(|p| p.0).collect() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_youtube_image_host_is_allowed() {
        assert!(allowed("https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg"));
        assert!(!allowed("http://i.ytimg.com/vi/x/y.jpg"));
        assert!(!allowed("https://evil.example/i.ytimg.com/"));
        assert!(!allowed("https://i.ytimg.com/a b"));
    }

    #[test]
    fn garbage_bytes_give_no_thumbnail() {
        assert_eq!(decode(b"not an image"), None);
    }

    #[test]
    fn oversized_images_are_refused() {
        let mut buf = Vec::new();
        let img = image::RgbImage::from_pixel(5000, 8, image::Rgb([1, 2, 3]));
        image::DynamicImage::ImageRgb8(img).write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png).unwrap();
        assert_eq!(decode(&buf), None);
    }

    #[test]
    fn decodes_webp() {
        let mut buf = Vec::new();
        let img = image::RgbImage::from_pixel(64, 36, image::Rgb([200, 100, 50]));
        image::DynamicImage::ImageRgb8(img).write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::WebP).unwrap();
        assert_eq!(&buf[8..12], b"WEBP");
        let t = decode(&buf).unwrap();
        assert_eq!(t.px[0], [200, 100, 50]);
    }

    #[test]
    fn fallback_is_the_jpeg_for_the_same_video() {
        assert_eq!(fallback_url("https://i.ytimg.com/vi_webp/dQw4w9WgXcQ/maxresdefault.webp").as_deref(), Some("https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg"));
        assert_eq!(fallback_url("https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg"), None);
        assert_eq!(fallback_url("https://i.ytimg.com/x/../.."), None);
    }

    #[test]
    fn decodes_a_real_png() {
        let mut buf = Vec::new();
        let img = image::RgbImage::from_pixel(64, 36, image::Rgb([10, 20, 30]));
        image::DynamicImage::ImageRgb8(img).write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png).unwrap();
        let t = decode(&buf).unwrap();
        assert_eq!(t.px.len(), THUMB_W as usize * THUMB_H as usize * 2);
        assert_eq!(t.px[0], [10, 20, 30]);
    }
}
