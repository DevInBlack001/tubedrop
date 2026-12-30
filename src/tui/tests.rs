use super::app::*;
use super::theme::Theme;
use super::ui;
use crate::config::Config;
use crate::meta::{Entry, Meta};
use crate::url::YtTarget;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;
use ratatui::Terminal;

fn key(c: KeyCode) -> KeyEvent {
    KeyEvent::new(c, KeyModifiers::NONE)
}

fn app() -> App {
    let mut cfg = Config::default();
    cfg.last_dest = Some("/tmp/tubedrop-test-dest".into());
    App::new(cfg, false, None)
}

fn screen(app: &App, w: u16, h: u16) -> String {
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| ui::draw(f, app, &Theme::default())).unwrap();
    let buf = t.backend().buffer().clone();
    (0..h).map(|y| (0..w).map(|x| buf[(x, y)].symbol().to_string()).collect::<String>()).collect::<Vec<_>>().join("\n")
}

const VID: &str = "https://www.youtube.com/watch?v=dQw4w9WgXcQ";

fn video_meta(title: &str) -> Meta {
    Meta { title: title.into(), thumbnail: Some("https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg".into()), entries: vec![], is_playlist: false }
}

fn playlist_meta(n: usize) -> Meta {
    let entries = (1..=n)
        .map(|i| Entry { id: format!("dQw4w9Wg{i:03}"), title: if i == 2 { "[Private video]".into() } else { format!("Video {i}") }, available: i != 2, index: i })
        .collect();
    Meta { title: "My list".into(), thumbnail: None, entries, is_playlist: true }
}

fn into_preview(a: &mut App, title: &str) {
    let cmds = a.on_paste(VID);
    let Cmd::Fetch { seq, .. } = cmds[0].clone() else { panic!() };
    a.update(Msg::Meta { seq, result: Ok(video_meta(title)) });
}

fn into_playlist(a: &mut App, n: usize) {
    let cmds = a.on_paste("https://www.youtube.com/playlist?list=PLabcdefghij");
    let Cmd::Fetch { seq, .. } = cmds[0].clone() else { panic!() };
    a.update(Msg::Meta { seq, result: Ok(playlist_meta(n)) });
}

#[test]
fn shows_title_after_paste() {
    let mut a = app();
    into_preview(&mut a, "A Fine Video Title");
    assert!(matches!(a.mode, Mode::Preview { .. }));
    assert!(screen(&a, 100, 30).contains("A Fine Video Title"));
}

#[test]
fn thumbnail_failure_still_shows_title() {
    let mut a = app();
    into_preview(&mut a, "No Picture Video");
    let seq = a.fetch_seq;
    a.update(Msg::Thumb { seq, thumb: None });
    assert!(screen(&a, 100, 30).contains("No Picture Video"));
}

#[test]
fn thumbnail_is_drawn_when_it_arrives() {
    let mut a = app();
    into_preview(&mut a, "With Picture");
    let seq = a.fetch_seq;
    let th = super::thumb::Thumb { w: super::thumb::THUMB_W, px: vec![[200, 10, 10]; super::thumb::THUMB_W as usize * super::thumb::THUMB_H as usize * 2] };
    a.update(Msg::Thumb { seq, thumb: Some(th) });
    assert!(screen(&a, 100, 40).contains('▀'));
}

#[test]
fn stale_fetch_results_are_ignored() {
    let mut a = app();
    let first = a.on_paste(VID);
    let Cmd::Fetch { seq: old, .. } = first[0].clone() else { panic!() };
    a.on_key(key(KeyCode::Esc));
    a.update(Msg::Meta { seq: old, result: Ok(video_meta("late")) });
    assert_eq!(a.mode, Mode::Jobs);
}

#[test]
fn rejected_url_shows_message_and_queues_nothing() {
    let mut a = app();
    let cmds = a.on_paste("https://github.com/Example/Repo.git");
    assert!(cmds.is_empty());
    assert_eq!(a.mode, Mode::Jobs);
    let n = a.notice.clone().unwrap();
    assert!(n.error && n.text.contains("YouTube"));
}

#[test]
fn enter_on_preview_queues_one_job_to_the_chosen_folder() {
    let mut a = app();
    into_preview(&mut a, "Queue Me");
    let cmds = a.on_key(key(KeyCode::Enter));
    let Cmd::Queue(reqs) = &cmds[0] else { panic!("{cmds:?}") };
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].title, "Queue Me");
    assert_eq!(reqs[0].url, VID);
    assert_eq!(reqs[0].dest, std::path::PathBuf::from("/tmp/tubedrop-test-dest"));
    assert_eq!(a.mode, Mode::Jobs);
}

#[test]
fn playlist_starts_with_available_entries_checked() {
    let mut a = app();
    into_playlist(&mut a, 5);
    let Mode::Playlist { checked, .. } = &a.mode else { panic!() };
    assert_eq!(checked, &vec![true, false, true, true, true]);
}

#[test]
fn playlist_toggle_all_none_invert() {
    let mut a = app();
    into_playlist(&mut a, 5);
    a.on_key(key(KeyCode::Char('n')));
    let Mode::Playlist { checked, .. } = &a.mode else { panic!() };
    assert!(checked.iter().all(|c| !c));
    a.on_key(key(KeyCode::Char(' ')));
    a.on_key(key(KeyCode::Char('a')));
    let Mode::Playlist { checked, .. } = &a.mode else { panic!() };
    assert_eq!(checked.iter().filter(|c| **c).count(), 4, "the private entry never gets checked");
    a.on_key(key(KeyCode::Char('i')));
    let Mode::Playlist { checked, .. } = &a.mode else { panic!() };
    assert_eq!(checked.iter().filter(|c| **c).count(), 0);
}

#[test]
fn unavailable_entry_cannot_be_toggled() {
    let mut a = app();
    into_playlist(&mut a, 5);
    a.on_key(key(KeyCode::Char('j')));
    a.on_key(key(KeyCode::Char(' ')));
    let Mode::Playlist { checked, .. } = &a.mode else { panic!() };
    assert!(!checked[1]);
}

#[test]
fn range_37_onwards_selects_the_rest_of_the_playlist() {
    let mut a = app();
    into_playlist(&mut a, 75);
    a.on_key(key(KeyCode::Char('r')));
    for c in "37-".chars() {
        a.on_key(key(KeyCode::Char(c)));
    }
    a.on_key(key(KeyCode::Enter));
    let Mode::Playlist { checked, range, .. } = &a.mode else { panic!() };
    assert!(range.is_none());
    assert_eq!(checked.iter().filter(|c| **c).count(), 39);
    assert!(!checked[35] && checked[36] && checked[74]);
}

#[test]
fn bad_range_keeps_the_prompt_open_with_a_message() {
    let mut a = app();
    into_playlist(&mut a, 10);
    a.on_key(key(KeyCode::Char('r')));
    a.on_key(key(KeyCode::Char('5')));
    a.on_key(key(KeyCode::Char('-')));
    a.on_key(key(KeyCode::Char('2')));
    a.on_key(key(KeyCode::Enter));
    let Mode::Playlist { range, .. } = &a.mode else { panic!() };
    assert!(range.is_some());
    assert!(a.notice.as_ref().unwrap().error);
}

#[test]
fn queue_selected_sends_only_checked_entries() {
    let mut a = app();
    into_playlist(&mut a, 5);
    a.on_key(key(KeyCode::Char('n')));
    a.on_key(key(KeyCode::Char(' ')));
    let cmds = a.on_key(key(KeyCode::Enter));
    let Cmd::Queue(reqs) = &cmds[0] else { panic!("{cmds:?}") };
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].title, "Video 1");
    assert_eq!(reqs[0].url, "https://www.youtube.com/watch?v=dQw4w9Wg001");
}

#[test]
fn enter_with_nothing_selected_queues_nothing() {
    let mut a = app();
    into_playlist(&mut a, 3);
    a.on_key(key(KeyCode::Char('n')));
    let cmds = a.on_key(key(KeyCode::Enter));
    assert!(cmds.is_empty());
    assert!(matches!(a.mode, Mode::Playlist { .. }));
}

#[test]
fn destination_prompt_accepts_a_path_and_remembers_it() {
    let mut a = app();
    a.on_key(key(KeyCode::Char('d')));
    a.on_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
    for c in "/tmp/somewhere".chars() {
        a.on_key(key(KeyCode::Char(c)));
    }
    let cmds = a.on_key(key(KeyCode::Enter));
    assert_eq!(a.dest, std::path::PathBuf::from("/tmp/somewhere"));
    assert!(matches!(cmds[0], Cmd::SaveConfig(_)));
    assert_eq!(a.mode, Mode::Jobs);
}

#[test]
fn relative_destination_is_refused() {
    let mut a = app();
    a.on_key(key(KeyCode::Char('d')));
    a.on_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
    for c in "relative/dir".chars() {
        a.on_key(key(KeyCode::Char(c)));
    }
    a.on_key(key(KeyCode::Enter));
    assert!(matches!(a.mode, Mode::Dest { .. }));
    assert_eq!(a.dest, std::path::PathBuf::from("/tmp/tubedrop-test-dest"));
}

#[test]
fn markup_shaped_titles_are_drawn_literally() {
    let mut a = app();
    into_preview(&mut a, "<img src=\"https://tracker.example/x\"> <b>bold</b>");
    let s = screen(&a, 100, 30);
    assert!(s.contains("<img src="));
}

#[test]
fn jobs_list_shows_at_most_the_rows_that_fit_and_follows_the_cursor() {
    use crate::engine::job::{Job, JobId, JobState};
    let mut a = app();
    a.jobs = (1..=30)
        .map(|i| Job { id: JobId(i), title: format!("job number {i}"), url: String::new(), dest: "/d".into(), state: JobState::Running, percent: 10.0, speed_bps: 1 << 20, eta_s: Some(30), file: None, format: Default::default() })
        .collect();
    a.cursor = 29;
    let s = screen(&a, 100, 12);
    assert!(s.contains("job number 30"));
    assert!(!s.contains("job number 1 "));
}

#[test]
fn formats_speed_and_eta() {
    assert_eq!(ui::fmt_speed(0), "-");
    assert_eq!(ui::fmt_speed(2 << 20), "2.0 MB/s");
    assert_eq!(ui::fmt_eta(Some(75)), "1m15s");
    assert_eq!(ui::fmt_eta(None), "-");
}

#[test]
fn whole_playlist_is_offered_for_a_video_opened_from_one() {
    let mut a = app();
    let cmds = a.on_paste("https://www.youtube.com/watch?v=dQw4w9WgXcQ&list=PLabcdefghij");
    let Cmd::Fetch { seq, target } = cmds[0].clone() else { panic!() };
    assert!(matches!(target, YtTarget::Video { list: Some(_), .. }));
    a.update(Msg::Meta { seq, result: Ok(video_meta("v")) });
    let cmds = a.on_key(key(KeyCode::Char('l')));
    assert!(matches!(&cmds[0], Cmd::Fetch { target: YtTarget::Playlist { .. }, .. }));
}

#[test]
fn queue_goes_to_the_download_manager_only_when_enabled_and_present() {
    let mut cfg = Config::default();
    cfg.last_dest = Some("/tmp/tubedrop-test-dest".into());
    cfg.use_download_manager = true;
    let mut a = App::new(cfg.clone(), false, Some("/opt/freedownloadmanager/freedownloadmanager".into()));
    into_preview(&mut a, "Via manager");
    let cmds = a.on_key(key(KeyCode::Enter));
    assert!(matches!(cmds[0], Cmd::HandOff(_)));
    // Enabled but no manager installed: the built-in downloader is used.
    let mut b = App::new(cfg, false, None);
    into_preview(&mut b, "Built in");
    assert!(matches!(b.on_key(key(KeyCode::Enter))[0], Cmd::Queue(_)));
}

#[test]
fn m_key_explains_when_no_manager_is_installed() {
    let mut a = app();
    let cmds = a.on_key(key(KeyCode::Char('m')));
    assert!(cmds.is_empty());
    assert!(a.notice.as_ref().unwrap().error);
}

#[test]
fn pasted_escape_sequences_never_reach_the_folder_prompt() {
    let mut a = app();
    a.on_key(key(KeyCode::Char('d')));
    a.on_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
    a.on_paste("/tmp/\u{1b}[31mred\u{202E}x");
    let Mode::Dest { input, .. } = &a.mode else { panic!() };
    assert_eq!(input, "/tmp/[31mredx");
}

fn failed_job(id: u64) -> crate::engine::job::Job {
    use crate::engine::job::{Job, JobId, JobState};
    Job { id: JobId(id), title: format!("job {id}"), url: String::new(), dest: "/d".into(), state: JobState::Failed("HTTP Error 403: Forbidden".into()), percent: 12.0, speed_bps: 0, eta_s: None, file: None, format: Default::default() }
}

#[test]
fn r_retries_the_selected_failed_download() {
    let mut a = app();
    a.jobs = vec![failed_job(7)];
    let cmds = a.on_key(key(KeyCode::Char('r')));
    assert_eq!(cmds, vec![Cmd::Daemon(crate::proto::Request::Retry { id: crate::engine::job::JobId(7) })]);
}

#[test]
fn r_on_a_running_download_explains_instead_of_retrying() {
    use crate::engine::job::JobState;
    let mut a = app();
    let mut j = failed_job(1);
    j.state = JobState::Running;
    a.jobs = vec![j];
    assert!(a.on_key(key(KeyCode::Char('r'))).is_empty());
    assert!(a.notice.as_ref().unwrap().error);
}

#[test]
fn capital_r_retries_every_failed_download() {
    let mut a = app();
    a.jobs = vec![failed_job(1), failed_job(2)];
    let cmds = a.on_key(key(KeyCode::Char('R')));
    assert_eq!(cmds, vec![Cmd::Daemon(crate::proto::Request::RetryFailed)]);
    let mut none = app();
    assert!(none.on_key(key(KeyCode::Char('R'))).is_empty());
}

#[test]
fn footer_offers_retry_when_a_failed_download_is_selected() {
    let mut a = app();
    a.jobs = vec![failed_job(1), failed_job(2)];
    let s = screen(&a, 140, 12);
    assert!(s.contains("r retry"), "{s}");
    assert!(s.contains("R retry all 2 failed"), "{s}");
    let calm = screen(&app(), 140, 12);
    assert!(!calm.contains("retry"));
}

#[test]
fn quality_and_type_keys_change_what_is_queued() {
    let mut a = app();
    into_preview(&mut a, "Pick Me");
    a.on_key(KeyEvent::new(KeyCode::Char('f'), KeyModifiers::NONE));
    a.on_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::NONE));
    let s = screen(&a, 100, 30);
    assert!(s.contains("1080p") && s.contains("mkv"), "{s}");
    let cmds = a.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    let Cmd::Queue(reqs) = &cmds[0] else { panic!("{cmds:?}") };
    assert_eq!(reqs[0].format.quality, crate::engine::format::Quality::P1080);
    assert_eq!(reqs[0].format.container, crate::engine::format::Container::Mkv);
    assert_eq!(a.cfg.format, reqs[0].format);
}

fn done_job(id: u64, file: Option<&str>) -> crate::engine::job::Job {
    let mut j = failed_job(id);
    j.state = crate::engine::job::JobState::Done;
    j.percent = 100.0;
    j.file = file.map(Into::into);
    j
}

#[test]
fn delete_key_removes_the_selected_finished_download_from_the_list() {
    let mut a = app();
    a.jobs = vec![done_job(4, Some("/d/a.mp4"))];
    let cmds = a.on_key(key(KeyCode::Delete));
    assert_eq!(cmds, vec![Cmd::Daemon(crate::proto::Request::Remove { id: crate::engine::job::JobId(4) })]);
    let mut b = app();
    b.jobs = vec![failed_job(5)];
    assert_eq!(b.on_key(key(KeyCode::Backspace)), vec![Cmd::Daemon(crate::proto::Request::Remove { id: crate::engine::job::JobId(5) })]);
}

#[test]
fn delete_key_leaves_an_active_download_alone() {
    let mut a = app();
    let mut j = done_job(1, None);
    j.state = crate::engine::job::JobState::Running;
    a.jobs = vec![j];
    assert!(a.on_key(key(KeyCode::Delete)).is_empty());
    assert!(a.notice.as_ref().unwrap().error);
}

#[test]
fn capital_d_asks_before_deleting_the_file() {
    let mut a = app();
    a.jobs = vec![done_job(4, Some("/d/a.mp4"))];
    assert!(a.on_key(key(KeyCode::Char('D'))).is_empty());
    assert!(matches!(a.mode, Mode::ConfirmDelete { .. }));
    assert!(screen(&a, 100, 20).contains("Delete file"));
    let cmds = a.on_key(key(KeyCode::Char('y')));
    assert_eq!(cmds, vec![Cmd::Daemon(crate::proto::Request::DeleteFile { id: crate::engine::job::JobId(4) })]);
    assert!(matches!(a.mode, Mode::Jobs));
}

#[test]
fn any_other_key_keeps_the_file() {
    let mut a = app();
    a.jobs = vec![done_job(4, Some("/d/a.mp4"))];
    a.on_key(key(KeyCode::Char('D')));
    assert!(a.on_key(key(KeyCode::Esc)).is_empty());
    assert!(matches!(a.mode, Mode::Jobs));
    assert!(!a.quit);
}

#[test]
fn capital_d_needs_a_completed_download_with_a_file() {
    let mut a = app();
    a.jobs = vec![failed_job(1)];
    assert!(a.on_key(key(KeyCode::Char('D'))).is_empty());
    assert!(matches!(a.mode, Mode::Jobs));
    assert!(a.notice.as_ref().unwrap().error);
    let mut b = app();
    b.jobs = vec![done_job(2, None)];
    b.on_key(key(KeyCode::Char('D')));
    assert!(matches!(b.mode, Mode::Jobs));
}

#[test]
fn footer_offers_remove_and_delete_for_a_completed_download() {
    let mut a = app();
    a.jobs = vec![done_job(1, Some("/d/a.mp4"))];
    let s = screen(&a, 160, 12);
    assert!(s.contains("del remove"), "{s}");
    assert!(s.contains("D delete file"), "{s}");
}
