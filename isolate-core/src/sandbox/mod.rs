//! Sandbox orchestration — pluggable backend architecture.
//!
//! Provides a `Sandbox` trait with platform-specific implementations:
//! - `BwrapSandbox` for Linux (bubblewrap)
//! - `MacOsSandbox` for macOS (sandbox-exec) — future implementation

pub mod bwrap;
#[cfg(target_os = "macos")]
pub mod macos;

use anyhow::Result;
use std::path::Path;
use std::process::Child;

/// Configuration for spawning a sandboxed process.
#[derive(Debug, Clone)]
pub struct SandboxConfig {
    /// Path to the file to make available (read-only) inside the sandbox.
    pub file_path: std::path::PathBuf,
    /// Command to execute inside the sandbox.
    pub command: Vec<String>,
    /// Whether to allow GUI (X11/Wayland) access.
    pub allow_gui: bool,
    /// Additional read-only bind mounts (source, dest).
    pub extra_ro_binds: Vec<(String, String)>,
    /// Additional writable bind mounts (source, dest) — use sparingly.
    pub extra_rw_binds: Vec<(String, String)>,
    /// Environment variables to set inside the sandbox (key, value).
    pub env_vars: Vec<(String, String)>,
    /// Whether the sandbox should die when the launching process exits.
    /// Set to `false` for detached viewers that must persist after the CLI returns.
    pub die_with_parent: bool,
}

impl SandboxConfig {
    /// Create a basic config to view a file with a given command.
    pub fn new(file_path: impl AsRef<Path>, command: Vec<String>) -> Self {
        Self {
            file_path: file_path.as_ref().to_path_buf(),
            command,
            allow_gui: true,
            extra_ro_binds: Vec::new(),
            extra_rw_binds: Vec::new(),
            env_vars: Vec::new(),
            die_with_parent: true,
        }
    }
}

/// Trait for sandbox backends.
pub trait Sandbox: Send + Sync {
    /// Spawn a process inside the sandbox. Returns the child process handle.
    fn spawn(&self, config: &SandboxConfig) -> Result<Child>;

    /// Check if this sandbox backend is available on the current system.
    fn is_available(&self) -> bool;

    /// Human-readable name of this sandbox backend.
    fn name(&self) -> &'static str;
}

/// Auto-detect and return the appropriate sandbox backend for the current platform.
pub fn detect_sandbox() -> Box<dyn Sandbox> {
    #[cfg(target_os = "linux")]
    {
        let bwrap = bwrap::BwrapSandbox::new();
        if bwrap.is_available() {
            return Box::new(bwrap);
        }
    }

    #[cfg(target_os = "macos")]
    {
        let macos = macos::MacOsSandbox::new();
        if macos.is_available() {
            return Box::new(macos);
        }
    }

    // Fallback: no sandbox available
    Box::new(NoopSandbox)
}

/// A no-op sandbox that runs commands directly (fallback, NOT secure).
struct NoopSandbox;

impl Sandbox for NoopSandbox {
    fn spawn(&self, config: &SandboxConfig) -> Result<Child> {
        eprintln!("[WARNING] No sandbox backend available! Running without isolation.");
        let mut cmd = std::process::Command::new(&config.command[0]);
        if config.command.len() > 1 {
            cmd.args(&config.command[1..]);
        }
        for (key, val) in &config.env_vars {
            cmd.env(key, val);
        }
        let child = cmd.spawn()?;
        Ok(child)
    }

    fn is_available(&self) -> bool {
        true // Always "available" as fallback
    }

    fn name(&self) -> &'static str {
        "none (UNSECURED)"
    }
}
