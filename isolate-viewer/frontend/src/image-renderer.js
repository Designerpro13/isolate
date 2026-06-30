// Image renderer with zoom support.

export class ImageRenderer {
  constructor(container) {
    this.container = container;
    this.scale = 1.0;
    this.img = null;
    this.onStateChange = null;
    this.naturalWidth = 0;
    this.naturalHeight = 0;
  }

  /** Load an image from base64 content with a given MIME type. */
  load(base64Content, mimeType) {
    this.container.innerHTML = "";
    this.container.className = "viewer image-view";

    const wrapper = document.createElement("div");
    wrapper.className = "image-wrapper";

    this.img = document.createElement("img");
    this.img.className = "rendered-image";
    this.img.src = `data:${mimeType};base64,${base64Content}`;
    this.img.alt = "Viewed image";

    this.img.addEventListener("load", () => {
      this.naturalWidth = this.img.naturalWidth;
      this.naturalHeight = this.img.naturalHeight;
      this._applyScale();
      this._notify();
    });

    this.img.addEventListener("error", () => {
      this.container.innerHTML = `
        <div class="text-view" style="color: var(--error); text-align: center; padding-top: 80px;">
          <p>Failed to render image. The file may be corrupted or use an unsupported format.</p>
        </div>`;
    });

    wrapper.appendChild(this.img);
    this.container.appendChild(wrapper);
  }

  _applyScale() {
    if (this.img && this.naturalWidth) {
      this.img.style.width = `${this.naturalWidth * this.scale}px`;
      this.img.style.height = "auto";
    }
  }

  setScale(scale) {
    this.scale = Math.max(0.1, Math.min(10.0, scale));
    this._applyScale();
    this._notify();
  }

  zoomIn() {
    this.setScale(this.scale + 0.25);
  }

  zoomOut() {
    this.setScale(this.scale - 0.25);
  }

  resetZoom() {
    this.setScale(1.0);
  }

  _notify() {
    if (this.onStateChange) {
      this.onStateChange({ scale: this.scale });
    }
  }
}
