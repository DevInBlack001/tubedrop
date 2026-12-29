use super::job::Job;
use super::progress::{parse_line, Line, Progress};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::mpsc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ctl {
    Pause,
    Resume,
    Cancel,
}

pub enum Update {
    Progress(Progress),
    File(PathBuf),
    Title(String),
}

pub type BoxFut<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;

#[derive(Debug, PartialEq, Eq)]
pub enum RunError {
    Cancelled,
    Failed(String),
}

pub trait Backend: Send + Sync + 'static {
    fn run(&self, job: Job, updates: mpsc::UnboundedSender<Update>, ctl: mpsc::UnboundedReceiver<Ctl>) -> BoxFut<Result<(), RunError>>;
}

pub struct YtDlpBackend {
    pub program: PathBuf,
}

impl YtDlpBackend {
    pub fn detect() -> Option<Self> {
        crate::meta::find_tool("yt-dlp").map(|program| Self { program })
    }
}

/// The yt-dlp output template for a destination: `%` in the folder name is
/// escaped so it is never read as a field.
pub fn output_template(dest: &std::path::Path) -> String {
    format!("{}/%(title).150B [%(id)s].%(ext)s", dest.to_string_lossy().replace('%', "%%"))
}

pub fn args_for(job: &Job) -> Vec<String> {
    let mut a: Vec<String> = [
        "--newline",
        "--progress",
        "--no-warnings",
        "--no-playlist",
        "--continue",
        "--progress-template",
        "download:TD|%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s|%(progress.speed)s|%(progress.eta)s",
        "--print",
        "before_dl:TDTITLE|%(title)s",
        "--print",
        "after_move:TDFILE|%(filepath)s",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    a.extend(job.format.args());
    a.push("-o".into());
    a.push(output_template(&job.dest));
    a.push("--".into());
    a.push(job.url.clone());
    a
}

fn signal_group(pid: u32, sig: i32) {
    // SAFETY: plain kill(2) on the child's own process group.
    unsafe {
        libc::kill(-(pid as i32), sig);
    }
}

impl Backend for YtDlpBackend {
    fn run(&self, job: Job, updates: mpsc::UnboundedSender<Update>, mut ctl: mpsc::UnboundedReceiver<Ctl>) -> BoxFut<Result<(), RunError>> {
        let program = self.program.clone();
        Box::pin(async move {
            let mut cmd = tokio::process::Command::new(program);
            cmd.args(args_for(&job))
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .process_group(0)
                .kill_on_drop(true);
            let mut child = cmd.spawn().map_err(|e| RunError::Failed(format!("cannot start yt-dlp: {e}")))?;
            let pid = child.id().unwrap_or(0);
            let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
            let mut errs = BufReader::new(child.stderr.take().unwrap()).lines();
            let mut last_err = String::new();
            let mut cancelled = false;
            let mut stdout_open = true;
            let mut stderr_open = true;
            let mut ctl_open = true;
            loop {
                tokio::select! {
                    l = lines.next_line(), if stdout_open => match l {
                        Ok(Some(l)) => match parse_line(&l) {
                            Some(Line::Progress(p)) => { let _ = updates.send(Update::Progress(p)); }
                            Some(Line::Title(t)) => { let _ = updates.send(Update::Title(t)); }
                            Some(Line::File(f)) => { let _ = updates.send(Update::File(PathBuf::from(f))); }
                            None => {}
                        },
                        _ => stdout_open = false,
                    },
                    l = errs.next_line(), if stderr_open => match l {
                        Ok(Some(l)) => if l.starts_with("ERROR") { last_err = crate::meta::clean_title(&l); },
                        _ => stderr_open = false,
                    },
                    c = ctl.recv(), if ctl_open => match c {
                        Some(Ctl::Pause) if pid != 0 => signal_group(pid, libc::SIGSTOP),
                        Some(Ctl::Resume) if pid != 0 => signal_group(pid, libc::SIGCONT),
                        Some(Ctl::Cancel) => {
                            cancelled = true;
                            if pid != 0 { signal_group(pid, libc::SIGCONT); signal_group(pid, libc::SIGTERM); }
                        }
                        Some(_) => {}
                        None => { ctl_open = false; cancelled = true; if pid != 0 { signal_group(pid, libc::SIGKILL); } }
                    },
                }
                if !stdout_open && !stderr_open {
                    break;
                }
            }
            let status = child.wait().await.map_err(|e| RunError::Failed(e.to_string()))?;
            if cancelled {
                Err(RunError::Cancelled)
            } else if status.success() {
                Ok(())
            } else if last_err.is_empty() {
                Err(RunError::Failed(format!("yt-dlp exited with {status}")))
            } else {
                Err(RunError::Failed(last_err))
            }
        })
    }
}
