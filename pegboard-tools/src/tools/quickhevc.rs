// Encode each MP4 to HEVC with NVENC, then remux every MKV in the folder back to MP4.

use crate::report;
use crate::utils::{self, check_dependencies, FlagSpec};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

const QUICKHEVC_FLAGS: &[FlagSpec] = &[FlagSpec {
    name: "delete",
    aliases: &["-del", "--delete"],
    expects_value: false,
}];

const HEVC_ARGS: &[&str] = &[
    "-map",
    "0:v",
    "-map",
    "0:a",
    "-c:v",
    "hevc_nvenc",
    "-profile:v",
    "main10",
    "-preset",
    "p7",
    "-tune",
    "hq",
    "-rc",
    "vbr",
    "-b:v",
    "90M",
    "-maxrate",
    "150M",
    "-bufsize",
    "200M",
    "-multipass",
    "fullres",
    "-spatial-aq",
    "1",
    "-temporal-aq",
    "1",
    "-rc-lookahead",
    "20",
    "-c:a",
    "copy",
];

pub fn run() -> io::Result<()> {
    let args = utils::cli_args("quickhevc");
    let (dir, flags) = utils::parse_args(&args, QUICKHEVC_FLAGS)?;
    if !dir.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("Expected a directory, got {}", dir.display()),
        ));
    }
    let delete = flags.get("delete").is_some_and(|flag| flag.is_set);

    check_dependencies(&["ffmpeg"], None)?;

    report::title("QuickHEVC: MP4 → HEVC, then back to MP4");
    report::scanning(&dir);
    if delete {
        report::info("Originals are deleted after a successful convert.");
    }

    report::info("Step 1: MP4 to HEVC MKV");
    convert_mp4s(&dir, delete)?;

    report::info("Step 2: MKV to MP4");
    remux_mkvs(&dir, delete)?;

    if delete {
        report::info("Delete mode was on.");
    } else {
        report::info("Original files were kept. Pass -del to delete them.");
    }
    report::done();
    Ok(())
}

fn convert_mp4s(dir: &Path, delete: bool) -> io::Result<()> {
    let files = files_with_ext(dir, "mp4")?;
    if files.is_empty() {
        report::info("No MP4 files.");
        return Ok(());
    }
    report::found_count("MP4 file", files.len());

    for input in files {
        let output = h265_mkv(&input);
        report::info(&format!("Converting {}", input.display()));
        if !ffmpeg_to_hevc(&input, &output)? {
            report::error_action("convert", &input.display().to_string());
            continue;
        }
        report::converted(&output.display().to_string());
        if delete {
            delete_original(&input);
        }
    }
    Ok(())
}

fn remux_mkvs(dir: &Path, delete: bool) -> io::Result<()> {
    let files = files_with_ext(dir, "mkv")?;
    if files.is_empty() {
        report::info("No MKV files.");
        return Ok(());
    }
    report::found_count("MKV file", files.len());

    for input in files {
        let output = input.with_extension("mp4");
        report::info(&format!("Converting {}", input.display()));
        if !ffmpeg_remux(&input, &output)? {
            report::error_action("convert", &input.display().to_string());
            continue;
        }
        report::converted(&output.display().to_string());
        if delete && !is_h265_intermediate(&input) {
            delete_original(&input);
        }
    }
    Ok(())
}

fn files_with_ext(dir: &Path, ext: &str) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_file()
            && path
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| extension.eq_ignore_ascii_case(ext))
        {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

fn h265_mkv(input: &Path) -> PathBuf {
    let stem = input
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("video");
    input.with_file_name(format!("{stem}_H265.mkv"))
}

fn is_h265_intermediate(path: &Path) -> bool {
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .is_some_and(|stem| stem.to_ascii_lowercase().ends_with("_h265"))
}

fn ffmpeg_to_hevc(input: &Path, output: &Path) -> io::Result<bool> {
    let status = Command::new("ffmpeg")
        .arg("-nostdin")
        .arg("-i")
        .arg(input)
        .args(HEVC_ARGS)
        .arg("-y")
        .arg(output)
        .status()?;
    Ok(status.success())
}

fn ffmpeg_remux(input: &Path, output: &Path) -> io::Result<bool> {
    let status = Command::new("ffmpeg")
        .arg("-nostdin")
        .arg("-i")
        .arg(input)
        .args(["-map", "0", "-c", "copy", "-y"])
        .arg(output)
        .status()?;
    Ok(status.success())
}

fn delete_original(path: &Path) {
    match fs::remove_file(path) {
        Ok(()) => report::deleted(path),
        Err(err) => report::error_path("delete original", path, Some(&err)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn h265_name_keeps_the_stem_suffix() {
        assert_eq!(
            h265_mkv(Path::new("D:/clips/C2345.MP4")),
            PathBuf::from("D:/clips/C2345_H265.mkv")
        );
    }

    #[test]
    fn generated_h265_files_are_kept_when_deleting() {
        assert!(is_h265_intermediate(Path::new("talk_H265.mkv")));
        assert!(is_h265_intermediate(Path::new("talk_h265.MKV")));
        assert!(!is_h265_intermediate(Path::new("talk.mkv")));
        assert!(!is_h265_intermediate(Path::new("talk_H265_notes.mkv")));
    }
}
