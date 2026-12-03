//! Isolate Viewer — Tauri v2 secure file viewer backend.
//!
//! Security model:
//! - The viewer runs INSIDE the sandbox (bwrap/sandbox-exec)
//! - The target file is mounted read-only at a known path
//! - The frontend webview can ONLY read the target file via the `load_file` command
//! - No filesystem write, no network, no shell execution is exposed via IPC

#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{Manager, State};

use isolate_core::archive::ArchiveEntry;
use isolate_core::convert::{build_plan, classify_result};

/// Maximum file size we will load into memory for viewing (256 MB).
const MAX_FILE_SIZE: u64 = 256 * 1024 * 1024;

/// The path to the file being viewed, set at startup from CLI args.
struct ViewerState {
    file_path: Mutex<Option<PathBuf>>,
}

/// Metadata about the loaded file, returned to the frontend.
#[derive(Serialize, Clone)]
struct FileInfo {
    /// Display name of the file
    name: String,
    /// File category (text, pdf, image, etc.)
    category: String,
    /// File size in bytes
    size: u64,
    /// File extension (lowercase, no dot)
    extension: String,
    /// MIME type (for building data URLs in the frontend)
    mime_type: String,
}

/// The content payload sent to the frontend.
#[derive(Serialize, Clone)]
struct FileContent {
    info: FileInfo,
    /// For text files: the UTF-8 content. For binary: base64-encoded.
    content: String,
    /// Whether `content` is base64-encoded (binary) or plain text.
    is_base64: bool,
}

/// Categorize a file by extension (mirrors isolate-core's FileCategory).
fn categorize(ext: &str) -> &'static str {
    match ext {
        "txt" | "md" | "markdown" | "csv" | "tsv" | "log" | "json" | "xml" | "yaml" | "yml"
        | "toml" | "ini" | "cfg" | "conf" | "sh" | "bash" | "py" | "rs" | "js" | "ts" | "html"
        | "htm" | "css" | "c" | "cpp" | "h" | "java" | "go" | "rb" | "php" | "sql" | "rtf"
        | "env" => "text",
        "pdf" => "pdf",
        "png" | "jpg" | "jpeg" | "gif" | "svg" | "webp" | "bmp" | "ico" | "tiff" | "tif"
        | "avif" => "image",
        "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" => "office",
        "odt" | "ods" | "odp" => "opendocument",
        "mp4" | "webm" | "ogv" | "avi" | "mkv" | "mov" | "mp3" | "ogg" | "wav" | "flac" | "aac"
        | "m4a" | "opus" => "multimedia",
        "zip" | "tar" | "gz" | "7z" | "rar" => "archive",
        _ => "unknown",
    }
}

/// Determine the MIME type from a file extension.
fn mime_type(ext: &str) -> &'static str {
    match ext {
        // Images
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "tiff" | "tif" => "image/tiff",
        "avif" => "image/avif",
        // PDF
        "pdf" => "application/pdf",
        // Video
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "ogv" => "video/ogg",
        "mkv" => "video/x-matroska",
        "mov" => "video/quicktime",
        "avi" => "video/x-msvideo",
        // Audio
        "mp3" => "audio/mpeg",
        "ogg" | "opus" => "audio/ogg",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "aac" | "m4a" => "audio/aac",
        _ => "application/octet-stream",
    }
}

/// Build file metadata from a path.
fn build_file_info(path: &PathBuf) -> Result<FileInfo, String> {
    let metadata = std::fs::metadata(path)
        .map_err(|e| format!("Cannot read file metadata: {}", e))?;

    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("unknown")
        .to_string();

    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    Ok(FileInfo {
        name,
        category: categorize(&extension).to_string(),
        size: metadata.len(),
        mime_type: mime_type(&extension).to_string(),
        extension,
    })
}

/// Tauri command: return metadata about the file being viewed.
#[tauri::command]
fn get_file_info(state: State<ViewerState>) -> Result<FileInfo, String> {
    let guard = state.file_path.lock().map_err(|e| e.to_string())?;
    let path = guard
        .as_ref()
        .ok_or_else(|| "No file loaded".to_string())?;
    build_file_info(path)
}

/// Tauri command: load the file content for the frontend.
///
/// This is the ONLY way the webview can access file data. It reads exclusively
/// from the pre-configured file path — the frontend cannot specify an arbitrary path.
#[tauri::command]
fn load_file(state: State<ViewerState>) -> Result<FileContent, String> {
    let guard = state.file_path.lock().map_err(|e| e.to_string())?;
    let path = guard
        .as_ref()
        .ok_or_else(|| "No file loaded".to_string())?;

    let info = build_file_info(path)?;

    if info.size > MAX_FILE_SIZE {
        return Err(format!(
            "File too large to view ({} MB). Maximum is {} MB.",
            info.size / (1024 * 1024),
            MAX_FILE_SIZE / (1024 * 1024)
        ));
    }

    // For text files, read as UTF-8. For binary, base64-encode.
    let is_text = info.category == "text";

    let bytes = std::fs::read(path).map_err(|e| format!("Cannot read file: {}", e))?;

    if is_text {
        match String::from_utf8(bytes.clone()) {
            Ok(text) => Ok(FileContent {
                info,
                content: text,
                is_base64: false,
            }),
            Err(_) => {
                // Not valid UTF-8 — fall back to base64
                Ok(FileContent {
                    info,
                    content: base64_encode(&bytes),
                    is_base64: true,
                })
            }
        }
    } else {
        Ok(FileContent {
            info,
            content: base64_encode(&bytes),
            is_base64: true,
        })
    }
}

/// Minimal base64 encoder (avoids extra dependency for simple use).
fn base64_encode(data: &[u8]) -> String {
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut result = String::with_capacity((data.len() + 2) / 3 * 4);

    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | (b[2] as u32);

        result.push(CHARS[((n >> 18) & 63) as usize] as char);
        result.push(CHARS[((n >> 12) & 63) as usize] as char);

        if chunk.len() > 1 {
            result.push(CHARS[((n >> 6) & 63) as usize] as char);
        } else {
            result.push('=');
        }

        if chunk.len() > 2 {
            result.push(CHARS[(n & 63) as usize] as char);
        } else {
            result.push('=');
        }
    }

    result
}

/// Session info returned to the launcher frontend.
#[derive(Serialize, Clone)]
struct SessionInfo {
    id: String,
    file_name: String,
    status: String,
    uptime: String,
}

/// Tauri command: list all active sessions (launcher mode).
///
/// Loads the SessionManager, refreshes process statuses, and returns
/// session info for each session.
#[tauri::command]
fn list_sessions() -> Result<Vec<SessionInfo>, String> {
    // The sandboxed viewer renders untrusted content and must not manage sessions.
    if !is_launcher_mode() {
        return Err("list_sessions is only available in launcher mode".to_string());
    }
    let mut mgr = isolate_core::session::SessionManager::load()
        .map_err(|e| format!("Failed to load session manager: {}", e))?;

    mgr.refresh_statuses()
        .map_err(|e| format!("Failed to refresh statuses: {}", e))?;

    let sessions = mgr.list_sessions();
    let infos: Vec<SessionInfo> = sessions
        .iter()
        .map(|s| SessionInfo {
            id: s.id.clone(),
            file_name: s.file_name.clone(),
            status: s.status.to_string(),
            uptime: s.uptime_display(),
        })
        .collect();

    Ok(infos)
}

/// Tauri command: crash (destroy) a session by ID (launcher mode).
///
/// Loads the SessionManager and destroys the specified session (kills process
/// and removes from store).
#[tauri::command]
fn crash_session(id: String) -> Result<(), String> {
    // The sandboxed viewer renders untrusted content and must not manage sessions.
    if !is_launcher_mode() {
        return Err("crash_session is only available in launcher mode".to_string());
    }
    let mut mgr = isolate_core::session::SessionManager::load()
        .map_err(|e| format!("Failed to load session manager: {}", e))?;

    mgr.destroy_session(&id)
        .map_err(|e| format!("Failed to destroy session '{}': {}", id, e))?;

    Ok(())
}

/// Check whether the viewer is launched in launcher mode (`ISOLATE_LAUNCHER=1`).
fn is_launcher_mode() -> bool {
    std::env::var("ISOLATE_LAUNCHER")
        .map(|v| v == "1")
        .unwrap_or(false)
}

/// Determine the file path to view from CLI args or the ISOLATE_FILE env var.
fn determine_file_path() -> Option<PathBuf> {
    // Priority 1: ISOLATE_FILE environment variable (set by the sandbox launcher)
    if let Ok(env_path) = std::env::var("ISOLATE_FILE") {
        if !env_path.is_empty() {
            return Some(PathBuf::from(env_path));
        }
    }

    // Priority 2: first CLI argument
    std::env::args().nth(1).map(PathBuf::from)
}

/// Default conversion timeout in seconds (90s).
const DEFAULT_CONVERSION_TIMEOUT_SECS: u64 = 90;

/// Tauri command: convert an Office/OpenDocument file to PDF using LibreOffice headless.
///
/// Takes NO parameters from the frontend (Req 2.9) — reads the file path from ViewerState.
/// Creates tmpfs profile+output dirs under /tmp, spawns LibreOffice with HOME set,
/// applies a wall-clock timeout, and returns the PDF as base64 FileContent.
#[tauri::command]
fn convert_office(state: State<ViewerState>) -> Result<FileContent, String> {
    let guard = state.file_path.lock().map_err(|e| e.to_string())?;
    let file_path = guard
        .as_ref()
        .ok_or_else(|| "No file loaded".to_string())?
        .clone();
    drop(guard);

    // Resolve LibreOffice binary path from env or default.
    let lo_path = std::env::var("ISOLATE_LIBREOFFICE_PATH")
        .unwrap_or_else(|_| "libreoffice".to_string());
    let lo_path = Path::new(&lo_path);

    // Resolve conversion timeout from env or default.
    let timeout_secs = std::env::var("ISOLATE_CONVERSION_TIMEOUT")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(DEFAULT_CONVERSION_TIMEOUT_SECS);
    let timeout = Duration::from_secs(timeout_secs);

    // Create tmpfs working directory under /tmp.
    let tmp_base = PathBuf::from("/tmp");
    let session_id = format!("isolate-conv-{}", std::process::id());
    let tmp_dir = tmp_base.join(&session_id);

    let profile_dir = tmp_dir.join("profile");
    let output_dir = tmp_dir.join("output");

    std::fs::create_dir_all(&profile_dir)
        .map_err(|e| format!("Failed to create profile dir: {}", e))?;
    std::fs::create_dir_all(&output_dir)
        .map_err(|e| format!("Failed to create output dir: {}", e))?;

    // Build the conversion plan from trusted state only.
    let plan = build_plan(&file_path, &tmp_dir, lo_path);

    // Spawn LibreOffice headless.
    let mut child = std::process::Command::new(&plan.program)
        .args(&plan.args)
        .envs(plan.env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| {
            let _ = std::fs::remove_dir_all(&tmp_dir);
            format!("Failed to spawn LibreOffice: {}", e)
        })?;

    // Wall-clock timeout loop: poll child every 100ms.
    let start = Instant::now();
    let poll_interval = Duration::from_millis(100);
    let mut timed_out = false;
    let mut exited_ok = false;

    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                exited_ok = status.success();
                break;
            }
            Ok(None) => {
                if start.elapsed() >= timeout {
                    // Kill the child on timeout.
                    let _ = child.kill();
                    let _ = child.wait();
                    timed_out = true;
                    break;
                }
                std::thread::sleep(poll_interval);
            }
            Err(e) => {
                let _ = std::fs::remove_dir_all(&tmp_dir);
                return Err(format!("Error waiting for LibreOffice: {}", e));
            }
        }
    }

    // Check if the expected output PDF exists.
    let output_exists = plan.expected_output.exists();

    // Classify the result using the pure function from isolate-core.
    classify_result(exited_ok, timed_out, output_exists).map_err(|e| {
        let _ = std::fs::remove_dir_all(&tmp_dir);
        e.to_string()
    })?;

    // Read the output PDF and return as base64 FileContent.
    let pdf_bytes = std::fs::read(&plan.expected_output).map_err(|e| {
        let _ = std::fs::remove_dir_all(&tmp_dir);
        format!("Failed to read converted PDF: {}", e)
    })?;

    // Clean up tmpfs working directory.
    let _ = std::fs::remove_dir_all(&tmp_dir);

    let pdf_name = plan
        .expected_output
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("output.pdf")
        .to_string();

    Ok(FileContent {
        info: FileInfo {
            name: pdf_name,
            category: "pdf".to_string(),
            size: pdf_bytes.len() as u64,
            extension: "pdf".to_string(),
            mime_type: "application/pdf".to_string(),
        },
        content: base64_encode(&pdf_bytes),
        is_base64: true,
    })
}

/// Tauri command: list all entries in the loaded ZIP archive.
///
/// Fully parses the archive and returns the flat entry list. The frontend uses
/// `build_tree` logic to render the navigable tree. Returns a descriptive error
/// if the file cannot be parsed as a valid ZIP (Req 4.4).
#[tauri::command]
fn list_archive(state: State<ViewerState>) -> Result<Vec<ArchiveEntry>, String> {
    let guard = state.file_path.lock().map_err(|e| e.to_string())?;
    let file_path = guard
        .as_ref()
        .ok_or_else(|| "No file loaded".to_string())?
        .clone();
    drop(guard);

    let file = std::fs::File::open(&file_path)
        .map_err(|e| format!("Cannot open archive file: {}", e))?;

    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| format!("Cannot parse ZIP archive: {}", e))?;

    let mut entries = Vec::with_capacity(archive.len());

    for i in 0..archive.len() {
        let entry = archive.by_index(i).map_err(|e| {
            format!("Cannot read archive entry at index {}: {}", i, e)
        })?;

        let path = entry.name().to_string();
        let is_dir = entry.is_dir();
        let size = entry.size();

        let name = path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or(&path)
            .to_string();

        entries.push(ArchiveEntry {
            index: i,
            path,
            name,
            size,
            is_dir,
        });
    }

    Ok(entries)
}

/// Tauri command: extract a single archive entry by index and return its content.
///
/// Extracts exactly the entry at `index` into a tmpfs directory, categorizes it,
/// and returns the content as `FileContent`. Non-previewable categories return an
/// unsupported-preview marker (Req 4.5).
#[tauri::command]
fn preview_archive_entry(state: State<ViewerState>, index: usize) -> Result<FileContent, String> {
    let guard = state.file_path.lock().map_err(|e| e.to_string())?;
    let file_path = guard
        .as_ref()
        .ok_or_else(|| "No file loaded".to_string())?
        .clone();
    drop(guard);

    let file = std::fs::File::open(&file_path)
        .map_err(|e| format!("Cannot open archive file: {}", e))?;

    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| format!("Cannot parse ZIP archive: {}", e))?;

    let mut entry = archive.by_index(index).map_err(|e| {
        format!("Cannot read archive entry at index {}: {}", index, e)
    })?;

    if entry.is_dir() {
        return Err("Cannot preview a directory entry".to_string());
    }

    let entry_name = entry.name().to_string();
    let extension = Path::new(&entry_name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    let category = categorize(&extension);

    // For non-previewable categories, return an unsupported-preview marker
    match category {
        "archive" | "office" | "opendocument" | "unknown" => {
            let leaf_name = entry_name
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or(&entry_name)
                .to_string();
            return Ok(FileContent {
                info: FileInfo {
                    name: leaf_name,
                    category: "unsupported".to_string(),
                    size: entry.size(),
                    extension,
                    mime_type: "application/octet-stream".to_string(),
                },
                content: String::new(),
                is_base64: false,
            });
        }
        _ => {}
    }

    // Refuse zip bombs before allocating or writing anything.
    let limits = isolate_core::archive::ExtractLimits::from_env();
    isolate_core::archive::check_entry(entry.size(), entry.compressed_size(), &limits)
        .map_err(|e| e.to_string())?;

    // Extract entry to tmpfs
    let tmp_dir = PathBuf::from("/tmp");
    let extract_dir = tmp_dir.join(format!("isolate-preview-{}", std::process::id()));
    std::fs::create_dir_all(&extract_dir)
        .map_err(|e| format!("Failed to create extraction dir: {}", e))?;

    let leaf_name = entry_name
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or(&entry_name)
        .to_string();

    let extract_path = extract_dir.join(&leaf_name);

    // Read the entry content
    let declared = entry.size();
    let buf = isolate_core::archive::read_entry_capped(&mut entry, declared, &limits)
        .map_err(|e| {
            let _ = std::fs::remove_dir_all(&extract_dir);
            e.to_string()
        })?;

    // Write to tmpfs for consistent handling
    std::fs::write(&extract_path, &buf)
        .map_err(|e| format!("Failed to write extracted file: {}", e))?;

    let size = buf.len() as u64;
    let mime = mime_type(&extension).to_string();

    // Build FileContent based on category
    let file_content = if category == "text" {
        match String::from_utf8(buf) {
            Ok(text) => FileContent {
                info: FileInfo {
                    name: leaf_name,
                    category: category.to_string(),
                    size,
                    extension,
                    mime_type: mime,
                },
                content: text,
                is_base64: false,
            },
            Err(e) => {
                let bytes = e.into_bytes();
                FileContent {
                    info: FileInfo {
                        name: leaf_name,
                        category: category.to_string(),
                        size,
                        extension,
                        mime_type: mime,
                    },
                    content: base64_encode(&bytes),
                    is_base64: true,
                }
            }
        }
    } else {
        // pdf, image, multimedia — base64-encode
        FileContent {
            info: FileInfo {
                name: leaf_name,
                category: category.to_string(),
                size,
                extension,
                mime_type: mime,
            },
            content: base64_encode(&buf),
            is_base64: true,
        }
    };

    // Clean up extracted file
    let _ = std::fs::remove_file(&extract_path);
    let _ = std::fs::remove_dir(&extract_dir);

    Ok(file_content)
}

/// Tauri command: open a file in a new sandboxed viewing session.
///
/// This command is ONLY available in launcher mode (unsandboxed). It locates the
/// `isolate` CLI binary and spawns `isolate -view <path>`, which handles sandbox
/// setup and session creation. This is safe because the launcher runs on the host
/// (not inside a sandbox) and only shows Isolate's own UI.
#[tauri::command]
fn open_file_in_session(path: String) -> Result<String, String> {
    // Safety check: only allow in launcher mode
    if !is_launcher_mode() {
        return Err("open_file_in_session is only available in launcher mode".to_string());
    }

    // Canonicalize so the CLI always receives an absolute path. A path such as
    // "--insecure" can then never be parsed as a command-line flag.
    let path = std::fs::canonicalize(&path)
        .map_err(|_| format!("File not found: {}", path))?
        .to_string_lossy()
        .into_owned();

    // Locate the `isolate` CLI binary (same search strategy as find_viewer_binary)
    let cli_bin = find_cli_binary()
        .ok_or_else(|| "Could not locate the 'isolate' CLI binary. Ensure it is built and on PATH.".to_string())?;

    // Spawn `isolate -view <path>` which handles sandbox + session creation
    std::process::Command::new(&cli_bin)
        .arg("-view")
        .arg(&path)
        .spawn()
        .map_err(|e| format!("Failed to spawn isolate -view: {}", e))?;

    Ok(format!("Opening {} in a new session", path))
}

/// Locate the `isolate` CLI binary on the system.
///
/// Search order:
/// 1. `ISOLATE_CLI_BIN` environment variable (explicit override)
/// 2. Same directory as the current executable
/// 3. Cargo target directories (for development)
/// 4. `isolate` on PATH
fn find_cli_binary() -> Option<PathBuf> {
    // 1. Explicit override
    if let Ok(path) = std::env::var("ISOLATE_CLI_BIN") {
        let p = PathBuf::from(&path);
        if p.exists() {
            return Some(p);
        }
    }

    // 2. Same directory as the current executable
    if let Ok(current_exe) = std::env::current_exe() {
        if let Some(dir) = current_exe.parent() {
            let candidate = dir.join("isolate");
            if candidate.exists() {
                return Some(candidate);
            }
        }
    }

    // 3. Development: look in target/debug and target/release
    for profile in &["debug", "release"] {
        let candidate = PathBuf::from(format!("target/{}/isolate", profile));
        if candidate.exists() {
            return candidate.canonicalize().ok();
        }
    }

    // 4. PATH lookup
    if let Ok(output) = std::process::Command::new("which")
        .arg("isolate")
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

/// Debug command: forwards WebView console messages to stderr.
/// Only active when ISOLATE_DEBUG is set (no IPC surface in production).
#[tauri::command]
fn debug_log(message: String) {
    eprintln!("[viewer-console] {}", message);
}

pub fn run() {
    let launcher_mode = is_launcher_mode();
    let file_path = if launcher_mode {
        None // Launcher mode does not load a file
    } else {
        determine_file_path()
    };

    if !launcher_mode && file_path.is_none() {
        eprintln!("[isolate-viewer] No file specified. Set ISOLATE_FILE or pass a path argument.");
    }

    let debug_mode = std::env::var("ISOLATE_DEBUG").map(|v| v == "1").unwrap_or(false);

    let mut builder = tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(ViewerState {
            file_path: Mutex::new(file_path),
        });

    // Register handlers — debug_log only in debug mode to keep IPC minimal.
    // open_file_in_session is always registered but self-guards against non-launcher use.
    if debug_mode {
        builder = builder.invoke_handler(tauri::generate_handler![
            get_file_info,
            load_file,
            convert_office,
            list_archive,
            preview_archive_entry,
            open_file_in_session,
            list_sessions,
            crash_session,
            debug_log
        ]);
    } else {
        builder = builder.invoke_handler(tauri::generate_handler![
            get_file_info,
            load_file,
            convert_office,
            list_archive,
            preview_archive_entry,
            open_file_in_session,
            list_sessions,
            crash_session
        ]);
    }

    builder
        .setup(move |app| {
            if let Some(window) = app.get_webview_window("main") {
                if launcher_mode {
                    // Launcher mode: set a distinct title
                    let _ = window.set_title("Isolate — Launcher");
                } else {
                    // Viewer mode: set the window title to include file name + session ID
                    let title = {
                        let state: State<ViewerState> = app.state();
                        let guard = state.file_path.lock().ok();
                        guard.and_then(|g| {
                            g.as_ref().and_then(|path| {
                                path.file_name()
                                    .and_then(|n| n.to_str())
                                    .map(|name| {
                                        let base = format!("Isolate — {}", name);
                                        // Append session ID if available (Req 5.2)
                                        match std::env::var("ISOLATE_SESSION_ID") {
                                            Ok(sid) if !sid.is_empty() => format!("{} [{}]", base, sid),
                                            _ => base,
                                        }
                                    })
                            })
                        })
                    };

                    if let Some(title) = title {
                        let _ = window.set_title(&title);
                    }
                }

                // In debug mode, inject a console bridge to forward logs to stderr.
                if debug_mode {
                    let _ = window.eval(
                        r#"
                        (function() {
                          const invoke = window.__TAURI__.core.invoke;
                          ['log', 'warn', 'error', 'info'].forEach(function(level) {
                            const orig = console[level];
                            console[level] = function(...args) {
                              try {
                                invoke('debug_log', { message: '[' + level + '] ' + args.map(String).join(' ') });
                              } catch (e) {}
                              orig.apply(console, args);
                            };
                          });
                          window.addEventListener('error', function(e) {
                            try { invoke('debug_log', { message: '[uncaught] ' + e.message + ' @ ' + e.filename + ':' + e.lineno }); } catch (_) {}
                          });
                          window.addEventListener('unhandledrejection', function(e) {
                            try { invoke('debug_log', { message: '[promise] ' + String(e.reason) }); } catch (_) {}
                          });
                        })();
                        "#,
                    );
                }

                // In launcher mode, inject a global flag so the frontend can detect it.
                if launcher_mode {
                    let _ = window.eval("window.__ISOLATE_LAUNCHER__ = true;");
                }
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Isolate Viewer");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_categorize() {
        assert_eq!(categorize("txt"), "text");
        assert_eq!(categorize("pdf"), "pdf");
        assert_eq!(categorize("png"), "image");
        assert_eq!(categorize("docx"), "office");
        assert_eq!(categorize("mp4"), "multimedia");
        assert_eq!(categorize("zip"), "archive");
        assert_eq!(categorize("xyz"), "unknown");
    }

    #[test]
    fn test_base64_encode() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foob"), "Zm9vYg==");
        assert_eq!(base64_encode(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn test_base64_encode_binary() {
        // Standard test vector
        assert_eq!(base64_encode(&[0xff, 0xfe, 0xfd]), "//79");
        assert_eq!(base64_encode(&[0x00, 0x00, 0x00]), "AAAA");
    }

    #[test]
    fn test_mime_type() {
        assert_eq!(mime_type("png"), "image/png");
        assert_eq!(mime_type("jpg"), "image/jpeg");
        assert_eq!(mime_type("jpeg"), "image/jpeg");
        assert_eq!(mime_type("svg"), "image/svg+xml");
        assert_eq!(mime_type("pdf"), "application/pdf");
        assert_eq!(mime_type("mp4"), "video/mp4");
        assert_eq!(mime_type("mp3"), "audio/mpeg");
        assert_eq!(mime_type("xyz"), "application/octet-stream");
    }
}
