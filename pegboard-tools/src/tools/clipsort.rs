use crate::report;
use crate::utils::confirm_file_exists;
use chrono::{DateTime, Datelike, Utc};
use inquire::Confirm;
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, BufRead};
use std::path::{Path, PathBuf};
use std::process::Command;
use walkdir::WalkDir;

const MONTH_NAMES: &[&str] = &[
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

pub fn run() -> io::Result<()> {
    let base_dir = std::env::current_dir()?;
    report::scanning(&base_dir);

    let ignore_pre_existing_folders =
        Confirm::new("Ignore pre-existing year folders (e.g. 2025) that already appear organized?")
            .with_default(true)
            .prompt()
            .unwrap_or(false);
    if ignore_pre_existing_folders {
        report::info_indent("Ignoring folders that match the organized year pattern.");
    }

    let files: Vec<PathBuf> = {
        let year_folder_regex =
            Regex::new(r"^(19\d{2}|20\d{2})$").expect("Valid year regex for organized folders");
        let ignore_pre_existing_folders = ignore_pre_existing_folders;
        WalkDir::new(&base_dir)
            .into_iter()
            .filter_entry({
                let year_folder_regex = year_folder_regex.clone();
                move |entry| {
                    if !ignore_pre_existing_folders {
                        return true;
                    }

                    let file_type = entry.file_type();
                    if !file_type.is_dir() || entry.depth() != 1 {
                        return true;
                    }

                    let Some(name) = entry.file_name().to_str() else {
                        return true;
                    };

                    !year_folder_regex.is_match(name)
                }
            })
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
            .map(|e| e.path().to_path_buf())
            .collect()
    };

    report::info_indent(&format!("Found {} video files", files.len()));

    let mut files_by_year: HashMap<u32, HashMap<u32, Vec<(PathBuf, String)>>> = HashMap::new();
    let mut moved_from: HashSet<(PathBuf, PathBuf)> = HashSet::new();
    let mut processed_count = 0usize;

    for (index, path) in files.iter().enumerate() {
        if (index + 1) % 100 == 0 || index + 1 == files.len() {
            report::progress(index + 1, files.len());
        }

        let Some(date_time) = get_video_date(path) else {
            continue;
        };
        let Some(duration_seconds) = get_video_duration(path) else {
            continue;
        };

        let year = date_time.year() as u32;
        let month = date_time.month();
        let duration_bucket = categorize_duration(duration_seconds);

        files_by_year
            .entry(year)
            .or_insert_with(HashMap::new)
            .entry(month)
            .or_insert_with(Vec::new)
            .push((path.clone(), duration_bucket));

        processed_count += 1;
    }

    report::info_indent(&format!("Ready to organize {} files", processed_count));

    for (year, months) in files_by_year.iter() {
        let year_folder = base_dir.join(year.to_string());

        for (month, files) in months {
            let month_name = MONTH_NAMES[(month - 1) as usize];
            let month_folder = year_folder.join(month_name);

            for (file_path, duration_bucket) in files {
                let duration_folder = month_folder.join(sanitize(duration_bucket));
                let filename = file_path.file_name().unwrap();
                let expected_path = duration_folder.join(filename);

                if confirm_file_exists(file_path, &expected_path)? {
                    continue;
                }

                fs::create_dir_all(&duration_folder)?;
                fs::rename(file_path, &expected_path)?;
                report::moved(&expected_path);

                if let Some(parent) = file_path.parent() {
                    moved_from.insert((parent.to_path_buf(), duration_folder.clone()));
                }
            }
        }
    }

    // Remove empty folders
    for (parent, _target) in moved_from {
        if parent == base_dir {
            continue; // Never delete base dir
        }
        if parent.read_dir()?.next().is_none() {
            fs::remove_dir(&parent)?;
            report::deleted_empty_folder(&parent);
        }
    }

    report::done();
    Ok(())
}

fn get_video_date(file: &Path) -> Option<DateTime<Utc>> {
    // Try creation date first
    if let Ok(metadata) = fs::metadata(file) {
        if let Ok(created) = metadata.created() {
            let datetime: DateTime<Utc> = created.into();
            return Some(datetime);
        }
    }

    // Fallback to modification date
    if let Ok(metadata) = fs::metadata(file) {
        if let Ok(modified) = metadata.modified() {
            let datetime: DateTime<Utc> = modified.into();
            return Some(datetime);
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
