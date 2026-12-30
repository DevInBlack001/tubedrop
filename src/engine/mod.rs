//! The download queue. The engine owns job state and runs at most `cap`
//! jobs at once through a `Backend`; clients observe it through `Event`s.

pub mod backend;
pub mod format;
pub mod job;
pub mod progress;

use backend::{Backend, Ctl, RunError, Update};
use job::{validate_dest, EnqueueError, Job, JobId, JobRequest, JobState};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::{broadcast, mpsc};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum Event {
    Updated(Job),
    Removed(JobId),
}

struct Slot {
    job: Job,
    ctl: Option<mpsc::UnboundedSender<Ctl>>,
    cancel_requested: bool,
}

struct Inner {
    cap: AtomicUsize,
    next: AtomicU64,
    slots: Mutex<Vec<Slot>>,
    events: broadcast::Sender<Event>,
    backend: Arc<dyn Backend>,
}

#[derive(Clone)]
pub struct Engine {
    inner: Arc<Inner>,
}

pub const MAX_JOBS: usize = 2000;

/// "Some Title [dQw4w9WgXcQ].mp4" -> "Some Title". Used when a job still shows its URL.
pub fn title_from_file(path: &std::path::Path) -> Option<String> {
    let stem = path.file_stem()?.to_string_lossy();
    if stem.starts_with('[') && stem.ends_with(']') {
        return None;
    }
    let stem = match stem.rfind(" [") {
        Some(i) if stem.ends_with(']') => &stem[..i],
        _ => &stem,
    };
    let t = crate::meta::clean_title(stem);
    (!t.is_empty()).then_some(t)
}

fn needs_name(job: &Job) -> bool {
    job.title.is_empty() || job.title == job.url
}

impl Engine {
    pub fn new(cap: usize, backend: Arc<dyn Backend>) -> Self {
        let (events, _) = broadcast::channel(1024);
        Engine {
            inner: Arc::new(Inner {
                cap: AtomicUsize::new(cap.clamp(1, 32)),
                next: AtomicU64::new(1),
                slots: Mutex::new(Vec::new()),
                events,
                backend,
            }),
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.inner.events.subscribe()
    }

    pub fn set_cap(&self, cap: usize) {
        self.inner.cap.store(cap.clamp(1, 32), Ordering::SeqCst);
        self.schedule();
    }

    pub fn snapshot(&self) -> Vec<Job> {
        self.inner.slots.lock().unwrap().iter().map(|s| s.job.clone()).collect()
    }

    /// Re-add jobs saved by an earlier run. Running and paused jobs resume as queued.
    pub fn restore(&self, jobs: Vec<Job>) {
        {
            let mut slots = self.inner.slots.lock().unwrap();
            // The saved file is only as trustworthy as a file the user can edit: re-check every job.
            for mut j in jobs.into_iter().filter(|j| crate::url::parse_youtube(&j.url).is_ok() && j.dest.is_absolute()).take(MAX_JOBS) {
                j.title = crate::meta::clean_title(&j.title);
                j.format = j.format.normalized();
                if needs_name(&j) {
                    if let Some(t) = j.file.as_deref().and_then(title_from_file) {
                        j.title = t;
                    }
                }
                if matches!(j.state, JobState::Running | JobState::Paused) {
                    j.state = JobState::Queued;
                }
                self.inner.next.fetch_max(j.id.0 + 1, Ordering::SeqCst);
                slots.push(Slot { job: j, ctl: None, cancel_requested: false });
            }
        }
        self.schedule();
    }

    pub fn enqueue(&self, req: JobRequest) -> Result<JobId, EnqueueError> {
        let url = crate::url::parse_youtube(&req.url).map_err(|_| EnqueueError::BadUrl)?.canonical();
        let dest = validate_dest(&req.dest).map_err(EnqueueError::BadDest)?;
        let id = JobId(self.inner.next.fetch_add(1, Ordering::SeqCst));
        let job = Job {
            id,
            title: crate::meta::clean_title(&req.title),
            url,
            dest,
            state: JobState::Queued,
            percent: 0.0,
            speed_bps: 0,
            eta_s: None,
            file: None,
            format: req.format.normalized(),
        };
        {
            let mut slots = self.inner.slots.lock().unwrap();
            // The same video going to the same folder twice would fight over one .part file.
            if slots.iter().any(|s| s.job.state.is_active() && s.job.url == job.url && s.job.dest == job.dest && s.job.format == job.format) {
                return Err(EnqueueError::Duplicate);
            }
            if slots.len() >= MAX_JOBS {
                // Drop the oldest finished job to make room.
                if let Some(pos) = slots.iter().position(|s| s.job.state.is_finished()) {
                    let gone = slots.remove(pos).job.id;
                    let _ = self.inner.events.send(Event::Removed(gone));
                } else {
                    return Err(EnqueueError::BadDest("the queue is full".into()));
                }
            }
            slots.push(Slot { job: job.clone(), ctl: None, cancel_requested: false });
        }
        let _ = self.inner.events.send(Event::Updated(job));
        self.schedule();
        Ok(id)
    }

    fn update<F: FnOnce(&mut Slot)>(&self, id: JobId, f: F) {
        let job = {
            let mut slots = self.inner.slots.lock().unwrap();
            let Some(slot) = slots.iter_mut().find(|s| s.job.id == id) else { return };
            f(slot);
            slot.job.clone()
        };
        let _ = self.inner.events.send(Event::Updated(job));
    }

    pub fn pause(&self, id: JobId) {
        self.update(id, |s| {
            if s.job.state == JobState::Running {
                if let Some(c) = &s.ctl {
                    let _ = c.send(Ctl::Pause);
                }
                s.job.state = JobState::Paused;
                s.job.speed_bps = 0;
                s.job.eta_s = None;
            }
        });
        self.schedule();
    }

    pub fn resume(&self, id: JobId) {
        self.update(id, |s| {
            if s.job.state == JobState::Paused {
                if let Some(c) = &s.ctl {
                    let _ = c.send(Ctl::Resume);
                }
                s.job.state = JobState::Running;
            }
        });
    }

    pub fn cancel(&self, id: JobId) {
        self.update(id, |s| match s.job.state {
            JobState::Queued => s.job.state = JobState::Cancelled,
            JobState::Running | JobState::Paused => {
                s.cancel_requested = true;
                if let Some(c) = &s.ctl {
                    let _ = c.send(Ctl::Cancel);
                }
            }
            _ => {}
        });
    }

    pub fn retry(&self, id: JobId) {
        self.update(id, |s| {
            if matches!(s.job.state, JobState::Failed(_) | JobState::Cancelled) {
                s.job.state = JobState::Queued;
                s.job.percent = 0.0;
                s.cancel_requested = false;
            }
        });
        self.schedule();
    }

    /// Queue every failed job again; returns how many were retried.
    pub fn retry_failed(&self) -> usize {
        let ids: Vec<JobId> = self.inner.slots.lock().unwrap().iter().filter(|s| matches!(s.job.state, JobState::Failed(_))).map(|s| s.job.id).collect();
        for id in &ids {
            self.retry(*id);
        }
        ids.len()
    }

    /// Drop one finished job from the list; its file is left alone.
    pub fn remove(&self, id: JobId) -> bool {
        let removed = {
            let mut slots = self.inner.slots.lock().unwrap();
            match slots.iter().position(|s| s.job.id == id && s.job.state.is_finished()) {
                Some(pos) => {
                    slots.remove(pos);
                    true
                }
                None => false,
            }
        };
        if removed {
            let _ = self.inner.events.send(Event::Removed(id));
        }
        removed
    }

    /// Delete a completed download's file, then drop the job from the list.
    /// Only a regular file inside the job's own folder is ever touched. A file
    /// that is already gone is not an error: the job is removed either way.
    pub fn delete_file(&self, id: JobId) -> Result<(), String> {
        let job = self.inner.slots.lock().unwrap().iter().find(|s| s.job.id == id).map(|s| s.job.clone()).ok_or("that download is no longer in the list")?;
        if job.state != JobState::Done {
            return Err("only a completed download has a file to delete".into());
        }
        let file = job.file.clone().ok_or("this download has no recorded file")?;
        match std::fs::symlink_metadata(&file) {
            Ok(m) if m.file_type().is_file() => {
                let dest = std::fs::canonicalize(&job.dest).map_err(|e| format!("cannot resolve the download folder ({})", e.kind()))?;
                let parent = file.parent().and_then(|p| std::fs::canonicalize(p).ok()).ok_or("cannot resolve the file's folder")?;
                if !parent.starts_with(&dest) {
                    return Err("the file is outside the download folder, so it was not deleted".into());
                }
                std::fs::remove_file(&file).map_err(|e| format!("cannot delete the file ({})", e.kind()))?;
            }
            Ok(_) => return Err("the recorded path is not a regular file, so it was not deleted".into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("cannot read the file ({})", e.kind())),
        }
        self.remove(id);
        Ok(())
    }

    /// Remove every finished job from the list.
    pub fn clear_finished(&self) {
        let gone: Vec<JobId> = {
            let mut slots = self.inner.slots.lock().unwrap();
            let gone = slots.iter().filter(|s| s.job.state.is_finished()).map(|s| s.job.id).collect();
            slots.retain(|s| s.job.state.is_active());
            gone
        };
        for id in gone {
            let _ = self.inner.events.send(Event::Removed(id));
        }
    }

    /// Start queued jobs while there are free slots. Paused jobs free their slot.
    fn schedule(&self) {
        loop {
            let started = {
                let mut slots = self.inner.slots.lock().unwrap();
                let running = slots.iter().filter(|s| s.job.state == JobState::Running).count();
                if running >= self.inner.cap.load(Ordering::SeqCst) {
                    return;
                }
                let Some(slot) = slots.iter_mut().find(|s| s.job.state == JobState::Queued) else { return };
                slot.job.state = JobState::Running;
                let (ctl_tx, ctl_rx) = mpsc::unbounded_channel();
                slot.ctl = Some(ctl_tx);
                (slot.job.clone(), ctl_rx)
            };
            let (job, ctl_rx) = started;
            let _ = self.inner.events.send(Event::Updated(job.clone()));
            self.spawn_job(job, ctl_rx);
        }
    }

    fn spawn_job(&self, job: Job, ctl_rx: mpsc::UnboundedReceiver<Ctl>) {
        let engine = self.clone();
        let id = job.id;
        let (up_tx, mut up_rx) = mpsc::unbounded_channel::<Update>();
        let fut = self.inner.backend.run(job, up_tx, ctl_rx);
        tokio::spawn(async move {
            let forward = {
                let engine = engine.clone();
                tokio::spawn(async move {
                    while let Some(u) = up_rx.recv().await {
                        engine.update(id, |s| match u {
                            Update::Progress(p) => {
                                if s.job.state == JobState::Running {
                                    s.job.percent = p.percent;
                                    s.job.speed_bps = p.speed_bps;
                                    s.job.eta_s = p.eta_s;
                                }
                            }
                            Update::File(f) => {
                                if needs_name(&s.job) {
                                    if let Some(t) = title_from_file(&f) {
                                        s.job.title = t;
                                    }
                                }
                                s.job.file = Some(f);
                            }
                            Update::Title(t) => {
                                if needs_name(&s.job) {
                                    s.job.title = t;
                                }
                            }
                        });
                    }
                })
            };
            let result = fut.await;
            let _ = forward.await;
            engine.update(id, |s| {
                s.ctl = None;
                s.job.speed_bps = 0;
                s.job.eta_s = None;
                s.job.state = match &result {
                    Ok(()) if !s.cancel_requested => {
                        s.job.percent = 100.0;
                        JobState::Done
                    }
                    Ok(()) | Err(RunError::Cancelled) => JobState::Cancelled,
                    Err(RunError::Failed(m)) => JobState::Failed(m.clone()),
                };
            });
            engine.schedule();
        });
    }
}

#[cfg(test)]
mod tests;
