//! High-level command implementations for the Isolate CLI.

use anyhow::{Context, Result};
use std::path::Path;

use crate::filetype::FileCategory;
use crate::sandbox::detect_sandbox;
use crate::session::SessionManager;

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
        eprintln!(
            "[WARNING] Sandbox backend '{}' is not available. Install it for secure viewing.",
            sandbox.name()
        );
        eprintln!("[WARNING] Continuing without sandbox isolation!");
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

    // Spawn the sandbox with the viewer (stub: just cat the file for now)
    let sandbox_file = crate::sandbox::bwrap::BwrapSandbox::sandbox_file_path(file);
    let config = crate::sandbox::SandboxConfig {
        file_path: file.to_path_buf(),
        command: vec!["cat".into(), sandbox_file.to_string_lossy().into()],
        allow_gui: false, // No GUI needed for cat stub
        extra_ro_binds: Vec::new(),
        extra_rw_binds: Vec::new(),
    };

    if sandbox.is_available() {
        if verbose {
            eprintln!("[isolate] Spawning sandbox...");
        }

        let mut child = sandbox.spawn(&config)
            .context("Failed to spawn sandbox")?;
        let pid = child.id();

        let session = session_mgr
            .create_session(file.to_path_buf(), pid, sandbox.name())
            .context("Failed to create session")?;

        println!(
            "  Session:  {} (use 'isolate -crash {}' to destroy)",
            session.id, session.id
        );
        println!();

        // Check if LibreOffice is needed
        if category.needs_libreoffice() {
            println!("  [INFO] This file type requires LibreOffice for rendering.");
            println!("         Ensure 'libreoffice' is installed.");
        }

        println!("  [STUB] Full viewer will be implemented in Task 4.");
        println!("         Currently showing file via 'cat' in sandbox:");
        println!("  ─────────────────────────────────────────────────");

        // Wait for the sandbox to finish
        let status = child.wait().context("Sandbox process error")?;
        if verbose {
            eprintln!("[isolate] Sandbox exited with: {}", status);
        }

        // Mark session as stopped
        session_mgr.mark_stopped(&session.id)?;
    } else {
        // No sandbox available — still create a session for tracking
        let pid = std::process::id();
        let session = session_mgr
            .create_session(file.to_path_buf(), pid, sandbox.name())
            .context("Failed to create session")?;

        println!(
            "  Session:  {} (use 'isolate -crash {}' to destroy)",
            session.id, session.id
        );
        println!();
        println!("  [WARNING] No sandbox! Showing file contents directly:");
        println!("  ─────────────────────────────────────────────────");
        // Read and display file directly (unsandboxed fallback)
        let content = std::fs::read_to_string(file)
            .unwrap_or_else(|_| "[binary file - cannot display as text]".to_string());
        println!("{}", content);
    }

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
