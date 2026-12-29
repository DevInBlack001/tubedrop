#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Progress {
    pub percent: f32,
    pub speed_bps: u64,
    pub eta_s: Option<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    Progress(Progress),
    File(String),
    Title(String),
}

fn num(s: &str) -> Option<f64> {
    let v: f64 = s.trim().parse().ok()?;
    v.is_finite().then_some(v)
}

/// Parse one stdout line produced with the progress templates in `backend`.
pub fn parse_line(line: &str) -> Option<Line> {
    if let Some(rest) = line.strip_prefix("TDTITLE|") {
        let t = crate::meta::clean_title(rest);
        return (!t.is_empty()).then_some(Line::Title(t));
    }
    if let Some(rest) = line.strip_prefix("TDFILE|") {
        let p = rest.trim_end();
        return (!p.is_empty() && p.len() <= 4096 && !p.chars().any(|c| c.is_control())).then(|| Line::File(p.to_owned()));
    }
    let rest = line.strip_prefix("TD|")?;
    let f: Vec<&str> = rest.trim_end().split('|').collect();
    if f.len() != 5 {
        return None;
    }
    let done = num(f[0])?;
    let total = num(f[1]).or_else(|| num(f[2]))?;
    if total <= 0.0 {
        return None;
    }
    Some(Line::Progress(Progress {
        percent: ((done / total) * 100.0).clamp(0.0, 100.0) as f32,
        speed_bps: num(f[3]).map(|v| v.max(0.0) as u64).unwrap_or(0),
        eta_s: num(f[4]).map(|v| v.max(0.0) as u64),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_progress_line_extracts_percent_speed_eta() {
        let l = parse_line("TD|7168|39590038|NA|3135993.6447272347|12").unwrap();
        let Line::Progress(p) = l else { panic!() };
        assert!(p.percent > 0.0 && p.percent < 0.1);
        assert_eq!(p.speed_bps, 3135993);
        assert_eq!(p.eta_s, Some(12));
    }

    #[test]
    fn uses_estimate_when_total_is_missing_and_tolerates_na() {
        let Line::Progress(p) = parse_line("TD|500|NA|1000|NA|NA").unwrap() else { panic!() };
        assert_eq!(p.percent, 50.0);
        assert_eq!(p.speed_bps, 0);
        assert_eq!(p.eta_s, None);
    }

    #[test]
    fn parses_every_line_of_a_real_capture() {
        let text = include_str!("../../tests/fixtures/progress.txt");
        let parsed: Vec<_> = text.lines().filter_map(parse_line).collect();
        assert_eq!(parsed.len(), text.lines().count());
        assert!(matches!(parsed.last(), Some(Line::File(p)) if p.ends_with(".mp4")));
    }

    #[test]
    fn parses_title_lines_and_strips_controls() {
        assert_eq!(parse_line("TDTITLE|My Video"), Some(Line::Title("My Video".into())));
        assert_eq!(parse_line("TDTITLE|A\u{1b}[31mB"), Some(Line::Title("A[31mB".into())));
        assert_eq!(parse_line("TDTITLE|"), None);
    }

    #[test]
    fn rejects_garbage_and_hostile_values() {
        assert_eq!(parse_line("[download] 50%"), None);
        assert_eq!(parse_line("TD|1|2|3"), None);
        assert_eq!(parse_line("TD|inf|inf|NA|NA|NA"), None);
        assert_eq!(parse_line("TD|5|0|NA|NA|NA"), None);
        assert_eq!(parse_line("TDFILE|/a/b\u{1b}[31m"), None);
    }
}
