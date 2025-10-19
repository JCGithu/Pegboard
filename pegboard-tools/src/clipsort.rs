use chrono::{DateTime, Utc};
use colored::*;
use regex::Regex;
use std::collections::HashSet;
use std::fs;
use std::io::{self, BufRead};
use std::path::{Path, PathBuf};
use std::process::Command;
use walkdir::WalkDir;

fn main() -> io::Result<()> {
    let base_dir = std::env::current_dir()?;
    println!("Scanning: {}", base_dir.display());

    let mut moved_from: HashSet<(PathBuf, PathBuf)> = HashSet::new();

    for entry in WalkDir::new(&base_dir)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| {
            e.file_type().is_file()
                && e.path().extension().map_or(false, |ext| {
                    matches!(
                        ext.to_str().unwrap_or("").to_lowercase().as_str(),
                        "mp4"
                            | "avi"
                            | "mov"
                            | "mkv"
                            | "wmv"
                            | "flv"
                            | "webm"
                            | "m4v"
                            | "3gp"
                            | "mpg"
                            | "mpeg"
                    )
                })
        })
    {
        let path = entry.path();
        let parent_dir = path.parent().unwrap().to_path_buf();

        // Get video metadata
        let date = get_video_date(path);
        let resolution = get_video_resolution(path);
        let duration = get_video_duration(path);

        if let (Some(date), Some(resolution), Some(duration)) = (date, resolution, duration) {
            let date_clean = sanitize(&date);
            let resolution_clean = sanitize(&resolution);
            let duration_bracket = categorize_duration(duration);

            let relative_target_dir = Path::new(&date_clean)
                .join(&resolution_clean)
                .join(&duration_bracket);
            let absolute_target_dir = base_dir.join(&relative_target_dir);

            let filename = path.file_name().unwrap();
            let expected_path = absolute_target_dir.join(filename);

            // Skip if file is already in the right place
            if fs::canonicalize(&expected_path).ok() == fs::canonicalize(path).ok() {
                continue;
            }

            fs::create_dir_all(&absolute_target_dir)?;
            fs::rename(path, &expected_path)?;
            println!("→ Moved: {}", expected_path.display());

            moved_from.insert((parent_dir, absolute_target_dir));
        }
    }

    // Remove empty folders
    for (parent, _target) in moved_from {
        if parent == base_dir {
            continue; // Never delete base dir
        }
        if parent.read_dir()?.next().is_none() {
            fs::remove_dir(&parent)?;
            println!("🗑 Deleted empty folder: {}", parent.display());
        }
    }

    let done = "\nDone.".green();
    println!("{done}");
    Ok(())
}

fn get_video_date(file: &Path) -> Option<String> {
    // Try creation date first
    if let Ok(metadata) = fs::metadata(file) {
        if let Ok(created) = metadata.created() {
            let datetime: DateTime<Utc> = created.into();
            return Some(datetime.format("%Y-%m-%d").to_string());
        }
    }

    // Fallback to modification date
    if let Ok(metadata) = fs::metadata(file) {
        if let Ok(modified) = metadata.modified() {
            let datetime: DateTime<Utc> = modified.into();
            return Some(datetime.format("%Y-%m-%d").to_string());
        }
    }

    None
}

fn get_video_resolution(file: &Path) -> Option<String> {
    let output = Command::new("ffprobe")
        .arg("-v")
        .arg("quiet")
        .arg("-select_streams")
        .arg("v:0")
        .arg("-show_entries")
        .arg("stream=width,height")
        .arg("-of")
        .arg("csv=s=x:p=0")
        .arg(file)
        .output()
        .ok()?;

    let line = output.stdout.lines().next()?.ok()?;
    let parts: Vec<&str> = line.split('x').collect();

    if parts.len() == 2 {
        if let (Ok(width), Ok(height)) = (
            parts[0].trim().parse::<u32>(),
            parts[1].trim().parse::<u32>(),
        ) {
            return Some(format!("{}x{}", width, height));
        }
    }

    None
}

fn get_video_duration(file: &Path) -> Option<f64> {
    let output = Command::new("ffprobe")
        .arg("-v")
        .arg("quiet")
        .arg("-show_entries")
        .arg("format=duration")
        .arg("-of")
        .arg("default=nw=1:nk=1")
        .arg(file)
        .output()
        .ok()?;

    let line = output.stdout.lines().next()?.ok()?;
    let cleaned = line.trim();
    cleaned.parse::<f64>().ok()
}

fn categorize_duration(duration_seconds: f64) -> String {
    let duration_minutes = duration_seconds / 60.0;

    match duration_minutes {
        m if m < 0.5 => "Under 30s".to_string(),
        m if m < 1.0 => "Under 1min".to_string(),
        m if m < 2.0 => "Under 2min".to_string(),
        m if m <= 5.0 => "2-5min".to_string(),
        m if m <= 10.0 => "5-10min".to_string(),
        _ => "10min+".to_string(),
    }
}

fn sanitize(name: &str) -> String {
    let re = Regex::new(r#"[:*?"<>|\\/\r\n]"#).unwrap();
    re.replace_all(name, "_").to_string()
}
