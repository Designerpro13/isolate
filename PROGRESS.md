# Isolate — Development Progress

A secure, disposable, read-only file viewer for untrusted files (email attachments, downloads).
This document tracks implementation progress against the 12-task plan.

Last updated: 2026-06-30

---

## Status Overview

| # | Task | Status |
|---|------|--------|
| 1 | Project Scaffolding & CLI Argument Parsing | ✅ Done |
| 2 | Session Manager — Lifecycle Tracking | ✅ Done |
| 3 | Bubblewrap Sandbox Orchestration (Linux) | ✅ Done |
| 4 | Tauri Viewer Shell — Basic Window & File Loading | ✅ Done |
| 5 | Document Rendering — PDF & Images | ✅ Done |
| 6 | Document Rendering — MS Office via LibreOffice | ⬜ Not started |
| 7 | Document Rendering — Multimedia & ZIP Viewer | ⬜ Not started |
| 8 | Viewer Polish — Copy, Toolbar, Keyboard Shortcuts | ⬜ Not started |
| 9 | GUI Launcher (`isolate -new`) — Drag-and-Drop | ⬜ Not started |
| 10 | macOS Sandbox Backend (Pluggable) | ⬜ Not started |
| 11 | AV Scanning — ClamAV & VirusTotal (v1.5) | ⬜ Not started |
| 12 | End-to-End Integration, Error Handling & Packaging | ⬜ Not started |

**Progress: 5 / 12 tasks complete.**

Tests: **35 passing** (31 in `isolate-core`, 4 in `isolate-viewer`).

---

## Architecture (current)

```
Host System
├── isolate CLI (isolate-cli)         → arg parsing, command dispatch
├── isolate-core (library)
│   ├── commands.rs    → view / crash / new / list handlers
│   ├── session.rs     → SessionManager (JSON persistence, lifecycle)
│   ├── sandbox/       → Sandbox trait + BwrapSandbox + NoopSandbox fallback
│   ├── viewer.rs      → locates viewer binary, builds sandbox launch config
│   ├── filetype.rs    → FileCategory detection by extension
│   ├── config.rs      → ~/.config/isolate/config.toml
│   └── error.rs       → IsolateError types
│
└── Sandbox boundary (bubblewrap) ═══════════════
    └── isolate-viewer (Tauri v2)
        ├── src/lib.rs           → IPC: load_file, get_file_info (+ debug_log)
        └── frontend/
            ├── main.js          → orchestrator, routes by category
            ├── pdf-renderer.js  → pdf.js (vendored, offline)
            ├── image-renderer.js→ data-URL images + zoom
            └── vendor/pdfjs/    → pdf.js 4.10.38 (offline copy)
```

---

## What Works Today

### CLI commands
```bash
isolate -view <file>     # Launch sandboxed viewer for a file
isolate -list            # List active sessions (ID, file, PID, status, uptime, backend)
isolate -crash <id>      # Destroy a session by ID / filename / PID
isolate -new             # GUI launcher (STUB — Task 9)
isolate -v ...           # Verbose mode (global flag)
```

### Security guarantees (verified by integration tests)
- **Read-only file access** — target file mounted via `--ro-bind`; writes fail.
- **No network** — `--unshare-net`; sandbox hostname forced to `isolate`.
- **Process isolation** — `--unshare-pid/ipc/uts`; only 2–4 PIDs visible inside.
- **No persistence** — tmpfs `/tmp` and `/run`; nothing written to host.

### Rendering
- **Plain text** — UTF-8 with monospace, selectable.
- **PDF** — pdf.js multi-page canvas + selectable text layer, zoom, page nav.
- **Images** — PNG/JPG/GIF/SVG/WebP/BMP/etc. with zoom and checkered transparency bg.

### Verified end-to-end
- `isolate -view doc.pdf` opens a sandboxed window, renders the PDF
  (`RENDER_OK pdf pages=1` confirmed via the `ISOLATE_DEBUG` console bridge,
  observed from **inside** the bwrap sandbox).
- Viewer **persists** after the CLI returns to the prompt.
- `isolate -list` shows it running; `isolate -crash <id>` terminates it.

---

## Key Design Decisions

- **Why bubblewrap over Docker?** Unprivileged, daemonless, instant startup,
  minimal attack surface. Used by Flatpak. (macOS will use `sandbox-exec` — Task 10.)
- **Why Tauri v2?** ~600 KB vs Electron's 100 MB+, granular IPC capabilities,
  WebView isolation. The viewer exposes only `load_file`/`get_file_info` — no
  fs-write, no network, no shell to the frontend.
- **Why vendor pdf.js?** The sandbox has no network, so pdf.js and its worker
  are bundled locally under `frontend/vendor/pdfjs/`.
- **`die_with_parent` flag** — Default `true` (no orphan sandboxes). The detached
  viewer sets it `false` so the window survives after `isolate -view` exits
  (cleanup handled by the session manager + `isolate -crash`).
- **vs. Dangerzone** — Dangerzone flattens docs to pixel-only PDFs (no copy, no
  selection, no interactivity). Isolate keeps interactive, selectable, zoomable
  rendering while still isolating the untrusted file.

---

## How to Build & Run

```bash
cd isolate
cargo build                       # builds CLI, core, and viewer
cargo test                        # runs all 35 tests

# Launch the viewer on a file
./target/debug/isolate -view /path/to/file.pdf

# Debug rendering (forwards WebView console to stderr)
ISOLATE_DEBUG=1 ./target/debug/isolate -view file.pdf
```

### Dependencies present in this environment
- Rust toolchain, `cargo-tauri` 2.11.4
- `bubblewrap` 0.9.0 (`/usr/bin/bwrap`)
- `libreoffice` 26.2 (for Task 6)
- `libwebkit2gtk-4.1`, `libgtk-3` (Tauri runtime)
- Node 21 / npm 10 (available; not currently required for the build)

---

## Next Up — Task 6: MS Office via LibreOffice Headless

**Goal:** Render `.docx/.xlsx/.pptx/.doc/.xls/.ppt` and OpenDocument formats.

**Planned approach (design already scoped):**
- Add a `convert_office` Tauri command in `isolate-viewer/src/lib.rs` that runs
  `libreoffice --headless --convert-to pdf --outdir <tmp> <preset-file>` on the
  file from `ViewerState` (JS cannot pass arbitrary args → safe).
- Conversion runs **inside** the sandbox (LibreOffice parses the untrusted doc in
  isolation). Output PDF goes to tmpfs `/tmp`.
- `HOME` must point to a writable tmpfs dir for the LibreOffice profile.
- Frontend: for `office`/`opendocument` category, show a "Converting with
  LibreOffice…" spinner, call `convert_office`, then render the returned PDF
  through the existing `PdfRenderer`.
- Handle errors: LibreOffice missing, conversion timeout, empty output.

**Verification plan:** create a sample `.docx` with headings/image, confirm
`RENDER_OK pdf` after conversion; confirm the original file remains unmodified.

---

## Remaining Tasks (7–12) — summary

- **7. Multimedia & ZIP** — HTML5 `<video>`/`<audio>`; ZIP tree view via the
  `zip` crate with per-entry preview into tmpfs.
- **8. Viewer polish** — copy-to-clipboard, refined toolbar, full keyboard
  shortcuts, session ID in title bar.
- **9. GUI launcher** — `isolate -new` drag-and-drop window + active session list
  with crash buttons + file picker.
- **10. macOS backend** — `SandboxExecBackend` with an SBPL profile mirroring the
  bwrap guarantees; runtime platform detection.
- **11. AV scanning (v1.5)** — toolbar "Scan" → ClamAV (local) or VirusTotal
  (API). Runs on the **host**, not in the sandbox. API key in `config.toml`.
- **12. Packaging** — dependency checks, install script, man page, `.deb`/`.rpm`,
  session auto-cleanup on timeout.

---

## Git History

```
1bc5bfe feat(viewer): PDF & image rendering with zoom controls
9d8050e feat(viewer): Tauri v2 shell with sandboxed file loading
3596c71 chore: add Cargo.lock
f9390c4 chore: add .gitignore
66445ff feat(sandbox): bubblewrap orchestration with full namespace isolation
7f5fc6c feat(core): session manager — lifecycle tracking with JSON persistence
f1c52fe feat(cli): argument parsing with clap — view, crash, new, list commands
9502534 feat: project scaffolding — Cargo workspace with cli, core, viewer crates
```
