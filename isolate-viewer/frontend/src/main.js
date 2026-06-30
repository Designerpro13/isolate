// Isolate Viewer — frontend logic.
//
// Loads the file via the Tauri `load_file` IPC command (the only data access
// available to the webview) and renders it according to its category.

const { invoke } = window.__TAURI__.core;

const els = {
  fileName: document.getElementById("file-name"),
  fileBadge: document.getElementById("file-badge"),
  fileMeta: document.getElementById("file-meta"),
  loading: document.getElementById("loading"),
  viewer: document.getElementById("viewer"),
  error: document.getElementById("error"),
};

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
  els.viewer.appendChild(pre);
}

/** Render a placeholder for not-yet-implemented categories. */
function renderPlaceholder(category) {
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

/** Main entry point. */
async function main() {
  try {
    const data = await invoke("load_file");
    const { info, content, is_base64 } = data;

    updateToolbar(info);

    // Hide loading, show viewer
    els.loading.classList.add("hidden");
    els.viewer.classList.remove("hidden");

    // Render based on category
    switch (info.category) {
      case "text":
        if (is_base64) {
          renderText("[Binary file — cannot display as text]");
        } else {
          renderText(content);
        }
        break;
      default:
        // PDF, image, office, multimedia, archive — implemented in later tasks
        renderPlaceholder(info.category);
        break;
    }
  } catch (err) {
    showError("Failed to load file", String(err));
  }
}

window.addEventListener("DOMContentLoaded", main);
