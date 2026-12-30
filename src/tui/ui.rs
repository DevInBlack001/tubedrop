use super::app::{App, Mode};
use super::theme::Theme;
use super::thumb::{Thumb, THUMB_H};
use crate::engine::job::{Job, JobState};
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph, Wrap};
use ratatui::Frame;

const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

pub fn fmt_speed(bps: u64) -> String {
    match bps {
        0 => "-".into(),
        b if b >= 1 << 20 => format!("{:.1} MB/s", b as f64 / (1u64 << 20) as f64),
        b => format!("{} KB/s", b / 1024),
    }
}

pub fn fmt_eta(s: Option<u64>) -> String {
    match s {
        None => "-".into(),
        Some(s) if s >= 3600 => format!("{}h{:02}m", s / 3600, s % 3600 / 60),
        Some(s) if s >= 60 => format!("{}m{:02}s", s / 60, s % 60),
        Some(s) => format!("{s}s"),
    }
}

pub fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_owned()
    } else {
        let mut o: String = s.chars().take(max.saturating_sub(1)).collect();
        o.push('…');
        o
    }
}

fn tilde(p: &std::path::Path) -> String {
    let shown = tilde_raw(p);
    shown.chars().filter(|c| !crate::meta::is_unsafe_char(*c)).collect()
}

fn tilde_raw(p: &std::path::Path) -> String {
    match crate::paths::home().and_then(|h| p.strip_prefix(&h).ok().map(|r| r.to_path_buf())) {
        Some(r) if r.as_os_str().is_empty() => "~".into(),
        Some(r) => format!("~/{}", r.display()),
        None => p.display().to_string(),
    }
}

fn bar(pct: f32, width: usize) -> String {
    let filled = ((pct.clamp(0.0, 100.0) / 100.0) * width as f32).round() as usize;
    format!("{}{}", "━".repeat(filled), "─".repeat(width - filled))
}

fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width);
    let h = h.min(area.height);
    Rect { x: area.x + (area.width - w) / 2, y: area.y + (area.height - h) / 2, width: w, height: h }
}

fn popup<'a>(f: &mut Frame, area: Rect, w: u16, h: u16, title: &'a str, t: &Theme) -> Rect {
    let r = centered(area, w, h);
    f.render_widget(Clear, r);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(t.accent))
        .style(Style::default().bg(t.bg).fg(t.fg))
        .title(Span::styled(format!(" {title} "), Style::default().fg(t.accent).add_modifier(Modifier::BOLD)));
    let inner = block.inner(r);
    f.render_widget(block, r);
    inner
}

fn hint(keys: &[(&str, &str)], t: &Theme) -> Line<'static> {
    let mut spans = Vec::new();
    for (i, (k, d)) in keys.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled("  ", Style::default()));
        }
        spans.push(Span::styled(k.to_string(), Style::default().fg(t.accent).add_modifier(Modifier::BOLD)));
        spans.push(Span::styled(format!(" {d}"), Style::default().fg(t.muted)));
    }
    Line::from(spans)
}

pub fn draw(f: &mut Frame, app: &App, t: &Theme) {
    let area = f.area();
    f.render_widget(Block::default().style(Style::default().bg(t.bg).fg(t.fg)), area);
    let rows = Layout::vertical([Constraint::Length(1), Constraint::Min(1), Constraint::Length(1), Constraint::Length(1)]).split(area);

    let header = Line::from(vec![
        Span::styled(" tubedrop ", Style::default().fg(t.bg).bg(t.accent).add_modifier(Modifier::BOLD)),
        Span::styled(format!("  {} active", app.active_count()), Style::default().fg(t.fg)),
        Span::styled(format!("   save to {}", tilde(&app.dest)), Style::default().fg(t.muted)),
        Span::styled(if app.manager.is_some() && app.cfg.use_download_manager { "   via Free Download Manager" } else { "" }, Style::default().fg(t.warn)),
    ]);
    f.render_widget(Paragraph::new(header), rows[0]);

    draw_jobs(f, app, t, rows[1]);

    if let Some(n) = &app.notice {
        let c = if n.error { t.err } else { t.ok };
        f.render_widget(Paragraph::new(Span::styled(format!(" {}", clip(&n.text, area.width as usize - 2)), Style::default().fg(c))), rows[2]);
    }
    let mut keys: Vec<(String, String)> = Vec::new();
    // A failed or cancelled download is selected: offer the retry first.
    if matches!(app.selected().map(|j| &j.state), Some(JobState::Failed(_) | JobState::Cancelled)) {
        keys.push(("r".into(), "retry".into()));
    }
    if let Some(j) = app.selected() {
        if j.state == JobState::Done && j.file.is_some() {
            keys.push(("del".into(), "remove".into()));
            keys.push(("D".into(), "delete file".into()));
        } else if j.state.is_finished() {
            keys.push(("del".into(), "remove".into()));
        }
    }
    let failed = app.failed_count();
    if failed > 0 {
        keys.push(("R".into(), format!("retry all {failed} failed")));
    }
    for (k, d) in [("n", "new link"), ("v", "paste clipboard"), ("s", "suggestions"), ("space", "pause"), ("c", "cancel"), ("o", "open"), ("d", "folder"), ("?", "help"), ("q", "quit")] {
        keys.push((k.into(), d.into()));
    }
    let pairs: Vec<(&str, &str)> = keys.iter().map(|(k, d)| (k.as_str(), d.as_str())).collect();
    f.render_widget(Paragraph::new(hint(&pairs, t)), rows[3]);

    match &app.mode {
        Mode::Jobs => {}
        Mode::Link(input) => {
            let r = popup(f, area, 72, 6, "New download", t);
            let lines = vec![
                Line::from(Span::styled("Paste or type a YouTube video or playlist link", Style::default().fg(t.muted))),
                Line::from(vec![Span::styled("> ", Style::default().fg(t.accent)), Span::raw(clip(input, r.width as usize - 4)), Span::styled("▏", Style::default().fg(t.accent))]),
                Line::raw(""),
                hint(&[("enter", "read link"), ("esc", "cancel")], t),
            ];
            f.render_widget(Paragraph::new(lines), r);
        }
        Mode::Fetching { target } => {
            let r = popup(f, area, 72, 6, "Reading link", t);
            let lines = vec![
                Line::from(vec![Span::styled(SPINNER[app.tick % SPINNER.len()], Style::default().fg(t.accent)), Span::raw(" fetching the title…")]),
                Line::from(Span::styled(clip(&target.canonical(), r.width as usize), Style::default().fg(t.muted))),
                Line::raw(""),
                hint(&[("esc", "cancel")], t),
            ];
            f.render_widget(Paragraph::new(lines), r);
        }
        Mode::Preview { target, meta, thumb } => {
            let h = if thumb.is_some() { THUMB_H + 10 } else { 10 };
            let r = popup(f, area, 72, h, "Ready to download", t);
            let mut y = r.y;
            if let Some(th) = thumb {
                draw_thumb(f, th, Rect { x: r.x, y, width: th.w.min(r.width), height: THUMB_H });
                y += THUMB_H + 1;
            }
            let body = Rect { x: r.x, y, width: r.width, height: r.height.saturating_sub(y - r.y) };
            let mut lines = vec![
                Line::from(Span::styled(meta.title.clone(), Style::default().fg(t.fg).add_modifier(Modifier::BOLD))),
                Line::raw(""),
                Line::from(vec![Span::styled("save to ", Style::default().fg(t.muted)), Span::raw(tilde(&app.dest))]),
                Line::from(vec![Span::styled("quality ", Style::default().fg(t.muted)), Span::styled(app.cfg.format.quality.label(), Style::default().fg(t.accent)), Span::styled("   type ", Style::default().fg(t.muted)), Span::styled(app.cfg.format.container.label(), Style::default().fg(t.accent))]),
                Line::raw(""),
            ];
            let mut keys = vec![("enter", "download"), ("f", "quality"), ("c", "type"), ("d", "folder")];
            if matches!(target, crate::url::YtTarget::Video { list: Some(_), .. }) {
                keys.push(("l", "whole playlist"));
            }
            keys.push(("esc", "cancel"));
            lines.push(hint(&keys, t));
            f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), body);
        }
        Mode::Playlist { meta, checked, cursor, range } => {
            let w = area.width.saturating_sub(4).min(100);
            let h = area.height.saturating_sub(2);
            let r = popup(f, area, w, h, &clip(&meta.title, w as usize - 6), t);
            let sel = checked.iter().filter(|c| **c).count();
            let list_h = r.height.saturating_sub(3) as usize;
            let top = cursor.saturating_sub(list_h.saturating_sub(1)).min(meta.entries.len().saturating_sub(list_h));
            let top = if *cursor < top { *cursor } else { top };
            let mut lines = vec![Line::from(Span::styled(format!("{sel} of {} selected   saving as {}", meta.entries.len(), app.cfg.format.label()), Style::default().fg(t.muted)))];
            for (i, e) in meta.entries.iter().enumerate().skip(top).take(list_h) {
                let mark = if !e.available { "[-]" } else if checked[i] { "[x]" } else { "[ ]" };
                let style = if !e.available {
                    Style::default().fg(t.muted)
                } else if i == *cursor {
                    Style::default().fg(t.fg).bg(t.sel_bg).add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(t.fg)
                };
                let mark_style = if checked[i] && e.available { style.fg(t.ok) } else { style };
                lines.push(Line::from(vec![
                    Span::styled(format!(" {mark} "), mark_style),
                    Span::styled(format!("{:>3}. {}", e.index, clip(&e.title, r.width as usize - 12)), style),
                ]));
            }
            f.render_widget(Paragraph::new(lines), Rect { height: r.height.saturating_sub(2), ..r });
            let foot = match range {
                Some(rg) => Line::from(vec![Span::styled("range ", Style::default().fg(t.accent)), Span::raw(rg.clone()), Span::styled("▏", Style::default().fg(t.accent)), Span::styled("  (e.g. 37-  or  1,4,7-9)  enter apply  esc back", Style::default().fg(t.muted))]),
                None => hint(&[("space", "toggle"), ("a", "all"), ("n", "none"), ("i", "invert"), ("r", "range"), ("f", "quality"), ("c", "type"), ("d", "folder"), ("enter", "download"), ("esc", "cancel")], t),
            };
            f.render_widget(Paragraph::new(foot), Rect { y: r.y + r.height - 1, height: 1, ..r });
        }
        Mode::Dest { input, .. } => {
            let r = popup(f, area, 76, 10, "Download folder", t);
            let marks = super::app::bookmarks();
            let mut lines = vec![
                Line::from(vec![Span::styled("> ", Style::default().fg(t.accent)), Span::raw(clip(input, r.width as usize - 4)), Span::styled("▏", Style::default().fg(t.accent))]),
                Line::from(Span::styled("A folder that does not exist yet is created.", Style::default().fg(t.muted))),
                Line::raw(""),
            ];
            for m in marks.iter().take(4) {
                lines.push(Line::from(Span::styled(format!("  {}", tilde(m)), Style::default().fg(t.muted))));
            }
            let mut keys = vec![("enter", "use"), ("tab", "next place")];
            if app.can_pick_dir {
                keys.push(("ctrl+f", "browse with fim"));
            }
            keys.push(("esc", "back"));
            lines.push(Line::raw(""));
            lines.push(hint(&keys, t));
            f.render_widget(Paragraph::new(lines), r);
        }
        Mode::Suggest { items, cursor } => {
            let h = (items.len() as u16 + 4).min(area.height.saturating_sub(2));
            let r = popup(f, area, 76, h, "From your clipboard history", t);
            let mut lines = Vec::new();
            for (i, it) in items.iter().enumerate().take(r.height.saturating_sub(2) as usize) {
                let style = if i == *cursor { Style::default().fg(t.fg).bg(t.sel_bg) } else { Style::default().fg(t.muted) };
                lines.push(Line::from(Span::styled(clip(&it.canonical(), r.width as usize), style)));
            }
            f.render_widget(Paragraph::new(lines), Rect { height: r.height.saturating_sub(1), ..r });
            f.render_widget(Paragraph::new(hint(&[("enter", "read link"), ("esc", "back")], t)), Rect { y: r.y + r.height - 1, height: 1, ..r });
        }
        Mode::ConfirmDelete { title, .. } => {
            let r = popup(f, area, 64, 7, "Delete file", t);
            let lines = vec![
                Line::from(Span::styled(clip(title, r.width as usize), Style::default().fg(t.fg))),
                Line::from(Span::styled("The file is removed from disk and cannot be recovered.", Style::default().fg(t.warn))),
                Line::raw(""),
                hint(&[("y", "delete the file"), ("any other key", "keep it")], t),
            ];
            f.render_widget(Paragraph::new(lines), r);
        }
        Mode::Help => {
            let r = popup(f, area, 60, 20, "Keys", t);
            let rows = [
                ("paste", "any YouTube link, anywhere"),
                ("n", "type a link"),
                ("v", "use the link on the clipboard"),
                ("s", "pick from clipboard history"),
                ("j / k", "move"),
                ("space", "pause or resume"),
                ("c", "cancel"),
                ("r", "retry the selected failed download"),
                ("R", "retry every failed download"),
                ("x", "clear all finished jobs"),
                ("del", "remove the selected one from the list"),
                ("D", "delete its file from disk (asks first)"),
                ("o", "open the folder"),
                ("d", "choose the download folder"),
                ("q", "quit (downloads keep running)"),
                ("", ""),
                ("playlist", "space  a  n  i  r (range)  enter"),
            ];
            let lines: Vec<Line> = rows.iter().map(|(k, d)| Line::from(vec![Span::styled(format!("{k:>9}  "), Style::default().fg(t.accent)), Span::raw(*d)])).collect();
            f.render_widget(Paragraph::new(lines), r);
        }
    }
}

fn draw_thumb(f: &mut Frame, th: &Thumb, area: Rect) {
    let w = th.w as usize;
    let lines: Vec<Line> = (0..THUMB_H as usize)
        .map(|row| {
            Line::from(
                (0..w)
                    .map(|c| {
                        let top = th.px[2 * row * w + c];
                        let bot = th.px[(2 * row + 1) * w + c];
                        Span::styled("▀", Style::default().fg(Color::Rgb(top[0], top[1], top[2])).bg(Color::Rgb(bot[0], bot[1], bot[2])))
                    })
                    .collect::<Vec<_>>(),
            )
        })
        .collect();
    f.render_widget(Paragraph::new(lines).alignment(Alignment::Left), area);
}

fn draw_jobs(f: &mut Frame, app: &App, t: &Theme, area: Rect) {
    if app.jobs.is_empty() {
        let msg = vec![
            Line::from(Span::styled("No downloads yet", Style::default().fg(t.fg).add_modifier(Modifier::BOLD))),
            Line::from(Span::styled("Paste a YouTube link, or press n to type one.", Style::default().fg(t.muted))),
        ];
        let r = centered(area, area.width, 2);
        f.render_widget(Paragraph::new(msg).alignment(Alignment::Center), r);
        return;
    }
    let h = area.height as usize;
    let top = app.cursor.saturating_sub(h.saturating_sub(1));
    let lines: Vec<Line> = app.jobs.iter().enumerate().skip(top).take(h).map(|(i, j)| job_line(j, i == app.cursor, t, area.width as usize)).collect();
    f.render_widget(Paragraph::new(lines), area);
}

fn job_line(j: &Job, selected: bool, t: &Theme, width: usize) -> Line<'static> {
    let (icon, color) = match &j.state {
        JobState::Running => ("▶", t.accent),
        JobState::Paused => ("⏸", t.warn),
        JobState::Queued => ("…", t.muted),
        JobState::Done => ("✔", t.ok),
        JobState::Failed(_) => ("✘", t.err),
        JobState::Cancelled => ("⊘", t.muted),
    };
    let bg = if selected { t.sel_bg } else { t.bg };
    let base = Style::default().bg(bg).fg(t.fg);
    let detail = match &j.state {
        JobState::Running | JobState::Paused => format!("{:>10} {:>7}", fmt_speed(j.speed_bps), fmt_eta(j.eta_s)),
        JobState::Queued => format!("{:>18}", "queued"),
        JobState::Done => format!("{:>18}", "done"),
        JobState::Cancelled => format!("{:>18}", "cancelled"),
        JobState::Failed(_) => format!("{:>18}", "failed"),
    };
    let mut title = j.title.clone();
    if let JobState::Failed(m) = &j.state {
        title = format!("{title}  ({m})");
    }
    let fixed = 2 + 5 + 13 + 19 + 2;
    let title = clip(&title, width.saturating_sub(fixed).max(8));
    let spans = vec![
        Span::styled(format!("{icon} "), base.fg(color)),
        Span::styled(format!("{:>4.0}% ", j.percent), base),
        Span::styled(format!("{} ", bar(j.percent, 10)), base.fg(color)),
        Span::styled(format!("{detail}  "), base.fg(t.muted)),
        Span::styled(title, base),
    ];
    let used: usize = spans.iter().map(|s| s.content.chars().count()).sum();
    let mut spans = spans;
    if used < width {
        spans.push(Span::styled(" ".repeat(width - used), base));
    }
    Line::from(spans)
}
