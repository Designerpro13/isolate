//! Configuration management for Isolate.
//!
//! Config is stored at `~/.config/isolate/config.toml`.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

/// Application configuration.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Config {
    /// Session auto-cleanup timeout in seconds (0 = disabled)
    #[serde(default = "default_timeout")]
    pub session_timeout_secs: u64,

    /// VirusTotal API key (optional, for v1.5 AV scanning)
    #[serde(default)]
    pub virustotal_api_key: Option<String>,

    /// Preferred AV scanner: "clamav", "virustotal", or "both"
    #[serde(default = "default_av_scanner")]
    pub av_scanner: String,

    /// Path to LibreOffice binary (auto-detected if not set)
    #[serde(default)]
    pub libreoffice_path: Option<String>,
}

fn default_timeout() -> u64 {
    0
}

fn default_av_scanner() -> String {
    "clamav".to_string()
}

impl Default for Config {
    fn default() -> Self {
        Self {
            session_timeout_secs: default_timeout(),
            virustotal_api_key: None,
            av_scanner: default_av_scanner(),
            libreoffice_path: None,
        }
    }
}

impl Config {
    /// Returns the path to the config file.
    pub fn config_path() -> Result<PathBuf> {
        let config_dir = dirs_path().context("Could not determine config directory")?;
        Ok(config_dir.join("config.toml"))
    }

    /// Load config from disk, or return defaults if file doesn't exist.
    pub fn load() -> Result<Self> {
        let path = Self::config_path()?;
        if path.exists() {
            let content = fs::read_to_string(&path)
                .with_context(|| format!("Failed to read config: {}", path.display()))?;
            let config: Config = toml::from_str(&content)
                .with_context(|| format!("Invalid config format: {}", path.display()))?;
            Ok(config)
        } else {
            Ok(Config::default())
        }
    }

    /// Save config to disk, creating directories if needed.
    pub fn save(&self) -> Result<()> {
        let path = Self::config_path()?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("Failed to create config dir: {}", parent.display()))?;
        }
        let content = toml::to_string_pretty(self).context("Failed to serialize config")?;
        fs::write(&path, content)
            .with_context(|| format!("Failed to write config: {}", path.display()))?;
        Ok(())
    }
}

/// Returns the config directory: `~/.config/isolate/`
fn dirs_path() -> Option<PathBuf> {
    dirs_config_dir().map(|d| d.join("isolate"))
}

/// Cross-platform config directory.
fn dirs_config_dir() -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        std::env::var("XDG_CONFIG_HOME")
            .ok()
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var("HOME")
                    .ok()
                    .map(|h| PathBuf::from(h).join(".config"))
            })
    }

    #[cfg(target_os = "macos")]
    {
        std::env::var("HOME")
            .ok()
            .map(|h| PathBuf::from(h).join(".config"))
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        std::env::var("HOME")
            .ok()
            .map(|h| PathBuf::from(h).join(".config"))
    }
}

/// Returns the data directory: `~/.local/share/isolate/`
pub fn data_dir() -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        std::env::var("XDG_DATA_HOME")
            .ok()
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var("HOME")
                    .ok()
                    .map(|h| PathBuf::from(h).join(".local/share"))
            })
            .map(|d| d.join("isolate"))
    }

    #[cfg(target_os = "macos")]
    {
        std::env::var("HOME")
            .ok()
            .map(|h| PathBuf::from(h).join(".local/share/isolate"))
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        std::env::var("HOME")
            .ok()
            .map(|h| PathBuf::from(h).join(".local/share/isolate"))
    }
}
