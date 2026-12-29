//! `tubedrop doctor`: a plain report of what is installed and whether the bar
//! widget is enabled. Distinguishes "not installed" from "found but not usable".

use crate::detect::Detection;

pub const PLUGIN_ID: &str = "devinblack001.tubedrop";

#[derive(Debug, PartialEq, Eq)]
pub enum PluginState {
    /// Not found among the shell's plugins.
    NotInstalled,
    Installed { enabled: bool, on_bar: bool },
}

/// `list_json` is the output of `omarchy plugin list --json`; `shell_json` is
/// the shell's layout file, searched for the widget id.
pub fn plugin_state(list_json: &str, shell_json: &str) -> PluginState {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(list_json) else { return PluginState::NotInstalled };
    let items = v.as_array().cloned().or_else(|| v.get("plugins").and_then(|p| p.as_array()).cloned()).unwrap_or_default();
    match items.iter().find(|p| p.get("id").and_then(|i| i.as_str()) == Some(PLUGIN_ID)) {
        None => PluginState::NotInstalled,
        Some(p) => PluginState::Installed {
            enabled: p.get("enabled").and_then(|e| e.as_bool()).unwrap_or(false),
            on_bar: shell_json.contains(&format!("\"{PLUGIN_ID}\"")),
        },
    }
}

fn line(ok: Option<bool>, name: &str, detail: &str) {
    let mark = match ok {
        Some(true) => "ok     ",
        Some(false) => "MISSING",
        None => "note   ",
    };
    println!("  [{mark}] {name:<22} {detail}");
}

fn run_capture(bin: &std::path::Path, args: &[&str]) -> Option<String> {
    use std::io::Read;
    let mut child = std::process::Command::new(bin).args(args).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().ok()?;
    let mut buf = Vec::new();
    child.stdout.take()?.take(1024 * 1024).read_to_end(&mut buf).ok()?;
    let _ = child.wait();
    String::from_utf8(buf).ok()
}

/// Returns the process exit code: 1 when something required is missing.
pub fn run() -> i32 {
    let mut bad = false;
    println!("tubedrop {}", env!("CARGO_PKG_VERSION"));
    println!("\nTools");
    for (name, required, why) in [("yt-dlp", true, "downloads"), ("ffmpeg", true, "merges audio and video"), ("curl", false, "thumbnails")] {
        match crate::meta::find_tool(name) {
            Some(p) => line(Some(true), name, &p.display().to_string()),
            None if required => {
                bad = true;
                line(Some(false), name, &format!("needed for {why}"));
            }
            None => line(None, name, &format!("not installed; {why} are skipped")),
        }
    }
    let clip = ["wl-paste", "xclip", "xsel"].iter().find_map(|n| crate::meta::find_tool(n).map(|p| (*n, p)));
    match clip {
        Some((n, _)) => line(Some(true), "clipboard tool", n),
        None => line(None, "clipboard tool", "none; the v key needs wl-clipboard, xclip or xsel"),
    }
    match crate::meta::find_tool("fim") {
        Some(p) => {
            let can = run_capture(&p, &["--help"]).is_some_and(|t| t.contains("--choose-dir"));
            line(Some(can), "fim folder picker", if can { "available (ctrl+f in the folder prompt)" } else { "fim found, but older than 0.9.0" });
        }
        None => line(None, "fim folder picker", "fim not installed (optional)"),
    }
    match crate::detect::detect() {
        Detection::Found(p) => line(Some(true), "download manager", &p.display().to_string()),
        Detection::NotExecutable(p) => line(Some(false), "download manager", &format!("{} exists but is not executable", p.display())),
        Detection::NotInstalled => line(None, "download manager", "Free Download Manager not installed (optional)"),
    }

    println!("\nDaemon");
    match crate::client::call(&crate::proto::Request::Ping) {
        Ok(_) => line(Some(true), "daemon", "running"),
        Err(_) => line(None, "daemon", "not running (starts when you open tubedrop; exits when idle)"),
    }

    println!("\nOmarchy bar widget");
    match crate::meta::find_tool("omarchy") {
        None => line(None, "shell", "no Omarchy shell found; the widget does not apply"),
        Some(omarchy) => {
            let list = run_capture(&omarchy, &["plugin", "list", "--json"]).unwrap_or_default();
            let cfg = std::env::var_os("XDG_CONFIG_HOME").map(std::path::PathBuf::from).filter(|p| p.is_absolute()).or_else(|| crate::paths::home().map(|h| h.join(".config")));
            let shell = cfg.and_then(|c| crate::paths::read_bounded(&c.join("omarchy/shell.json"), 1024 * 1024).ok()).unwrap_or_default();
            match plugin_state(&list, &shell) {
                PluginState::NotInstalled => line(Some(false), "widget", "not installed (run install.sh)"),
                PluginState::Installed { enabled, on_bar } => {
                    line(Some(enabled), "widget enabled", if enabled { "yes" } else { "no; run: omarchy plugin enable devinblack001.tubedrop" });
                    line(Some(on_bar), "widget on the bar", if on_bar { "yes" } else { "no; run: omarchy bar put devinblack001.tubedrop --section right" });
                }
            }
        }
    }
    i32::from(bad)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = r#"[{"id":"other.one","enabled":true},{"id":"devinblack001.tubedrop","enabled":true,"active":false}]"#;

    #[test]
    fn reports_enabled_and_on_bar() {
        let shell = r#"{"bar":{"right":[{"id":"devinblack001.tubedrop"}]}}"#;
        assert_eq!(plugin_state(LIST, shell), PluginState::Installed { enabled: true, on_bar: true });
    }

    #[test]
    fn reports_installed_but_not_on_the_bar() {
        assert_eq!(plugin_state(LIST, "{}"), PluginState::Installed { enabled: true, on_bar: false });
    }

    #[test]
    fn reports_disabled_and_missing_and_garbage() {
        let off = r#"[{"id":"devinblack001.tubedrop","enabled":false}]"#;
        assert_eq!(plugin_state(off, "{}"), PluginState::Installed { enabled: false, on_bar: false });
        assert_eq!(plugin_state(r#"[{"id":"x"}]"#, "{}"), PluginState::NotInstalled);
        assert_eq!(plugin_state("not json", "{}"), PluginState::NotInstalled);
    }
}
