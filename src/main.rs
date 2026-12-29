mod client;
mod config;
mod daemon;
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
  tubedrop add URL [DIR]   Queue one video without opening the interface
  tubedrop status [--json] Show the active downloads
  tubedrop daemon          Run the background daemon in the foreground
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
            let s = client::status();
            if args.iter().any(|a| a == "--json") {
                println!("{}", serde_json::to_string(&s).unwrap_or_else(|_| "{\"active\":0,\"jobs\":[]}".into()));
            } else if s.active == 0 {
                println!("no active downloads");
            } else {
                println!("{} active", s.active);
                for j in &s.jobs {
                    println!("{:>5.1}%  {:<7} {}", j.percent, j.state, j.title);
                }
            }
        }
        Some("add") => {
            let Some(raw) = args.get(1) else {
                eprintln!("usage: tubedrop add URL [DIR]");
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
            let dest = args.get(2).map(std::path::PathBuf::from).unwrap_or_else(|| config::Config::load().dest());
            if let Err(e) = client::ensure_daemon() {
                eprintln!("[tubedrop] {e}");
                std::process::exit(1);
            }
            match client::call(&Request::Enqueue { title: target.canonical(), url: target.canonical(), dest }) {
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
