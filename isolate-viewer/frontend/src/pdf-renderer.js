// PDF renderer using the locally-vendored pdf.js (offline, no network).

import * as pdfjsLib from "../vendor/pdfjs/pdf.mjs";

// Point pdf.js at the local worker (bundled, no CDN/network).
pdfjsLib.GlobalWorkerOptions.workerSrc = "../vendor/pdfjs/pdf.worker.mjs";

/**
 * Decode a base64 string into a Uint8Array.
 */
function base64ToBytes(base64) {
  const binary = atob(base64);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) {
    bytes[i] = binary.charCodeAt(i);
  }
  return bytes;
}

export class PdfRenderer {
  constructor(container) {
    this.container = container;
    this.pdfDoc = null;
    this.scale = 1.0;
    this.currentPage = 1;
    this.numPages = 0;
    this.onStateChange = null;
  }

  /** Load a PDF from base64 content. */
  async load(base64Content) {
    const bytes = base64ToBytes(base64Content);
    const loadingTask = pdfjsLib.getDocument({ data: bytes });
    this.pdfDoc = await loadingTask.promise;
    this.numPages = this.pdfDoc.numPages;
    this.currentPage = 1;
    await this.renderAllPages();
    this._notify();
  }

  /** Render all pages stacked vertically. */
  async renderAllPages() {
    this.container.innerHTML = "";
    this.container.className = "viewer pdf-view";

    for (let pageNum = 1; pageNum <= this.numPages; pageNum++) {
      const page = await this.pdfDoc.getPage(pageNum);
      const viewport = page.getViewport({ scale: this.scale });

      const pageWrapper = document.createElement("div");
      pageWrapper.className = "pdf-page";
      pageWrapper.dataset.pageNumber = pageNum;

      const canvas = document.createElement("canvas");
      const ctx = canvas.getContext("2d");
      canvas.width = viewport.width;
      canvas.height = viewport.height;
      canvas.style.width = `${viewport.width}px`;
      canvas.style.height = `${viewport.height}px`;

      pageWrapper.appendChild(canvas);
      this.container.appendChild(pageWrapper);

      await page.render({ canvasContext: ctx, viewport }).promise;

      // Render a selectable text layer for copy support
      await this._renderTextLayer(page, viewport, pageWrapper);
    }
  }

  /** Render an invisible-but-selectable text layer over the canvas. */
  async _renderTextLayer(page, viewport, pageWrapper) {
    try {
      const textContent = await page.getTextContent();
      const textLayerDiv = document.createElement("div");
      textLayerDiv.className = "pdf-text-layer";
      textLayerDiv.style.width = `${viewport.width}px`;
      textLayerDiv.style.height = `${viewport.height}px`;

      // Simple text positioning for copy/select support
      textContent.items.forEach((item) => {
        const span = document.createElement("span");
        span.textContent = item.str;
        const tx = pdfjsLib.Util.transform(viewport.transform, item.transform);
        const fontSize = Math.sqrt(tx[2] * tx[2] + tx[3] * tx[3]);
        span.style.left = `${tx[4]}px`;
        span.style.top = `${tx[5] - fontSize}px`;
        span.style.fontSize = `${fontSize}px`;
        textLayerDiv.appendChild(span);
      });

      pageWrapper.appendChild(textLayerDiv);
    } catch (e) {
      // Text layer is best-effort; rendering still works without it
      console.warn("Text layer failed:", e);
    }
  }

  async setScale(scale) {
    this.scale = Math.max(0.25, Math.min(5.0, scale));
    await this.renderAllPages();
    this._notify();
  }

  async zoomIn() {
    await this.setScale(this.scale + 0.25);
  }

  async zoomOut() {
    await this.setScale(this.scale - 0.25);
  }

  async resetZoom() {
    await this.setScale(1.0);
  }

  /** Scroll to a specific page. */
  goToPage(pageNum) {
    const clamped = Math.max(1, Math.min(this.numPages, pageNum));
    this.currentPage = clamped;
    const pageEl = this.container.querySelector(
      `[data-page-number="${clamped}"]`
    );
    if (pageEl) {
      pageEl.scrollIntoView({ behavior: "smooth", block: "start" });
    }
    this._notify();
  }

  nextPage() {
    this.goToPage(this.currentPage + 1);
  }

  prevPage() {
    this.goToPage(this.currentPage - 1);
  }

  _notify() {
    if (this.onStateChange) {
      this.onStateChange({
        scale: this.scale,
        currentPage: this.currentPage,
        numPages: this.numPages,
      });
    }
  }
}
