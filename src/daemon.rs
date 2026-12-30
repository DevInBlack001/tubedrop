//! The background daemon: owns the engine, serves clients on a private Unix
//! socket, saves the queue, and exits after a quiet spell with nothing to do.

use crate::engine::backend::{Backend, YtDlpBackend};
use crate::engine::Engine;
use crate::proto::{Request, Response, MAX_LINE};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};

pub const IDLE_EXIT: Duration = Duration::from_secs(600);

/// Bind the socket with mode 0600, replacing a stale one but never a live one.
pub fn bind(path: &Path) -> Result<UnixListener, String> {
    use std::os::unix::fs::FileTypeExt;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    }
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if !meta.file_type().is_socket() {
            return Err(format!("{} exists and is not a socket", path.display()));
        }
        if std::os::unix::net::UnixStream::connect(path).is_ok() {
            return Err("tubedrop is already running".into());
        }
        let _ = std::fs::remove_file(path);
    }
    // The socket lives in the user's private runtime directory; tighten its own mode at once.
    let l = UnixListener::bind(path).map_err(|e| format!("cannot bind {}: {e}", path.display()))?;
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(|e| format!("cannot protect {}: {e}", path.display()))?;
    Ok(l)
}

pub async fn run() -> Result<(), String> {
    let sock = crate::paths::socket().ok_or("no runtime directory for the socket")?;
    let listener = bind(&sock)?;
    let backend: Arc<dyn Backend> = Arc::new(YtDlpBackend::detect().ok_or("yt-dlp is not installed")?);
    let cfg = crate::config::Config::load();
    let engine = Engine::new(cfg.concurrency, backend);
    let state = crate::state::jobs_path();
    if let Some(p) = &state {
        engine.restore(crate::state::load_jobs(p));
    }
    serve(listener, engine, state, IDLE_EXIT).await;
    let _ = std::fs::remove_file(&sock);
    Ok(())
}

pub async fn serve(listener: UnixListener, engine: Engine, state: Option<PathBuf>, idle_exit: Duration) {
    let conns = Arc::new(AtomicUsize::new(0));
    let stop = Arc::new(tokio::sync::Notify::new());
    let state_path = state.clone();

    if let Some(path) = state {
        let engine = engine.clone();
        tokio::spawn(async move {
            let mut rx = engine.subscribe();
            let mut tick = tokio::time::interval(Duration::from_secs(1));
            let mut dirty = false;
            loop {
                tokio::select! {
                    r = rx.recv() => match r {
                        Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => dirty = true,
                        Err(_) => break,
                    },
                    _ = tick.tick() => if dirty {
                        dirty = false;
                        let _ = crate::state::save_jobs(&path, &engine.snapshot());
                    },
                }
            }
        });
    }

    let mut quiet_since = tokio::time::Instant::now();
    let mut check = tokio::time::interval(idle_exit.min(Duration::from_secs(30)));
    loop {
        tokio::select! {
            a = listener.accept() => {
                let Ok((stream, _)) = a else { continue };
                let (engine, conns, stop) = (engine.clone(), conns.clone(), stop.clone());
                conns.fetch_add(1, Ordering::SeqCst);
                tokio::spawn(async move {
                    handle(stream, engine, stop).await;
                    conns.fetch_sub(1, Ordering::SeqCst);
                });
            }
            _ = stop.notified() => {
                if let Some(p) = &state_path {
                    let _ = crate::state::save_jobs(p, &engine.snapshot());
                }
                break;
            }
            _ = check.tick() => {
                let busy = conns.load(Ordering::SeqCst) > 0 || engine.snapshot().iter().any(|j| j.state.is_active());
                if busy {
                    quiet_since = tokio::time::Instant::now();
                } else if quiet_since.elapsed() >= idle_exit {
                    break;
                }
            }
        }
    }
}

async fn send(w: &mut tokio::net::unix::OwnedWriteHalf, r: &Response) -> bool {
    let mut line = serde_json::to_vec(r).unwrap_or_default();
    line.push(b'\n');
    w.write_all(&line).await.is_ok()
}

async fn handle(stream: UnixStream, engine: Engine, stop: Arc<tokio::sync::Notify>) {
    // Defense in depth on top of the 0600 socket: only this user may talk to the daemon.
    // SAFETY: geteuid never fails.
    match stream.peer_cred() {
        Ok(c) if c.uid() == unsafe { libc::geteuid() } => {}
        _ => return,
    }
    let (rd, mut wr) = stream.into_split();
    let mut rd = BufReader::new(rd).take(MAX_LINE as u64);
    loop {
        rd.set_limit(MAX_LINE as u64);
        let mut line = String::new();
        match rd.read_line(&mut line).await {
            Ok(0) | Err(_) => return,
            Ok(_) if !line.ends_with('\n') => {
                let _ = send(&mut wr, &Response::Err { msg: "request too long".into() }).await;
                return;
            }
            Ok(_) => {}
        }
        let req: Request = match serde_json::from_str(line.trim()) {
            Ok(r) => r,
            Err(_) => {
                if !send(&mut wr, &Response::Err { msg: "bad request".into() }).await {
                    return;
                }
                continue;
            }
        };
        let resp = match req {
            Request::Ping => Response::Ok { id: None },
            Request::List => Response::Jobs { jobs: engine.snapshot() },
            Request::Subscribe => {
                let mut events = engine.subscribe();
                if !send(&mut wr, &Response::Jobs { jobs: engine.snapshot() }).await {
                    return;
                }
                loop {
                    match events.recv().await {
                        Ok(event) => {
                            if !send(&mut wr, &Response::Event { event }).await {
                                return;
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                            if !send(&mut wr, &Response::Jobs { jobs: engine.snapshot() }).await {
                                return;
                            }
                        }
                        Err(_) => return,
                    }
                }
            }
            Request::Enqueue { title, url, dest, format } => match engine.enqueue(crate::engine::job::JobRequest { title, url, dest, format }) {
                Ok(id) => Response::Ok { id: Some(id) },
                Err(e) => Response::Err { msg: e.to_string() },
            },
            Request::Pause { id } => {
                engine.pause(id);
                Response::Ok { id: None }
            }
            Request::Resume { id } => {
                engine.resume(id);
                Response::Ok { id: None }
            }
            Request::Cancel { id } => {
                engine.cancel(id);
                Response::Ok { id: None }
            }
            Request::Retry { id } => {
                engine.retry(id);
                Response::Ok { id: None }
            }
            Request::RetryFailed => {
                engine.retry_failed();
                Response::Ok { id: None }
            }
            Request::Remove { id } => {
                if engine.remove(id) {
                    Response::Ok { id: None }
                } else {
                    Response::Err { msg: "only a finished download can be removed".into() }
                }
            }
            Request::DeleteFile { id } => match engine.delete_file(id) {
                Ok(()) => Response::Ok { id: None },
                Err(msg) => Response::Err { msg },
            },
            Request::ClearFinished => {
                engine.clear_finished();
                Response::Ok { id: None }
            }
            Request::Shutdown => {
                let _ = send(&mut wr, &Response::Ok { id: None }).await;
                stop.notify_one();
                return;
            }
            Request::SetCap { cap } => {
                engine.set_cap(cap);
                Response::Ok { id: None }
            }
        };
        if !send(&mut wr, &resp).await {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client;
    use crate::engine::backend::*;
    use crate::engine::job::{Job, JobState};
    use tokio::sync::mpsc;

    struct Idle;
    impl Backend for Idle {
        fn run(&self, _j: Job, _u: mpsc::UnboundedSender<Update>, mut ctl: mpsc::UnboundedReceiver<Ctl>) -> BoxFut<Result<(), RunError>> {
            Box::pin(async move {
                while let Some(c) = ctl.recv().await {
                    if c == Ctl::Cancel {
                        return Err(RunError::Cancelled);
                    }
                }
                Ok(())
            })
        }
    }

    #[tokio::test]
    async fn socket_mode_is_0600_and_stale_socket_is_replaced() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("t.sock");
        let l = bind(&p).unwrap();
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(bind(&p).is_err(), "a live socket is not replaced");
        drop(l);
        assert!(bind(&p).is_ok(), "a stale socket is replaced");
    }

    #[tokio::test]
    async fn refuses_to_replace_a_regular_file() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("t.sock");
        std::fs::write(&p, b"x").unwrap();
        assert!(bind(&p).is_err());
        assert_eq!(std::fs::read(&p).unwrap(), b"x");
    }

    #[tokio::test]
    async fn enqueue_list_and_cancel_over_the_socket() {
        let d = tempfile::tempdir().unwrap();
        let sock = d.path().join("t.sock");
        let engine = Engine::new(2, Arc::new(Idle));
        let l = bind(&sock).unwrap();
        tokio::spawn(serve(l, engine, None, Duration::from_secs(600)));
        let s2 = sock.clone();
        let dest = d.path().to_path_buf();
        let out = tokio::task::spawn_blocking(move || {
            let r = client::call_at(&s2, &Request::Enqueue { title: "t".into(), url: "https://youtu.be/dQw4w9WgXcQ".into(), dest: dest.clone(), format: Default::default() }).unwrap();
            let Response::Ok { id: Some(id) } = r else { panic!("{r:?}") };
            let bad = client::call_at(&s2, &Request::Enqueue { title: "t".into(), url: "https://example.com/x".into(), dest, format: Default::default() }).unwrap();
            assert!(matches!(bad, Response::Err { .. }));
            std::thread::sleep(Duration::from_millis(100));
            let Response::Jobs { jobs } = client::call_at(&s2, &Request::List).unwrap() else { panic!() };
            assert_eq!(jobs.len(), 1);
            assert_eq!(jobs[0].state, JobState::Running);
            client::call_at(&s2, &Request::Cancel { id }).unwrap();
            std::thread::sleep(Duration::from_millis(100));
            client::status_at(&s2)
        })
        .await
        .unwrap();
        assert_eq!(out.active, 0);
    }

    #[tokio::test]
    async fn oversized_and_malformed_requests_are_rejected() {
        let d = tempfile::tempdir().unwrap();
        let sock = d.path().join("t.sock");
        let l = bind(&sock).unwrap();
        tokio::spawn(serve(l, Engine::new(1, Arc::new(Idle)), None, Duration::from_secs(600)));
        let mut c = UnixStream::connect(&sock).await.unwrap();
        c.write_all(b"not json\n").await.unwrap();
        let mut r = BufReader::new(&mut c);
        let mut line = String::new();
        r.read_line(&mut line).await.unwrap();
        assert!(line.contains("bad request"));
        let big = vec![b'a'; MAX_LINE + 10];
        r.get_mut().write_all(&big).await.unwrap();
        r.get_mut().write_all(b"\n").await.unwrap();
        line.clear();
        r.read_line(&mut line).await.unwrap();
        assert!(line.contains("too long"));
    }

    #[tokio::test]
    async fn restart_restores_queued_jobs() {
        let d = tempfile::tempdir().unwrap();
        let state = d.path().join("jobs.json");
        let e1 = Engine::new(1, Arc::new(Idle));
        for n in 0..2 {
            e1.enqueue(crate::engine::job::JobRequest { title: format!("t{n}"), url: format!("https://youtu.be/dQw4w9Wg{n:03}"), dest: d.path().to_path_buf(), format: Default::default() }).unwrap();
        }
        crate::state::save_jobs(&state, &e1.snapshot()).unwrap();
        let e2 = Engine::new(1, Arc::new(Idle));
        e2.restore(crate::state::load_jobs(&state));
        assert_eq!(e2.snapshot().len(), 2);
    }

    #[tokio::test]
    async fn shutdown_saves_the_queue_and_ends_the_daemon() {
        let d = tempfile::tempdir().unwrap();
        let sock = d.path().join("t.sock");
        let state = d.path().join("jobs.json");
        let engine = Engine::new(1, Arc::new(Idle));
        engine.enqueue(crate::engine::job::JobRequest { title: "t".into(), url: "https://youtu.be/dQw4w9WgXcQ".into(), dest: d.path().to_path_buf(), format: Default::default() }).unwrap();
        let l = bind(&sock).unwrap();
        let task = tokio::spawn(serve(l, engine, Some(state.clone()), Duration::from_secs(600)));
        let s2 = sock.clone();
        tokio::task::spawn_blocking(move || client::call_at(&s2, &Request::Shutdown).unwrap()).await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), task).await.expect("daemon stops").unwrap();
        assert_eq!(crate::state::load_jobs(&state).len(), 1);
    }

    #[test]
    fn status_is_idle_without_a_daemon() {
        let d = tempfile::tempdir().unwrap();
        let s = client::status_at(&d.path().join("none.sock"));
        assert_eq!((s.active, s.jobs.len()), (0, 0));
    }
}
