use crate::report;
use crate::utils;
use rayon::prelude::*;
use std::fs;
use std::io;
use std::path::Path;
use std::process::Command;
use walkdir::WalkDir;

fn convert_flac_to_mp3(input_path: &Path, output_path: &Path) -> bool {
    let filename = input_path.file_name().unwrap().to_str().unwrap_or("");
    let status = Command::new("ffmpeg")
        .args(&[
            "-i",
            input_path.to_str().unwrap(),
            "-ab",
            "320k",
            "-map_metadata",
            "0",
            "-id3v2_version",
            "3",
            "-loglevel",
            "error",
            output_path.to_str().unwrap(),
        ])
        .status()
        .expect("Failed to execute ffmpeg");

    if status.success() {
        report::converted(filename);
        true
    } else {
        report::error_action("convert", &input_path.display().to_string());
        false
    }
}

pub fn run() -> io::Result<()> {
    let delete_originals = utils::user_prompt("Delete original files?");
    let input_dir = Path::new(".");

    WalkDir::new(input_dir)
        .into_iter()
        .par_bridge()
        .filter_map(Result::ok)
        .filter(|e| {
            e.path().extension().map_or(false, |ext| {
                matches!(
                    ext.to_str().unwrap_or("").to_lowercase().as_str(),
                    "flac" | "wav"
                )
            })
        })
        .for_each(|entry| {
            let new_path = entry.path().with_extension("mp3");
            let filename = new_path.file_name().unwrap().to_str().unwrap_or("");

            if new_path.exists() {
                report::skipped(&format!("{} already exists (skipping)", filename));
                return;
            }

            if convert_flac_to_mp3(entry.path(), &new_path) && delete_originals {
                if let Err(e) = fs::remove_file(entry.path()) {
                    report::error_path("delete original", entry.path(), Some(&e));
                } else {
                    report::deleted(entry.path());
                }
            }
        });
    Ok(())
}
