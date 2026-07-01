// Isolate Viewer — frontend orchestrator.
//
// Loads the file via the Tauri `load_file` IPC command (the only data access
// available to the webview) and routes it to the appropriate renderer.

import { PdfRenderer } from "./pdf-renderer.js";
import { ImageRenderer } from "./image-renderer.js";
import { MultimediaRenderer } from "./multimedia-renderer.js";

const { invoke } = window.__TAURI__.core;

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

/** Update the toolbar with file metadata. */
function updateToolbar(info) {
  els.fileName.textContent = info.name;
  els.fileName.title = info.name;
  els.fileBadge.textContent = info.category;
  els.fileMeta.textContent = formatSize(info.size);
}

/** Show zoom controls and wire them to the active renderer. */
function enableZoomControls() {
  els.zoomControls.classList.remove("hidden");
}

/** Show page navigation controls (PDF only). */
function enablePageControls() {
  els.pageControls.classList.remove("hidden");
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

/** Set up keyboard shortcuts. */
function setupKeyboardShortcuts() {
  window.addEventListener("keydown", (e) => {
    // Zoom shortcuts (Ctrl/Cmd + +/-/0)
    if ((e.ctrlKey || e.metaKey) && activeRenderer) {
      if (e.key === "+" || e.key === "=") {
        e.preventDefault();
        activeRenderer.zoomIn?.();
      } else if (e.key === "-") {
        e.preventDefault();
        activeRenderer.zoomOut?.();
      } else if (e.key === "0") {
        e.preventDefault();
        activeRenderer.resetZoom?.();
      }
    }

    // Page navigation (arrow keys for PDF)
    if (activeRenderer && activeRenderer.nextPage) {
      if (e.key === "ArrowRight" || e.key === "PageDown") {
        activeRenderer.nextPage();
      } else if (e.key === "ArrowLeft" || e.key === "PageUp") {
        activeRenderer.prevPage();
      }
    }
  });
}

/** Main entry point. */
async function main() {
  setupKeyboardShortcuts();

  try {
    const data = await invoke("load_file");
    const { info, content, is_base64 } = data;

    updateToolbar(info);

    // Hide loading, show viewer
    els.loading.classList.add("hidden");
    els.viewer.classList.remove("hidden");

    // Route to the appropriate renderer
    switch (info.category) {
      case "text":
        if (is_base64) {
          renderText("[Binary file — cannot display as text]");
        } else {
          renderText(content);
        }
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

      default:
        // office, archive — implemented in later tasks
        renderPlaceholder(info.category);
        break;
    }
  } catch (err) {
    showError("Failed to load file", String(err));
  }
}

window.addEventListener("DOMContentLoaded", main);
