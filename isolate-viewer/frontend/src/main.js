// Isolate Viewer — frontend orchestrator.
//
// Loads the file via the Tauri `load_file` IPC command (the only data access
// available to the webview) and routes it to the appropriate renderer.

import { PdfRenderer } from "./pdf-renderer.js";
import { ImageRenderer } from "./image-renderer.js";
import { MultimediaRenderer } from "./multimedia-renderer.js";
import { ArchiveRenderer } from "./archive-renderer.js";

const { invoke } = window.__TAURI__.core;

// Tauri clipboard-manager plugin API
const clipboard = window.__TAURI__.clipboardManager;

const els = {
  fileName: document.getElementById("file-name"),
  fileBadge: document.getElementById("file-badge"),
  fileMeta: document.getElementById("file-meta"),
  loading: document.getElementById("loading"),
  viewer: document.getElementById("viewer"),
  error: document.getElementById("error"),
  zoomControls: document.getElementById("zoom-controls"),
  zoomLevel: document.getElementById("zoom-level"),
  zoomIn: document.getElementById("zoom-in"),
  zoomOut: document.getElementById("zoom-out"),
  zoomReset: document.getElementById("zoom-reset"),
  pageControls: document.getElementById("page-controls"),
  pageInfo: document.getElementById("page-info"),
  pagePrev: document.getElementById("page-prev"),
  pageNext: document.getElementById("page-next"),
  copyControls: document.getElementById("copy-controls"),
  copyBtn: document.getElementById("copy-btn"),
};

// Active renderer (set based on file category)
let activeRenderer = null;

/** Format a byte count into a human-readable string. */
function formatSize(bytes) {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024)
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

/** Show an error message in the UI. */
function showError(title, message) {
  els.loading.classList.add("hidden");
  els.viewer.classList.add("hidden");
  els.error.classList.remove("hidden");
  els.error.innerHTML = `
    <h2>⚠ ${escapeHtml(title)}</h2>
    <p>${escapeHtml(message)}</p>
  `;
}

/** Escape HTML special characters to prevent injection. */
function escapeHtml(str) {
  const div = document.createElement("div");
  div.textContent = str;
  return div.innerHTML;
}

/** Render plain text content. */
function renderText(content) {
  const pre = document.createElement("div");
  pre.className = "text-view";
  pre.textContent = content;
  els.viewer.innerHTML = "";
  els.viewer.className = "viewer";
  els.viewer.appendChild(pre);
}

/** Render a placeholder for not-yet-implemented categories. */
function renderPlaceholder(category) {
  els.viewer.className = "viewer";
  els.viewer.innerHTML = `
    <div class="text-view" style="color: var(--text-dim); text-align: center; padding-top: 80px;">
      <p style="font-size: 16px; margin-bottom: 8px;">
        <strong>${escapeHtml(category)}</strong> rendering coming soon.
      </p>
      <p>This file category will be supported in an upcoming task.</p>
    </div>
  `;
}

/**
 * Show a conversion-in-progress indicator in the viewer area.
 * Returns the indicator element, or null if it cannot be created/appended (Req 2.5).
 */
function showConversionIndicator() {
  if (!els.viewer) {
    return null;
  }

  const indicator = document.createElement("div");
  indicator.className = "conversion-indicator";
  indicator.innerHTML = `
    <div class="spinner"></div>
    <p>Converting document to PDF…</p>
  `;

  try {
    els.viewer.innerHTML = "";
    els.viewer.className = "viewer";
    els.viewer.appendChild(indicator);
  } catch (e) {
    return null;
  }

  return indicator;
}

/** Remove the conversion indicator from the viewer. */
function removeConversionIndicator(indicator) {
  if (indicator && indicator.parentNode) {
    indicator.parentNode.removeChild(indicator);
  }
}

/**
 * Render an office/opendocument file by converting it to PDF via LibreOffice.
 * Shows a conversion indicator, calls the convert_office IPC, and routes
 * the resulting PDF to the existing PdfRenderer.
 */
async function renderOffice() {
  // Req 2.5: Show conversion indicator; abort if it cannot be displayed
  const indicator = showConversionIndicator();
  if (!indicator) {
    showError("Conversion failed", "Unable to display conversion indicator.");
    return;
  }

  try {
    // Req 2.1: Call convert_office IPC (takes no arguments)
    const result = await invoke("convert_office");

    // Remove the indicator on success
    removeConversionIndicator(indicator);

    // Req 2.4: Route the returned PDF to PdfRenderer
    await renderPdf(result.content);
    console.log(`RENDER_OK office->pdf pages=${activeRenderer.numPages}`);
  } catch (err) {
    // Remove the indicator on error
    removeConversionIndicator(indicator);

    // Display error via existing showError path
    showError("Conversion failed", String(err));
  }
}

/** Update the toolbar with file metadata. */
function updateToolbar(info) {
  els.fileName.textContent = info.name;
  els.fileName.title = info.name;
  els.fileBadge.textContent = info.category;
  els.fileMeta.textContent = formatSize(info.size);
}

/** Hide all toolbar controls (zoom, page, copy). Called before rendering. */
function hideAllControls() {
  els.zoomControls.classList.add("hidden");
  els.pageControls.classList.add("hidden");
  els.copyControls.classList.add("hidden");
}

/** Show zoom controls and wire them to the active renderer. */
function enableZoomControls() {
  els.zoomControls.classList.remove("hidden");
}

/** Show page navigation controls (PDF only). */
function enablePageControls() {
  els.pageControls.classList.remove("hidden");
}

/** Show copy controls (for text and pdf where content is selectable). */
function enableCopyControls() {
  els.copyControls.classList.remove("hidden");
}

/** Update the zoom level display. */
function updateZoomDisplay(scale) {
  els.zoomLevel.textContent = `${Math.round(scale * 100)}%`;
}

/** Update the page info display. */
function updatePageDisplay(current, total) {
  els.pageInfo.textContent = `${current} / ${total}`;
}

/** Render a PDF document. */
async function renderPdf(content) {
  const renderer = new PdfRenderer(els.viewer);
  activeRenderer = renderer;

  renderer.onStateChange = (state) => {
    updateZoomDisplay(state.scale);
    updatePageDisplay(state.currentPage, state.numPages);
  };

  await renderer.load(content);

  enableZoomControls();
  enablePageControls();
  enableCopyControls();

  els.zoomIn.onclick = () => renderer.zoomIn();
  els.zoomOut.onclick = () => renderer.zoomOut();
  els.zoomReset.onclick = () => renderer.resetZoom();
  els.pagePrev.onclick = () => renderer.prevPage();
  els.pageNext.onclick = () => renderer.nextPage();
}

/** Render an image. */
function renderImage(content, mimeType) {
  const renderer = new ImageRenderer(els.viewer);
  activeRenderer = renderer;

  renderer.onStateChange = (state) => {
    updateZoomDisplay(state.scale);
  };

  renderer.load(content, mimeType);

  enableZoomControls();

  els.zoomIn.onclick = () => renderer.zoomIn();
  els.zoomOut.onclick = () => renderer.zoomOut();
  els.zoomReset.onclick = () => renderer.resetZoom();
}

/** Render multimedia (audio/video). */
function renderMultimedia(content, mimeType) {
  const renderer = new MultimediaRenderer(els.viewer);
  activeRenderer = renderer;
  renderer.load(content, mimeType);
}

/** Render a ZIP archive tree with per-entry preview. */
async function renderArchive() {
  const renderer = new ArchiveRenderer(els.viewer);
  activeRenderer = renderer;
  await renderer.load();
}

/** Set up keyboard shortcuts. */
function setupKeyboardShortcuts() {
  window.addEventListener("keydown", (e) => {
    // Copy shortcut (Ctrl/Cmd+C): write selection to clipboard via Tauri plugin
    if ((e.ctrlKey || e.metaKey) && e.key === "c") {
      const selection = window.getSelection().toString();
      if (selection) {
        e.preventDefault();
        copyToClipboard(selection);
      }
      // If no selection, let the browser handle it (no-op)
      return;
    }

    // Zoom shortcuts (Ctrl/Cmd + +/-/0): only when renderer supports zoom
    if ((e.ctrlKey || e.metaKey) && activeRenderer) {
      if ((e.key === "+" || e.key === "=") && activeRenderer.zoomIn) {
        e.preventDefault();
        activeRenderer.zoomIn();
        return;
      } else if (e.key === "-" && activeRenderer.zoomOut) {
        e.preventDefault();
        activeRenderer.zoomOut();
        return;
      } else if (e.key === "0" && activeRenderer.resetZoom) {
        e.preventDefault();
        activeRenderer.resetZoom();
        return;
      }
    }

    // Page navigation (arrow keys / PageDown/Up): only when renderer supports pagination
    if (activeRenderer && activeRenderer.nextPage && activeRenderer.prevPage) {
      if (e.key === "ArrowRight" || e.key === "PageDown") {
        e.preventDefault();
        activeRenderer.nextPage();
      } else if (e.key === "ArrowLeft" || e.key === "PageUp") {
        e.preventDefault();
        activeRenderer.prevPage();
      }
    }
  });
}

/** Copy text to the system clipboard via the Tauri clipboard-manager plugin. */
async function copyToClipboard(text) {
  if (!text) return;
  try {
    await clipboard.writeText(text);
  } catch (err) {
    console.error("Clipboard write failed:", err);
  }
}

/** Set up the Copy toolbar button. */
function setupCopyButton() {
  if (els.copyBtn) {
    els.copyBtn.addEventListener("click", () => {
      const selection = window.getSelection().toString();
      if (selection) {
        copyToClipboard(selection);
      }
    });
  }
}

/** Render the launcher UI (drag-and-drop, file picker, session list). */
function renderLauncher() {
  // Hide loading, show viewer
  els.loading.classList.add("hidden");
  els.viewer.classList.remove("hidden");

  // Hide all toolbar controls — launcher doesn't need them
  hideAllControls();

  // Update toolbar for launcher mode
  els.fileName.textContent = "Isolate Launcher";
  els.fileBadge.textContent = "";
  els.fileMeta.textContent = "";

  // Hide the sandbox indicator — launcher runs unsandboxed (it shows no untrusted content)
  const secureIndicator = document.querySelector(".secure-indicator");
  if (secureIndicator) {
    secureIndicator.style.display = "none";
  }

  // Render a basic launcher placeholder UI
  els.viewer.className = "viewer launcher-view";
  els.viewer.innerHTML = `
    <div class="launcher-container">
      <div class="launcher-header">
        <h1>Isolate</h1>
        <p class="launcher-subtitle">Secure, disposable file viewer</p>
      </div>

      <div class="launcher-drop-zone" id="launcher-drop-zone">
        <div class="drop-icon">📂</div>
        <p class="drop-text">Drop a file here to open it securely</p>
        <p class="drop-hint">or use the file picker below</p>
      </div>

      <div class="launcher-actions">
        <button class="launcher-btn" id="launcher-pick-file">Open File…</button>
      </div>

      <div class="launcher-sessions">
        <h2>Active Sessions</h2>
        <div id="session-list" class="session-list">
          <p class="session-empty">Loading sessions…</p>
        </div>
      </div>
    </div>
  `;

  // Wire drag-and-drop on the drop zone
  setupLauncherDropZone();

  // Wire file picker button
  setupLauncherFilePicker();

  // Load and render active sessions
  loadSessionList();

  // Set up periodic refresh every 5 seconds
  setInterval(loadSessionList, 5000);
}

/** Load and render the active session list from the backend. */
async function loadSessionList() {
  const sessionListEl = document.getElementById("session-list");
  if (!sessionListEl) return;

  try {
    const sessions = await invoke("list_sessions");

    if (sessions.length === 0) {
      sessionListEl.innerHTML = `<p class="session-empty">No active sessions</p>`;
      return;
    }

    sessionListEl.innerHTML = "";
    for (const session of sessions) {
      const row = document.createElement("div");
      row.className = "session-row";
      row.dataset.sessionId = session.id;

      const info = document.createElement("span");
      info.className = "session-info";
      info.textContent = `${session.id} \u2014 ${session.file_name}`;

      const crashBtn = document.createElement("button");
      crashBtn.className = "session-crash-btn";
      crashBtn.textContent = "Crash";
      crashBtn.addEventListener("click", () => crashSession(session.id, row));

      row.appendChild(info);
      row.appendChild(crashBtn);
      sessionListEl.appendChild(row);
    }
  } catch (err) {
    sessionListEl.innerHTML = `<p class="session-empty">Failed to load sessions</p>`;
    console.error("Failed to load sessions:", err);
  }
}

/** Crash a session and remove its row from the list. */
async function crashSession(id, rowEl) {
  try {
    await invoke("crash_session", { id });
    // Remove the row from the DOM
    if (rowEl && rowEl.parentNode) {
      rowEl.parentNode.removeChild(rowEl);
    }
    // If no rows left, show the empty message
    const sessionListEl = document.getElementById("session-list");
    if (sessionListEl && sessionListEl.children.length === 0) {
      sessionListEl.innerHTML = `<p class="session-empty">No active sessions</p>`;
    }
  } catch (err) {
    console.error(`Failed to crash session '${id}':`, err);
  }
}

/** Open a file in a new sandboxed session via the backend IPC command. */
async function openFileInSession(filePath) {
  if (!filePath) return;
  try {
    await invoke("open_file_in_session", { path: filePath });
  } catch (err) {
    console.error("Failed to open file in session:", err);
    // Show a brief error in the drop zone
    const dropZone = document.getElementById("launcher-drop-zone");
    if (dropZone) {
      const originalHTML = dropZone.innerHTML;
      dropZone.innerHTML = `<p class="drop-text" style="color: var(--error, #e74c3c);">⚠ ${escapeHtml(String(err))}</p>`;
      setTimeout(() => {
        dropZone.innerHTML = originalHTML;
      }, 3000);
    }
  }
}

/** Set up drag-and-drop event listeners on the launcher drop zone. */
function setupLauncherDropZone() {
  const dropZone = document.getElementById("launcher-drop-zone");
  if (!dropZone) return;

  // Use Tauri's drag-drop event listener for file paths from the OS
  // In Tauri v2 with withGlobalTauri, file drop events come through the
  // webview's native drag events with file paths available.
  dropZone.addEventListener("dragover", (e) => {
    e.preventDefault();
    e.stopPropagation();
    dropZone.classList.add("drag-over");
  });

  dropZone.addEventListener("dragenter", (e) => {
    e.preventDefault();
    e.stopPropagation();
    dropZone.classList.add("drag-over");
  });

  dropZone.addEventListener("dragleave", (e) => {
    e.preventDefault();
    e.stopPropagation();
    dropZone.classList.remove("drag-over");
  });

  dropZone.addEventListener("drop", async (e) => {
    e.preventDefault();
    e.stopPropagation();
    dropZone.classList.remove("drag-over");

    // In Tauri v2, file drops from the OS provide file paths via dataTransfer.files
    // but paths are only available through the Tauri drag-drop event system.
    // For webview file drops, we get File objects — extract paths if available.
    const files = e.dataTransfer?.files;
    if (files && files.length > 0) {
      for (let i = 0; i < files.length; i++) {
        const file = files[i];
        // Tauri webview exposes the native path on dropped files
        const path = file.path || file.name;
        if (path) {
          await openFileInSession(path);
        }
      }
    }
  });

  // Also listen for Tauri's onDragDropEvent if available (gives native file paths)
  if (window.__TAURI__?.event?.listen) {
    window.__TAURI__.event.listen("tauri://drag-drop", async (event) => {
      const paths = event.payload?.paths || [];
      for (const path of paths) {
        await openFileInSession(path);
      }
    });
  }
}

/** Set up the file picker button in the launcher. */
function setupLauncherFilePicker() {
  const pickBtn = document.getElementById("launcher-pick-file");
  if (!pickBtn) return;

  pickBtn.addEventListener("click", async () => {
    try {
      // Use Tauri's dialog plugin to open a file picker
      const dialog = window.__TAURI__?.dialog;
      if (!dialog) {
        console.error("Tauri dialog plugin not available");
        return;
      }

      const selected = await dialog.open({
        multiple: true,
        title: "Select a file to view securely",
      });

      if (selected) {
        // `selected` is a string (single file) or array (multiple files)
        const paths = Array.isArray(selected) ? selected : [selected];
        for (const path of paths) {
          if (path) {
            await openFileInSession(path);
          }
        }
      }
    } catch (err) {
      console.error("File picker error:", err);
    }
  });
}

/** Main entry point. */
async function main() {
  setupKeyboardShortcuts();
  setupCopyButton();

  // Check if we're in launcher mode (flag injected by the backend via window eval)
  if (window.__ISOLATE_LAUNCHER__) {
    renderLauncher();
    return;
  }

  try {
    const data = await invoke("load_file");
    const { info, content, is_base64 } = data;

    updateToolbar(info);

    // Hide loading, show viewer
    els.loading.classList.add("hidden");
    els.viewer.classList.remove("hidden");

    // Hide all controls before rendering; each renderer enables what it needs
    hideAllControls();

    // Route to the appropriate renderer
    switch (info.category) {
      case "text":
        if (is_base64) {
          renderText("[Binary file — cannot display as text]");
        } else {
          renderText(content);
        }
        enableCopyControls();
        break;

      case "pdf":
        await renderPdf(content);
        console.log(`RENDER_OK pdf pages=${activeRenderer.numPages}`);
        break;

      case "image":
        renderImage(content, info.mime_type);
        console.log(`RENDER_OK image mime=${info.mime_type}`);
        break;

      case "multimedia":
        renderMultimedia(content, info.mime_type);
        console.log(`RENDER_OK multimedia mime=${info.mime_type}`);
        break;

      case "office":
      case "opendocument":
        await renderOffice();
        break;

      case "archive":
        await renderArchive();
        console.log("RENDER_OK archive");
        break;

      default:
        renderPlaceholder(info.category);
        break;
    }
  } catch (err) {
    showError("Failed to load file", String(err));
  }
}

window.addEventListener("DOMContentLoaded", main);
