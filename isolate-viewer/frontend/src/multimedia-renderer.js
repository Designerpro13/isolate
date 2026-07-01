// Multimedia renderer — plays audio/video via HTML5 elements.

export class MultimediaRenderer {
  constructor(container) {
    this.container = container;
    this.element = null;
  }

  /**
   * Load multimedia content from base64 data with a given MIME type.
   *
   * Selects <video> or <audio> based on the MIME major type.
   * Displays an error if the MIME type doesn't match audio or video,
   * or if the media cannot be decoded.
   *
   * @param {string} base64Content - The base64-encoded file content.
   * @param {string} mimeType - The full MIME type (e.g. "video/mp4", "audio/mpeg").
   */
  load(base64Content, mimeType) {
    this.container.innerHTML = "";
    this.container.className = "viewer multimedia-view";

    const majorType = (mimeType || "").split("/")[0];

    // Req 3.5: If MIME major type is neither video nor audio, show error.
    if (majorType !== "video" && majorType !== "audio") {
      this._showError(
        "Media type mismatch",
        `Expected an audio or video MIME type but got "${mimeType}".`
      );
      return;
    }

    const tag = majorType === "video" ? "video" : "audio";
    const dataUrl = `data:${mimeType};base64,${base64Content}`;

    const wrapper = document.createElement("div");
    wrapper.className = "multimedia-wrapper";

    this.element = document.createElement(tag);
    this.element.className = "rendered-media";
    this.element.controls = true;
    this.element.src = dataUrl;

    // Req 3.4: On decode error, display unsupported-format message.
    this.element.addEventListener("error", () => {
      this._showError(
        "Unsupported format",
        `The file could not be played. The format "${mimeType}" may not be supported by this viewer.`
      );
    });

    wrapper.appendChild(this.element);
    this.container.appendChild(wrapper);
  }

  /** Display an error message in the container. */
  _showError(title, message) {
    this.element = null;
    this.container.innerHTML = `
      <div class="text-view" style="color: var(--error); text-align: center; padding-top: 80px;">
        <p style="font-size: 16px; margin-bottom: 8px;"><strong>${this._escapeHtml(title)}</strong></p>
        <p>${this._escapeHtml(message)}</p>
      </div>`;
  }

  /** Escape HTML special characters. */
  _escapeHtml(str) {
    const div = document.createElement("div");
    div.textContent = str;
    return div.innerHTML;
  }
}
