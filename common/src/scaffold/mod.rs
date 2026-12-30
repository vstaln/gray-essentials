pub mod fs;
pub mod patch;

use std::path::{Path, PathBuf};

pub fn clean_path(path: &Path) -> PathBuf {
    fs::clean_path(path)
}

pub fn patch_paths(input: &str) -> Result<Vec<String>, String> {
    patch::patch_paths(input)
}

pub fn patch_added_sections(input: &str) -> Result<Vec<(String, String)>, String> {
    patch::added_sections(input)
}
