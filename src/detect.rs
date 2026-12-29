//! Finding a download manager to hand links to. Only Free Download Manager's
//! own binary names are recognised. Note that a bare `fdm` on PATH is the
//! unrelated "fetch and deliver mail" tool and is never used.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Detection {
    Found(PathBuf),
    /// The file exists but cannot be run by this user (fix: permissions, not installing).
    NotExecutable(PathBuf),
    NotInstalled,
}

impl Detection {
    pub fn path(&self) -> Option<&Path> {
        match self {
            Detection::Found(p) => Some(p),
            _ => None,
        }
    }
}

fn executable(p: &Path) -> Option<bool> {
    use std::os::unix::fs::PermissionsExt;
    let m = std::fs::metadata(p).ok()?;
    m.is_file().then(|| m.permissions().mode() & 0o111 != 0)
}

pub fn detect_in(env_override: Option<PathBuf>, candidates: &[PathBuf]) -> Detection {
    let mut not_exec = None;
    for p in env_override.iter().chain(candidates.iter()) {
        match executable(p) {
            Some(true) => return Detection::Found(p.clone()),
            Some(false) => not_exec = not_exec.or(Some(p.clone())),
            None => {}
        }
    }
    not_exec.map(Detection::NotExecutable).unwrap_or(Detection::NotInstalled)
}

/// Candidate locations, most specific first. Never includes a bare `fdm`.
pub fn candidates() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = vec![
        "/usr/bin/freedownloadmanager".into(),
        "/usr/local/bin/freedownloadmanager".into(),
        "/opt/freedownloadmanager/freedownloadmanager".into(),
        "/opt/freedownloadmanager/fdm".into(),
    ];
    if let Some(path) = std::env::var_os("PATH") {
        v.extend(std::env::split_paths(&path).filter(|d| d.is_absolute()).map(|d| d.join("freedownloadmanager")));
    }
    v
}

pub fn detect() -> Detection {
    let env = std::env::var_os("TUBEDROP_FDM").map(PathBuf::from).filter(|p| p.is_absolute());
    detect_in(env, &candidates())
}

/// Hand one link to the manager. The manager chooses its own save folder.
/// Unverified against a real install: FDM is documented to accept a URL
/// argument, which is all this passes.
pub fn hand_off(manager: &Path, url: &str) -> std::io::Result<()> {
    if crate::url::parse_youtube(url).is_err() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a YouTube link"));
    }
    std::process::Command::new(manager)
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn make(dir: &Path, name: &str, mode: u32) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, b"#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode)).unwrap();
        p
    }

    #[test]
    fn never_selects_mail_fdm() {
        assert!(candidates().iter().all(|c| c.file_name().unwrap() != "fdm" || c.parent().unwrap().ends_with("freedownloadmanager")));
        let d = tempfile::tempdir().unwrap();
        make(d.path(), "fdm", 0o755);
        // Only the mail tool exists: nothing is detected.
        assert_eq!(detect_in(None, &[d.path().join("freedownloadmanager")]), Detection::NotInstalled);
    }

    #[test]
    fn env_override_wins() {
        let d = tempfile::tempdir().unwrap();
        let a = make(d.path(), "mine", 0o755);
        let b = make(d.path(), "freedownloadmanager", 0o755);
        assert_eq!(detect_in(Some(a.clone()), &[b]), Detection::Found(a));
    }

    #[test]
    fn reports_not_installed_vs_not_executable() {
        let d = tempfile::tempdir().unwrap();
        let blocked = make(d.path(), "freedownloadmanager", 0o644);
        assert_eq!(detect_in(None, &[blocked.clone()]), Detection::NotExecutable(blocked));
        assert_eq!(detect_in(None, &[d.path().join("missing")]), Detection::NotInstalled);
    }

    #[test]
    fn an_executable_candidate_beats_a_blocked_one() {
        let d = tempfile::tempdir().unwrap();
        let blocked = make(d.path(), "a", 0o644);
        let ok = make(d.path(), "b", 0o755);
        assert_eq!(detect_in(None, &[blocked, ok.clone()]), Detection::Found(ok));
    }

    #[test]
    fn hand_off_refuses_non_youtube_links() {
        let d = tempfile::tempdir().unwrap();
        let m = make(d.path(), "freedownloadmanager", 0o755);
        assert!(hand_off(&m, "https://example.com/x").is_err());
    }
}
