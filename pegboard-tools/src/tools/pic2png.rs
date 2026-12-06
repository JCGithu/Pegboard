//! Convert images in a folder to PNG using ImageMagick.
//! Scans for image formats, lets the user choose which to convert, then optionally
//! prompts to delete originals after successful conversion.

use inquire::{Confirm, MultiSelect};
use pegboard_tools::report;
use pegboard_tools::utils::is_command_available;
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use walkdir::WalkDir;

/// Image extensions that ImageMagick can typically convert to PNG (excluding png).
const IMAGE_EXTENSIONS: &[&str] = &[
    "heic", "heif", "jpg", "jpeg", "tiff", "tif", "bmp", "webp", "gif", "ico", "tga", "ppm", "pgm",
];

fn main() -> io::Result<()> {
    let base_dir = std::env::current_dir()?;

    let magick = find_imagemagick().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "ImageMagick is required but not found in PATH. Please install ImageMagick (magick or convert).",
        )
    })?;

    report::title("pic2png: Images → PNG (ImageMagick)");
    report::scanning(&base_dir);

    let by_ext = scan_image_files(&base_dir);
    if by_ext.is_empty() {
        report::warn("No convertible image files found.");
        return Ok(());
    }

    // List formats found
    report::info("Image formats found:");
    let mut ext_list: Vec<_> = by_ext.iter().collect();
    ext_list.sort_by_key(|(ext, _)| *ext);
    for (ext, paths) in &ext_list {
        let n = paths.len();
        let s = if n == 1 { " file" } else { " files" };
        report::info_indent(&format!(".{} ({} {})", ext, n, s));
    }

    // Build multi-select options: ".ext (N files)"
    let options: Vec<String> = ext_list
        .iter()
        .map(|(ext, paths)| format!(".{} ({} files)", ext, paths.len()))
        .collect();
    let selected = MultiSelect::new("Which formats do you want to convert to PNG?", options)
        .prompt()
        .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;

    if selected.is_empty() {
        report::warn("No formats selected. Nothing to do.");
        return Ok(());
    }

    // Map back from ".ext (N files)" to extension and collect all paths to convert
    let to_convert: Vec<PathBuf> = selected
        .iter()
        .filter_map(|s| {
            let ext = s.strip_prefix('.').and_then(|t| t.split_whitespace().next())?;
            by_ext.get(ext).map(|v| v.as_slice())
        })
        .flatten()
        .cloned()
        .collect();

    report::found_count("file to convert", to_convert.len());

    let mut converted = Vec::new();
    let mut failed = Vec::new();

    for path in &to_convert {
        let png_path = path.with_extension("png");
        if png_path.exists() {
            report::info_indent(&format!("{} (PNG already exists)", path.display()));
            continue;
        }
        print!("  Converting {} ... ", path.display());
        io::Write::flush(&mut io::stdout())?;
        match convert_to_png(&magick, path, &png_path) {
            Ok(()) => {
                report::ok();
                converted.push(path.clone());
            }
            Err(e) => {
                report::failed();
                failed.push((path.clone(), e));
            }
        }
    }

    if !failed.is_empty() {
        report::error_section_header("Some conversions failed:");
        for (path, err) in &failed {
            report::error_path("convert", path, Some(err.as_ref()));
        }
    }

    if converted.is_empty() {
        report::warn("Nothing new to convert.");
        return Ok(());
    }

    report::done_summary(&format!(
        "Successfully converted {} file(s) to PNG.",
        converted.len()
    ));

    let delete = Confirm::new("Delete the original files that were converted?")
        .with_default(false)
        .prompt()
        .unwrap_or(false);

    if delete {
        for path in &converted {
            if path.exists() {
                if let Err(e) = std::fs::remove_file(path) {
                    report::error_path("delete", path, Some(&e));
                } else {
                    report::deleted(path);
                }
            }
        }
    }

    report::done();
    Ok(())
}

/// Scan directory for image files, grouped by extension (lowercase).
fn scan_image_files(dir: &Path) -> HashMap<String, Vec<PathBuf>> {
    let mut by_ext: HashMap<String, Vec<PathBuf>> = HashMap::new();

    for entry in WalkDir::new(dir)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
    {
        let p = entry.path();
        if let Some(ext) = p.extension() {
            let ext = ext.to_string_lossy().to_lowercase();
            if IMAGE_EXTENSIONS.contains(&ext.as_str()) {
                by_ext.entry(ext).or_default().push(p.to_path_buf());
            }
        }
    }
    by_ext
}

/// Prefer `magick` (ImageMagick 7), fall back to `convert` (ImageMagick 6).
fn find_imagemagick() -> Option<String> {
    if is_command_available("magick") {
        Some("magick".to_string())
    } else if is_command_available("convert") {
        Some("convert".to_string())
    } else {
        None
    }
}

fn convert_to_png(
    magick_cmd: &str,
    src: &Path,
    dest: &Path,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let out = if magick_cmd == "magick" {
        Command::new("magick").arg(src).arg(dest).output()
    } else {
        Command::new("convert").arg(src).arg(dest).output()
    }?;

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(stderr.trim().to_string().into());
    }
    Ok(())
}
