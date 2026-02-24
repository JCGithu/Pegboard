// Library interface for pegboard-tools
// This exposes the main functionality for use by the Tauri GUI

use std::error::Error;

mod core;

/// Shared utilities (args, prompts, flags, folder helpers, pattern detection).
pub use core::lib_utils as utils;

/// Consistent CLI styling (errors, success, info, done) for all pegboard tools.
/// Enable the "report" feature for colored output.
pub use core::lib_report as report;

/// Sort video clips by date, resolution, and duration
/// Returns a summary of operations performed
pub fn sort_clips(directory: &str) -> Result<String, Box<dyn Error>> {
    // TODO: Extract logic from clipsort.rs main()
    // For now, this is a placeholder that can be called from Tauri
    Ok(format!("Would sort clips in: {}", directory))
}

/// Sort songs by artist and album
/// Returns a summary of operations performed
pub fn sort_songs(directory: &str) -> Result<String, Box<dyn Error>> {
    // TODO: Extract logic from songsort.rs main()
    Ok(format!("Would sort songs in: {}", directory))
}

/// Convert FLAC/WAV files to MP3
/// Returns a summary of conversions performed
pub fn convert_flac_to_mp3(
    directory: &str,
    delete_originals: bool,
) -> Result<String, Box<dyn Error>> {
    // TODO: Extract logic from flac2mp3.rs main()
    Ok(format!(
        "Would convert FLAC files in: {} (delete: {})",
        directory, delete_originals
    ))
}

/// Extract archives (rar, zip, 7z)
/// Returns a summary of extractions performed
pub fn extract_archives(
    directory: &str,
    overwrite: bool,
    delete_after: bool,
) -> Result<String, Box<dyn Error>> {
    // TODO: Extract logic from unbox.rs main()
    Ok(format!(
        "Would extract archives in: {} (overwrite: {}, delete: {})",
        directory, overwrite, delete_after
    ))
}

/// Sort films by name and year
/// Returns a summary of operations performed
pub fn sort_films(directory: &str) -> Result<String, Box<dyn Error>> {
    // TODO: Extract logic from filmsort.rs when implemented
    Ok(format!("Would sort films in: {}", directory))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sort_clips() {
        let result = sort_clips(".");
        assert!(result.is_ok());
    }
}
