//! Blocking client for the daemon socket. Used by the CLI, the TUI's worker
//! threads and `status --json` (which the bar widget polls).

use crate::proto::{Request, Response, Status};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

const MAX_REPLY: u64 = 8 * 1024 * 1024;

pub fn call_at(sock: &Path, req: &Request) -> std::io::Result<Response> {
    let mut s = UnixStream::connect(sock)?;
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    s.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut line = serde_json::to_vec(req)?;
    line.push(b'\n');
    s.write_all(&line)?;
    let mut r = BufReader::new(s.take(MAX_REPLY));
    let mut reply = String::new();
    r.read_line(&mut reply)?;
    serde_json::from_str(reply.trim()).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

pub fn call(req: &Request) -> std::io::Result<Response> {
    let p = crate::paths::socket().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no runtime directory"))?;
    call_at(&p, req)
}

/// The bar widget's view. Never starts the daemon; no daemon means idle.
pub fn status_at(sock: &Path) -> Status {
    match call_at(sock, &Request::List) {
        Ok(Response::Jobs { jobs }) => crate::proto::status_from(&jobs),
        _ => Status { active: 0, jobs: Vec::new() },
    }
}

pub fn status() -> Status {
    match crate::paths::socket() {
        Some(p) => status_at(&p),
        None => Status { active: 0, jobs: Vec::new() },
    }
}

/// Open a long-lived event stream (no read timeout).
pub fn subscribe() -> std::io::Result<BufReader<UnixStream>> {
    let p = crate::paths::socket().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no runtime directory"))?;
    let mut s = UnixStream::connect(p)?;
    let mut line = serde_json::to_vec(&Request::Subscribe)?;
    line.push(b'\n');
    s.write_all(&line)?;
    Ok(BufReader::new(s))
}

/// Start the daemon if it is not running and wait until it answers.
pub fn ensure_daemon() -> std::io::Result<()> {
    if call(&Request::Ping).is_ok() {
        return Ok(());
    }
    use std::os::unix::process::CommandExt;
    let exe = std::env::current_exe()?;
    std::process::Command::new(exe)
        .arg("daemon")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .process_group(0)
        .spawn()?;
    for _ in 0..50 {
        std::thread::sleep(Duration::from_millis(100));
        if call(&Request::Ping).is_ok() {
            return Ok(());
        }
    }
    Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "the daemon did not start"))
}
