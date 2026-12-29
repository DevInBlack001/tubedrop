use crate::engine::job::Job;
use std::path::PathBuf;

const MAX_STATE_BYTES: u64 = 8 * 1024 * 1024;

pub fn jobs_path() -> Option<PathBuf> {
    crate::paths::state_dir().map(|d| d.join("jobs.json"))
}

pub fn save_jobs(path: &std::path::Path, jobs: &[Job]) -> std::io::Result<()> {
    crate::paths::write_private(path, &serde_json::to_vec(jobs)?)
}

/// Load saved jobs. A missing, oversized, symlinked or corrupt file yields no jobs.
pub fn load_jobs(path: &std::path::Path) -> Vec<Job> {
    crate::paths::read_bounded(path, MAX_STATE_BYTES).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::job::{JobId, JobState};

    fn job() -> Job {
        Job { id: JobId(7), title: "t".into(), url: "u".into(), dest: "/d".into(), state: JobState::Queued, percent: 0.0, speed_bps: 0, eta_s: None, file: None, format: Default::default() }
    }

    #[test]
    fn saves_and_loads_with_private_mode() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("s/jobs.json");
        save_jobs(&p, &[job()]).unwrap();
        assert_eq!(load_jobs(&p), vec![job()]);
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn rejects_state_file_symlink() {
        let d = tempfile::tempdir().unwrap();
        let real = d.path().join("real.json");
        save_jobs(&real, &[job()]).unwrap();
        let link = d.path().join("jobs.json");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(load_jobs(&link).is_empty());
    }

    #[test]
    fn corrupt_or_missing_state_is_empty() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("jobs.json");
        assert!(load_jobs(&p).is_empty());
        std::fs::write(&p, b"{not json").unwrap();
        assert!(load_jobs(&p).is_empty());
    }
}
