# Isolate

A secure, disposable, read-only file viewer for untrusted files.

Isolate opens files (email attachments, downloads, etc.) inside a sandboxed environment with:
- **No network access** — prevents data exfiltration
- **No write access** — file is mounted read-only
- **No persistence** — sandbox is destroyed after viewing
- **Process isolation** — isolated PID/IPC/UTS namespaces

## Installation

### Prerequisites

- **Rust** (1.70+)
- **Bubblewrap** (Linux): `sudo apt install bubblewrap`
- **LibreOffice** (for Office documents): `sudo apt install libreoffice`
- **ClamAV** (optional, for v1.5 AV scanning): `sudo apt install clamav`

### Build

```bash
cargo install --path isolate-cli
```

## Usage

```bash
# Open a file in the secure viewer
isolate -view ./document.pdf

# Open the GUI launcher (drag-and-drop)
isolate -new

# List active sessions
isolate -list

# Destroy a viewing session
isolate -crash <session-id>
```

## Supported File Types

| Category | Extensions |
|----------|-----------|
| Plain Text | .txt, .md, .csv, .json, .xml, .yaml, .py, .rs, .js, .html, ... |
| PDF | .pdf |
| Images | .png, .jpg, .gif, .svg, .webp, .bmp, .ico, .tiff |
| MS Office | .doc, .docx, .xls, .xlsx, .ppt, .pptx |
| OpenDocument | .odt, .ods, .odp |
| Multimedia | .mp4, .webm, .mp3, .ogg, .wav, .flac |
| Archives | .zip, .tar, .gz, .7z, .rar |

## Architecture

```
Host System
├── isolate CLI (argument parsing, session management)
├── Session Manager (tracks active viewers)
└── Sandbox Boundary ═══════════════════════════
    ├── Bubblewrap (Linux) / sandbox-exec (macOS)
    ├── LibreOffice Headless (document conversion)
    └── Tauri Viewer (webview rendering)
        ├── pdf.js (PDF)
        ├── mammoth.js (DOCX)
        ├── SheetJS (XLSX)
        └── HTML5 media (video/audio)
```

## v1.5 Features (Planned)

- **AV Scanning**: Scan files via ClamAV (local) or VirusTotal (API upload)
- Triggered explicitly from the viewer UI
- Scanning runs on the host, viewer remains sandboxed

## License

MIT
