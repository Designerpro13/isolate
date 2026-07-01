//! High-level command implementations for the Isolate CLI.

use anyhow::{Context, Result};
use std::path::Path;

use crate::filetype::FileCategory;
use crate::sandbox::detect_sandbox;
use crate::session::{generate_session_id, SessionManager};

/// Handle `isolate -view <file>` command.
pub fn view(file: &Path, verbose: bool) -> Result<()> {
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
    let sandbox = detect_sandbox();
    if verbose {
        eprintln!("[isolate] Sandbox backend: {}", sandbox.name());
        eprintln!("[isolate] Sandbox available: {}", sandbox.is_available());
    }

    if !sandbox.is_available() {
        // On macOS, refuse to launch without sandbox isolation (Req 7.5).
        // There is no unsandboxed fallback on macOS.
        #[cfg(target_os = "macos")]
        {
            anyhow::bail!(
                "sandbox-exec is not available on this system. \
                 Cannot launch viewer without isolation on macOS."
            );
        }

        #[cfg(not(target_os = "macos"))]
        {
            eprintln!(
                "[WARNING] Sandbox backend '{}' is not available. Install it for secure viewing.",
                sandbox.name()
            );
            eprintln!("[WARNING] Continuing without sandbox isolation!");
        }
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
    println!("  Sandbox:  {}", sandbox.name());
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
        let mut config = crate::viewer::build_viewer_config(file, &viewer_bin)
            .context("Failed to build viewer config")?;

        // Add WebKit support binds
        config
            .extra_ro_binds
            .extend(crate::viewer::webkit_support_binds());

        if sandbox.is_available() {
            if verbose {
                eprintln!("[isolate] Launching viewer in sandbox...");
            }

            // Generate the session ID before spawning so it can be passed into the sandbox
            let session_id = generate_session_id();
            config.env_vars.push((
                "ISOLATE_SESSION_ID".to_string(),
                session_id.clone(),
            ));

            let child = sandbox
                .spawn(&config)
                .context("Failed to launch viewer in sandbox")?;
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

/// Launch the viewer without a sandbox (fallback when bwrap is unavailable).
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
pub fn new_gui(verbose: bool) -> Result<()> {
    if verbose {
        eprintln!("[isolate] Launching GUI launcher...");
    }

    println!("╭──────────────────────────────────────────────╮");
    println!("│  Isolate — GUI Launcher                      │");
    println!("╰──────────────────────────────────────────────╯");
    println!();
    println!("  [STUB] GUI launcher will be implemented in Task 9.");
    println!("         This will open a drag-and-drop Tauri window.");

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
