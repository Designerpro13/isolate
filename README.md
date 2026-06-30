# Isolate

A secure, disposable, read-only file viewer for untrusted files.

Isolate opens files (email attachments, downloads, etc.) inside a sandboxed environment with:
- **No network access** — prevents data exfiltration
- **No write access** — file is mounted read-only
- **No persistence** — sandbox is destroyed after viewing
- **Process isolation** — isolated PID/IPC/UTS namespaces

> **Status:** In active development — 5 of 12 tasks complete. Text, PDF, and image
> viewing work end-to-end inside the bubblewrap sandbox. See [PROGRESS.md](PROGRESS.md)
> for the full breakdown and what's next.

## Installation

### Prerequisites

- **Rust** (1.70+) and `cargo-tauri` 2.x (`cargo install tauri-cli --version "^2"`)
- **Bubblewrap** (Linux): `sudo apt install bubblewrap`
- **WebKitGTK / GTK3** (Tauri runtime): `sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev`
- **LibreOffice** (for Office documents — Task 6): `sudo apt install libreoffice`
- **ClamAV** (optional, for v1.5 AV scanning): `sudo apt install clamav`

### Build & Test

```bash
cd isolate
cargo build      # builds isolate CLI, core library, and the Tauri viewer
cargo test       # 35 tests (sandbox isolation, session lifecycle, rendering)
```

## Usage

```bash
# Open a file in the secure viewer
./target/debug/isolate -view ./document.pdf

# List active sessions (ID, file, PID, status, uptime, sandbox backend)
./target/debug/isolate -list

# Destroy a viewing session (by ID, filename, or PID)
./target/debug/isolate -crash <session-id>

# Open the GUI launcher (drag-and-drop) — STUB, Task 9
./target/debug/isolate -new

# Verbose / debug
./target/debug/isolate -v -view ./file.pdf
ISOLATE_DEBUG=1 ./target/debug/isolate -view ./file.pdf   # forwards WebView console to stderr
```

## Supported File Types

| Category | Extensions | Status |
|----------|-----------|--------|
| Plain Text | .txt, .md, .csv, .json, .xml, .yaml, .py, .rs, .js, .html, ... |   Working |
| PDF | .pdf |   Working |
| Images | .png, .jpg, .gif, .svg, .webp, .bmp, .ico, .tiff |   Working |
| MS Office | .doc, .docx, .xls, .xlsx, .ppt, .pptx |  [ToDo]Task 6 |
| OpenDocument | .odt, .ods, .odp |  [ToDo]Task 6 |
| Multimedia | .mp4, .webm, .mp3, .ogg, .wav, .flac |  [ToDo]Task 7 |
| Archives | .zip, .tar, .gz, .7z, .rar |  [ToDo]Task 7 |

## Architecture

```
Host System
├── isolate CLI (argument parsing, session management)
├── Session Manager (tracks active viewers)
└── Sandbox Boundary ═══════════════════════════
    ├── Bubblewrap (Linux) / sandbox-exec (macOS — Task 10)
    ├── LibreOffice Headless (document conversion — Task 6)
    └── Tauri Viewer (webview rendering)
        ├── pdf.js (PDF)              [YES]  vendored, offline
        ├── image renderer            [YES]
        └── HTML5 media / ZIP tree     [ToDo]Task 7
```

## v1.5 Features (Planned — Task 11)

- **AV Scanning**: Scan files via ClamAV (local) or VirusTotal (API upload)
- Triggered explicitly from the viewer UI
- Scanning runs on the host, viewer remains sandboxed

## License

MIT
