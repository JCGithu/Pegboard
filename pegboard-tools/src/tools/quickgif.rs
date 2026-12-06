// Convert a video to GIF: ffmpeg PNG sequence → gifski.
// Source fps is chosen up front so ffmpeg drops frames; gifski --fps sets playback speed.

use crate::report;
use crate::utils::{check_dependencies, file_size, parse_args, FlagResult, FlagSpec};
use inquire::{Select, Text};
use std::collections::HashMap;
use std::fs;
use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const FRAME_PATTERN: &str = "frame%04d.png";
const SOURCE_FPS_MARKER: &str = ".source_fps";
const PNG_FOLDER_NAME: &str = "PNG";

#[derive(Clone, Debug, Default)]
struct GifskiOptions {
    fps: Option<u32>,
    width: Option<u32>,
    quality: Option<u8>,
    motion_quality: Option<u8>,
    lossy_quality: Option<u8>,
}

const NEXT_DONE: &str = "No — finished";
const NEXT_GIFSKI: &str = "Yes — different gifski settings";
const NEXT_SOURCE_FPS: &str = "Change source FPS";

static QUICKGIF_FLAGS: &[FlagSpec] = &[
    FlagSpec {
        name: "output",
        aliases: &["-o", "--output"],
        expects_value: true,
    },
    FlagSpec {
        name: "source_fps",
        aliases: &["--source-fps"],
        expects_value: true,
    },
    FlagSpec {
        name: "fps",
        aliases: &["--fps"],
        expects_value: true,
    },
    FlagSpec {
        name: "width",
        aliases: &["-W", "--width"],
        expects_value: true,
    },
    FlagSpec {
        name: "quality",
        aliases: &["-Q", "--quality"],
        expects_value: true,
    },
    FlagSpec {
        name: "motion_quality",
        aliases: &["--motion-quality"],
        expects_value: true,
    },
    FlagSpec {
        name: "lossy_quality",
        aliases: &["--lossy-quality"],
        expects_value: true,
    },
    FlagSpec {
        name: "logging",
        aliases: &["-l", "--logging"],
        expects_value: false,
    },
];

pub fn run() -> io::Result<()> {
    let mut args = crate::utils::cli_args("quickgif");
    if needs_video_prompt(&args) {
        match Text::new("Video file").prompt() {
            Ok(path) => {
                let path = path.trim();
                if path.is_empty() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "No video file provided",
                    ));
                }
                args.insert(0, path.to_string());
            }
            Err(inquire::error::InquireError::OperationCanceled)
            | Err(inquire::error::InquireError::OperationInterrupted) => return Ok(()),
            Err(err) => return Err(io::Error::new(io::ErrorKind::Other, err.to_string())),
        }
    }
    let (input, flags) = parse_quickgif_args(&args)?;

    let logging = flags.get("logging").map_or(false, |f| f.is_set);

    report::title("QuickGIF: video → GIF (ffmpeg + gifski)");
    report::info(&format!("Input: {}", input.display()));

    let mut source_fps = resolve_initial_source_fps(&flags)?;
    let frames_dir = frames_dir_for_video(&input);
    let force_re_extract = resolve_initial_extract(&frames_dir, source_fps)?;

    ensure_png_sequence(&input, source_fps, logging, force_re_extract)?;
    let mut frames = collect_frame_paths(&frames_dir)?;

    let mut opts = build_gifski_options(&flags, source_fps)?;
    let mut output = output_path(&input, flags.get("output"), 1);
    let mut version = 1u32;

    loop {
        report::info(&format!("--- GIF version {} ---", version));
        print_gifski_options(&opts, &output, source_fps);
        encode_gif(&output, &frames, &opts, logging)?;

        match prompt_next_action()? {
            NextAction::Done => break,
            NextAction::NewGifskiSettings => {
                version += 1;
                opts = prompt_gifski_options(&opts, source_fps)?;
                output = prompt_output_path(&input, version, &output)?;
            }
            NextAction::ChangeSourceFps => {
                source_fps = prompt_source_fps(Some(source_fps))?;
                reextract_png_sequence(&input, source_fps, logging)?;
                frames = collect_frame_paths(&frames_dir)?;
                version += 1;
                opts = prompt_gifski_options(&opts, source_fps)?;
                output = prompt_output_path(&input, version, &output)?;
            }
        }
    }

    delete_frames_dir(&frames_dir)?;
    report::done();
    Ok(())
}

enum NextAction {
    Done,
    NewGifskiSettings,
    ChangeSourceFps,
}

fn prompt_next_action() -> io::Result<NextAction> {
    let choice = Select::new(
        "Create another GIF?",
        vec![NEXT_GIFSKI, NEXT_SOURCE_FPS, NEXT_DONE],
    )
    .prompt()
    .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;

    Ok(match choice {
        NEXT_GIFSKI => NextAction::NewGifskiSettings,
        NEXT_SOURCE_FPS => NextAction::ChangeSourceFps,
        NEXT_DONE => NextAction::Done,
        _ => NextAction::Done,
    })
}

fn resolve_initial_source_fps(flags: &HashMap<String, FlagResult>) -> io::Result<u32> {
    if let Some(f) = flags.get("source_fps") {
        if f.is_set {
            let raw = f.value.as_deref().ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "--source-fps expects a value")
            })?;
            return parse_fps_flag(raw);
        }
    }
    prompt_source_fps(None)
}

fn resolve_initial_extract(frames_dir: &Path, source_fps: u32) -> io::Result<bool> {
    if !png_folder_has_frames(frames_dir)? {
        return Ok(false);
    }
    let marked = read_source_fps_marker(frames_dir);
    if marked == Some(source_fps) {
        let reuse = Select::new(
            "PNG folder already has frames at this source fps. Re-extract from video?",
            vec!["No — reuse existing frames", "Yes — re-extract"],
        )
        .with_starting_cursor(0)
        .prompt()
        .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
        return Ok(reuse == "Yes — re-extract");
    }
    Ok(true)
}

fn prompt_source_fps(current: Option<u32>) -> io::Result<u32> {
    let help = "Frames are sampled with ffmpeg's fps filter (e.g. 30 on a 60fps video keeps every 2nd frame). \
                gifski --fps should usually match for natural playback.";
    let raw = if let Some(fps) = current {
        let default = fps.to_string();
        Text::new("Source FPS (ffmpeg extraction rate)")
            .with_default(&default)
            .with_help_message(help)
            .prompt()
    } else {
        Text::new("Source FPS (ffmpeg extraction rate)")
            .with_help_message(help)
            .prompt()
    }
    .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
    parse_fps_flag(raw.trim())
}

fn prompt_gifski_options(previous: &GifskiOptions, source_fps: u32) -> io::Result<GifskiOptions> {
    report::info(&format!(
        "Enter gifski settings (leave blank to keep previous; --fps playback defaults to source fps {source_fps}):"
    ));

    Ok(GifskiOptions {
        fps: prompt_optional_u32(
            "gifski --fps (playback)",
            previous.fps.or(Some(source_fps)),
            parse_fps_flag,
        )?,
        width: prompt_optional_u32("--width", previous.width, parse_width_flag)?,
        quality: prompt_optional_u8("--quality", previous.quality, |s| {
            parse_quality_flag("quality", s)
        })?,
        motion_quality: prompt_optional_u8("--motion-quality", previous.motion_quality, |s| {
            parse_quality_flag("motion-quality", s)
        })?,
        lossy_quality: prompt_optional_u8("--lossy-quality", previous.lossy_quality, |s| {
            parse_quality_flag("lossy-quality", s)
        })?,
    })
}

fn prompt_optional_u32(
    label: &str,
    previous: Option<u32>,
    parse: fn(&str) -> io::Result<u32>,
) -> io::Result<Option<u32>> {
    let default = previous
        .map(|v| v.to_string())
        .unwrap_or_else(|| "unchanged".to_string());
    let raw = Text::new(label)
        .with_help_message(&format!("Current: {default}. Leave empty to keep."))
        .prompt()
        .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(previous);
    }
    parse(trimmed).map(Some)
}

fn prompt_optional_u8(
    label: &str,
    previous: Option<u8>,
    parse: fn(&str) -> io::Result<u8>,
) -> io::Result<Option<u8>> {
    let default = previous
        .map(|v| v.to_string())
        .unwrap_or_else(|| "unchanged".to_string());
    let raw = Text::new(label)
        .with_help_message(&format!("Current: {default}. Leave empty to keep."))
        .prompt()
        .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(previous);
    }
    parse(trimmed).map(Some)
}

fn prompt_output_path(input: &Path, version: u32, previous_output: &Path) -> io::Result<PathBuf> {
    let default = versioned_output_path(input, version)
        .to_string_lossy()
        .into_owned();
    let raw = Text::new("Output GIF path")
        .with_default(&default)
        .with_help_message(&format!(
            "Previous: {}. Press Enter for default.",
            previous_output.display()
        ))
        .prompt()
        .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
    Ok(PathBuf::from(raw.trim()))
}

fn versioned_output_path(input: &Path, version: u32) -> PathBuf {
    let parent = input.parent().unwrap_or_else(|| Path::new("."));
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("video");
    if version <= 1 {
        parent.join(format!("{stem}.gif"))
    } else {
        parent.join(format!("{stem}_{version}.gif"))
    }
}

fn needs_video_prompt(args: &[String]) -> bool {
    if !io::stdin().is_terminal() {
        return false;
    }
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if !arg.starts_with('-') {
            return false;
        }
        if QUICKGIF_FLAGS
            .iter()
            .find(|spec| spec.aliases.contains(&arg.as_str()))
            .is_some_and(|spec| spec.expects_value)
        {
            iter.next();
        }
    }
    true
}

fn parse_quickgif_args(args: &[String]) -> io::Result<(PathBuf, HashMap<String, FlagResult>)> {
    let mut flag_args: Vec<String> = Vec::new();
    let mut positionals: Vec<String> = Vec::new();
    let mut iter = args.iter().peekable();

    while let Some(arg) = iter.next() {
        if arg.starts_with('-') {
            flag_args.push(arg.clone());
            if let Some(spec) = QUICKGIF_FLAGS
                .iter()
                .find(|s| s.aliases.contains(&arg.as_str()))
            {
                if spec.expects_value {
                    if let Some(val) = iter.next() {
                        flag_args.push(val.clone());
                    } else {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidInput,
                            format!("Flag '{}' expects a value", arg),
                        ));
                    }
                }
            }
        } else {
            positionals.push(arg.clone());
        }
    }

    let (_, flags) = parse_args(&flag_args, QUICKGIF_FLAGS)?;

    let input = match positionals.len() {
        0 => {
            if flags.get("check").map_or(false, |f| f.is_set) {
                return Ok((PathBuf::new(), flags));
            }
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Usage: quickgif [OPTIONS] <video>\n       quickgif --check",
            ));
        }
        1 => PathBuf::from(&positionals[0]),
        n => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("Expected one video file, got {} arguments", n),
            ));
        }
    };

    if !input.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("Video file not found: {}", input.display()),
        ));
    }

    Ok((input, flags))
}

fn build_gifski_options(
    flags: &HashMap<String, FlagResult>,
    source_fps: u32,
) -> io::Result<GifskiOptions> {
    let fps = match flags.get("fps") {
        Some(f) if f.is_set => Some(parse_fps_flag(f.value.as_deref().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "--fps expects a value")
        })?)?),
        _ => Some(source_fps),
    };
    let width = match flags.get("width") {
        Some(f) if f.is_set => Some(parse_width_flag(f.value.as_deref().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "--width expects a value")
        })?)?),
        _ => None,
    };
    let quality = match flags.get("quality") {
        Some(f) if f.is_set => Some(parse_quality_flag(
            "quality",
            f.value.as_deref().ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "--quality expects a value")
            })?,
        )?),
        _ => None,
    };
    let motion_quality = match flags.get("motion_quality") {
        Some(f) if f.is_set => Some(parse_quality_flag(
            "motion-quality",
            f.value.as_deref().ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "--motion-quality expects a value",
                )
            })?,
        )?),
        _ => None,
    };
    let lossy_quality = match flags.get("lossy_quality") {
        Some(f) if f.is_set => Some(parse_quality_flag(
            "lossy-quality",
            f.value.as_deref().ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "--lossy-quality expects a value",
                )
            })?,
        )?),
        _ => None,
    };

    Ok(GifskiOptions {
        fps,
        width,
        quality,
        motion_quality,
        lossy_quality,
    })
}

fn output_path(input: &Path, output_flag: Option<&FlagResult>, version: u32) -> PathBuf {
    if version == 1 {
        if let Some(flag) = output_flag {
            if flag.is_set {
                if let Some(ref value) = flag.value {
                    return PathBuf::from(value);
                }
            }
        }
    }
    versioned_output_path(input, version)
}

fn frames_dir_for_video(input: &Path) -> PathBuf {
    input
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(PNG_FOLDER_NAME)
}

fn png_folder_has_frames(frames_dir: &Path) -> io::Result<bool> {
    if !frames_dir.is_dir() {
        return Ok(false);
    }
    Ok(!collect_frame_paths(frames_dir)?.is_empty())
}

fn read_source_fps_marker(frames_dir: &Path) -> Option<u32> {
    let path = frames_dir.join(SOURCE_FPS_MARKER);
    let raw = fs::read_to_string(path).ok()?;
    parse_fps_flag(raw.trim()).ok()
}

fn ensure_png_sequence(
    input: &Path,
    source_fps: u32,
    logging: bool,
    force_re_extract: bool,
) -> io::Result<PathBuf> {
    check_dependencies(&["ffmpeg", "gifski"], None)?;

    if !input.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("Input video not found: {}", input.display()),
        ));
    }

    let frames_dir = frames_dir_for_video(input);
    let has_frames = png_folder_has_frames(&frames_dir)?;
    let marked_fps = read_source_fps_marker(&frames_dir);

    if has_frames && !force_re_extract {
        if marked_fps == Some(source_fps) {
            let count = collect_frame_paths(&frames_dir)?.len();
            report::info_indent(&format!(
                "Using {} existing frame(s) at {} source fps in {}",
                count,
                source_fps,
                frames_dir.display()
            ));
            return Ok(frames_dir);
        }
        if marked_fps.is_some() {
            report::info_indent(&format!(
                "Existing frames were extracted at {} fps; re-extracting at {} fps",
                marked_fps.unwrap(),
                source_fps
            ));
        }
    }

    extract_png_sequence_at_fps(input, &frames_dir, source_fps, logging)?;

    let frames = collect_frame_paths(&frames_dir)?;
    if frames.is_empty() {
        let _ = fs::remove_dir_all(&frames_dir);
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "ffmpeg produced no PNG frames",
        ));
    }

    report::info_indent(&format!(
        "Extracted {} frame(s) to {}",
        frames.len(),
        frames_dir.display()
    ));
    Ok(frames_dir)
}

fn collect_frame_paths(frames_dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut frames: Vec<PathBuf> = fs::read_dir(frames_dir)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("png"))
                .unwrap_or(false)
        })
        .collect();
    frames.sort();
    Ok(frames)
}

fn encode_gif(
    output: &Path,
    frames: &[PathBuf],
    opts: &GifskiOptions,
    logging: bool,
) -> io::Result<()> {
    if frames.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "No PNG frames to encode",
        ));
    }
    run_gifski(output, frames, opts, logging)?;
    report::created(output);
    preview_gif(output, logging)?;
    Ok(())
}

fn preview_gif(output: &Path, logging: bool) -> io::Result<()> {
    let size = file_size(output)?;
    report::info(&format!("GIF size: {size}"));

    let deps = check_dependencies(&[], Some(&["ffplay"]))?;
    if !deps.is_available("ffplay") {
        return Ok(());
    }

    let mut cmd = Command::new("ffplay");
    cmd.arg("-loop").arg("0").arg("-hide_banner").arg(output);
    if !logging {
        cmd.arg("-loglevel").arg("error");
    }
    let status = cmd.status()?;
    if !status.success() {
        report::warn("ffplay exited with an error");
    }
    Ok(())
}

fn delete_frames_dir(frames_dir: &Path) -> io::Result<()> {
    if frames_dir.exists() {
        fs::remove_dir_all(frames_dir)?;
        report::info_indent(&format!("Removed {}", frames_dir.display()));
    }
    Ok(())
}

fn reextract_png_sequence(input: &Path, source_fps: u32, logging: bool) -> io::Result<PathBuf> {
    let frames_dir = frames_dir_for_video(input);
    extract_png_sequence_at_fps(input, &frames_dir, source_fps, logging)?;
    Ok(frames_dir)
}

fn extract_png_sequence_at_fps(
    input: &Path,
    frames_dir: &Path,
    source_fps: u32,
    logging: bool,
) -> io::Result<()> {
    if frames_dir.exists() {
        fs::remove_dir_all(frames_dir)?;
    }
    fs::create_dir_all(frames_dir)?;

    report::info(&format!(
        "Extracting PNG sequence with ffmpeg at {} fps…",
        source_fps
    ));
    let pattern = frames_dir.join(FRAME_PATTERN);
    let fps_filter = format!("fps={}", source_fps);
    let mut cmd = Command::new("ffmpeg");
    cmd.arg("-y")
        .arg("-i")
        .arg(input)
        .arg("-vf")
        .arg(&fps_filter)
        .arg(&pattern);
    if !logging {
        cmd.arg("-hide_banner").arg("-loglevel").arg("error");
    }
    cmd.stdout(Stdio::inherit());
    cmd.stderr(Stdio::inherit());
    let status = cmd.status()?;
    if !status.success() {
        return Err(io::Error::new(
            io::ErrorKind::Other,
            "ffmpeg failed to extract PNG frames",
        ));
    }

    fs::write(frames_dir.join(SOURCE_FPS_MARKER), source_fps.to_string())?;
    Ok(())
}

fn print_source_fps(source_fps: u32) {
    report::info_indent(&format!(
        "Source fps: {} (ffmpeg `fps` filter — drops frames before gifski)",
        source_fps
    ));
}

fn print_gifski_options(opts: &GifskiOptions, output: &Path, source_fps: u32) {
    report::info(&format!("Output: {}", output.display()));
    print_source_fps(source_fps);
    if opts.fps.is_some()
        || opts.width.is_some()
        || opts.quality.is_some()
        || opts.motion_quality.is_some()
        || opts.lossy_quality.is_some()
    {
        report::info("Gifski options (playback speed for PNG input):");
        if let Some(fps) = opts.fps {
            report::info_indent(&format!("--fps {}", fps));
        }
        if let Some(w) = opts.width {
            report::info_indent(&format!("--width {}", w));
        }
        if let Some(q) = opts.quality {
            report::info_indent(&format!("--quality {}", q));
        }
        if let Some(q) = opts.motion_quality {
            report::info_indent(&format!("--motion-quality {}", q));
        }
        if let Some(q) = opts.lossy_quality {
            report::info_indent(&format!("--lossy-quality {}", q));
        }
    }
}

fn run_gifski(
    output: &Path,
    frames: &[PathBuf],
    opts: &GifskiOptions,
    logging: bool,
) -> io::Result<()> {
    report::info("Encoding GIF with gifski…");
    let mut cmd = Command::new("gifski");
    cmd.arg("-o").arg(output);
    if let Some(fps) = opts.fps {
        cmd.arg("--fps").arg(fps.to_string());
    }
    if let Some(w) = opts.width {
        cmd.arg("--width").arg(w.to_string());
    }
    if let Some(q) = opts.quality {
        cmd.arg("--quality").arg(q.to_string());
    }
    if let Some(q) = opts.motion_quality {
        cmd.arg("--motion-quality").arg(q.to_string());
    }
    if let Some(q) = opts.lossy_quality {
        cmd.arg("--lossy-quality").arg(q.to_string());
    }
    if !logging {
        cmd.arg("--quiet");
    }
    for frame in frames {
        cmd.arg(frame);
    }

    let status = if logging {
        cmd.stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .status()?
    } else {
        cmd.output().map(|o| run_output_status(&o))?
    };

    if !status.success() {
        return Err(io::Error::new(
            io::ErrorKind::Other,
            "gifski failed to create GIF",
        ));
    }
    Ok(())
}

fn run_output_status(output: &Output) -> std::process::ExitStatus {
    output.status
}

fn validate_quality(name: &str, value: u8) -> io::Result<()> {
    if (1..=100).contains(&value) {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} must be between 1 and 100, got {}", name, value),
        ))
    }
}

fn parse_quality_flag(name: &str, raw: &str) -> io::Result<u8> {
    let value: u8 = raw.parse().map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} expects a number 1–100, got '{}'", name, raw),
        )
    })?;
    validate_quality(name, value)?;
    Ok(value)
}

fn parse_fps_flag(raw: &str) -> io::Result<u32> {
    let fps: u32 = raw.parse().map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("--fps expects a positive integer, got '{}'", raw),
        )
    })?;
    if fps == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "--fps must be greater than 0",
        ));
    }
    Ok(fps)
}

fn parse_width_flag(raw: &str) -> io::Result<u32> {
    let w: u32 = raw.parse().map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("--width expects a positive integer, got '{}'", raw),
        )
    })?;
    if w == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "--width must be greater than 0",
        ));
    }
    Ok(w)
}
