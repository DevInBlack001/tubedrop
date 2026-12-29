use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct JobId(pub u64);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum JobState {
    Queued,
    Running,
    Paused,
    Done,
    Failed(String),
    Cancelled,
}

impl JobState {
    pub fn is_active(&self) -> bool {
        matches!(self, JobState::Queued | JobState::Running | JobState::Paused)
    }
    pub fn is_finished(&self) -> bool {
        !self.is_active()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Job {
    pub id: JobId,
    pub title: String,
    pub url: String,
    pub dest: PathBuf,
    pub state: JobState,
    pub percent: f32,
    pub speed_bps: u64,
    pub eta_s: Option<u64>,
    pub file: Option<PathBuf>,
    #[serde(default)]
    pub format: super::format::Format,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobRequest {
    pub title: String,
    pub url: String,
    pub dest: PathBuf,
    #[serde(default)]
    pub format: super::format::Format,
}

#[derive(Debug, Clone, PartialEq)]
pub enum EnqueueError {
    BadUrl,
    BadDest(String),
    Duplicate,
}

impl std::fmt::Display for EnqueueError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EnqueueError::BadUrl => f.write_str("not a YouTube link"),
            EnqueueError::BadDest(why) => write!(f, "cannot use that folder: {why}"),
            EnqueueError::Duplicate => f.write_str("already in the queue for that folder"),
        }
    }
}

/// Check a destination folder before any job starts: it must be (or be
/// creatable as) a real directory the user can write to.
pub fn validate_dest(dest: &std::path::Path) -> Result<PathBuf, String> {
    if !dest.is_absolute() {
        return Err("the path must be absolute".into());
    }
    if dest.as_os_str().len() > 4096 || dest.to_string_lossy().chars().any(|c| c.is_control()) {
        return Err("the path is invalid".into());
    }
    if !dest.exists() {
        std::fs::create_dir_all(dest).map_err(|e| format!("cannot create it ({})", e.kind()))?;
    }
    let canon = std::fs::canonicalize(dest).map_err(|e| format!("cannot resolve it ({})", e.kind()))?;
    let meta = std::fs::metadata(&canon).map_err(|e| format!("cannot read it ({})", e.kind()))?;
    if !meta.is_dir() {
        return Err("it is not a folder".into());
    }
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(canon.as_os_str().as_bytes()).map_err(|_| "the path is invalid".to_string())?;
    // SAFETY: c is a valid NUL-terminated string for the duration of the call.
    if unsafe { libc::access(c.as_ptr(), libc::W_OK) } != 0 {
        return Err("it is not writable".into());
    }
    Ok(canon)
}
