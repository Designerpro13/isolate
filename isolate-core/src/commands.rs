//! High-level command implementations for the Isolate CLI.

use anyhow::{Context, Result};
use std::path::Path;

use crate::filetype::FileCategory;
use crate::sandbox::detect_sandbox;
use crate::session::{generate_session_id, SessionManager};

/// Handle `isolate -view <file>` command.
///
/// Without a working sandbox this fails, unless `insecure` is set, in which case
/// the viewer runs WITHOUT isolation after a loud warning.
pub fn view(file: &Path, verbose: bool, insecure: bool) -> Result<()> {
    // Validate file exists
    if !file.exists() {
        anyhow::bail!("File not found: {}", file.display());
    }

    // Detect file type
    let category = FileCategory::from_path(file);
    if verbose {
        eprintln!("[isolate] File: {}", file.display());
        eprintln!("[isolate] Category: {}", category.label());
    }

    // Detect sandbox backend
    // Fail closed: no working sandbox means no viewing, unless --insecure.
    let sandbox = match detect_sandbox() {
        Ok(s) => Some(s),
        Err(e) if insecure => {
            eprintln!("[WARNING] {}", e);
            eprintln!("[WARNING] --insecure given: continuing WITHOUT sandbox isolation!");
            None
        }
        Err(e) => return Err(e.context("Refusing to open the file without isolation")),
    };
    let sandbox_name = sandbox.as_ref().map(|s| s.name()).unwrap_or("none (UNSECURED)");
    if verbose {
        eprintln!("[isolate] Sandbox backend: {}", sandbox_name);
    }

    // For now, we'll launch the viewer directly.
    // In future tasks, this will:
    // 1. Convert Office docs via LibreOffice (Task 6)
    // 2. Launch the Tauri viewer inside the sandbox (Task 4)
    //
    // Current stub: print session info
    println!("╭──────────────────────────────────────────────╮");
    println!("│  Isolate — Secure File Viewer                │");
    println!("╰──────────────────────────────────────────────╯");
    println!();
    println!("  File:     {}", file.display());
    println!("  Type:     {}", category.label());
    println!("  Sandbox:  {}", sandbox_name);
    println!();

    // Create a session
    let mut session_mgr =
        SessionManager::load().context("Failed to load session manager")?;

    // Clean up stale sessions
    let stale = session_mgr.cleanup_stale()?;
    if verbose && !stale.is_empty() {
        eprintln!("[isolate] Cleaned up {} stale session(s)", stale.len());
    }

    // Locate the viewer binary
    let viewer_bin = crate::viewer::find_viewer_binary();
    if verbose {
        match &viewer_bin {
            Some(p) => eprintln!("[isolate] Viewer binary: {}", p.display()),
            None => eprintln!("[isolate] Viewer binary not found"),
        }
    }

    // Check if LibreOffice is needed (conversion implemented in Task 6)
    if category.needs_libreoffice() {
        println!("  [INFO] This file type requires LibreOffice for full rendering (Task 6).");
    }

    if let Some(viewer_bin) = viewer_bin {
        // Build the viewer launch config
        let app_config = crate::config::Config::load().unwrap_or_else(|e| {
            eprintln!("[WARNING] Could not load config ({}); using defaults", e);
            crate::config::Config::default()
        });
        let mut config = crate::viewer::build_viewer_config(file, &viewer_bin, &app_config)
            .context("Failed to build viewer config")?;

        // Add WebKit support binds
        config
            .extra_ro_binds
            .extend(crate::viewer::webkit_support_binds());

        if let Some(sandbox) = &sandbox {
            if verbose {
                eprintln!("[isolate] Launching viewer in sandbox...");
                print_protections(&config);
            }

            // Generate the session ID before spawning so it can be passed into the sandbox
            let session_id = generate_session_id();
            config.env_vars.push((
                "ISOLATE_SESSION_ID".to_string(),
                session_id.clone(),
            ));

            // Req 1.7: If the sandbox cannot spawn or isolate required namespaces,
            // abort the viewing session with an isolation error. There is no
            // unsandboxed fallback when the sandbox is available but fails to isolate.
            let child = sandbox.spawn(&config).map_err(|e| {
                anyhow::anyhow!(
                    "Isolation error: failed to isolate the viewing session \
                     (sandbox backend '{}' could not spawn the process). \
                     Aborting — no unsandboxed fallback is permitted. \
                     Cause: {}",
                    sandbox.name(),
                    e
                )
            })?;
            let pid = child.id();

            let session = session_mgr
                .create_session_with_id(session_id, file.to_path_buf(), pid, sandbox.name())
                .context("Failed to create session")?;

            println!(
                "  Session:  {} (use 'isolate -crash {}' to destroy)",
                session.id, session.id
            );
            println!();
            println!("  ✓ Secure viewer launched. The window is sandboxed:");
            println!("    • Read-only file access");
            println!("    • No network");
            println!("    • Isolated process namespace");
            if config.seccomp {
                println!("    • Seccomp syscall filter");
            }
            println!("    • Resource limits (CPU, file size, open files)");

            // Detach: don't wait. The viewer runs independently.
            // The session persists until the window closes or `isolate -crash`.
            std::mem::forget(child);
        } else {
            launch_unsandboxed(file, &viewer_bin, &mut session_mgr)?;
        }
    } else {
        eprintln!();
        eprintln!("  [ERROR] Viewer binary 'isolate-viewer' not found.");
        eprintln!("          Build it with: cargo build");
        eprintln!("          Or set ISOLATE_VIEWER_BIN to its path.");
        anyhow::bail!("Viewer binary not found");
    }

    Ok(())
}

/// Print the isolation layers that are active for this launch (verbose mode).
fn print_protections(config: &crate::sandbox::SandboxConfig) {
    let onoff = |b: bool| if b { "on" } else { "off" };
    eprintln!("[isolate] Protections:");
    eprintln!("[isolate]   seccomp filter: {}", onoff(config.seccomp));
    eprintln!("[isolate]   GUI sockets:    {}", onoff(config.allow_gui));
    eprintln!("[isolate]   GPU devices:    {}", onoff(config.allow_gpu));
    eprintln!("[isolate]   limits:         {:?}", config.limits);
}

/// Launch the viewer WITHOUT a sandbox. Only reachable with `--insecure`.
/// Passes the file path directly via ISOLATE_FILE.
fn launch_unsandboxed(
    file: &Path,
    viewer_bin: &Path,
    session_mgr: &mut SessionManager,
) -> Result<()> {
    eprintln!();
    eprintln!("  [WARNING] No sandbox available — launching viewer WITHOUT isolation!");

    // Generate the session ID before spawning so it can be passed into the viewer
    let session_id = generate_session_id();

    let child = std::process::Command::new(viewer_bin)
        .env("ISOLATE_FILE", file)
        .env("ISOLATE_SESSION_ID", &session_id)
        .spawn()
        .context("Failed to launch viewer")?;
    let pid = child.id();

    let session = session_mgr
        .create_session_with_id(session_id, file.to_path_buf(), pid, "none (UNSECURED)")
        .context("Failed to create session")?;

    println!(
        "  Session:  {} (use 'isolate -crash {}' to destroy)",
        session.id, session.id
    );

    std::mem::forget(child);
    Ok(())
}

/// Handle `isolate -crash <target>` command.
pub fn crash(target: &str, verbose: bool) -> Result<()> {
    if verbose {
        eprintln!("[isolate] Destroying session: {}", target);
    }

    let mut session_mgr =
        SessionManager::load().context("Failed to load session manager")?;

    match session_mgr.destroy_session(target) {
        Ok(session) => {
            println!(
                "✓ Destroyed session '{}' (file: {}, PID: {})",
                session.id, session.file_name, session.pid
            );
            Ok(())
        }
        Err(e) => {
            eprintln!("✗ Failed to destroy session '{}': {}", target, e);
            Err(e)
        }
    }
}

/// Handle `isolate -new` command (GUI launcher).
///
/// Launches `isolate-viewer` in an unsandboxed launcher mode. The launcher
/// window shows only Isolate's own UI (drag-and-drop, file picker, session list)
/// and does NOT display any untrusted content — therefore no sandbox is needed.
/// The mode is signalled to the viewer via the `ISOLATE_LAUNCHER=1` env var.
pub fn new_gui(verbose: bool) -> Result<()> {
    if verbose {
        eprintln!("[isolate] Launching GUI launcher...");
    }

    let viewer_bin = crate::viewer::find_viewer_binary()
        .context("Could not locate the isolate-viewer binary. Build it with 'cargo build' or set ISOLATE_VIEWER_BIN.")?;

    if verbose {
        eprintln!("[isolate] Viewer binary: {}", viewer_bin.display());
    }

    println!("╭──────────────────────────────────────────────╮");
    println!("│  Isolate — GUI Launcher                      │");
    println!("╰──────────────────────────────────────────────╯");
    println!();

    let mut child = std::process::Command::new(&viewer_bin)
        .env("ISOLATE_LAUNCHER", "1")
        .spawn()
        .context("Failed to launch GUI launcher")?;

    let pid = child.id();
    println!("  Launcher PID: {}", pid);
    println!("  Close the launcher window to return to the terminal.");
    println!();

    // Wait for the launcher to exit (blocks until the window is closed).
    let status = child.wait().context("Failed to wait for launcher process")?;

    if verbose {
        eprintln!("[isolate] Launcher exited with status: {}", status);
    }

    Ok(())
}

/// Handle `isolate -list` command.
pub fn list(verbose: bool) -> Result<()> {
    let mut session_mgr =
        SessionManager::load().context("Failed to load session manager")?;

    // Clean up stale sessions first
    let stale = session_mgr.cleanup_stale()?;
    if verbose && !stale.is_empty() {
        eprintln!("[isolate] Cleaned up {} stale session(s)", stale.len());
    }

    // Refresh statuses of remaining sessions
    session_mgr.refresh_statuses()?;

    let sessions = session_mgr.list_sessions();

    if sessions.is_empty() {
        println!("No active sessions.");
        return Ok(());
    }

    println!(
        "╭────────────────────────────────────────────────────────────────────────────╮"
    );
    println!(
        "│  Active Isolate Sessions ({} total)                                        │",
        sessions.len()
    );
    println!(
        "├──────────┬──────────────────────┬────────┬──────────┬─────────┬───────────┤"
    );
    println!(
        "│  ID      │  File                │  PID   │  Status  │  Uptime │  Sandbox  │"
    );
    println!(
        "├──────────┼──────────────────────┼────────┼──────────┼─────────┼───────────┤"
    );

    for session in sessions {
        let status_icon = match session.status {
            crate::session::SessionStatus::Running => "●",
            crate::session::SessionStatus::Stopped => "○",
        };
        println!(
            "│  {:<6}  │  {:<18}  │  {:<4}  │  {} {:<5}  │  {:<5}  │  {:<7}  │",
            session.id,
            truncate_str(&session.file_name, 18),
            session.pid,
            status_icon,
            session.status,
            session.uptime_display(),
            truncate_str(&session.sandbox_backend, 7),
        );
    }

    println!(
        "╰──────────┴──────────────────────┴────────┴──────────┴─────────┴───────────╯"
    );
    println!();
    println!("  Use 'isolate -crash <ID>' to destroy a session.");

    Ok(())
}

/// Truncate a string to a maximum length, adding "…" if truncated.
fn truncate_str(s: &str, max_len: usize) -> String {
    if s.len() <= max_len {
        s.to_string()
    } else {
        format!("{}…", &s[..max_len - 1])
    }
}

/// Handle `isolate -scan <file>` command.
pub fn scan_file(file: &Path, verbose: bool) -> Result<()> {
    if verbose {
        eprintln!("[isolate] Scanning file: {}", file.display());
    }

    // Validate file exists
    if !file.exists() {
        anyhow::bail!("File not found: {}", file.display());
    }

    // Load config to get scanner settings
    let config = crate::config::Config::load()
        .context("Failed to load configuration")?;

    if verbose {
        eprintln!("[isolate] AV engine: {}", config.av_scanner);
    }

    println!("╭──────────────────────────────────────────────╮");
    println!("│  Isolate — AV Scanner                        │");
    println!("╰──────────────────────────────────────────────╯");
    println!();
    println!("  File:    {}", file.display());
    println!("  Engine:  {}", config.av_scanner);
    println!("  Scanning...");
    println!();

    match crate::scan::scan(file, &config) {
        Ok(verdict) => {
            let icon = match verdict.status {
                crate::scan::ScanStatus::Clean => "✓",
                crate::scan::ScanStatus::Infected => "✗",
                crate::scan::ScanStatus::Error => "⚠",
            };
            let status_label = match verdict.status {
                crate::scan::ScanStatus::Clean => "CLEAN",
                crate::scan::ScanStatus::Infected => "INFECTED",
                crate::scan::ScanStatus::Error => "ERROR",
            };

            println!("  {} Verdict: {}", icon, status_label);
            println!("  Engine:  {}", verdict.engine);
            println!("  Detail:  {}", verdict.detail);
            Ok(())
        }
        Err(e) => {
            eprintln!("  ✗ Scan failed: {}", e);
            Err(e.into())
        }
    }
}
