#![allow(non_upper_case_globals)]

use std::path::PathBuf;

use anyhow::Result;

pub mod context;
pub mod engine_host;
mod ibus_frontend;
pub mod ui;
pub mod wrapper_bindings;

/// `~/.local/share/akaza`
pub fn data_dir() -> Result<PathBuf> {
    Ok(xdg::BaseDirectories::with_prefix("akaza").create_data_directory("")?)
}
