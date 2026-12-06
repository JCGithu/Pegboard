use inquire::Confirm;
use inquire::Select;
use pegboard_tools::report;
use pegboard_tools::utils::remove_empty_folders;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

fn main() -> io::Result<()> {
    let base_dir = std::env::current_dir()?;
    report::scanning(&base_dir);

    // Ask user to choose between root or sub-folder
    let move_option = Select::new(
        "Move files to root or sub-folder?",
        vec!["root", "sub-folder"],
    )
    .prompt()
    .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "Invalid selection"))?;

    match move_option {
        "root" => move_all_to_root(&base_dir)?,
        "sub-folder" => move_to_parent(&base_dir)?,
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid option",
            ))
        }
    }

    // Ask if user wants to delete empty directories
    let delete_empty = Confirm::new("Delete empty directories?")
        .with_default(true)
        .prompt()
        .unwrap_or(false);

    if delete_empty {
        report::info("Removing empty directories...");
        remove_empty_folders(&base_dir, &base_dir)?;
    }

    report::done();
    Ok(())
}

fn move_all_to_root(base_dir: &Path) -> io::Result<()> {
    report::info("Moving all files to root directory...");

    let mut moved_count = 0;

    // Walk through all directories and subdirectories
    for entry in WalkDir::new(base_dir)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
    {
        let file_path = entry.path();

        // Skip if file is already in root
        if file_path.parent() == Some(base_dir) {
            continue;
        }

        let filename = file_path
            .file_name()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Invalid filename"))?;

        let target_path = base_dir.join(filename);

        // Handle filename conflicts by appending a number
        let final_target = handle_filename_conflict(&target_path)?;

        fs::rename(file_path, &final_target)?;
        report::moved(&final_target);
        moved_count += 1;
    }

    report::info_indent(&format!("Moved {} files to root", moved_count));
    Ok(())
}

fn move_to_parent(base_dir: &Path) -> io::Result<()> {
    report::info("Moving files from nested folders to their parent...");

    let mut moved_count = 0;

    // Get all directories at depth 1 (direct children of base_dir)
    let top_level_dirs: Vec<PathBuf> = fs::read_dir(base_dir)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();

    for dir in top_level_dirs {
        // Walk through subdirectories within this top-level directory
        for entry in WalkDir::new(&dir)
            .min_depth(2) // Start from depth 2 (skip the top-level dir itself)
            .into_iter()
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_file())
        {
            let file_path = entry.path();
            let parent_dir = file_path
                .parent()
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Invalid file path"))?;

            // Move file to the parent directory (one level up)
            let target_dir = parent_dir.parent().ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "No parent directory")
            })?;

            // Skip if already in the target directory
            if target_dir == parent_dir {
                continue;
            }

            let filename = file_path
                .file_name()
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Invalid filename"))?;

            let target_path = target_dir.join(filename);

            // Handle filename conflicts
            let final_target = handle_filename_conflict(&target_path)?;

            fs::rename(file_path, &final_target)?;
            report::moved(&final_target);
            moved_count += 1;
        }
    }

    report::info_indent(&format!("Moved {} files to parent directories", moved_count));
    Ok(())
}

fn handle_filename_conflict(target_path: &Path) -> io::Result<PathBuf> {
    if !target_path.exists() {
        return Ok(target_path.to_path_buf());
    }

    let parent = target_path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Invalid path"))?;

    let stem = target_path
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Invalid filename"))?;

    let extension = target_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{}", e))
        .unwrap_or_default();

    let mut counter = 1;
    loop {
        let new_name = format!("{}_{}{}", stem, counter, extension);
        let new_path = parent.join(new_name);

        if !new_path.exists() {
            return Ok(new_path);
        }

        counter += 1;

        // Safety check to prevent infinite loop
        if counter > 10000 {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Too many filename conflicts",
            ));
        }
    }
}
