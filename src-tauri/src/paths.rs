//! Filesystem locations used by the app.

use std::path::PathBuf;

pub fn home_dir() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

/// `config.json` in the OS config dir (`dirs::config_dir()/img-forge`).
pub fn config_path() -> PathBuf {
    dirs::config_dir().unwrap_or_else(home_dir).join("img-forge").join("config.json")
}

/// Working copies of pasted pictures, which have no file of their own.
pub fn pasted_root() -> PathBuf {
    dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("img-forge").join("pasted")
}

/// Where pasted pictures are converted to when no output folder is chosen.
pub fn pasted_out_dir() -> PathBuf {
    dirs::picture_dir().unwrap_or_else(home_dir).join(crate::imaging::pipeline::DEFAULT_OUT_DIR)
}
