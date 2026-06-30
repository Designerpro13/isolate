// Prevents an additional console window on Windows in release.
#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

fn main() {
    isolate_viewer_lib::run();
}
