//! Session lifecycle management.
//!
//! Each file opened in Isolate gets a unique session that tracks:
//! - Session ID (short UUID)
//! - File path and name
//! - Sandbox process PID
//! - Start time
//! - Status (running, stopped)
//!
//! Sessions are persisted to `~/.local/share/isolate/sessions.json`.

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

use crate::config::data_dir;
use crate::error::IsolateError;

/// Generate a new session ID (first 8 characters of a UUID v4).
///
/// This can be called before spawning a sandbox so the ID is known ahead of time.
pub fn generate_session_id() -> String {
    Uuid::new_v4().to_string()[..8].to_string()
}

/// Status of a session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionStatus {
    /// Process is running inside the sandbox.
    Running,
    /// Process has stopped (exited or was killed).
    Stopped,
}

impl std::fmt::Display for SessionStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Running => write!(f, "running"),
            Self::Stopped => write!(f, "stopped"),
        }
    }
}

/// A single viewing session.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    /// Unique session identifier (short form: first 8 chars of UUID)
    pub id: String,
    /// Original file path
    pub file_path: PathBuf,
    /// File name (for display)
    pub file_name: String,
    /// PID of the sandbox process
    pub pid: u32,
    /// When the session was created
    pub created_at: DateTime<Utc>,
    /// Current session status
    pub status: SessionStatus,
    /// Sandbox backend used (e.g., "bwrap", "sandbox-exec", "none")
    pub sandbox_backend: String,
}

impl Session {
    /// Create a new session (does not persist — call `SessionManager::save` after).
    pub fn new(file_path: PathBuf, pid: u32, sandbox_backend: &str) -> Self {
        let id = generate_session_id();
        Self::with_id(id, file_path, pid, sandbox_backend)
    }

    /// Create a new session with a pre-generated ID.
    pub fn with_id(id: String, file_path: PathBuf, pid: u32, sandbox_backend: &str) -> Self {
        let file_name = file_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown")
            .to_string();

        Self {
            id,
            file_path,
            file_name,
            pid,
            created_at: Utc::now(),
            status: SessionStatus::Running,
            sandbox_backend: sandbox_backend.to_string(),
        }
    }

    /// Calculate how long this session has been alive.
    pub fn uptime(&self) -> chrono::Duration {
        Utc::now() - self.created_at
    }

    /// Format uptime as a human-readable string.
    pub fn uptime_display(&self) -> String {
        let duration = self.uptime();
        let total_secs = duration.num_seconds();

        if total_secs < 60 {
            format!("{}s", total_secs)
        } else if total_secs < 3600 {
            format!("{}m {}s", total_secs / 60, total_secs % 60)
        } else {
            let hours = total_secs / 3600;
            let mins = (total_secs % 3600) / 60;
            format!("{}h {}m", hours, mins)
        }
    }

    /// Check if the process is still alive.
    pub fn is_alive(&self) -> bool {
        is_process_alive(self.pid)
    }
}

/// Manages the session store on disk.
#[derive(Debug)]
pub struct SessionManager {
    store_path: PathBuf,
    sessions: Vec<Session>,
}

impl SessionManager {
    /// Load the session manager, reading existing sessions from disk.
    pub fn load() -> Result<Self> {
        let store_path = Self::default_store_path()?;
        Self::with_store_path(store_path)
    }

    /// Create a new session manager using a custom store path (for testing).
    pub fn with_store_path(store_path: PathBuf) -> Result<Self> {
        let sessions = if store_path.exists() {
            let content = fs::read_to_string(&store_path)
                .with_context(|| format!("Failed to read session store: {}", store_path.display()))?;
            // Handle corrupted JSON gracefully
            match serde_json::from_str(&content) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!(
                        "[WARNING] Session store corrupted ({}), starting fresh",
                        e
                    );
                    Vec::new()
                }
            }
        } else {
            Vec::new()
        };

        Ok(Self {
            store_path,
            sessions,
        })
    }

    /// Returns the default path to the session store file.
    fn default_store_path() -> Result<PathBuf> {
        let dir = data_dir().context("Could not determine data directory")?;
        Ok(dir.join("sessions.json"))
    }

    /// Returns the store path (useful for testing/inspection).
    pub fn store_path(&self) -> &Path {
        &self.store_path
    }

    /// Register a new session and persist to disk.
    pub fn create_session(
        &mut self,
        file_path: PathBuf,
        pid: u32,
        sandbox_backend: &str,
    ) -> Result<Session> {
        let session = Session::new(file_path, pid, sandbox_backend);
        self.sessions.push(session.clone());
        self.save()?;
        Ok(session)
    }

    /// Register a new session with a pre-generated ID and persist to disk.
    ///
    /// Use this when the session ID must be known before spawning (e.g., to pass
    /// it into the sandbox via an environment variable).
    pub fn create_session_with_id(
        &mut self,
        id: String,
        file_path: PathBuf,
        pid: u32,
        sandbox_backend: &str,
    ) -> Result<Session> {
        let session = Session::with_id(id, file_path, pid, sandbox_backend);
        self.sessions.push(session.clone());
        self.save()?;
        Ok(session)
    }

    /// List all active sessions.
    pub fn list_sessions(&self) -> &[Session] {
        &self.sessions
    }

    /// Get the count of active sessions.
    pub fn active_count(&self) -> usize {
        self.sessions
            .iter()
            .filter(|s| s.status == SessionStatus::Running)
            .count()
    }

    /// Find a session by ID, filename, or PID.
    pub fn find_session(&self, target: &str) -> Option<&Session> {
        self.sessions.iter().find(|s| {
            s.id == target || s.file_name == target || s.pid.to_string() == target
        })
    }

    /// Find a session mutably by ID.
    fn find_session_mut(&mut self, target: &str) -> Option<&mut Session> {
        self.sessions.iter_mut().find(|s| {
            s.id == target || s.file_name == target || s.pid.to_string() == target
        })
    }

    /// Destroy a session: kill the process and remove from store.
    ///
    /// If the process is already dead, removes the session from store without error.
    pub fn destroy_session(&mut self, target: &str) -> Result<Session> {
        let session = self
            .find_session(target)
            .ok_or_else(|| IsolateError::SessionNotFound(target.to_string()))?
            .clone();

        // Attempt to kill the process (graceful if already dead)
        if is_process_alive(session.pid) {
            kill_process(session.pid)?;
        }

        // Remove from store
        self.sessions.retain(|s| s.id != session.id);
        self.save()?;

        Ok(session)
    }

    /// Mark a session as stopped (process exited naturally).
    pub fn mark_stopped(&mut self, session_id: &str) -> Result<()> {
        if let Some(session) = self.find_session_mut(session_id) {
            session.status = SessionStatus::Stopped;
            self.save()?;
        }
        Ok(())
    }

    /// Refresh status of all sessions by checking if their processes are alive.
    pub fn refresh_statuses(&mut self) -> Result<()> {
        let mut changed = false;
        for session in &mut self.sessions {
            if session.status == SessionStatus::Running && !is_process_alive(session.pid) {
                session.status = SessionStatus::Stopped;
                changed = true;
            }
        }
        if changed {
            self.save()?;
        }
        Ok(())
    }

    /// Remove stale sessions (where the process is no longer running).
    /// Returns the list of removed sessions.
    pub fn cleanup_stale(&mut self) -> Result<Vec<Session>> {
        let mut stale = Vec::new();
        let mut active = Vec::new();

        for session in self.sessions.drain(..) {
            if is_process_alive(session.pid) {
                active.push(session);
            } else {
                stale.push(session);
            }
        }

        self.sessions = active;
        if !stale.is_empty() {
            self.save()?;
        }

        Ok(stale)
    }

    /// Destroy all sessions (kill all processes and clear store).
    pub fn destroy_all(&mut self) -> Result<Vec<Session>> {
        let mut destroyed = Vec::new();

        for session in self.sessions.drain(..) {
            if is_process_alive(session.pid) {
                let _ = kill_process(session.pid);
            }
            destroyed.push(session);
        }

        self.save()?;
        Ok(destroyed)
    }

    /// Persist sessions to disk.
    fn save(&self) -> Result<()> {
        if let Some(parent) = self.store_path.parent() {
            fs::create_dir_all(parent).with_context(|| {
                format!(
                    "Failed to create session store dir: {}",
                    parent.display()
                )
            })?;
        }
        let content = serde_json::to_string_pretty(&self.sessions)
            .context("Failed to serialize sessions")?;
        fs::write(&self.store_path, &content).with_context(|| {
            format!(
                "Failed to write session store: {}",
                self.store_path.display()
            )
        })?;
        Ok(())
    }
}

/// Kill a process by PID (SIGTERM, then SIGKILL if needed).
fn kill_process(pid: u32) -> Result<()> {
    #[cfg(unix)]
    {
        use std::process::Command;

        // First try SIGTERM for graceful shutdown
        let status = Command::new("kill")
            .arg("-TERM")
            .arg(pid.to_string())
            .status();

        match status {
            Ok(s) if s.success() => {
                // Wait briefly, then check if still alive
                std::thread::sleep(std::time::Duration::from_millis(200));
                if is_process_alive(pid) {
                    // Force kill
                    let _ = Command::new("kill")
                        .arg("-KILL")
                        .arg(pid.to_string())
                        .status();
                    // Wait for kernel to reap
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                Ok(())
            }
            Ok(_) => {
                // SIGTERM failed (maybe permission issue), try SIGKILL
                let kill_status = Command::new("kill")
                    .arg("-KILL")
                    .arg(pid.to_string())
                    .status()
                    .map_err(|e| IsolateError::ProcessError(e.to_string()))?;

                if kill_status.success() {
                    Ok(())
                } else {
                    Err(IsolateError::ProcessError(format!(
                        "Failed to kill process {} (permission denied?)",
                        pid
                    ))
                    .into())
                }
            }
            Err(e) => Err(IsolateError::ProcessError(format!(
                "Failed to send signal to process {}: {}",
                pid, e
            ))
            .into()),
        }
    }

    #[cfg(not(unix))]
    {
        let _ = pid;
        Err(
            IsolateError::ProcessError("Process killing not supported on this platform".into())
                .into(),
        )
    }
}

/// Pure predicate: returns whether a session created at `created_at` is expired
/// given the current time `now` and a `timeout_secs` value.
///
/// Returns `false` when `timeout_secs == 0` (expiry disabled).
/// Otherwise returns `true` when the elapsed time exceeds `timeout_secs`.
pub fn is_expired(created_at: DateTime<Utc>, now: DateTime<Utc>, timeout_secs: u64) -> bool {
    if timeout_secs == 0 {
        return false;
    }
    let elapsed = (now - created_at).num_seconds();
    elapsed > timeout_secs as i64
}

/// Check if a process is still running (not zombie or dead).
pub fn is_process_alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        // Check /proc/<pid>/status to see if it's a zombie or alive
        let status_path = format!("/proc/{}/status", pid);
        match std::fs::read_to_string(&status_path) {
            Ok(content) => {
                // If the state line says "Z (zombie)", it's effectively dead
                for line in content.lines() {
                    if line.starts_with("State:") {
                        return !line.contains("zombie") && !line.contains("dead");
                    }
                }
                // If we can read /proc/<pid>/status but can't find State, assume alive
                true
            }
            Err(_) => false, // /proc/<pid> doesn't exist — process is dead
        }
    }

    #[cfg(not(unix))]
    {
        let _ = pid;
        false
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command as StdCommand;
    use tempfile::NamedTempFile;

    #[test]
    fn test_session_creation() {
        let session = Session::new(PathBuf::from("/tmp/test.pdf"), 12345, "bwrap");
        assert_eq!(session.id.len(), 8);
        assert_eq!(session.file_name, "test.pdf");
        assert_eq!(session.pid, 12345);
        assert_eq!(session.status, SessionStatus::Running);
        assert_eq!(session.sandbox_backend, "bwrap");
    }

    #[test]
    fn test_session_uptime_display() {
        let mut session = Session::new(PathBuf::from("/tmp/test.pdf"), 12345, "bwrap");
        // Just created, uptime should be "0s" or "1s"
        let display = session.uptime_display();
        assert!(display.ends_with('s'));

        // Manually set created_at to 2 hours ago
        session.created_at = Utc::now() - chrono::Duration::hours(2);
        let display = session.uptime_display();
        assert!(display.starts_with("2h"));
    }

    #[test]
    fn test_session_manager_create_and_list() {
        let tmp = NamedTempFile::new().unwrap();
        let store_path = tmp.path().to_path_buf();

        let mut mgr = SessionManager::with_store_path(store_path).unwrap();
        assert_eq!(mgr.list_sessions().len(), 0);

        mgr.create_session(PathBuf::from("/tmp/file1.txt"), 1001, "bwrap")
            .unwrap();
        mgr.create_session(PathBuf::from("/tmp/file2.pdf"), 1002, "bwrap")
            .unwrap();

        assert_eq!(mgr.list_sessions().len(), 2);
        assert_eq!(mgr.list_sessions()[0].file_name, "file1.txt");
        assert_eq!(mgr.list_sessions()[1].file_name, "file2.pdf");
    }

    #[test]
    fn test_session_manager_find() {
        let tmp = NamedTempFile::new().unwrap();
        let store_path = tmp.path().to_path_buf();

        let mut mgr = SessionManager::with_store_path(store_path).unwrap();
        let session = mgr
            .create_session(PathBuf::from("/tmp/test.docx"), 2001, "bwrap")
            .unwrap();

        // Find by ID
        assert!(mgr.find_session(&session.id).is_some());
        // Find by filename
        assert!(mgr.find_session("test.docx").is_some());
        // Find by PID
        assert!(mgr.find_session("2001").is_some());
        // Not found
        assert!(mgr.find_session("nonexistent").is_none());
    }

    #[test]
    fn test_session_manager_destroy_not_found() {
        let tmp = NamedTempFile::new().unwrap();
        let store_path = tmp.path().to_path_buf();

        let mut mgr = SessionManager::with_store_path(store_path).unwrap();
        let result = mgr.destroy_session("nonexistent");
        assert!(result.is_err());
        let err_msg = result.unwrap_err().to_string();
        assert!(err_msg.contains("Session not found"));
    }

    #[test]
    fn test_session_persistence() {
        let tmp = NamedTempFile::new().unwrap();
        let store_path = tmp.path().to_path_buf();

        // Create sessions
        {
            let mut mgr = SessionManager::with_store_path(store_path.clone()).unwrap();
            mgr.create_session(PathBuf::from("/tmp/a.txt"), 3001, "bwrap")
                .unwrap();
            mgr.create_session(PathBuf::from("/tmp/b.txt"), 3002, "sandbox-exec")
                .unwrap();
        }

        // Reload and verify persistence
        {
            let mgr = SessionManager::with_store_path(store_path).unwrap();
            assert_eq!(mgr.list_sessions().len(), 2);
            assert_eq!(mgr.list_sessions()[1].sandbox_backend, "sandbox-exec");
        }
    }

    #[test]
    fn test_session_manager_destroy_real_process() {
        let tmp = NamedTempFile::new().unwrap();
        let store_path = tmp.path().to_path_buf();

        // Spawn a real process (sleep) — use setsid so it's not our direct child
        let child = StdCommand::new("setsid")
            .arg("sleep")
            .arg("60")
            .spawn()
            .expect("Failed to spawn sleep");

        let pid = child.id();

        let mut mgr = SessionManager::with_store_path(store_path).unwrap();
        let session = mgr
            .create_session(PathBuf::from("/tmp/test.txt"), pid, "bwrap")
            .unwrap();

        // Verify process is alive
        assert!(is_process_alive(pid), "Process {} should be alive", pid);

        // Destroy session
        let destroyed = mgr.destroy_session(&session.id).unwrap();
        assert_eq!(destroyed.id, session.id);

        // Wait for process to be fully reaped
        std::thread::sleep(std::time::Duration::from_millis(500));

        // Verify process is dead
        assert!(!is_process_alive(pid), "Process {} should be dead after destroy", pid);

        // Verify session is removed from store
        assert_eq!(mgr.list_sessions().len(), 0);
    }

    #[test]
    fn test_session_manager_cleanup_stale() {
        let tmp = NamedTempFile::new().unwrap();
        let store_path = tmp.path().to_path_buf();

        let mut mgr = SessionManager::with_store_path(store_path).unwrap();

        // Add a session with a PID that definitely doesn't exist
        mgr.create_session(PathBuf::from("/tmp/ghost.txt"), 99999, "bwrap")
            .unwrap();

        // Spawn a real process
        let child = StdCommand::new("setsid")
            .arg("sleep")
            .arg("60")
            .spawn()
            .expect("Failed to spawn sleep");
        let live_pid = child.id();
        mgr.create_session(PathBuf::from("/tmp/alive.txt"), live_pid, "bwrap")
            .unwrap();

        assert_eq!(mgr.list_sessions().len(), 2);

        // Cleanup stale
        let stale = mgr.cleanup_stale().unwrap();
        assert_eq!(stale.len(), 1);
        assert_eq!(stale[0].file_name, "ghost.txt");

        // Only the live session remains
        assert_eq!(mgr.list_sessions().len(), 1);
        assert_eq!(mgr.list_sessions()[0].file_name, "alive.txt");

        // Clean up the spawned process
        let _ = kill_process(live_pid);
    }

    #[test]
    fn test_session_manager_destroy_already_dead() {
        let tmp = NamedTempFile::new().unwrap();
        let store_path = tmp.path().to_path_buf();

        // Spawn and immediately kill a process
        let mut child = StdCommand::new("sleep")
            .arg("60")
            .spawn()
            .expect("Failed to spawn sleep");
        let pid = child.id();
        child.kill().unwrap();
        child.wait().unwrap();

        let mut mgr = SessionManager::with_store_path(store_path).unwrap();
        mgr.create_session(PathBuf::from("/tmp/dead.txt"), pid, "bwrap")
            .unwrap();

        // Destroying a session whose process is already dead should succeed
        let result = mgr.destroy_session("dead.txt");
        assert!(result.is_ok());
        assert_eq!(mgr.list_sessions().len(), 0);
    }

    #[test]
    fn test_session_manager_destroy_all() {
        let tmp = NamedTempFile::new().unwrap();
        let store_path = tmp.path().to_path_buf();

        let mut mgr = SessionManager::with_store_path(store_path).unwrap();

        // Spawn two processes with setsid so they aren't our direct children
        let child1 = StdCommand::new("setsid")
            .arg("sleep")
            .arg("60")
            .spawn()
            .expect("Failed to spawn");
        let child2 = StdCommand::new("setsid")
            .arg("sleep")
            .arg("60")
            .spawn()
            .expect("Failed to spawn");

        let pid1 = child1.id();
        let pid2 = child2.id();

        mgr.create_session(PathBuf::from("/tmp/a.txt"), pid1, "bwrap")
            .unwrap();
        mgr.create_session(PathBuf::from("/tmp/b.txt"), pid2, "bwrap")
            .unwrap();

        assert_eq!(mgr.list_sessions().len(), 2);

        let destroyed = mgr.destroy_all().unwrap();
        assert_eq!(destroyed.len(), 2);
        assert_eq!(mgr.list_sessions().len(), 0);

        // Wait for processes to be fully reaped
        std::thread::sleep(std::time::Duration::from_millis(500));
        assert!(!is_process_alive(pid1));
        assert!(!is_process_alive(pid2));
    }

    #[test]
    fn test_session_manager_active_count() {
        let tmp = NamedTempFile::new().unwrap();
        let store_path = tmp.path().to_path_buf();

        let mut mgr = SessionManager::with_store_path(store_path).unwrap();

        // Spawn a real process
        let child = StdCommand::new("setsid")
            .arg("sleep")
            .arg("60")
            .spawn()
            .expect("Failed to spawn");
        let pid = child.id();

        mgr.create_session(PathBuf::from("/tmp/live.txt"), pid, "bwrap")
            .unwrap();
        mgr.create_session(PathBuf::from("/tmp/fake.txt"), 99999, "bwrap")
            .unwrap();

        // Before refresh, both show as "Running" (status is based on creation)
        assert_eq!(mgr.active_count(), 2);

        // After refresh, only the live one is running
        mgr.refresh_statuses().unwrap();
        assert_eq!(mgr.active_count(), 1);

        // Clean up
        let _ = kill_process(pid);
    }

    #[test]
    fn test_corrupted_store_recovery() {
        let tmp = NamedTempFile::new().unwrap();
        let store_path = tmp.path().to_path_buf();

        // Write garbage to the store file
        fs::write(&store_path, "this is not valid json{{{").unwrap();

        // Should recover gracefully with empty session list
        let mgr = SessionManager::with_store_path(store_path).unwrap();
        assert_eq!(mgr.list_sessions().len(), 0);
    }

    #[test]
    fn test_mark_stopped() {
        let tmp = NamedTempFile::new().unwrap();
        let store_path = tmp.path().to_path_buf();

        let mut mgr = SessionManager::with_store_path(store_path).unwrap();
        let session = mgr
            .create_session(PathBuf::from("/tmp/x.txt"), 5001, "bwrap")
            .unwrap();

        assert_eq!(mgr.list_sessions()[0].status, SessionStatus::Running);

        mgr.mark_stopped(&session.id).unwrap();
        assert_eq!(mgr.list_sessions()[0].status, SessionStatus::Stopped);
    }
}
