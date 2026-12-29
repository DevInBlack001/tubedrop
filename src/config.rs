use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    /// Most downloads that run at once.
    pub concurrency: usize,
    /// Folder used when none is chosen. Empty means the XDG download folder.
    pub default_dest: Option<PathBuf>,
    /// Folder of the last job, offered next time.
    pub last_dest: Option<PathBuf>,
    /// Hand downloads to Free Download Manager when it is installed.
    pub use_download_manager: bool,
    /// Quality and file type chosen last time.
    pub format: crate::engine::format::Format,
}

impl Default for Config {
    fn default() -> Self {
        Config { concurrency: 4, default_dest: None, last_dest: None, use_download_manager: false, format: Default::default() }
    }
}

impl Config {
    pub fn path() -> Option<PathBuf> {
        crate::paths::config_dir().map(|d| d.join("config.json"))
    }

    pub fn load() -> Config {
        let Some(p) = Self::path() else { return Config::default() };
        let mut c: Config = crate::paths::read_bounded(&p, 64 * 1024).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        c.concurrency = c.concurrency.clamp(1, 32);
        c
    }

    pub fn save(&self) -> std::io::Result<()> {
        let p = Self::path().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no config dir"))?;
        crate::paths::write_private(&p, serde_json::to_string_pretty(self)?.as_bytes())
    }

    /// Where a new download goes unless the user picks another folder.
    pub fn dest(&self) -> PathBuf {
        self.last_dest.clone().or_else(|| self.default_dest.clone()).unwrap_or_else(crate::paths::default_download_dir)
    }
}
