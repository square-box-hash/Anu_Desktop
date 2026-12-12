//! Application paths and OS keychain secret storage.

pub mod secrets;

use directories::ProjectDirs;
use std::path::PathBuf;

/// Returns the per-user Anu data directory (e.g. `%APPDATA%\Anu\`).
pub fn app_data_dir() -> Option<PathBuf> {
    ProjectDirs::from("com", "anu", "Anu").map(|dirs| dirs.data_dir().to_path_buf())
}
