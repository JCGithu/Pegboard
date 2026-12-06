use pegboard_tools::report;
use pegboard_tools::utils;
use std::collections::HashSet;
use std::env;
use std::fs;
use std::io::{self};
use std::path::PathBuf;
use std::process::Command;
use walkdir::WalkDir;

fn main() -> io::Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();

    let (base_dir, flags) = utils::parse_args(&args, utils::PEGBOARD_FLAGS)?;
    let logging = flags.get("logging").map_or(false, |flag| flag.is_set);
    if let Some(example_flag) = flags.get("example") {
        if example_flag.is_set {
            report::info(&format!(
                "Example flag value: {}",
                example_flag.value.as_deref().unwrap_or("none")
            ));
        }
    }
    let overwrite = utils::user_prompt("Overwrite existing files?");

    report::scanning(&base_dir);

    let mut to_delete: HashSet<PathBuf> = HashSet::new();

    WalkDir::new(base_dir)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| {
            e.path().extension().map_or(false, |ext| {
                matches!(
                    ext.to_str().unwrap_or("").to_lowercase().as_str(),
                    "rar" | "zip" | "7z"
                )
            })
        })
        .for_each(|entry| {
            let new_path = entry.path().with_extension("");
            let filename = new_path
                .file_name()
                .map(|name| name.to_string_lossy())
                .unwrap_or_else(|| entry.path().to_string_lossy());
            let output_dir = new_path.to_string_lossy();
            let fileformat = format!("-o{}", output_dir);

            let mut args = vec!["e", "-y", &fileformat, entry.path().to_str().unwrap()];

            if !logging {
                args.insert(1, "-bb0");
                args.insert(2, "-bso0");
                args.insert(3, "-bsp0");
            };

            if overwrite {
                args.push("-aoa");
            } else {
                args.push("-aos");
            }

            let status = Command::new("7z")
                .args(&args)
                .status()
                .expect("Failed to run 7z");

            if status.success() {
                to_delete.insert(entry.path().to_path_buf());
                report::extracted(&filename.to_string());
            } else {
                report::error_action("extract", &entry.path().display().to_string());
            }
        });

    let delete_originals = utils::user_prompt("Delete ZIPs successfully extracted?");
    if delete_originals && to_delete.len() > 0 {
        for path in to_delete {
            if let Err(e) = fs::remove_file(&path) {
                report::error_path("delete", &path, Some(&e));
            }
        }
    }
    report::done();
    Ok(())
}
