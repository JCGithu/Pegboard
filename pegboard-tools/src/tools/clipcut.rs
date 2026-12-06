// Preview a scaled proxy of a time range, then copy that range from the original.

use crate::report;
use crate::utils::check_dependencies;
use inquire::{Select, Text};
use std::fs;
use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};
use std::process::Command;

const CUT: &str = "Yes, cut the original";
const REPLAY: &str = "Replay";
const RETIME: &str = "No, choose different times";

pub fn run() -> io::Result<()> {
    check_dependencies(&["ffmpeg", "ffplay"], None)?;

    let args = crate::utils::cli_args("clipcut");
    let Some(input) = source_file(&args)? else {
        return Ok(());
    };

    report::title("ClipCut: preview a cut, then copy it from the original");
    report::info(&format!("Input: {}", input.display()));
    report::info("A blank in-point starts at the beginning. A blank out-point runs to the end.");

    let dir = parent_dir(&input);
    let stem = file_stem(&input);
    let proxy = dir.join(format!("{stem}_proxy.mp4"));
    let default_name = format!("{stem}_CUT.mov");

    loop {
        let Some((start, end)) = prompt_range()? else {
            remove_proxy(&proxy);
            return Ok(());
        };
        if let Err(err) = render_proxy(&input, &start, &end, &proxy) {
            remove_proxy(&proxy);
            return Err(err);
        }

        loop {
            preview(&proxy)?;
            match confirm()? {
                None => {
                    remove_proxy(&proxy);
                    return Ok(());
                }
                Some(Answer::Replay) => continue,
                Some(Answer::Retime) => {
                    remove_proxy(&proxy);
                    break;
                }
                Some(Answer::Cut) => {
                    let Some(output) = prompt_output(dir, &default_name)? else {
                        remove_proxy(&proxy);
                        return Ok(());
                    };
                    let cut = cut_original(&input, &start, &end, &output);
                    remove_proxy(&proxy);
                    cut?;
                    report::created(&output);
                    report::done();
                    return Ok(());
                }
            }
        }
    }
}

enum Answer {
    Cut,
    Replay,
    Retime,
}

fn source_file(args: &[String]) -> io::Result<Option<PathBuf>> {
    if args.len() > 1 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Expected one video file",
        ));
    }

    let raw = if let Some(arg) = args.first() {
        if arg.starts_with('-') {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("Unknown flag '{arg}'"),
            ));
        }
        arg.clone()
    } else if !io::stdin().is_terminal() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "No video file provided",
        ));
    } else {
        match Text::new("Source file").prompt() {
            Ok(value) => value,
            Err(inquire::error::InquireError::OperationCanceled)
            | Err(inquire::error::InquireError::OperationInterrupted) => return Ok(None),
            Err(err) => return Err(io::Error::new(io::ErrorKind::Other, err.to_string())),
        }
    };

    let raw = strip_quotes(&raw);
    if raw.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "No video file provided",
        ));
    }
    let path = PathBuf::from(raw);
    if path.is_file() {
        Ok(Some(path))
    } else {
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("File not found: {}", path.display()),
        ))
    }
}

fn prompt_range() -> io::Result<Option<(String, String)>> {
    let Some(start) = prompt_line(
        "In point (HH:MM:SS)",
        Some("Leave empty to start at the beginning."),
    )?
    else {
        return Ok(None);
    };
    let Some(end) = prompt_line(
        "Out point (HH:MM:SS)",
        Some("Leave empty to run through the end."),
    )?
    else {
        return Ok(None);
    };
    Ok(Some((
        strip_quotes(&start).to_string(),
        strip_quotes(&end).to_string(),
    )))
}

fn prompt_output(dir: &Path, default_name: &str) -> io::Result<Option<PathBuf>> {
    let default = dir.join(default_name);
    let shown = default.display().to_string();
    let answer = Text::new("Output path")
        .with_default(&shown)
        .with_help_message(
            "Enter keeps this path. A bare filename is saved next to the source. No extension adds .mov.",
        )
        .prompt();
    match answer {
        Ok(value) => Ok(Some(resolve_output(&value, dir, default_name))),
        Err(inquire::error::InquireError::OperationCanceled)
        | Err(inquire::error::InquireError::OperationInterrupted) => Ok(None),
        Err(err) => Err(io::Error::new(io::ErrorKind::Other, err.to_string())),
    }
}

fn confirm() -> io::Result<Option<Answer>> {
    match Select::new("Is the clip correct?", vec![CUT, REPLAY, RETIME]).prompt() {
        Ok(choice) if choice == CUT => Ok(Some(Answer::Cut)),
        Ok(choice) if choice == REPLAY => Ok(Some(Answer::Replay)),
        Ok(_) => Ok(Some(Answer::Retime)),
        Err(inquire::error::InquireError::OperationCanceled)
        | Err(inquire::error::InquireError::OperationInterrupted) => Ok(None),
        Err(err) => Err(io::Error::new(io::ErrorKind::Other, err.to_string())),
    }
}

fn prompt_line(message: &str, help: Option<&str>) -> io::Result<Option<String>> {
    let mut text = Text::new(message);
    if let Some(help) = help {
        text = text.with_help_message(help);
    }
    match text.prompt() {
        Ok(value) => Ok(Some(value)),
        Err(inquire::error::InquireError::OperationCanceled)
        | Err(inquire::error::InquireError::OperationInterrupted) => Ok(None),
        Err(err) => Err(io::Error::new(io::ErrorKind::Other, err.to_string())),
    }
}

fn render_proxy(input: &Path, start: &str, end: &str, proxy: &Path) -> io::Result<()> {
    report::info(&format!("Proxy: {}", proxy.display()));
    let mut cmd = Command::new("ffmpeg");
    cmd.arg("-nostdin").arg("-v").arg("error");
    push_seek(&mut cmd, start, end);
    cmd.arg("-i").arg(input).args([
        "-vf",
        "scale=-1:720",
        "-c:v",
        "libx264",
        "-preset",
        "fast",
        "-crf",
        "23",
        "-c:a",
        "aac",
        "-movflags",
        "+faststart",
        "-y",
    ]);
    cmd.arg(proxy);
    if cmd.status()?.success() {
        Ok(())
    } else {
        Err(io::Error::new(io::ErrorKind::Other, "Proxy render failed"))
    }
}

fn cut_original(input: &Path, start: &str, end: &str, output: &Path) -> io::Result<()> {
    report::info(&format!("Cutting {}", output.display()));
    let mut cmd = Command::new("ffmpeg");
    cmd.arg("-nostdin").arg("-v").arg("error");
    push_seek(&mut cmd, start, end);
    cmd.arg("-i")
        .arg(input)
        .args(["-c", "copy", "-y"])
        .arg(output);
    if cmd.status()?.success() {
        Ok(())
    } else {
        Err(io::Error::new(io::ErrorKind::Other, "Final cut failed"))
    }
}

fn push_seek(cmd: &mut Command, start: &str, end: &str) {
    if !start.is_empty() {
        cmd.arg("-ss").arg(start);
    }
    if !end.is_empty() {
        cmd.arg("-to").arg(end);
    }
}

fn preview(proxy: &Path) -> io::Result<()> {
    let status = Command::new("ffplay")
        .args(["-autoexit", "-loglevel", "quiet"])
        .arg(proxy)
        .status()?;
    if !status.success() {
        report::warn("Playback stopped before the end.");
    }
    Ok(())
}

fn remove_proxy(proxy: &Path) {
    if proxy.exists() {
        if let Err(err) = fs::remove_file(proxy) {
            report::warn(&format!("Could not remove {}: {err}", proxy.display()));
        }
    }
}

fn resolve_output(custom: &str, source_dir: &Path, default_name: &str) -> PathBuf {
    let custom = strip_quotes(custom);
    if custom.is_empty() {
        return source_dir.join(default_name);
    }
    let entered = PathBuf::from(custom);
    let mut path = match entered.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => entered,
        _ => source_dir.join(entered),
    };
    if path.extension().is_none() {
        path.set_extension("mov");
    }
    path
}

fn parent_dir(path: &Path) -> &Path {
    path.parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

fn file_stem(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "clip".to_string())
}

fn strip_quotes(value: &str) -> &str {
    value.trim().trim_matches('"')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_output_uses_the_default_name() {
        let dir = Path::new("D:/clips");
        assert_eq!(
            resolve_output("  ", dir, "take_CUT.mov"),
            dir.join("take_CUT.mov")
        );
    }

    #[test]
    fn bare_filename_is_saved_next_to_the_source() {
        let dir = Path::new("D:/clips");
        assert_eq!(
            resolve_output("scene", dir, "take_CUT.mov"),
            dir.join("scene.mov")
        );
        assert_eq!(
            resolve_output("scene.mxf", dir, "take_CUT.mov"),
            dir.join("scene.mxf")
        );
    }

    #[test]
    fn a_path_with_a_directory_is_kept() {
        let dir = Path::new("D:/clips");
        assert_eq!(
            resolve_output("E:/out/scene", dir, "take_CUT.mov"),
            PathBuf::from("E:/out/scene.mov")
        );
    }
}
