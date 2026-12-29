//! The terminal interface: a jobs list (an FDM-style view of the daemon's
//! queue) with overlays for new links, playlists and folders.

mod app;
mod clip;
mod ranges;
mod theme;
mod thumb;
mod ui;

use app::{App, Cmd, Msg};
use crossterm::event::{self, DisableBracketedPaste, EnableBracketedPaste, Event as CEvent, KeyEventKind};
use crossterm::terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen};
use crossterm::execute;
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use std::io::{self, BufRead, Stdout};
use std::sync::mpsc::{channel, Sender};
use std::time::Duration;

type Term = Terminal<CrosstermBackend<Stdout>>;

fn setup() -> io::Result<Term> {
    enable_raw_mode()?;
    let mut out = io::stdout();
    execute!(out, EnterAlternateScreen, EnableBracketedPaste)?;
    Terminal::new(CrosstermBackend::new(out))
}

fn restore(term: &mut Term) {
    let _ = disable_raw_mode();
    let _ = execute!(term.backend_mut(), DisableBracketedPaste, LeaveAlternateScreen);
    let _ = term.show_cursor();
}

fn install_panic_hook() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), DisableBracketedPaste, LeaveAlternateScreen);
        prev(info);
    }));
}

/// Does the installed fim offer `--choose-dir`?
fn fim_can_pick() -> bool {
    let Some(fim) = crate::meta::find_tool("fim") else { return false };
    std::process::Command::new(fim)
        .arg("--help")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).contains("--choose-dir"))
        .unwrap_or(false)
}

fn spawn_subscriber(tx: Sender<Msg>) {
    std::thread::spawn(move || loop {
        if let Ok(mut r) = crate::client::subscribe() {
            let mut line = String::new();
            loop {
                line.clear();
                match r.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => match serde_json::from_str::<crate::proto::Response>(line.trim()) {
                        Ok(crate::proto::Response::Jobs { jobs }) => {
                            let _ = tx.send(Msg::Jobs(jobs));
                        }
                        Ok(crate::proto::Response::Event { event }) => {
                            let _ = tx.send(Msg::Event(event));
                        }
                        _ => {}
                    },
                }
            }
            let _ = tx.send(Msg::Disconnected);
        }
        std::thread::sleep(Duration::from_secs(1));
        let _ = crate::client::ensure_daemon();
    });
}

fn pick_dir(term: &mut Term, start: &std::path::Path) -> Option<std::path::PathBuf> {
    let fim = crate::meta::find_tool("fim")?;
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| std::path::PathBuf::from("/tmp"));
    let out = dir.join(format!("tubedrop-pick-{}", std::process::id()));
    let _ = std::fs::remove_file(&out);
    restore(term);
    let status = std::process::Command::new(fim).arg("--choose-dir").arg(&out).arg("--").arg(start).status();
    let _ = enable_raw_mode();
    let _ = execute!(term.backend_mut(), EnterAlternateScreen, EnableBracketedPaste);
    let _ = term.clear();
    let picked = match status {
        Ok(s) if s.success() => crate::paths::read_bounded(&out, 8192).ok().map(|s| std::path::PathBuf::from(s.trim())).filter(|p| p.is_absolute() && p.is_dir()),
        _ => None,
    };
    let _ = std::fs::remove_file(&out);
    picked
}

/// Run a clipboard tool and keep at most 8 KiB of its output, however much it prints.
fn read_clipboard_tool(bin: &std::path::Path, args: &[&str]) -> Option<String> {
    use std::io::Read;
    let mut child = std::process::Command::new(bin).args(args).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().ok()?;
    let mut buf = Vec::new();
    child.stdout.take()?.take(8192).read_to_end(&mut buf).ok()?;
    // Closing our end of the pipe (above) lets a chatty tool stop; make sure it is gone.
    let _ = child.kill();
    let ok = child.wait().map(|s| s.success() || !buf.is_empty()).unwrap_or(false);
    let text: String = String::from_utf8_lossy(&buf).chars().take(4096).collect();
    (ok && !text.trim().is_empty()).then_some(text)
}

fn exec(cmds: Vec<Cmd>, rt: &tokio::runtime::Runtime, tx: &Sender<Msg>, term: &mut Term, app: &mut App) {
    for cmd in cmds {
        match cmd {
            Cmd::Fetch { seq, target } => {
                let tx = tx.clone();
                rt.spawn(async move {
                    let result = crate::meta::fetch(&target).await.map_err(|e| e.to_string());
                    let _ = tx.send(Msg::Meta { seq, result });
                });
            }
            Cmd::Thumb { seq, url } => {
                let tx = tx.clone();
                std::thread::spawn(move || {
                    let _ = tx.send(Msg::Thumb { seq, thumb: thumb::fetch(&url) });
                });
            }
            Cmd::Queue(reqs) => {
                let tx = tx.clone();
                std::thread::spawn(move || {
                    let (mut ok, mut bad) = (0, 0);
                    let mut why = String::new();
                    for r in reqs {
                        match crate::client::call(&crate::proto::Request::Enqueue { title: r.title, url: r.url, dest: r.dest, format: r.format }) {
                            Ok(crate::proto::Response::Ok { .. }) => ok += 1,
                            Ok(crate::proto::Response::Err { msg }) => {
                                bad += 1;
                                why = msg;
                            }
                            _ => {
                                bad += 1;
                                why = "the daemon did not answer".into();
                            }
                        }
                    }
                    if bad > 0 {
                        let _ = tx.send(Msg::Notice(format!("{bad} not queued: {why}"), true));
                    } else {
                        let _ = tx.send(Msg::Notice(format!("queued {ok}"), false));
                    }
                });
            }
            Cmd::HandOff(reqs) => {
                let Some(mgr) = app.manager.clone() else { continue };
                let tx = tx.clone();
                std::thread::spawn(move || {
                    let bad = reqs.iter().filter(|r| crate::detect::hand_off(&mgr, &r.url).is_err()).count();
                    let msg = if bad == 0 { format!("sent {} to the download manager", reqs.len()) } else { format!("{bad} could not be sent to the download manager") };
                    let _ = tx.send(Msg::Notice(msg, bad > 0));
                });
            }
            Cmd::Daemon(req) => {
                let tx = tx.clone();
                std::thread::spawn(move || {
                    if let Ok(crate::proto::Response::Err { msg }) = crate::client::call(&req) {
                        let _ = tx.send(Msg::Notice(msg, true));
                    }
                });
            }
            Cmd::OpenFolder(dir) => {
                let tx = tx.clone();
                std::thread::spawn(move || {
                    let Some(opener) = crate::meta::find_tool("xdg-open") else {
                        let _ = tx.send(Msg::Notice("xdg-open is not installed".into(), true));
                        return;
                    };
                    let _ = std::process::Command::new(opener).arg(dir).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
                });
            }
            Cmd::PickDir(start) => {
                if let Some(p) = pick_dir(term, &start) {
                    let _ = tx.send(Msg::Picked(p));
                }
            }
            Cmd::SaveConfig(cfg) => {
                let _ = cfg.save();
            }
            Cmd::ReadClipboard => {
                let tx = tx.clone();
                std::thread::spawn(move || {
                    // Wayland first, then the two common X11 tools.
                    let candidates: [(&str, &[&str]); 3] =
                        [("wl-paste", &["--no-newline", "--type", "text/plain"]), ("xclip", &["-selection", "clipboard", "-o"]), ("xsel", &["--clipboard", "--output"])];
                    let mut found_tool = false;
                    for (name, args) in candidates {
                        let Some(bin) = crate::meta::find_tool(name) else { continue };
                        found_tool = true;
                        if let Some(text) = read_clipboard_tool(&bin, args) {
                            let _ = tx.send(Msg::Clipboard(text));
                            return;
                        }
                    }
                    let msg = if found_tool { "the clipboard has no text" } else { "install wl-clipboard, xclip or xsel, or paste into the window" };
                    let _ = tx.send(Msg::Notice(msg.into(), true));
                });
            }
            Cmd::Suggestions => {
                let tx = tx.clone();
                std::thread::spawn(move || {
                    let _ = tx.send(Msg::Suggestions(clip::suggestions()));
                });
            }
        }
    }
}

pub fn run() -> io::Result<()> {
    crate::client::ensure_daemon()?;
    let theme = theme::load();
    let mut app = App::new(crate::config::Config::load(), fim_can_pick(), crate::detect::detect().path().map(|p| p.to_path_buf()));
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    let (tx, rx) = channel::<Msg>();
    spawn_subscriber(tx.clone());

    install_panic_hook();
    let mut term = setup()?;
    let mut dirty = true;
    let result = (|| -> io::Result<()> {
        loop {
            if dirty || matches!(app.mode, app::Mode::Fetching { .. }) {
                app.tick = app.tick.wrapping_add(1);
                term.draw(|f| ui::draw(f, &app, &theme))?;
                dirty = false;
            }
            if event::poll(Duration::from_millis(100))? {
                dirty = true;
                let cmds = match event::read()? {
                    CEvent::Key(k) if k.kind == KeyEventKind::Press => app.on_key(k),
                    CEvent::Paste(s) => app.on_paste(&s.chars().take(4096).collect::<String>()),
                    _ => vec![],
                };
                exec(cmds, &rt, &tx, &mut term, &mut app);
            }
            while let Ok(m) = rx.try_recv() {
                dirty = true;
                let cmds = app.update(m);
                exec(cmds, &rt, &tx, &mut term, &mut app);
            }
            dirty |= app.expire_notice();
            if app.quit {
                return Ok(());
            }
        }
    })();
    restore(&mut term);
    result
}

#[cfg(test)]
mod tests;
