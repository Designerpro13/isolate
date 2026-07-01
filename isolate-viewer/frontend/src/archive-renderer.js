// Archive renderer — displays ZIP archive entries as a navigable tree with
// per-entry preview. Calls `list_archive` for the flat entry list, builds
// the tree client-side, and on selection calls `preview_archive_entry`.

const { invoke } = window.__TAURI__.core;

export class ArchiveRenderer {
  constructor(container) {
    this.container = container;
    this.entries = [];
    this.previewArea = null;
  }

  /** Load the archive entry list and render the tree. */
  async load() {
    this.container.innerHTML = "";
    this.container.className = "viewer archive-view";

    try {
      this.entries = await invoke("list_archive");
      const tree = this._buildTree(this.entries);
      this._render(tree);
    } catch (err) {
      this._showError("Failed to load archive", String(err));
    }
  }

  /**
   * Build a hierarchical tree from the flat entry list.
   * Mirrors the Rust `build_tree` logic: splits paths on `/`, creates
   * synthetic directory nodes for intermediate segments, sorts directories
   * first then alphabetically.
   */
  _buildTree(entries) {
    const root = { name: "", entry: null, children: [] };

    for (const entry of entries) {
      const parts = entry.path
        .split("/")
        .filter((s) => s.length > 0);

      if (parts.length === 0) continue;
      this._insertEntry(root, parts, entry);
    }

    this._sortTree(root);
    return root;
  }

  _insertEntry(node, parts, entry) {
    if (parts.length === 0) return;

    const segment = parts[0];
    const remaining = parts.slice(1);

    let child = node.children.find((c) => c.name === segment);
    if (!child) {
      child = { name: segment, entry: null, children: [] };
      node.children.push(child);
    }

    if (remaining.length === 0) {
      child.entry = entry;
    } else {
      this._insertEntry(child, remaining, entry);
    }
  }

  _sortTree(node) {
    node.children.sort((a, b) => {
      const aIsDir = a.entry ? a.entry.is_dir : true;
      const bIsDir = b.entry ? b.entry.is_dir : true;
      if (bIsDir !== aIsDir) return bIsDir ? 1 : -1;
      return a.name.localeCompare(b.name);
    });
    for (const child of node.children) {
      this._sortTree(child);
    }
  }

  /** Render the full archive view: tree panel + preview panel. */
  _render(tree) {
    const layout = document.createElement("div");
    layout.className = "archive-layout";

    // Tree panel
    const treePanel = document.createElement("div");
    treePanel.className = "archive-tree-panel";

    const treeEl = document.createElement("ul");
    treeEl.className = "archive-tree";
    for (const child of tree.children) {
      treeEl.appendChild(this._renderNode(child));
    }
    treePanel.appendChild(treeEl);

    // Preview panel
    this.previewArea = document.createElement("div");
    this.previewArea.className = "archive-preview-panel";
    this.previewArea.innerHTML = `
      <div class="archive-preview-placeholder">
        <p>Select an entry to preview</p>
      </div>`;

    layout.appendChild(treePanel);
    layout.appendChild(this.previewArea);
    this.container.appendChild(layout);
  }

  /** Render a single tree node (recursive). */
  _renderNode(node) {
    const li = document.createElement("li");
    const isDir = node.entry ? node.entry.is_dir : node.children.length > 0;

    const row = document.createElement("div");
    row.className = "archive-entry-row";

    if (isDir) {
      // Directory node
      const toggle = document.createElement("span");
      toggle.className = "archive-toggle";
      toggle.textContent = "▶";

      const name = document.createElement("span");
      name.className = "archive-entry-name archive-dir-name";
      name.textContent = node.name;

      row.appendChild(toggle);
      row.appendChild(name);
      li.appendChild(row);

      // Children (initially collapsed)
      const childrenUl = document.createElement("ul");
      childrenUl.className = "archive-tree archive-tree-collapsed";
      for (const child of node.children) {
        childrenUl.appendChild(this._renderNode(child));
      }
      li.appendChild(childrenUl);

      // Toggle expand/collapse
      row.addEventListener("click", () => {
        const collapsed = childrenUl.classList.toggle("archive-tree-collapsed");
        toggle.textContent = collapsed ? "▶" : "▼";
      });
    } else {
      // File node
      const icon = document.createElement("span");
      icon.className = "archive-file-icon";
      icon.textContent = "📄";

      const name = document.createElement("span");
      name.className = "archive-entry-name";
      name.textContent = node.name;

      const size = document.createElement("span");
      size.className = "archive-entry-size";
      size.textContent = this._formatSize(node.entry ? node.entry.size : 0);

      row.appendChild(icon);
      row.appendChild(name);
      row.appendChild(size);
      li.appendChild(row);

      // Click to preview
      if (node.entry) {
        row.classList.add("archive-entry-clickable");
        row.addEventListener("click", () => this._previewEntry(node.entry));
      }
    }

    return li;
  }

  /** Preview a selected archive entry. */
  async _previewEntry(entry) {
    if (!this.previewArea) return;

    // Show loading state
    this.previewArea.innerHTML = `
      <div class="archive-preview-loading">
        <div class="spinner"></div>
        <p>Loading preview…</p>
      </div>`;

    try {
      const result = await invoke("preview_archive_entry", { index: entry.index });
      this._renderPreview(result);
    } catch (err) {
      this.previewArea.innerHTML = `
        <div class="archive-preview-error">
          <p><strong>Preview failed</strong></p>
          <p>${this._escapeHtml(String(err))}</p>
        </div>`;
    }
  }

  /** Render the preview content based on the returned category. */
  _renderPreview(result) {
    const { info, content, is_base64 } = result;
    this.previewArea.innerHTML = "";

    switch (info.category) {
      case "text":
        this._renderTextPreview(content, is_base64);
        break;

      case "image":
        this._renderImagePreview(content, info.mime_type);
        break;

      case "pdf":
        this._renderPdfPreview(info.name);
        break;

      case "multimedia":
        this._renderMultimediaPreview(content, info.mime_type);
        break;

      case "unsupported":
      default:
        // Req 4.5: Non-renderable entries show an unsupported-preview message
        this.previewArea.innerHTML = `
          <div class="archive-preview-unsupported">
            <p>Preview not available for this file type</p>
            <p class="archive-preview-detail">${this._escapeHtml(info.name)} (${this._escapeHtml(info.extension || "unknown")})</p>
          </div>`;
        break;
    }
  }

  _renderTextPreview(content, isBase64) {
    if (isBase64) {
      this.previewArea.innerHTML = `
        <div class="archive-preview-text">[Binary file — cannot display as text]</div>`;
    } else {
      const pre = document.createElement("div");
      pre.className = "archive-preview-text";
      pre.textContent = content;
      this.previewArea.appendChild(pre);
    }
  }

  _renderImagePreview(base64Content, mimeType) {
    const wrapper = document.createElement("div");
    wrapper.className = "archive-preview-image";

    const img = document.createElement("img");
    img.src = `data:${mimeType};base64,${base64Content}`;
    img.alt = "Archive entry preview";

    wrapper.appendChild(img);
    this.previewArea.appendChild(wrapper);
  }

  _renderPdfPreview(name) {
    // PDF preview within archives is limited — show a message
    this.previewArea.innerHTML = `
      <div class="archive-preview-unsupported">
        <p>PDF preview within archives is not supported inline</p>
        <p class="archive-preview-detail">${this._escapeHtml(name)}</p>
      </div>`;
  }

  _renderMultimediaPreview(base64Content, mimeType) {
    const majorType = (mimeType || "").split("/")[0];
    const tag = majorType === "video" ? "video" : "audio";

    const wrapper = document.createElement("div");
    wrapper.className = "archive-preview-multimedia";

    const el = document.createElement(tag);
    el.controls = true;
    el.src = `data:${mimeType};base64,${base64Content}`;

    wrapper.appendChild(el);
    this.previewArea.appendChild(wrapper);
  }

  /** Format bytes into a human-readable string. */
  _formatSize(bytes) {
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  }

  /** Escape HTML special characters. */
  _escapeHtml(str) {
    const div = document.createElement("div");
    div.textContent = str;
    return div.innerHTML;
  }

  /** Show an error in the container. */
  _showError(title, message) {
    this.container.innerHTML = `
      <div class="text-view" style="color: var(--error); text-align: center; padding-top: 80px;">
        <p style="font-size: 16px; margin-bottom: 8px;"><strong>${this._escapeHtml(title)}</strong></p>
        <p>${this._escapeHtml(message)}</p>
      </div>`;
  }
}
