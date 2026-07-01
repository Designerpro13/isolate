//! Isolate Core — Session management, sandbox orchestration, and file handling.
//!
//! This crate provides the core functionality for the Isolate secure file viewer:
//! - Session lifecycle management (create, list, destroy)
//! - Sandbox orchestration (bubblewrap on Linux, sandbox-exec on macOS)
//! - File type detection and routing
//! - Configuration management

pub mod archive;
pub mod commands;
pub mod config;
pub mod convert;
pub mod error;
pub mod sandbox;
pub mod scan;
pub mod session;
pub mod filetype;
pub mod viewer;
