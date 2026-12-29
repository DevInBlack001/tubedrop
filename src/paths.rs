//! Where tubedrop keeps its socket, state and config. Every location can be
//! overridden by an environment variable, then falls back to the XDG default.

use std::path::PathBuf;

fn env_abs(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute())
}

pub fn home() -> Option<PathBuf> {
    env_abs("HOME")
}

pub fn socket() -> Option<PathBuf> {
    if let Some(p) = env_abs("TUBEDROP_SOCKET") {
        return Some(p);
    }
    let rt = env_abs("XDG_RUNTIME_DIR").or_else(|| {
        // SAFETY: getuid never fails.
        let p = PathBuf::from(format!("/run/user/{}", unsafe { libc::getuid() }));
        p.is_dir().then_some(p)
    })?;
    Some(rt.join("tubedrop.sock"))
}

pub fn state_dir() -> Option<PathBuf> {
    if let Some(p) = env_abs("TUBEDROP_STATE_DIR") {
        return Some(p);
    }
    env_abs("XDG_STATE_HOME").or_else(|| home().map(|h| h.join(".local/state"))).map(|p| p.join("tubedrop"))
}

pub fn config_dir() -> Option<PathBuf> {
    if let Some(p) = env_abs("TUBEDROP_CONFIG_DIR") {
        return Some(p);
    }
    env_abs("XDG_CONFIG_HOME").or_else(|| home().map(|h| h.join(".config"))).map(|p| p.join("tubedrop"))
}

pub fn default_download_dir() -> PathBuf {
    if let (Some(h), Some(cfg)) = (home(), env_abs("XDG_CONFIG_HOME").or_else(|| home().map(|h| h.join(".config")))) {
        // user-dirs.dirs is a shell-style file; read only the one key, never source it.
        if let Ok(text) = read_bounded(&cfg.join("user-dirs.dirs"), 64 * 1024) {
            for line in text.lines() {
                if let Some(v) = line.trim().strip_prefix("XDG_DOWNLOAD_DIR=") {
                    let v = v.trim().trim_matches('"');
                    let v = v.replace("$HOME", &h.to_string_lossy());
                    let p = PathBuf::from(v);
                    if p.is_absolute() && !v_has_control(&p) {
                        return p;
                    }
                }
            }
        }
        return h.join("Downloads");
    }
    PathBuf::from("/tmp")
}

fn v_has_control(p: &std::path::Path) -> bool {
    p.to_string_lossy().chars().any(|c| c.is_control())
}

/// Read at most `max` bytes of a regular file, refusing symlinks.
pub fn read_bounded(path: &std::path::Path, max: u64) -> std::io::Result<String> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    let f = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path)?;
    let meta = f.metadata()?;
    if !meta.is_file() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a regular file"));
    }
    if meta.len() > max {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "file too large"));
    }
    let mut s = String::new();
    f.take(max).read_to_string(&mut s)?;
    Ok(s)
}

/// Write a file atomically with mode 0600 (temp file in the same folder, then rename).
pub fn write_private(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let dir = path.parent().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "no parent"))?;
    std::fs::create_dir_all(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).ok();
    let tmp = dir.join(format!(".{}.tmp{}", path.file_name().unwrap().to_string_lossy(), std::process::id()));
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).custom_flags(libc::O_NOFOLLOW).open(&tmp)?;
    f.write_all(data)?;
    f.sync_all()?;
    std::fs::rename(&tmp, path)
}
