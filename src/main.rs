mod client;
mod config;
mod daemon;
mod detect;
mod doctor;
mod engine;
mod meta;
mod paths;
mod proto;
mod state;
mod tui;
mod url;

use proto::{Request, Response};

const HELP: &str = "tubedrop - TUI YouTube downloader

Usage:
  tubedrop                 Open the interface (starts the daemon if needed)
  tubedrop add URL [DIR] [--quality best|1080|720|480|audio] [--type mp4|mkv|webm|mp3|m4a|opus]
                           Queue one video without opening the interface
  tubedrop status [--json] Show the active downloads
  tubedrop daemon          Run the background daemon in the foreground
  tubedrop doctor          Check tools, the daemon and the bar widget
  tubedrop stop            Stop the daemon (the queue is saved and resumes later)
  tubedrop --version | --help
";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--version") | Some("-V") => println!("tubedrop {}", env!("CARGO_PKG_VERSION")),
        Some("--help") | Some("-h") => print!("{HELP}"),
        Some("daemon") => {
            let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("runtime");
            if let Err(e) = rt.block_on(daemon::run()) {
                eprintln!("[tubedrop] {e}");
                std::process::exit(1);
            }
        }
        Some("status") => {
            use std::io::Write;
            let s = client::status();
            let mut out = String::new();
            if args.iter().any(|a| a == "--json") {
                out = serde_json::to_string(&s).unwrap_or_else(|_| "{\"active\":0,\"jobs\":[]}".into());
                out.push('\n');
            } else if s.active == 0 {
                out.push_str("no active downloads\n");
            } else {
                out.push_str(&format!("{} active\n", s.active));
                for j in &s.jobs {
                    out.push_str(&format!("{:>5.1}%  {:<7} {}\n", j.percent, j.state, j.title));
                }
            }
            // A closed pipe (for example `| head`) is not an error worth a panic.
            let _ = std::io::stdout().write_all(out.as_bytes());
        }
        Some("doctor") => std::process::exit(doctor::run()),
        Some("stop") => match client::call(&Request::Shutdown) {
            Ok(_) => println!("daemon stopped"),
            Err(_) => println!("daemon is not running"),
        },
        Some("add") => {
            let mut pos: Vec<&String> = Vec::new();
            let mut format = config::Config::load().format;
            let mut it = args.iter().skip(1);
            while let Some(a) = it.next() {
                use engine::format::{Container as C, Quality as Q};
                match a.as_str() {
                    "--quality" | "--type" => {
                        let v = it.next().map(|v| v.as_str()).unwrap_or("");
                        let ok = if a == "--quality" {
                            let q = match v { "best" => Some(Q::Best), "1080" => Some(Q::P1080), "720" => Some(Q::P720), "480" => Some(Q::P480), "audio" => Some(Q::Audio), _ => None };
                            q.map(|q| format.quality = q).is_some()
                        } else {
                            let c = match v { "mp4" => Some(C::Mp4), "mkv" => Some(C::Mkv), "webm" => Some(C::Webm), "mp3" => Some(C::Mp3), "m4a" => Some(C::M4a), "opus" => Some(C::Opus), _ => None };
                            c.map(|c| format.container = c).is_some()
                        };
                        if !ok {
                            eprintln!("[tubedrop] unknown value for {a}; try --help");
                            std::process::exit(2);
                        }
                    }
                    _ => pos.push(a),
                }
            }
            let format = format.normalized();
            let Some(raw) = pos.first().copied() else {
                eprintln!("usage: tubedrop add URL [DIR] [--quality Q] [--type T]");
                std::process::exit(2);
            };
            let target = match url::parse_youtube(raw) {
                Ok(t @ url::YtTarget::Video { .. }) => t,
                Ok(_) => {
                    eprintln!("[tubedrop] playlists are chosen in the interface");
                    std::process::exit(2);
                }
                Err(e) => {
                    eprintln!("[tubedrop] {e}");
                    std::process::exit(2);
                }
            };
            let dest = pos.get(1).map(|p| std::path::PathBuf::from(p.as_str())).unwrap_or_else(|| config::Config::load().dest());
            if let Err(e) = client::ensure_daemon() {
                eprintln!("[tubedrop] {e}");
                std::process::exit(1);
            }
            // Look the name up so the list shows it; fall back to the link if that fails.
            let title = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .ok()
                .and_then(|rt| rt.block_on(meta::fetch(&target)).ok())
                .map(|m| m.title)
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| target.canonical());
            match client::call(&Request::Enqueue { title, url: target.canonical(), dest, format }) {
                Ok(Response::Ok { id: Some(id) }) => println!("queued job {}", id.0),
                Ok(Response::Err { msg }) => {
                    eprintln!("[tubedrop] {msg}");
                    std::process::exit(1);
                }
                other => {
                    eprintln!("[tubedrop] unexpected reply: {other:?}");
                    std::process::exit(1);
                }
            }
        }
        None => {
            if let Err(e) = tui::run() {
                eprintln!("[tubedrop] {e}");
                std::process::exit(1);
            }
        }
        Some(other) => {
            eprintln!("[tubedrop] unknown command '{}'; try --help", meta::clean_title(other));
            std::process::exit(2);
        }
    }
}
