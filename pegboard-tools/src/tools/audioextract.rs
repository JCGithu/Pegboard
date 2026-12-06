// Extract every audio stream from a video to a 16-bit WAV.

use crate::report;
use crate::utils::check_dependencies;
use inquire::Text;
use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn run() -> io::Result<()> {
    let args = crate::utils::cli_args("audioextract");
    let Some(input) = input_file(&args)? else {
        return Ok(());
    };

    check_dependencies(&["ffmpeg", "ffprobe"], None)?;

    report::title("AudioExtract: audio streams → WAV");
    report::info(&format!("Input: {}", input.display()));

    let indexes = audio_stream_indexes(&input)?;
    if indexes.is_empty() {
        report::warn("No audio streams found.");
        report::done();
        return Ok(());
    }
    report::found_count("audio stream", indexes.len());

    let mut failed = false;
    for index in indexes {
        let output = wav_path(&input, index);
        match extract_stream(&input, index, &output) {
            Ok(()) => report::created(&output),
            Err(err) => {
                failed = true;
                report::error_path("extract audio", &output, Some(&err));
            }
        }
    }

    if failed {
        return Err(io::Error::new(
            io::ErrorKind::Other,
            "One or more audio streams were not extracted",
        ));
    }
    report::done();
    Ok(())
}

fn input_file(args: &[String]) -> io::Result<Option<PathBuf>> {
    if args.len() > 1 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Expected one video file",
        ));
    }
    if let Some(arg) = args.first() {
        if arg.starts_with('-') {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("Unknown flag '{arg}'"),
            ));
        }
        return Ok(Some(require_file(strip_quotes(arg))?));
    }
    if !io::stdin().is_terminal() {
        return Ok(Some(require_file("input.mp4")?));
    }

    match Text::new("Video file").with_default("input.mp4").prompt() {
        Ok(value) => {
            let value = strip_quotes(&value);
            if value.is_empty() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "No video file provided",
                ));
            }
            Ok(Some(require_file(value)?))
        }
        Err(inquire::error::InquireError::OperationCanceled)
        | Err(inquire::error::InquireError::OperationInterrupted) => Ok(None),
        Err(err) => Err(io::Error::new(io::ErrorKind::Other, err.to_string())),
    }
}

fn require_file(path: &str) -> io::Result<PathBuf> {
    let path = PathBuf::from(path);
    if path.is_file() {
        Ok(path)
    } else {
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("File not found: {}", path.display()),
        ))
    }
}

fn strip_quotes(value: &str) -> &str {
    value.trim().trim_matches('"')
}

fn audio_stream_indexes(input: &Path) -> io::Result<Vec<u32>> {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "a",
            "-show_entries",
            "stream=index",
            "-of",
            "csv=p=0",
        ])
        .arg(input)
        .output()?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        return Err(io::Error::new(
            io::ErrorKind::Other,
            format!("ffprobe failed: {}", err.trim()),
        ));
    }
    parse_stream_indexes(&String::from_utf8_lossy(&output.stdout))
}

fn parse_stream_indexes(text: &str) -> io::Result<Vec<u32>> {
    let mut indexes = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let field = line.split(',').next().unwrap_or(line).trim();
        let index: u32 = field.parse().map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Could not read an audio stream index from '{line}'"),
            )
        })?;
        indexes.push(index);
    }
    Ok(indexes)
}

fn wav_path(input: &Path, index: u32) -> PathBuf {
    let stem = input
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("audio");
    let name = format!("{stem}_audio_{index}.wav");
    match input.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.join(name),
        _ => PathBuf::from(name),
    }
}

fn extract_stream(input: &Path, index: u32, output: &Path) -> io::Result<()> {
    let status = Command::new("ffmpeg")
        .arg("-y")
        .arg("-nostdin")
        .arg("-i")
        .arg(input)
        .arg("-map")
        .arg(format!("0:{index}"))
        .args(["-c:a", "pcm_s16le", "-loglevel", "error"])
        .arg(output)
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::Other,
            format!("ffmpeg failed to extract stream {index}"),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_stream_indexes() {
        assert_eq!(parse_stream_indexes("1\r\n3\n").unwrap(), vec![1, 3]);
        assert!(parse_stream_indexes(" \n").unwrap().is_empty());
        assert!(parse_stream_indexes("nope").is_err());
    }

    #[test]
    fn names_wavs_from_the_source_stem() {
        let path = wav_path(Path::new("D:/clips/interview.mp4"), 1);
        assert_eq!(path, PathBuf::from("D:/clips/interview_audio_1.wav"));
    }
}
