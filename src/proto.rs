//! Newline-delimited JSON over the daemon socket. One request per line; the
//! daemon answers each with one `Response`. After `Subscribe` it streams
//! `Response::Event` lines until the client disconnects.

use crate::engine::job::{Job, JobId};
use crate::engine::Event;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const MAX_LINE: usize = 64 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "op")]
pub enum Request {
    Ping,
    List,
    Subscribe,
    Enqueue {
        title: String,
        url: String,
        dest: PathBuf,
        #[serde(default)]
        format: crate::engine::format::Format,
    },
    Pause { id: JobId },
    Resume { id: JobId },
    Cancel { id: JobId },
    Retry { id: JobId },
    ClearFinished,
    /// Drop one finished download from the list. The file stays on disk.
    Remove { id: JobId },
    /// Delete a finished download's file from disk and drop it from the list.
    DeleteFile { id: JobId },
    /// Queue every failed download again.
    RetryFailed,
    SetCap { cap: usize },
    /// Save the queue and exit; unfinished jobs resume as queued next time.
    Shutdown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum Response {
    Ok { id: Option<JobId> },
    Err { msg: String },
    Jobs { jobs: Vec<Job> },
    Event { event: Event },
}

/// The compact summary the bar widget reads.
#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct Status {
    pub active: usize,
    pub jobs: Vec<StatusJob>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct StatusJob {
    pub id: u64,
    pub title: String,
    pub state: String,
    pub percent: f32,
    pub speed_bps: u64,
    pub eta_s: Option<u64>,
}

pub const STATUS_MAX_JOBS: usize = 10;

pub fn status_from(jobs: &[Job]) -> Status {
    use crate::engine::job::JobState::*;
    let active = jobs.iter().filter(|j| j.state.is_active()).count();
    let mut shown: Vec<&Job> = jobs.iter().filter(|j| matches!(j.state, Running | Paused | Queued)).collect();
    shown.sort_by_key(|j| match j.state {
        Running => 0,
        Paused => 1,
        _ => 2,
    });
    let jobs = shown
        .into_iter()
        .take(STATUS_MAX_JOBS)
        .map(|j| StatusJob {
            id: j.id.0,
            title: j.title.clone(),
            state: match j.state {
                Running => "running",
                Paused => "paused",
                _ => "queued",
            }
            .to_string(),
            percent: j.percent,
            speed_bps: j.speed_bps,
            eta_s: j.eta_s,
        })
        .collect();
    Status { active, jobs }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::job::JobState;

    fn job(id: u64, st: JobState) -> Job {
        Job { id: JobId(id), title: format!("t{id}"), url: String::new(), dest: "/d".into(), state: st, percent: 1.0, speed_bps: 2, eta_s: None, file: None, format: Default::default() }
    }

    #[test]
    fn roundtrips_requests() {
        let r = Request::Enqueue { title: "t".into(), url: "u".into(), dest: "/d".into(), format: Default::default() };
        let s = serde_json::to_string(&r).unwrap();
        assert_eq!(serde_json::from_str::<Request>(&s).unwrap(), r);
        assert_eq!(serde_json::from_str::<Request>(r#"{"op":"Pause","id":3}"#).unwrap(), Request::Pause { id: JobId(3) });
    }

    #[test]
    fn rejects_unknown_ops() {
        assert!(serde_json::from_str::<Request>(r#"{"op":"Shell","cmd":"x"}"#).is_err());
    }

    #[test]
    fn status_lists_running_first_and_caps_at_ten() {
        let mut jobs: Vec<Job> = (0..12).map(|i| job(i, JobState::Queued)).collect();
        jobs.push(job(100, JobState::Running));
        jobs.push(job(101, JobState::Done));
        let s = status_from(&jobs);
        assert_eq!(s.active, 13);
        assert_eq!(s.jobs.len(), STATUS_MAX_JOBS);
        assert_eq!(s.jobs[0].id, 100);
        assert_eq!(s.jobs[0].state, "running");
    }
}
