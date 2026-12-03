//! Sandbox orchestration — pluggable backend architecture.
//!
//! Provides a `Sandbox` trait with platform-specific implementations:
//! - `BwrapSandbox` for Linux (bubblewrap)
//! - `SandboxExecBackend` for macOS (sandbox-exec / SBPL)
//!
//! There is deliberately no "run without isolation" backend: if no working
//! sandbox is found, `detect_sandbox` returns an error.

pub mod bwrap;
pub mod macos;
pub mod seccomp;

use anyhow::Result;
use std::path::Path;
use std::process::Child;

/// Resource limits applied to the sandboxed process tree (inherited by children).
///
/// `RLIMIT_AS` and `RLIMIT_NPROC` are intentionally not used: the former breaks
/// the WebKit JIT and the latter counts every process of the host user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceLimits {
    /// Max CPU seconds per process (`RLIMIT_CPU`). `None` = unlimited.
    pub cpu_secs: Option<u64>,
    /// Max size in bytes of any file a process may write (`RLIMIT_FSIZE`).
    pub fsize_bytes: Option<u64>,
    /// Max open file descriptors (`RLIMIT_NOFILE`).
    pub nofile: Option<u64>,
    /// Disable core dumps (`RLIMIT_CORE = 0`).
    pub no_core_dumps: bool,
}

impl Default for ResourceLimits {
    fn default() -> Self {
        Self {
            cpu_secs: Some(3600),
            fsize_bytes: Some(512 * 1024 * 1024),
            nofile: Some(4096),
            no_core_dumps: true,
        }
    }
}

/// Configuration for spawning a sandboxed process.
///
/// Everything beyond the read-only target file is opt-in: `SandboxConfig::new`
/// grants no GUI, no GPU and no extra mounts.
#[derive(Debug, Clone)]
pub struct SandboxConfig {
    /// Path to the file to make available (read-only) inside the sandbox.
    pub file_path: std::path::PathBuf,
    /// Command to execute inside the sandbox.
    pub command: Vec<String>,
    /// Whether to allow GUI (X11/Wayland) access. Default: false.
    pub allow_gui: bool,
    /// Whether to expose the GPU render nodes (`/dev/dri`). Default: false.
    pub allow_gpu: bool,
    /// Additional read-only bind mounts (source, dest).
    pub extra_ro_binds: Vec<(String, String)>,
    /// Additional writable bind mounts (source, dest) — use sparingly.
    pub extra_rw_binds: Vec<(String, String)>,
    /// Environment variables to set inside the sandbox (key, value).
    pub env_vars: Vec<(String, String)>,
    /// Whether the sandbox should die when the launching process exits.
    /// Set to `false` for detached viewers that must persist after the CLI returns.
    pub die_with_parent: bool,
    /// Apply the seccomp deny-list filter (Linux). Default: true.
    pub seccomp: bool,
    /// Resource limits for the sandboxed process tree.
    pub limits: ResourceLimits,
}

impl SandboxConfig {
    /// Create a basic config to view a file with a given command.
    pub fn new(file_path: impl AsRef<Path>, command: Vec<String>) -> Self {
        Self {
            file_path: file_path.as_ref().to_path_buf(),
            command,
            allow_gui: false,
            allow_gpu: false,
            extra_ro_binds: Vec::new(),
            extra_rw_binds: Vec::new(),
            env_vars: Vec::new(),
            die_with_parent: true,
            seccomp: true,
            limits: ResourceLimits::default(),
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

/// Auto-detect and return a working sandbox backend for the current platform.
///
/// Returns an error when no usable backend exists. There is no unsandboxed
/// fallback.
pub fn detect_sandbox() -> Result<Box<dyn Sandbox>> {
    #[cfg(target_os = "linux")]
    {
        let bwrap = bwrap::BwrapSandbox::new();
        if bwrap.is_available() {
            return Ok(Box::new(bwrap));
        }
        anyhow::bail!(
            "No working sandbox backend: bubblewrap (bwrap) is missing or cannot create \
             namespaces (are unprivileged user namespaces enabled?). \
             Install bubblewrap, or re-run with --insecure to view WITHOUT isolation."
        );
    }

    #[cfg(target_os = "macos")]
    {
        let macos = macos::SandboxExecBackend::new();
        if macos.is_available() {
            return Ok(Box::new(macos));
        }
        anyhow::bail!(
            "No working sandbox backend: sandbox-exec is not available. \
             Re-run with --insecure to view WITHOUT isolation."
        );
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        anyhow::bail!(
            "No sandbox backend exists for this platform. \
             Re-run with --insecure to view WITHOUT isolation."
        );
    }
}
