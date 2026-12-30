//! TUI state and key handling. Pure logic: input goes in, `Cmd` effects come
//! out, and the event loop in `mod.rs` performs them.

use super::thumb::Thumb;
use crate::config::Config;
use crate::engine::job::{Job, JobId, JobRequest, JobState};
use crate::engine::Event;
use crate::meta::Meta;
use crate::proto::Request;
use crate::url::{parse_youtube, video_url, YtTarget};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub const NOTICE_TTL: Duration = Duration::from_secs(6);

#[derive(Debug, Clone, PartialEq)]
pub enum Mode {
    Jobs,
    Link(String),
    Fetching { target: YtTarget },
    Preview { target: YtTarget, meta: Meta, thumb: Option<Thumb> },
    Playlist { meta: Meta, checked: Vec<bool>, cursor: usize, range: Option<String> },
    Dest { input: String, back: Box<Mode> },
    Suggest { items: Vec<YtTarget>, cursor: usize },
    /// Waiting for y/n before deleting a finished download's file.
    ConfirmDelete { id: JobId, title: String },
    Help,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Cmd {
    Fetch { seq: u64, target: YtTarget },
    Thumb { seq: u64, url: String },
    Queue(Vec<JobRequest>),
    HandOff(Vec<JobRequest>),
    Daemon(Request),
    OpenFolder(PathBuf),
    PickDir(PathBuf),
    SaveConfig(Config),
    ReadClipboard,
    Suggestions,
}

#[derive(Debug)]
pub enum Msg {
    Meta { seq: u64, result: Result<Meta, String> },
    Thumb { seq: u64, thumb: Option<Thumb> },
    Event(Event),
    Jobs(Vec<Job>),
    Notice(String, bool),
    Picked(PathBuf),
    Clipboard(String),
    Suggestions(Vec<YtTarget>),
    Disconnected,
}

#[derive(Debug, Clone)]
pub struct Notice {
    pub text: String,
    pub error: bool,
    pub at: Instant,
}

pub struct App {
    pub jobs: Vec<Job>,
    pub mode: Mode,
    pub dest: PathBuf,
    pub cfg: Config,
    pub notice: Option<Notice>,
    pub cursor: usize,
    pub fetch_seq: u64,
    pub can_pick_dir: bool,
    /// A detected download manager (Free Download Manager), if any.
    pub manager: Option<PathBuf>,
    pub quit: bool,
    pub tick: usize,
}

pub fn expand_tilde(s: &str) -> PathBuf {
    let s = s.trim();
    if s == "~" || s.starts_with("~/") {
        if let Some(h) = crate::paths::home() {
            return h.join(s.trim_start_matches('~').trim_start_matches('/'));
        }
    }
    PathBuf::from(s)
}

pub fn bookmarks() -> Vec<PathBuf> {
    let Some(h) = crate::paths::home() else { return Vec::new() };
    let mut v = vec![crate::paths::default_download_dir()];
    for d in ["Videos", "Music", "Documents", "Desktop"] {
        let p = h.join(d);
        if p.is_dir() && !v.contains(&p) {
            v.push(p);
        }
    }
    v
}

impl App {
    pub fn new(cfg: Config, can_pick_dir: bool, manager: Option<PathBuf>) -> Self {
        let dest = cfg.dest();
        App { jobs: Vec::new(), mode: Mode::Jobs, dest, cfg, notice: None, cursor: 0, fetch_seq: 0, can_pick_dir, manager, quit: false, tick: 0 }
    }

    pub fn say(&mut self, text: impl Into<String>, error: bool) {
        self.notice = Some(Notice { text: text.into(), error, at: Instant::now() });
    }

    pub fn expire_notice(&mut self) -> bool {
        if self.notice.as_ref().is_some_and(|n| n.at.elapsed() > NOTICE_TTL) {
            self.notice = None;
            return true;
        }
        false
    }

    pub fn active_count(&self) -> usize {
        self.jobs.iter().filter(|j| j.state.is_active()).count()
    }

    pub fn failed_count(&self) -> usize {
        self.jobs.iter().filter(|j| matches!(j.state, JobState::Failed(_))).count()
    }

    pub fn selected(&self) -> Option<&Job> {
        self.jobs.get(self.cursor)
    }

    fn clamp_cursor(&mut self) {
        self.cursor = self.cursor.min(self.jobs.len().saturating_sub(1));
    }

    // ---- messages from workers ----

    pub fn update(&mut self, msg: Msg) -> Vec<Cmd> {
        match msg {
            Msg::Jobs(j) => {
                self.jobs = j;
                self.clamp_cursor();
            }
            Msg::Event(Event::Updated(job)) => match self.jobs.iter_mut().find(|j| j.id == job.id) {
                Some(slot) => *slot = job,
                None => self.jobs.push(job),
            },
            Msg::Event(Event::Removed(id)) => {
                self.jobs.retain(|j| j.id != id);
                self.clamp_cursor();
            }
            Msg::Notice(t, e) => self.say(t, e),
            Msg::Disconnected => self.say("lost the daemon, reconnecting", true),
            Msg::Meta { seq, result } => {
                if seq != self.fetch_seq || !matches!(self.mode, Mode::Fetching { .. }) {
                    return vec![];
                }
                match result {
                    Err(e) => {
                        self.mode = Mode::Jobs;
                        self.say(e, true);
                    }
                    Ok(meta) if meta.is_playlist => {
                        if meta.entries.is_empty() {
                            self.mode = Mode::Jobs;
                            self.say("that playlist has no videos", true);
                        } else {
                            let checked = meta.entries.iter().map(|e| e.available).collect();
                            self.mode = Mode::Playlist { meta, checked, cursor: 0, range: None };
                        }
                    }
                    Ok(meta) => {
                        let Mode::Fetching { target } = self.mode.clone() else { return vec![] };
                        let cmd = meta.thumbnail.clone().map(|url| Cmd::Thumb { seq, url });
                        self.mode = Mode::Preview { target, meta, thumb: None };
                        return cmd.into_iter().collect();
                    }
                }
            }
            Msg::Thumb { seq, thumb } => {
                if seq == self.fetch_seq {
                    if let Mode::Preview { thumb: slot, .. } = &mut self.mode {
                        *slot = thumb;
                    }
                }
            }
            Msg::Picked(p) => {
                if let Mode::Dest { input, .. } = &mut self.mode {
                    *input = p.to_string_lossy().into_owned();
                }
            }
            Msg::Clipboard(text) => return self.submit_link(&text),
            Msg::Suggestions(items) => {
                if items.is_empty() {
                    self.say("no YouTube links found in the clipboard history", false);
                } else {
                    self.mode = Mode::Suggest { items, cursor: 0 };
                }
            }
        }
        vec![]
    }

    // ---- links ----

    pub fn submit_link(&mut self, raw: &str) -> Vec<Cmd> {
        let first = raw.split_whitespace().next().unwrap_or("");
        match parse_youtube(first) {
            Err(e) => {
                self.mode = Mode::Jobs;
                self.say(format!("{e}"), true);
                vec![]
            }
            Ok(t) => self.start_fetch(t),
        }
    }

    fn start_fetch(&mut self, target: YtTarget) -> Vec<Cmd> {
        self.fetch_seq += 1;
        self.mode = Mode::Fetching { target: target.clone() };
        vec![Cmd::Fetch { seq: self.fetch_seq, target }]
    }

    pub fn on_paste(&mut self, text: &str) -> Vec<Cmd> {
        // Pasted text can carry terminal escapes; keep only printable characters of its first line.
        let first: String = text.lines().next().unwrap_or("").chars().filter(|c| !crate::meta::is_unsafe_char(*c)).collect();
        let text = if matches!(self.mode, Mode::Dest { .. } | Mode::Playlist { range: Some(_), .. }) { first.as_str() } else { text };
        match &mut self.mode {
            Mode::Jobs | Mode::Link(_) | Mode::Suggest { .. } | Mode::Help => self.submit_link(text),
            Mode::Dest { input, .. } => {
                input.push_str(text);
                vec![]
            }
            Mode::Playlist { range: Some(r), .. } => {
                r.push_str(text);
                vec![]
            }
            _ => vec![],
        }
    }

    // ---- keys ----

    pub fn on_key(&mut self, key: KeyEvent) -> Vec<Cmd> {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            self.quit = true;
            return vec![];
        }
        let mode = std::mem::replace(&mut self.mode, Mode::Jobs);
        match mode {
            Mode::Jobs => self.key_jobs(key),
            Mode::Link(input) => self.key_link(input, key),
            Mode::Fetching { target } => {
                if key.code == KeyCode::Esc {
                    self.fetch_seq += 1;
                } else {
                    self.mode = Mode::Fetching { target };
                }
                vec![]
            }
            Mode::Preview { target, meta, thumb } => self.key_preview(target, meta, thumb, key),
            Mode::Playlist { meta, checked, cursor, range } => self.key_playlist(meta, checked, cursor, range, key),
            Mode::Dest { input, back } => self.key_dest(input, back, key),
            Mode::Suggest { items, cursor } => self.key_suggest(items, cursor, key),
            Mode::ConfirmDelete { id, title } => {
                if matches!(key.code, KeyCode::Char('y') | KeyCode::Char('Y')) {
                    self.say(format!("deleted the file for {title}"), false);
                    return vec![Cmd::Daemon(Request::DeleteFile { id })];
                }
                vec![]
            }
            Mode::Help => vec![],
        }
    }

    fn key_jobs(&mut self, key: KeyEvent) -> Vec<Cmd> {
        let sel = self.selected().map(|j| (j.id, j.state.clone(), j.dest.clone()));
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => self.quit = true,
            KeyCode::Char('n') => self.mode = Mode::Link(String::new()),
            KeyCode::Char('v') => return vec![Cmd::ReadClipboard],
            KeyCode::Char('s') => return vec![Cmd::Suggestions],
            KeyCode::Char('?') => self.mode = Mode::Help,
            KeyCode::Char('m') => {
                if self.manager.is_some() {
                    self.cfg.use_download_manager = !self.cfg.use_download_manager;
                    let on = self.cfg.use_download_manager;
                    self.say(if on { "new downloads go to Free Download Manager" } else { "new downloads use the built-in downloader" }, false);
                    return vec![Cmd::SaveConfig(self.cfg.clone())];
                }
                self.say("no download manager found (Free Download Manager is not installed)", true);
            }
            KeyCode::Char('j') | KeyCode::Down => self.cursor = (self.cursor + 1).min(self.jobs.len().saturating_sub(1)),
            KeyCode::Char('k') | KeyCode::Up => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Char(' ') => match sel {
                Some((id, JobState::Running, _)) => return vec![Cmd::Daemon(Request::Pause { id })],
                Some((id, JobState::Paused, _)) => return vec![Cmd::Daemon(Request::Resume { id })],
                _ => {}
            },
            KeyCode::Char('c') => {
                if let Some((id, st, _)) = sel {
                    if st.is_active() {
                        return vec![Cmd::Daemon(Request::Cancel { id })];
                    }
                }
            }
            KeyCode::Char('r') => match sel {
                Some((id, JobState::Failed(_) | JobState::Cancelled, _)) => {
                    self.say("retrying", false);
                    return vec![Cmd::Daemon(Request::Retry { id })];
                }
                Some(_) => self.say("only a failed or cancelled download can be retried", true),
                None => {}
            },
            KeyCode::Char('R') => {
                let n = self.failed_count();
                if n == 0 {
                    self.say("no failed downloads to retry", false);
                } else {
                    self.say(format!("retrying {n} failed"), false);
                    return vec![Cmd::Daemon(Request::RetryFailed)];
                }
            }
            KeyCode::Char('x') => return vec![Cmd::Daemon(Request::ClearFinished)],
            KeyCode::Delete | KeyCode::Backspace => match sel {
                Some((id, st, _)) if st.is_finished() => return vec![Cmd::Daemon(Request::Remove { id })],
                Some(_) => self.say("cancel it first (c), then remove it", true),
                None => {}
            },
            KeyCode::Char('D') => match self.selected().map(|j| (j.id, j.title.clone(), j.state.clone(), j.file.is_some())) {
                Some((id, title, JobState::Done, true)) => self.mode = Mode::ConfirmDelete { id, title },
                Some(_) => self.say("only a completed download has a file to delete", true),
                None => {}
            },
            KeyCode::Char('o') => {
                let dir = sel.map(|s| s.2).unwrap_or_else(|| self.dest.clone());
                return vec![Cmd::OpenFolder(dir)];
            }
            KeyCode::Char('d') => self.mode = Mode::Dest { input: self.dest.to_string_lossy().into_owned(), back: Box::new(Mode::Jobs) },
            _ => {}
        }
        vec![]
    }

    fn key_link(&mut self, mut input: String, key: KeyEvent) -> Vec<Cmd> {
        match key.code {
            KeyCode::Esc => return vec![],
            KeyCode::Enter => return self.submit_link(&input),
            KeyCode::Backspace => {
                input.pop();
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => input.clear(),
            KeyCode::Char(c) if !c.is_control() && input.len() < crate::url::MAX_URL_LEN => input.push(c),
            _ => {}
        }
        self.mode = Mode::Link(input);
        vec![]
    }

    fn key_suggest(&mut self, items: Vec<YtTarget>, mut cursor: usize, key: KeyEvent) -> Vec<Cmd> {
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => return vec![],
            KeyCode::Char('j') | KeyCode::Down => cursor = (cursor + 1).min(items.len().saturating_sub(1)),
            KeyCode::Char('k') | KeyCode::Up => cursor = cursor.saturating_sub(1),
            KeyCode::Enter => {
                if let Some(t) = items.get(cursor).cloned() {
                    return self.start_fetch(t);
                }
                return vec![];
            }
            _ => {}
        }
        self.mode = Mode::Suggest { items, cursor };
        vec![]
    }

    fn key_preview(&mut self, target: YtTarget, meta: Meta, thumb: Option<Thumb>, key: KeyEvent) -> Vec<Cmd> {
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => return vec![],
            KeyCode::Enter => {
                let req = JobRequest { title: meta.title.clone(), url: target.canonical(), dest: self.dest.clone(), format: self.cfg.format };
                self.say(format!("queued: {}", meta.title), false);
                return self.queue(vec![req]);
            }
            KeyCode::Char('f') | KeyCode::Tab => self.cfg.format = self.cfg.format.next_quality(),
            KeyCode::Char('c') => self.cfg.format = self.cfg.format.next_container(),
            KeyCode::Char('d') => {
                let back = Mode::Preview { target, meta, thumb };
                self.mode = Mode::Dest { input: self.dest.to_string_lossy().into_owned(), back: Box::new(back) };
                return vec![];
            }
            KeyCode::Char('l') => {
                if let YtTarget::Video { list: Some(id), .. } = &target {
                    return self.start_fetch(YtTarget::Playlist { id: id.clone() });
                }
            }
            _ => {}
        }
        self.mode = Mode::Preview { target, meta, thumb };
        vec![]
    }

    fn key_playlist(&mut self, meta: Meta, mut checked: Vec<bool>, mut cursor: usize, mut range: Option<String>, key: KeyEvent) -> Vec<Cmd> {
        let n = meta.entries.len();
        if let Some(mut r) = range.take() {
            match key.code {
                KeyCode::Esc => {}
                KeyCode::Enter => match super::ranges::parse_ranges(&r, n) {
                    Ok(sel) => {
                        for (i, c) in checked.iter_mut().enumerate() {
                            *c = sel.contains(&(i + 1)) && meta.entries[i].available;
                        }
                        let first = sel.first().copied().unwrap_or(1);
                        cursor = first.saturating_sub(1).min(n - 1);
                    }
                    Err(e) => {
                        self.say(e, true);
                        range = Some(r);
                    }
                },
                KeyCode::Backspace => {
                    r.pop();
                    range = Some(r);
                }
                KeyCode::Char(c) if (c.is_ascii_digit() || c == '-' || c == ',' || c == ' ') && r.len() < 64 => {
                    r.push(c);
                    range = Some(r);
                }
                _ => range = Some(r),
            }
            self.mode = Mode::Playlist { meta, checked, cursor, range };
            return vec![];
        }
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => return vec![],
            KeyCode::Char('j') | KeyCode::Down => cursor = (cursor + 1).min(n - 1),
            KeyCode::Char('k') | KeyCode::Up => cursor = cursor.saturating_sub(1),
            KeyCode::PageDown => cursor = (cursor + 10).min(n - 1),
            KeyCode::PageUp => cursor = cursor.saturating_sub(10),
            KeyCode::Home | KeyCode::Char('g') => cursor = 0,
            KeyCode::End | KeyCode::Char('G') => cursor = n - 1,
            KeyCode::Char(' ') => {
                if meta.entries[cursor].available {
                    checked[cursor] = !checked[cursor];
                }
                cursor = (cursor + 1).min(n - 1);
            }
            KeyCode::Char('a') => checked = meta.entries.iter().map(|e| e.available).collect(),
            KeyCode::Char('n') => checked = vec![false; n],
            KeyCode::Char('i') => {
                for (i, c) in checked.iter_mut().enumerate() {
                    *c = meta.entries[i].available && !*c;
                }
            }
            KeyCode::Char('r') => range = Some(String::new()),
            KeyCode::Char('f') => self.cfg.format = self.cfg.format.next_quality(),
            KeyCode::Char('c') => self.cfg.format = self.cfg.format.next_container(),
            KeyCode::Char('d') => {
                let back = Mode::Playlist { meta, checked, cursor, range };
                self.mode = Mode::Dest { input: self.dest.to_string_lossy().into_owned(), back: Box::new(back) };
                return vec![];
            }
            KeyCode::Enter => {
                let reqs: Vec<JobRequest> = meta
                    .entries
                    .iter()
                    .zip(&checked)
                    .filter(|(e, c)| **c && e.available)
                    .filter_map(|(e, _)| video_url(&e.id).map(|url| JobRequest { title: e.title.clone(), url, dest: self.dest.clone(), format: self.cfg.format }))
                    .collect();
                if reqs.is_empty() {
                    self.say("nothing selected", true);
                } else {
                    self.say(format!("queued {} videos", reqs.len()), false);
                    return self.queue(reqs);
                }
            }
            _ => {}
        }
        self.mode = Mode::Playlist { meta, checked, cursor, range };
        vec![]
    }

    fn key_dest(&mut self, mut input: String, back: Box<Mode>, key: KeyEvent) -> Vec<Cmd> {
        match key.code {
            KeyCode::Esc => {
                self.mode = *back;
                return vec![];
            }
            KeyCode::Enter => {
                let p = expand_tilde(&input);
                if !p.is_absolute() || p.to_string_lossy().chars().any(|c| c.is_control()) {
                    self.say("type an absolute folder path (or start with ~/)", true);
                } else {
                    self.dest = p.clone();
                    self.cfg.last_dest = Some(p);
                    self.say(format!("destination: {}", self.dest.display()), false);
                    self.mode = *back;
                    return vec![Cmd::SaveConfig(self.cfg.clone())];
                }
            }
            KeyCode::Tab => {
                let marks = bookmarks();
                if !marks.is_empty() {
                    let cur = expand_tilde(&input);
                    let next = marks.iter().position(|m| *m == cur).map(|i| (i + 1) % marks.len()).unwrap_or(0);
                    input = marks[next].to_string_lossy().into_owned();
                }
            }
            KeyCode::Char('f') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                if self.can_pick_dir {
                    let start = expand_tilde(&input);
                    self.mode = Mode::Dest { input, back };
                    return vec![Cmd::PickDir(if start.is_dir() { start } else { self.dest.clone() })];
                }
                self.say("folder picking needs fim 0.9.0 or newer", true);
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => input.clear(),
            KeyCode::Backspace => {
                input.pop();
            }
            KeyCode::Char(c) if !c.is_control() && !key.modifiers.contains(KeyModifiers::CONTROL) && input.len() < 4096 => input.push(c),
            _ => {}
        }
        self.mode = Mode::Dest { input, back };
        vec![]
    }

    fn queue(&mut self, reqs: Vec<JobRequest>) -> Vec<Cmd> {
        self.mode = Mode::Jobs;
        self.cfg.last_dest = Some(self.dest.clone());
        let first = if self.manager.is_some() && self.cfg.use_download_manager { Cmd::HandOff(reqs) } else { Cmd::Queue(reqs) };
        vec![first, Cmd::SaveConfig(self.cfg.clone())]
    }

    #[allow(dead_code)]
    pub fn job_ids(&self) -> Vec<JobId> {
        self.jobs.iter().map(|j| j.id).collect()
    }
}
