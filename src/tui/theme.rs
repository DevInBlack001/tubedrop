//! Colors follow the live Omarchy theme when it can be read, with a built-in
//! dark palette as the fallback.

use ratatui::style::Color;

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub bg: Color,
    pub fg: Color,
    pub muted: Color,
    pub accent: Color,
    pub ok: Color,
    pub warn: Color,
    pub err: Color,
    pub sel_bg: Color,
}

impl Default for Theme {
    fn default() -> Self {
        Theme {
            bg: Color::Rgb(0x14, 0x14, 0x1a),
            fg: Color::Rgb(0xe6, 0xe6, 0xea),
            muted: Color::Rgb(0x7a, 0x7a, 0x88),
            accent: Color::Rgb(0x7a, 0xa2, 0xf7),
            ok: Color::Rgb(0x9e, 0xce, 0x6a),
            warn: Color::Rgb(0xe0, 0xaf, 0x68),
            err: Color::Rgb(0xf7, 0x76, 0x8e),
            sel_bg: Color::Rgb(0x2a, 0x2a, 0x37),
        }
    }
}

fn hex(v: &str) -> Option<Color> {
    let v = v.trim().trim_matches('"').trim_start_matches('#');
    if v.len() != 6 || !v.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(v, 16).ok()?;
    Some(Color::Rgb((n >> 16) as u8, (n >> 8) as u8, n as u8))
}

pub fn parse(text: &str) -> Theme {
    let mut t = Theme::default();
    for line in text.lines().take(200) {
        let Some((k, v)) = line.split_once('=') else { continue };
        let Some(c) = hex(v.split('#').next().map(|_| v).unwrap_or(v)) else { continue };
        match k.trim() {
            "background" => t.bg = c,
            "foreground" => t.fg = c,
            "muted" => t.muted = c,
            "accent" => t.accent = c,
            "green" => t.ok = c,
            "yellow" => t.warn = c,
            "red" => t.err = c,
            "selection" | "lighter_background" => t.sel_bg = c,
            _ => {}
        }
    }
    t
}

pub fn load() -> Theme {
    let path = std::env::var_os("TUBEDROP_THEME_FILE")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            let base = std::env::var_os("XDG_STATE_HOME").map(std::path::PathBuf::from).filter(|p| p.is_absolute()).or_else(|| crate::paths::home().map(|h| h.join(".local/state")))?;
            Some(base.join("omarchy/current/theme/colors.toml"))
        });
    path.and_then(|p| crate::paths::read_bounded(&p, 64 * 1024).ok()).map(|t| parse(&t)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_known_keys_and_ignores_junk() {
        let t = parse("accent = \"#c95961\"\nbackground = \"#140001\"\nred = \"zzzzzz\"\nnonsense\n");
        assert_eq!(t.accent, Color::Rgb(0xc9, 0x59, 0x61));
        assert_eq!(t.bg, Color::Rgb(0x14, 0x00, 0x01));
        assert_eq!(t.err, Theme::default().err);
    }
}
