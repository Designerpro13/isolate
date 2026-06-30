//! Error types for the Isolate application.

use thiserror::Error;

#[derive(Error, Debug)]
pub enum IsolateError {
    #[error("File not found: {0}")]
    FileNotFound(String),

    #[error("Unsupported file type: {0}")]
    UnsupportedFileType(String),

    #[error("Session not found: {0}")]
    SessionNotFound(String),

    #[error("Sandbox error: {0}")]
    SandboxError(String),

    #[error("Sandbox backend not available: {0}")]
    SandboxUnavailable(String),

    #[error("LibreOffice not found — required for Office document conversion")]
    LibreOfficeNotFound,

    #[error("Document conversion failed: {0}")]
    ConversionFailed(String),

    #[error("Configuration error: {0}")]
    ConfigError(String),

    #[error("AV scan error: {0}")]
    ScanError(String),

    #[error("Session store error: {0}")]
    SessionStoreError(String),

    #[error("Process error: {0}")]
    ProcessError(String),
}
