//! Viewer launcher — locates the isolate-viewer binary and launches it
//! inside the sandbox with the target file mounted read-only.

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::sandbox::bwrap::BwrapSandbox;
use crate::sandbox::SandboxConfig;

/// `timeout` binary used to enforce the optional session lifetime inside the sandbox.
const TIMEOUT_BIN: &str = "/usr/bin/timeout";

/// The path inside the sandbox where the viewer binary is mounted.
const SANDBOX_VIEWER_BIN: &str = "/tmp/isolate-viewer-bin";

/// Locate the `isolate-viewer` binary on the system.
///
/// Search order:
/// 1. `ISOLATE_VIEWER_BIN` environment variable (explicit override)
/// 2. Same directory as the current executable
/// 3. Cargo target directories (for development)
/// 4. `isolate-viewer` on PATH
pub fn find_viewer_binary() -> Option<PathBuf> {
    // 1. Explicit override
    if let Ok(path) = std::env::var("ISOLATE_VIEWER_BIN") {
        let p = PathBuf::from(path);
        if p.exists() {
            return Some(p);
        }
    }

    // 2. Same directory as the current executable
    if let Ok(current_exe) = std::env::current_exe() {
        if let Some(dir) = current_exe.parent() {
            let candidate = dir.join("isolate-viewer");
            if candidate.exists() {
                return Some(candidate);
            }
        }
    }

    // 3. Development: look in target/debug and target/release
    for profile in &["debug", "release"] {
        // Relative to current working directory
        let candidate = PathBuf::from(format!("target/{}/isolate-viewer", profile));
        if candidate.exists() {
            return candidate.canonicalize().ok();
        }
    }

    // 4. PATH lookup
    if let Ok(output) = std::process::Command::new("which")
        .arg("isolate-viewer")
        .output()
    {
        if output.status.success() {
            if let Ok(s) = String::from_utf8(output.stdout) {
                let p = PathBuf::from(s.trim());
                if p.exists() {
                    return Some(p);
                }
            }
        }
    }

    None
}

/// Build a sandbox configuration to launch the viewer for the given file.
///
/// The viewer binary is mounted read-only inside the sandbox, and the target
/// file is mounted read-only at its sandbox path. The viewer is told which
/// file to load via the `ISOLATE_FILE` environment variable.
///
/// Limits and the optional lifetime cap (`session_timeout_secs`) come from `app_config`.
pub fn build_viewer_config(
    file: &Path,
    viewer_bin: &Path,
    app_config: &Config,
) -> Result<SandboxConfig> {
    let sandbox_file = BwrapSandbox::sandbox_file_path(file);

    let mut command = vec![SANDBOX_VIEWER_BIN.to_string()];
    if app_config.session_timeout_secs > 0 {
        // Enforce the lifetime cap from inside the sandbox; no host daemon needed.
        if !Path::new(TIMEOUT_BIN).exists() {
            anyhow::bail!(
                "session_timeout_secs is set but {} is not available to enforce it",
                TIMEOUT_BIN
            );
        }
        command = vec![
            TIMEOUT_BIN.to_string(),
            "-s".to_string(),
            "KILL".to_string(),
            app_config.session_timeout_secs.to_string(),
            SANDBOX_VIEWER_BIN.to_string(),
        ];
    }

    let mut config = SandboxConfig::new(file, command);
    config.limits = app_config.limits.to_resource_limits();
    // Archive-preview caps are enforced by the viewer, which cannot read the host config.
    config.env_vars.push((
        "ISOLATE_MAX_EXTRACT_BYTES".to_string(),
        (app_config.limits.max_extract_mb * 1024 * 1024).to_string(),
    ));
    config.env_vars.push((
        "ISOLATE_MAX_EXTRACT_RATIO".to_string(),
        app_config.limits.max_extract_ratio.to_string(),
    ));
    // The viewer window needs the display socket. GPU stays off: WebKit is
    // told below to use software rendering.
    config.allow_gui = true;
    // The viewer must persist after `isolate -view` returns to the prompt.
    // Cleanup is handled by the session manager + `isolate -crash`.
    config.die_with_parent = false;

    // Mount the viewer binary read-only inside the sandbox
    config.extra_ro_binds.push((
        viewer_bin.to_string_lossy().to_string(),
        SANDBOX_VIEWER_BIN.to_string(),
    ));

    // Tell the viewer which file to load
    config.env_vars.push((
        "ISOLATE_FILE".to_string(),
        sandbox_file.to_string_lossy().to_string(),
    ));

    // Ensure WebKit can run inside the sandbox without GPU issues
    config.env_vars.push((
        "WEBKIT_DISABLE_COMPOSITING_MODE".to_string(),
        "1".to_string(),
    ));
    config.env_vars.push((
        "WEBKIT_DISABLE_DMABUF_RENDERER".to_string(),
        "1".to_string(),
    ));

    // Propagate debug flag into the sandbox if set on the host
    if std::env::var("ISOLATE_DEBUG").map(|v| v == "1").unwrap_or(false) {
        config
            .env_vars
            .push(("ISOLATE_DEBUG".to_string(), "1".to_string()));
    }

    Ok(config)
}

/// Get the WebKit data directory binds needed for the viewer to run.
/// Returns extra read-only binds for WebKit's shared resources.
pub fn webkit_support_binds() -> Vec<(String, String)> {
    let mut binds = Vec::new();
    // WebKitGTK network process and web process binaries
    for path in &[
        "/usr/libexec/webkit2gtk-4.1",
        "/usr/lib/x86_64-linux-gnu/webkit2gtk-4.1",
        "/usr/lib/webkit2gtk-4.1",
    ] {
        if Path::new(path).exists() {
            binds.push((path.to_string(), path.to_string()));
        }
    }
    binds
}

/// Locate the viewer and produce the full launch configuration.
pub fn prepare_viewer_launch(file: &Path, app_config: &Config) -> Result<(SandboxConfig, PathBuf)> {
    let viewer_bin = find_viewer_binary()
        .context("Could not locate the isolate-viewer binary. Build it with 'cargo build' or set ISOLATE_VIEWER_BIN.")?;

    let config = build_viewer_config(file, &viewer_bin, app_config)?;
    Ok((config, viewer_bin))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_build_viewer_config() {
        let file = Path::new("/tmp/document.pdf");
        let viewer = Path::new("/usr/bin/isolate-viewer");
        let config = build_viewer_config(file, viewer, &Config::default()).unwrap();

        // Command should invoke the sandboxed viewer binary
        assert_eq!(config.command, vec![SANDBOX_VIEWER_BIN.to_string()]);
        assert!(config.allow_gui);
        assert!(!config.allow_gpu);
        assert!(config.seccomp);

        // Viewer binary should be bind-mounted
        assert!(config
            .extra_ro_binds
            .iter()
            .any(|(src, dest)| src == "/usr/bin/isolate-viewer" && dest == SANDBOX_VIEWER_BIN));

        // ISOLATE_FILE env var should point to the sandbox file path
        let isolate_file = config
            .env_vars
            .iter()
            .find(|(k, _)| k == "ISOLATE_FILE")
            .map(|(_, v)| v.clone());
        assert_eq!(
            isolate_file,
            Some("/tmp/isolate-file/document.pdf".to_string())
        );
    }

    #[test]
    fn test_lifetime_cap_wraps_command_with_timeout() {
        if !Path::new(TIMEOUT_BIN).exists() {
            return;
        }
        let mut app = Config::default();
        app.session_timeout_secs = 30;
        let config =
            build_viewer_config(Path::new("/tmp/a.pdf"), Path::new("/usr/bin/v"), &app).unwrap();
        assert_eq!(
            config.command,
            vec![TIMEOUT_BIN, "-s", "KILL", "30", SANDBOX_VIEWER_BIN]
        );
    }

    #[test]
    fn test_limits_and_extract_caps_propagate() {
        let mut app = Config::default();
        app.limits.max_extract_mb = 3;
        app.limits.max_extract_ratio = 50;
        let config =
            build_viewer_config(Path::new("/tmp/a.pdf"), Path::new("/usr/bin/v"), &app).unwrap();
        assert_eq!(config.limits, app.limits.to_resource_limits());
        let env = |k: &str| config.env_vars.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
        assert_eq!(env("ISOLATE_MAX_EXTRACT_BYTES"), Some((3u64 * 1024 * 1024).to_string()));
        assert_eq!(env("ISOLATE_MAX_EXTRACT_RATIO"), Some("50".to_string()));
    }
}
