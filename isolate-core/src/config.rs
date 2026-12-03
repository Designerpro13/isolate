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

    /// Resource limits for the sandboxed viewer (`[limits]` table).
    #[serde(default)]
    pub limits: LimitsConfig,
}

/// Resource limits for the sandboxed viewer. A value of 0 means "no limit"
/// for the CPU, file-size and open-file settings.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct LimitsConfig {
    /// Max CPU seconds per sandboxed process.
    #[serde(default = "default_cpu_secs")]
    pub cpu_secs: u64,
    /// Max size (MiB) of any single file the sandbox may write.
    #[serde(default = "default_max_file_mb")]
    pub max_file_mb: u64,
    /// Max open file descriptors.
    #[serde(default = "default_max_open_files")]
    pub max_open_files: u64,
    /// Max decompressed size (MiB) of one archive entry that may be previewed.
    #[serde(default = "default_max_extract_mb")]
    pub max_extract_mb: u64,
    /// Max compression ratio of one archive entry that may be previewed.
    #[serde(default = "default_max_extract_ratio")]
    pub max_extract_ratio: u64,
}

fn default_cpu_secs() -> u64 {
    3600
}
fn default_max_file_mb() -> u64 {
    512
}
fn default_max_open_files() -> u64 {
    4096
}
fn default_max_extract_mb() -> u64 {
    256
}
fn default_max_extract_ratio() -> u64 {
    200
}

impl Default for LimitsConfig {
    fn default() -> Self {
        Self {
            cpu_secs: default_cpu_secs(),
            max_file_mb: default_max_file_mb(),
            max_open_files: default_max_open_files(),
            max_extract_mb: default_max_extract_mb(),
            max_extract_ratio: default_max_extract_ratio(),
        }
    }
}

impl LimitsConfig {
    /// Convert to the sandbox's rlimit settings (0 = unlimited).
    pub fn to_resource_limits(&self) -> crate::sandbox::ResourceLimits {
        let opt = |v: u64| if v == 0 { None } else { Some(v) };
        crate::sandbox::ResourceLimits {
            cpu_secs: opt(self.cpu_secs),
            fsize_bytes: opt(self.max_file_mb).map(|m| m * 1024 * 1024),
            nofile: opt(self.max_open_files),
            no_core_dumps: true,
        }
    }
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
            limits: LimitsConfig::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_default_when_missing_from_toml() {
        let cfg: Config = toml::from_str("session_timeout_secs = 5").unwrap();
        assert_eq!(cfg.limits, LimitsConfig::default());
        assert_eq!(cfg.session_timeout_secs, 5);
    }

    #[test]
    fn limits_round_trip() {
        let mut cfg = Config::default();
        cfg.limits.cpu_secs = 10;
        cfg.limits.max_extract_mb = 7;
        let s = toml::to_string_pretty(&cfg).unwrap();
        let back: Config = toml::from_str(&s).unwrap();
        assert_eq!(back.limits, cfg.limits);
    }

    #[test]
    fn partial_limits_table_fills_defaults() {
        let cfg: Config = toml::from_str("[limits]\ncpu_secs = 9").unwrap();
        assert_eq!(cfg.limits.cpu_secs, 9);
        assert_eq!(cfg.limits.max_open_files, 4096);
    }

    #[test]
    fn zero_means_unlimited() {
        let l = LimitsConfig { cpu_secs: 0, max_file_mb: 0, max_open_files: 0, ..Default::default() };
        let r = l.to_resource_limits();
        assert_eq!((r.cpu_secs, r.fsize_bytes, r.nofile), (None, None, None));
    }

    #[test]
    fn mb_converted_to_bytes() {
        let l = LimitsConfig { max_file_mb: 2, ..Default::default() };
        assert_eq!(l.to_resource_limits().fsize_bytes, Some(2 * 1024 * 1024));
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
