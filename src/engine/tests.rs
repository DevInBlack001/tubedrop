use super::backend::*;
use super::job::*;
use super::*;
use std::sync::atomic::AtomicUsize;
use tokio::sync::Notify;

/// A backend that runs until released (or cancelled) and tracks concurrency.
struct Fake {
    release: Arc<Notify>,
    live: Arc<AtomicUsize>,
    peak: Arc<AtomicUsize>,
    fail: bool,
}

impl Fake {
    fn new(fail: bool) -> (Arc<Self>, Arc<Notify>, Arc<AtomicUsize>) {
        let release = Arc::new(Notify::new());
        let peak = Arc::new(AtomicUsize::new(0));
        (Arc::new(Fake { release: release.clone(), live: Arc::new(AtomicUsize::new(0)), peak: peak.clone(), fail }), release, peak)
    }
}

impl Backend for Fake {
    fn run(&self, _job: Job, up: mpsc::UnboundedSender<Update>, mut ctl: mpsc::UnboundedReceiver<Ctl>) -> BoxFut<Result<(), RunError>> {
        let (release, live, peak, fail) = (self.release.clone(), self.live.clone(), self.peak.clone(), self.fail);
        Box::pin(async move {
            let now = live.fetch_add(1, Ordering::SeqCst) + 1;
            peak.fetch_max(now, Ordering::SeqCst);
            let _ = up.send(Update::Progress(progress::Progress { percent: 42.0, speed_bps: 1000, eta_s: Some(3) }));
            let r = loop {
                tokio::select! {
                    _ = release.notified() => break if fail { Err(RunError::Failed("boom".into())) } else { Ok(()) },
                    c = ctl.recv() => if c == Some(Ctl::Cancel) { break Err(RunError::Cancelled) },
                }
            };
            live.fetch_sub(1, Ordering::SeqCst);
            r
        })
    }
}

fn req(dest: &std::path::Path, n: u32) -> JobRequest {
    JobRequest { title: format!("t{n}"), url: format!("https://www.youtube.com/watch?v=dQw4w9Wg{n:03}"), dest: dest.to_path_buf(), format: Default::default() }
}

async fn settle() {
    tokio::time::sleep(std::time::Duration::from_millis(60)).await;
}

fn count(e: &Engine, f: impl Fn(&JobState) -> bool) -> usize {
    e.snapshot().iter().filter(|j| f(&j.state)).count()
}

#[tokio::test]
async fn runs_up_to_cap_concurrently() {
    let dir = tempfile::tempdir().unwrap();
    let (b, _rel, peak) = Fake::new(false);
    let e = Engine::new(3, b);
    for n in 0..6 {
        e.enqueue(req(dir.path(), n)).unwrap();
    }
    settle().await;
    assert_eq!(count(&e, |s| *s == JobState::Running), 3);
    assert_eq!(count(&e, |s| *s == JobState::Queued), 3);
    assert_eq!(peak.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn queued_job_starts_when_slot_frees() {
    let dir = tempfile::tempdir().unwrap();
    let (b, rel, _) = Fake::new(false);
    let e = Engine::new(1, b);
    e.enqueue(req(dir.path(), 0)).unwrap();
    e.enqueue(req(dir.path(), 1)).unwrap();
    settle().await;
    assert_eq!(count(&e, |s| *s == JobState::Queued), 1);
    rel.notify_one();
    settle().await;
    assert_eq!(count(&e, |s| *s == JobState::Done), 1);
    assert_eq!(count(&e, |s| *s == JobState::Running), 1);
}

#[tokio::test]
async fn progress_reaches_the_job() {
    let dir = tempfile::tempdir().unwrap();
    let (b, _, _) = Fake::new(false);
    let e = Engine::new(1, b);
    e.enqueue(req(dir.path(), 0)).unwrap();
    settle().await;
    let j = &e.snapshot()[0];
    assert_eq!((j.percent, j.speed_bps, j.eta_s), (42.0, 1000, Some(3)));
}

#[tokio::test]
async fn cancel_kills_running_job_and_frees_slot() {
    let dir = tempfile::tempdir().unwrap();
    let (b, _, _) = Fake::new(false);
    let e = Engine::new(1, b);
    let a = e.enqueue(req(dir.path(), 0)).unwrap();
    e.enqueue(req(dir.path(), 1)).unwrap();
    settle().await;
    e.cancel(a);
    settle().await;
    assert_eq!(e.snapshot()[0].state, JobState::Cancelled);
    assert_eq!(e.snapshot()[1].state, JobState::Running);
}

#[tokio::test]
async fn retry_requeues_failed_job() {
    let dir = tempfile::tempdir().unwrap();
    let (b, rel, _) = Fake::new(true);
    let e = Engine::new(1, b);
    let a = e.enqueue(req(dir.path(), 0)).unwrap();
    settle().await;
    rel.notify_one();
    settle().await;
    assert_eq!(e.snapshot()[0].state, JobState::Failed("boom".into()));
    e.retry(a);
    settle().await;
    assert_eq!(e.snapshot()[0].state, JobState::Running);
}

#[tokio::test]
async fn pause_frees_a_slot_for_the_next_job() {
    let dir = tempfile::tempdir().unwrap();
    let (b, _, _) = Fake::new(false);
    let e = Engine::new(1, b);
    let a = e.enqueue(req(dir.path(), 0)).unwrap();
    e.enqueue(req(dir.path(), 1)).unwrap();
    settle().await;
    e.pause(a);
    settle().await;
    assert_eq!(e.snapshot()[0].state, JobState::Paused);
    assert_eq!(e.snapshot()[1].state, JobState::Running);
}

#[tokio::test]
async fn refuses_bad_destination_and_bad_url() {
    let dir = tempfile::tempdir().unwrap();
    let (b, _, _) = Fake::new(false);
    let e = Engine::new(1, b);
    let file = dir.path().join("afile");
    std::fs::write(&file, b"x").unwrap();
    assert!(matches!(e.enqueue(req(&file, 0)), Err(EnqueueError::BadDest(_))));
    assert!(matches!(e.enqueue(req(std::path::Path::new("relative/dir"), 0)), Err(EnqueueError::BadDest(_))));
    let mut ro = req(dir.path(), 1);
    ro.url = "https://github.com/example/repo.git".into();
    assert_eq!(e.enqueue(ro), Err(EnqueueError::BadUrl));
    assert!(e.snapshot().is_empty());
}

#[tokio::test]
async fn refuses_unwritable_destination() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let ro = dir.path().join("ro");
    std::fs::create_dir(&ro).unwrap();
    std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o500)).unwrap();
    if unsafe { libc::geteuid() } != 0 {
        assert!(validate_dest(&ro).is_err());
    }
    std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o700)).unwrap();
}

#[tokio::test]
async fn restore_requeues_interrupted_jobs_and_keeps_ids_unique() {
    let dir = tempfile::tempdir().unwrap();
    let (b, _, _) = Fake::new(false);
    let e = Engine::new(1, b);
    let a = e.enqueue(req(dir.path(), 0)).unwrap();
    settle().await;
    let saved = e.snapshot();
    let (b2, _, _) = Fake::new(false);
    let e2 = Engine::new(1, b2);
    e2.restore(saved);
    let fresh = e2.enqueue(req(dir.path(), 1)).unwrap();
    assert_ne!(a, fresh);
    settle().await;
    assert_eq!(e2.snapshot()[0].state, JobState::Running);
}

#[test]
fn output_template_escapes_percent_in_destination() {
    assert_eq!(output_template(std::path::Path::new("/a/50%/b")), "/a/50%%/b/%(title).150B [%(id)s].%(ext)s");
}

#[test]
fn args_end_with_double_dash_then_url() {
    let j = Job {
        id: JobId(1), title: "t".into(), url: "https://www.youtube.com/watch?v=dQw4w9WgXcQ".into(), dest: "/d".into(),
        state: JobState::Queued, percent: 0.0, speed_bps: 0, eta_s: None, file: None, format: Default::default(),
    };
    let a = args_for(&j);
    assert_eq!(a[a.len() - 2], "--");
    assert!(a.contains(&"--progress".to_string()));
}

#[tokio::test]
async fn refuses_a_video_already_active_for_the_same_folder() {
    let dir = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let (b, rel, _) = Fake::new(false);
    let e = Engine::new(1, b);
    let a = e.enqueue(req(dir.path(), 0)).unwrap();
    // Same video, tracking parameters and all, same folder: refused.
    let mut dup = req(dir.path(), 0);
    dup.url.push_str("&pp=abc&si=xyz");
    assert_eq!(e.enqueue(dup.clone()), Err(EnqueueError::Duplicate));
    // Same video to another folder is fine.
    assert!(e.enqueue(req(other.path(), 0)).is_ok());
    // Once the first one is finished the video may be queued again.
    settle().await;
    rel.notify_one();
    settle().await;
    assert_eq!(e.snapshot().iter().find(|j| j.id == a).unwrap().state, JobState::Done);
    assert!(e.enqueue(dup).is_ok());
}

#[test]
fn args_ask_yt_dlp_for_the_real_title() {
    let j = Job {
        id: JobId(1), title: "t".into(), url: "https://www.youtube.com/watch?v=dQw4w9WgXcQ".into(), dest: "/d".into(),
        state: JobState::Queued, percent: 0.0, speed_bps: 0, eta_s: None, file: None, format: Default::default(),
    };
    assert!(args_for(&j).iter().any(|a| a.starts_with("before_dl:TDTITLE|")));
}

#[test]
fn title_comes_from_the_finished_file_name() {
    use std::path::Path;
    assert_eq!(title_from_file(Path::new("/d/12 - A Fine Title [dQw4w9WgXcQ].mp4")).as_deref(), Some("12 - A Fine Title"));
    assert_eq!(title_from_file(Path::new("/d/No Id Here.webm")).as_deref(), Some("No Id Here"));
    assert_eq!(title_from_file(Path::new("/d/[dQw4w9WgXcQ].mp4")), None);
}

#[tokio::test]
async fn restored_jobs_with_url_titles_get_their_name_back() {
    let dir = tempfile::tempdir().unwrap();
    let (b, _, _) = Fake::new(false);
    let e = Engine::new(1, b);
    let url = "https://www.youtube.com/watch?v=dQw4w9WgXcQ".to_string();
    e.restore(vec![Job {
        id: JobId(9), title: url.clone(), url, dest: dir.path().to_path_buf(), state: JobState::Done, percent: 100.0, speed_bps: 0, eta_s: None,
        file: Some(dir.path().join("Real Name [dQw4w9WgXcQ].mp4")),
        format: Default::default(),
    }]);
    assert_eq!(e.snapshot()[0].title, "Real Name");
}

#[tokio::test]
async fn restore_drops_tampered_jobs() {
    let dir = tempfile::tempdir().unwrap();
    let (b, _, _) = Fake::new(false);
    let e = Engine::new(1, b);
    let mk = |url: &str, dest: &str| Job {
        id: JobId(5), title: "t\u{202E}x".into(), url: url.into(), dest: dest.into(), state: JobState::Done, percent: 100.0, speed_bps: 0, eta_s: None, file: None, format: Default::default(),
    };
    e.restore(vec![
        mk("https://evil.example/payload", dir.path().to_str().unwrap()),
        mk("https://www.youtube.com/watch?v=dQw4w9WgXcQ", "relative/dir"),
        mk("https://www.youtube.com/watch?v=dQw4w9WgXcQ", dir.path().to_str().unwrap()),
    ]);
    let snap = e.snapshot();
    assert_eq!(snap.len(), 1);
    assert_eq!(snap[0].title, "tx");
}

#[tokio::test]
async fn retry_failed_requeues_only_failed_jobs() {
    let dir = tempfile::tempdir().unwrap();
    let (b, rel, _) = Fake::new(true);
    let e = Engine::new(1, b);
    e.enqueue(req(dir.path(), 0)).unwrap();
    e.enqueue(req(dir.path(), 1)).unwrap();
    settle().await;
    rel.notify_one();
    settle().await;
    assert_eq!(count(&e, |s| matches!(s, JobState::Failed(_))), 1);
    assert_eq!(e.retry_failed(), 1);
    settle().await;
    assert_eq!(count(&e, |s| matches!(s, JobState::Failed(_))), 0);
    assert_eq!(e.retry_failed(), 0);
}

#[test]
fn args_carry_the_chosen_format_before_the_url() {
    use crate::engine::format::{Container, Format, Quality};
    let mut j = Job { id: JobId(1), title: "t".into(), url: "https://www.youtube.com/watch?v=dQw4w9WgXcQ".into(), dest: "/d".into(), state: JobState::Queued, percent: 0.0, speed_bps: 0, eta_s: None, file: None, format: Format { quality: Quality::Audio, container: Container::M4a } };
    let a = args_for(&j);
    let x = a.iter().position(|s| s == "--audio-format").unwrap();
    assert_eq!(a[x + 1], "m4a");
    assert!(x < a.iter().position(|s| s == "--").unwrap());
    let o = a.iter().position(|s| s == "-o").unwrap();
    assert!(a[o + 1].contains("%(title)"), "the template must follow -o");
    j.format = Format::default();
    assert!(args_for(&j).contains(&"--merge-output-format".to_string()));
}

#[tokio::test]
async fn same_video_in_another_format_is_not_a_duplicate() {
    use crate::engine::format::{Container, Format, Quality};
    let dir = tempfile::tempdir().unwrap();
    let (b, _, _) = Fake::new(true);
    let e = Engine::new(1, b);
    let mut r = req(dir.path(), 1);
    assert!(e.enqueue(r.clone()).is_ok());
    assert_eq!(e.enqueue(r.clone()), Err(EnqueueError::Duplicate));
    r.format = Format { quality: Quality::Audio, container: Container::Mp3 };
    assert!(e.enqueue(r).is_ok());
}

fn done_job(id: u64, dest: &std::path::Path, file: Option<std::path::PathBuf>) -> Job {
    Job {
        id: JobId(id),
        title: format!("t{id}"),
        url: format!("https://www.youtube.com/watch?v=dQw4w9Wg{id:03}"),
        dest: dest.to_path_buf(),
        state: JobState::Done,
        percent: 100.0,
        speed_bps: 0,
        eta_s: None,
        file,
        format: Default::default(),
    }
}

#[tokio::test]
async fn remove_drops_a_finished_job_and_keeps_its_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.mp4");
    std::fs::write(&file, b"x").unwrap();
    let (b, _, _) = Fake::new(false);
    let e = Engine::new(1, b);
    e.restore(vec![done_job(1, dir.path(), Some(file.clone()))]);
    let mut rx = e.subscribe();
    assert!(e.remove(JobId(1)));
    assert!(e.snapshot().is_empty());
    assert!(file.exists());
    assert!(matches!(rx.try_recv(), Ok(Event::Removed(JobId(1)))));
    assert!(!e.remove(JobId(1)));
}

#[tokio::test]
async fn remove_refuses_an_active_job() {
    let dir = tempfile::tempdir().unwrap();
    let (b, _, _) = Fake::new(false);
    let e = Engine::new(1, b);
    let a = e.enqueue(req(dir.path(), 0)).unwrap();
    settle().await;
    assert!(!e.remove(a));
    assert_eq!(e.snapshot().len(), 1);
}

#[tokio::test]
async fn delete_file_removes_the_file_and_the_job() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.mp4");
    std::fs::write(&file, b"x").unwrap();
    let (b, _, _) = Fake::new(false);
    let e = Engine::new(1, b);
    e.restore(vec![done_job(1, dir.path(), Some(file.clone()))]);
    assert_eq!(e.delete_file(JobId(1)), Ok(()));
    assert!(!file.exists());
    assert!(e.snapshot().is_empty());
}

#[tokio::test]
async fn delete_file_tolerates_a_file_that_is_already_gone() {
    let dir = tempfile::tempdir().unwrap();
    let (b, _, _) = Fake::new(false);
    let e = Engine::new(1, b);
    e.restore(vec![done_job(1, dir.path(), Some(dir.path().join("gone.mp4")))]);
    assert_eq!(e.delete_file(JobId(1)), Ok(()));
    assert!(e.snapshot().is_empty());
}

#[tokio::test]
async fn delete_file_refuses_paths_outside_the_download_folder() {
    let dir = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let outside = other.path().join("precious.txt");
    std::fs::write(&outside, b"x").unwrap();
    let (b, _, _) = Fake::new(false);
    let e = Engine::new(1, b);
    e.restore(vec![done_job(1, dir.path(), Some(outside.clone()))]);
    assert!(e.delete_file(JobId(1)).is_err());
    assert!(outside.exists());
    assert_eq!(e.snapshot().len(), 1);
}

#[tokio::test]
async fn delete_file_refuses_symlinks_and_directories() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("real.mp4");
    std::fs::write(&target, b"x").unwrap();
    let link = dir.path().join("link.mp4");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let sub = dir.path().join("sub");
    std::fs::create_dir(&sub).unwrap();
    let (b, _, _) = Fake::new(false);
    let e = Engine::new(1, b);
    e.restore(vec![done_job(1, dir.path(), Some(link.clone())), done_job(2, dir.path(), Some(sub.clone()))]);
    assert!(e.delete_file(JobId(1)).is_err());
    assert!(e.delete_file(JobId(2)).is_err());
    assert!(target.exists() && link.exists() && sub.exists());
}

#[tokio::test]
async fn delete_file_refuses_a_job_that_is_not_done() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.mp4");
    std::fs::write(&file, b"x").unwrap();
    let mut j = done_job(1, dir.path(), Some(file.clone()));
    j.state = JobState::Failed("boom".into());
    let (b, _, _) = Fake::new(false);
    let e = Engine::new(1, b);
    e.restore(vec![j]);
    assert!(e.delete_file(JobId(1)).is_err());
    assert!(file.exists());
}
