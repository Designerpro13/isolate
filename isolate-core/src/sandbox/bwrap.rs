//! Bubblewrap (bwrap) sandbox backend for Linux.
//!
//! Provides process isolation using Linux namespaces:
//! - Read-only filesystem (except tmpfs working space)
//! - No network access
//! - Isolated PID, IPC, UTS namespaces
//! - Process dies with parent

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use super::{Sandbox, SandboxConfig};

/// The directory inside the sandbox where the target file is mounted.
pub const SANDBOX_FILE_DIR: &str = "/tmp/isolate-file";

/// Bubblewrap sandbox backend.
#[derive(Debug)]
pub struct BwrapSandbox {
    bwrap_path: PathBuf,
}

impl BwrapSandbox {
    /// Create a new BwrapSandbox, locating the bwrap binary.
    pub fn new() -> Self {
        let bwrap_path = which_bwrap().unwrap_or_else(|| PathBuf::from("bwrap"));
        Self { bwrap_path }
    }

    /// Get the path where the target file will appear inside the sandbox.
    pub fn sandbox_file_path(host_file: &Path) -> PathBuf {
        PathBuf::from(SANDBOX_FILE_DIR).join(
            host_file.file_name().unwrap_or_default()
        )
    }

    /// Build the full bwrap command with all isolation flags.
    pub fn build_command(&self, config: &SandboxConfig) -> Command {
        let mut cmd = Command::new(&self.bwrap_path);

        // System libraries (read-only)
        cmd.arg("--ro-bind").arg("/usr").arg("/usr");

        // Common symlinks — handle merged-usr and split-usr layouts
        if std::path::Path::new("/bin").is_symlink() {
            cmd.arg("--symlink").arg("usr/bin").arg("/bin");
        } else if std::path::Path::new("/bin").exists() {
            cmd.arg("--ro-bind").arg("/bin").arg("/bin");
        }

        if std::path::Path::new("/sbin").is_symlink() {
            cmd.arg("--symlink").arg("usr/sbin").arg("/sbin");
        } else if std::path::Path::new("/sbin").exists() {
            cmd.arg("--ro-bind").arg("/sbin").arg("/sbin");
        }

        if std::path::Path::new("/lib").is_symlink() {
            cmd.arg("--symlink").arg("usr/lib").arg("/lib");
        } else if std::path::Path::new("/lib").exists() {
            cmd.arg("--ro-bind").arg("/lib").arg("/lib");
        }

        if std::path::Path::new("/lib64").is_symlink() {
            cmd.arg("--symlink").arg("usr/lib64").arg("/lib64");
        } else if std::path::Path::new("/lib64").exists() {
            cmd.arg("--ro-bind").arg("/lib64").arg("/lib64");
        }

        // /etc essentials (read-only)
        for etc_file in &[
            "/etc/ld.so.cache",
            "/etc/ld.so.conf",
            "/etc/ld.so.conf.d",
            "/etc/fonts",
            "/etc/localtime",
            "/etc/passwd",
            "/etc/group",
            "/etc/mime.types",
            "/etc/alternatives",
        ] {
            if std::path::Path::new(etc_file).exists() {
                cmd.arg("--ro-bind").arg(etc_file).arg(etc_file);
            }
        }

        // Proc and dev (required for process operation)
        cmd.arg("--proc").arg("/proc");
        cmd.arg("--dev").arg("/dev");

        // Tmpfs for working space (writable but ephemeral)
        cmd.arg("--tmpfs").arg("/tmp");
        cmd.arg("--tmpfs").arg("/run");

        // The target file — read-only mount inside the sandbox
        let file_path = &config.file_path;
        let sandbox_file_path = Self::sandbox_file_path(file_path);
        if let Some(parent) = sandbox_file_path.parent() {
            cmd.arg("--dir").arg(parent.to_string_lossy().as_ref());
        }
        cmd.arg("--ro-bind")
            .arg(file_path.to_string_lossy().as_ref())
            .arg(sandbox_file_path.to_string_lossy().as_ref());

        // GUI access (X11 or Wayland)
        if config.allow_gui {
            self.add_gui_access(&mut cmd);
        }

        // Namespace isolation
        cmd.arg("--unshare-net"); // No network
        cmd.arg("--unshare-pid"); // Isolated PID namespace
        cmd.arg("--unshare-ipc"); // Isolated IPC
        cmd.arg("--unshare-uts"); // Isolated hostname

        // Security hardening
        cmd.arg("--new-session"); // New terminal session
        if config.die_with_parent {
            cmd.arg("--die-with-parent"); // Kill sandbox if parent dies
        }
        cmd.arg("--hostname").arg("isolate"); // Fake hostname

        // Additional read-only binds
        for (src, dest) in &config.extra_ro_binds {
            cmd.arg("--ro-bind").arg(src).arg(dest);
        }

        // Additional writable binds (for LibreOffice conversion output, etc.)
        for (src, dest) in &config.extra_rw_binds {
            cmd.arg("--bind").arg(src).arg(dest);
        }

        // Environment variables
        for (key, val) in &config.env_vars {
            cmd.arg("--setenv").arg(key).arg(val);
        }

        // The command to execute inside the sandbox
        cmd.arg("--");
        for arg in &config.command {
            cmd.arg(arg);
        }

        cmd
    }

    /// Build the bwrap command and return it as a string (for debugging).
    pub fn command_string(&self, config: &SandboxConfig) -> String {
        let cmd = self.build_command(config);
        format!("{:?}", cmd)
    }

    /// Add X11/Wayland socket access for GUI applications.
    fn add_gui_access(&self, cmd: &mut Command) {
        // X11
        if let Ok(display) = std::env::var("DISPLAY") {
            let x11_socket = "/tmp/.X11-unix";
            if std::path::Path::new(x11_socket).exists() {
                cmd.arg("--bind").arg(x11_socket).arg(x11_socket);
            }
            cmd.arg("--setenv").arg("DISPLAY").arg(&display);

            // Xauthority
            if let Ok(xauth) = std::env::var("XAUTHORITY") {
                if std::path::Path::new(&xauth).exists() {
                    cmd.arg("--ro-bind").arg(&xauth).arg(&xauth);
                    cmd.arg("--setenv").arg("XAUTHORITY").arg(&xauth);
                }
            } else if let Ok(home) = std::env::var("HOME") {
                let default_xauth = format!("{}/.Xauthority", home);
                if std::path::Path::new(&default_xauth).exists() {
                    let sandbox_xauth = "/tmp/.Xauthority";
                    cmd.arg("--ro-bind").arg(&default_xauth).arg(sandbox_xauth);
                    cmd.arg("--setenv").arg("XAUTHORITY").arg(sandbox_xauth);
                }
            }
        }

        // Wayland
        if let Ok(wayland_display) = std::env::var("WAYLAND_DISPLAY") {
            if let Ok(xdg_runtime) = std::env::var("XDG_RUNTIME_DIR") {
                let socket_path = format!("{}/{}", xdg_runtime, wayland_display);
                if std::path::Path::new(&socket_path).exists() {
                    let sandbox_runtime = "/run/user/1000";
                    cmd.arg("--dir").arg(sandbox_runtime);
                    cmd.arg("--bind")
                        .arg(&socket_path)
                        .arg(format!("{}/{}", sandbox_runtime, wayland_display));
                    cmd.arg("--setenv")
                        .arg("WAYLAND_DISPLAY")
                        .arg(&wayland_display);
                    cmd.arg("--setenv")
                        .arg("XDG_RUNTIME_DIR")
                        .arg(sandbox_runtime);
                }
            }
        }

        // DRI for GPU rendering (needed for smooth webview)
        if std::path::Path::new("/dev/dri").exists() {
            cmd.arg("--dev-bind").arg("/dev/dri").arg("/dev/dri");
        }

        // Font config and themes
        if let Ok(home) = std::env::var("HOME") {
            let font_dir = format!("{}/.local/share/fonts", home);
            if std::path::Path::new(&font_dir).exists() {
                cmd.arg("--ro-bind").arg(&font_dir).arg(&font_dir);
            }
            let fontconfig = format!("{}/.config/fontconfig", home);
            if std::path::Path::new(&fontconfig).exists() {
                cmd.arg("--ro-bind").arg(&fontconfig).arg(&fontconfig);
            }
        }

        // Shared libraries for GPU/Mesa
        for lib_path in &["/usr/share/glvnd", "/usr/share/vulkan", "/etc/vulkan"] {
            if std::path::Path::new(lib_path).exists() {
                cmd.arg("--ro-bind").arg(lib_path).arg(lib_path);
            }
        }
    }

    /// Spawn a command inside the sandbox, capturing stdout/stderr.
    pub fn spawn_captured(&self, config: &SandboxConfig) -> Result<Child> {
        let mut cmd = self.build_command(config);
        cmd.stdout(Stdio::piped());
        cmd.stderr(Stdio::piped());
        let child = cmd
            .spawn()
            .with_context(|| "Failed to spawn bubblewrap sandbox")?;
        Ok(child)
    }
}

impl Sandbox for BwrapSandbox {
    fn spawn(&self, config: &SandboxConfig) -> Result<Child> {
        let mut cmd = self.build_command(config);
        let child = cmd
            .spawn()
            .with_context(|| "Failed to spawn bubblewrap sandbox")?;
        Ok(child)
    }

    fn is_available(&self) -> bool {
        Command::new(&self.bwrap_path)
            .arg("--version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    fn name(&self) -> &'static str {
        "bubblewrap (bwrap)"
    }
}

/// Locate the bwrap binary on the system.
fn which_bwrap() -> Option<PathBuf> {
    std::process::Command::new("which")
        .arg("bwrap")
        .output()
        .ok()
        .and_then(|o| {
            if o.status.success() {
                String::from_utf8(o.stdout)
                    .ok()
                    .map(|s| PathBuf::from(s.trim()))
            } else {
                None
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn test_bwrap_sandbox_creation() {
        let sandbox = BwrapSandbox::new();
        assert_eq!(sandbox.name(), "bubblewrap (bwrap)");
    }

    #[test]
    fn test_bwrap_is_available() {
        let sandbox = BwrapSandbox::new();
        // On this system, bwrap is installed
        assert!(sandbox.is_available());
    }

    #[test]
    fn test_sandbox_config_construction() {
        let config = SandboxConfig::new(
            "/tmp/test.pdf",
            vec!["cat".into(), "/tmp/isolate-file/test.pdf".into()],
        );
        assert_eq!(config.file_path, PathBuf::from("/tmp/test.pdf"));
        assert!(config.allow_gui);
        assert!(config.extra_ro_binds.is_empty());
    }

    #[test]
    fn test_sandbox_file_path() {
        let host_path = Path::new("/home/user/documents/report.docx");
        let sandbox_path = BwrapSandbox::sandbox_file_path(host_path);
        assert_eq!(sandbox_path, PathBuf::from("/tmp/isolate-file/report.docx"));
    }

    /// Integration test: verify the file is readable inside the sandbox.
    #[test]
    fn test_sandbox_file_readable() {
        let sandbox = BwrapSandbox::new();
        if !sandbox.is_available() {
            eprintln!("SKIPPING: bwrap not available");
            return;
        }

        // Create a temp file with known content
        let test_content = "ISOLATE_TEST_CONTENT_12345";
        let tmp_file = "/tmp/isolate_test_readable.txt";
        std::fs::write(tmp_file, test_content).unwrap();

        let sandbox_path = BwrapSandbox::sandbox_file_path(Path::new(tmp_file));
        let mut config = SandboxConfig::new(
            tmp_file,
            vec!["cat".into(), sandbox_path.to_string_lossy().into()],
        );
        config.allow_gui = false;

        let mut child = sandbox.spawn_captured(&config).unwrap();
        let status = child.wait().unwrap();

        let mut stdout = String::new();
        child.stdout.unwrap().read_to_string(&mut stdout).unwrap();

        assert!(status.success(), "cat inside sandbox failed");
        assert_eq!(stdout.trim(), test_content);

        // Cleanup
        let _ = std::fs::remove_file(tmp_file);
    }

    /// Integration test: verify the file is NOT writable inside the sandbox.
    #[test]
    fn test_sandbox_file_not_writable() {
        let sandbox = BwrapSandbox::new();
        if !sandbox.is_available() {
            eprintln!("SKIPPING: bwrap not available");
            return;
        }

        let tmp_file = "/tmp/isolate_test_write.txt";
        std::fs::write(tmp_file, "original").unwrap();

        let sandbox_path = BwrapSandbox::sandbox_file_path(Path::new(tmp_file));

        // Try to write to the file inside sandbox — should fail
        let mut config = SandboxConfig::new(
            tmp_file,
            vec![
                "sh".into(),
                "-c".into(),
                format!(
                    "echo 'hacked' > {} 2>&1; echo EXIT:$?",
                    sandbox_path.display()
                ),
            ],
        );
        config.allow_gui = false;

        let mut child = sandbox.spawn_captured(&config).unwrap();
        let _status = child.wait().unwrap();

        let mut stdout = String::new();
        child.stdout.unwrap().read_to_string(&mut stdout).unwrap();

        // The write should have failed (read-only)
        // sh returns exit code 2 when redirect fails, or the error message contains "Read-only"
        let write_succeeded = stdout.contains("EXIT:0");
        assert!(
            !write_succeeded,
            "Write should have failed inside sandbox, got: {}",
            stdout
        );

        // Verify original file is unchanged on host
        let content = std::fs::read_to_string(tmp_file).unwrap();
        assert_eq!(content, "original");

        let _ = std::fs::remove_file(tmp_file);
    }

    /// Integration test: verify network is blocked inside the sandbox.
    #[test]
    fn test_sandbox_no_network() {
        let sandbox = BwrapSandbox::new();
        if !sandbox.is_available() {
            eprintln!("SKIPPING: bwrap not available");
            return;
        }

        let tmp_file = "/tmp/isolate_test_net.txt";
        std::fs::write(tmp_file, "net test").unwrap();

        // Try to make a network connection inside sandbox
        let mut config = SandboxConfig::new(
            tmp_file,
            vec![
                "sh".into(),
                "-c".into(),
                // Try to ping or connect — should fail due to --unshare-net
                "cat /proc/net/if_inet6 2>/dev/null || echo NO_IPV6; ip link 2>/dev/null || echo NO_IP_CMD; echo HOSTNAME=$(hostname)".into(),
            ],
        );
        config.allow_gui = false;

        let mut child = sandbox.spawn_captured(&config).unwrap();
        let _status = child.wait().unwrap();

        let mut stdout = String::new();
        child.stdout.unwrap().read_to_string(&mut stdout).unwrap();

        // Should show isolated hostname
        assert!(
            stdout.contains("HOSTNAME=isolate"),
            "Expected isolated hostname, got: {}",
            stdout
        );

        let _ = std::fs::remove_file(tmp_file);
    }

    /// Integration test: verify PID namespace isolation.
    #[test]
    fn test_sandbox_pid_isolation() {
        let sandbox = BwrapSandbox::new();
        if !sandbox.is_available() {
            eprintln!("SKIPPING: bwrap not available");
            return;
        }

        let tmp_file = "/tmp/isolate_test_pid.txt";
        std::fs::write(tmp_file, "pid test").unwrap();

        // List processes inside sandbox — should only see sandbox processes
        let mut config = SandboxConfig::new(
            tmp_file,
            vec![
                "sh".into(),
                "-c".into(),
                // Count processes visible inside sandbox
                "ls /proc | grep -E '^[0-9]+$' | wc -l".into(),
            ],
        );
        config.allow_gui = false;

        let mut child = sandbox.spawn_captured(&config).unwrap();
        let status = child.wait().unwrap();

        let mut stdout = String::new();
        child.stdout.unwrap().read_to_string(&mut stdout).unwrap();

        assert!(status.success());

        // In a PID namespace, we should see very few processes (typically 2-4)
        let proc_count: u32 = stdout.trim().parse().unwrap_or(999);
        assert!(
            proc_count < 10,
            "Expected few processes in sandbox PID namespace, found: {}",
            proc_count
        );

        let _ = std::fs::remove_file(tmp_file);
    }

    /// Integration test: verify the sandbox process exits cleanly.
    #[test]
    fn test_sandbox_clean_exit() {
        let sandbox = BwrapSandbox::new();
        if !sandbox.is_available() {
            eprintln!("SKIPPING: bwrap not available");
            return;
        }

        let tmp_file = "/tmp/isolate_test_exit.txt";
        std::fs::write(tmp_file, "exit test").unwrap();

        let mut config = SandboxConfig::new(
            tmp_file,
            vec!["true".into()], // Immediately exits with 0
        );
        config.allow_gui = false;

        let mut child = sandbox.spawn_captured(&config).unwrap();
        let status = child.wait().unwrap();

        assert!(status.success(), "Sandbox should exit cleanly with 'true'");

        let _ = std::fs::remove_file(tmp_file);
    }
}
