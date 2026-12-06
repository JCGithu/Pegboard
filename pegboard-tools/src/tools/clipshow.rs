// Generate a slideshow video from images and video clips in the current (or given) folder using FFmpeg.
// Requires ImageMagick: images are converted to PNG with -auto-orient; video clips are included as-is at full length.
// Defaults: 1080p, images resized to fit, 15 seconds per image; videos play in full.

use crate::report;
use crate::utils::{
    check_dependencies, command_available, parse_args, user_prompt, FlagResult, FlagSpec,
};
use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use walkdir::WalkDir;

// HEIC/HEIF omitted: many FFmpeg builds lack libheif; convert those to JPEG first if needed
const IMAGE_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "gif", "bmp", "tiff", "tif", "webp"];

const UNSUPPORTED_HEIC_EXTENSIONS: &[&str] = &["heic", "heif"];

const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "avi", "mov", "mkv", "wmv", "flv", "webm", "m4v", "3gp", "mpg", "mpeg",
];

const DEFAULT_WIDTH: u32 = 1920;
const DEFAULT_HEIGHT: u32 = 1080;
const AUDIO_SAMPLE_RATE: u32 = 44100;
const DEFAULT_DURATION_SECS: u32 = 15;
const DEFAULT_FPS: u32 = 25;
const DEFAULT_OUTPUT_NAME: &str = "clipshow.mp4";

static CLIPSHOW_FLAGS: &[FlagSpec] = &[
    FlagSpec {
        name: "output",
        aliases: &["-o", "--output"],
        expects_value: true,
    },
    FlagSpec {
        name: "duration",
        aliases: &["-t", "--duration"],
        expects_value: true,
    },
    FlagSpec {
        name: "resolution",
        aliases: &["-r", "--resolution"],
        expects_value: true,
    },
    FlagSpec {
        name: "fps",
        aliases: &["-fps", "--fps"],
        expects_value: true,
    },
    FlagSpec {
        name: "fade",
        aliases: &["-f", "--fade"],
        expects_value: true,
    },
    FlagSpec {
        name: "number",
        aliases: &["-n", "--number"],
        expects_value: false,
    },
    FlagSpec {
        name: "logging",
        aliases: &["-l", "--logging"],
        expects_value: false,
    },
    FlagSpec {
        name: "dry",
        aliases: &["-d", "--dry"],
        expects_value: false,
    },
];

#[derive(Clone, Copy, PartialEq)]
enum FadeMode {
    None,
    Cross,
    DipBlack,
    DipWhite,
}

pub fn run() -> io::Result<()> {
    let args = crate::utils::cli_args("clipshow");
    let (base_dir, flags) = parse_args(&args, CLIPSHOW_FLAGS)?;

    check_dependencies(&["ffmpeg"], None)?;
    let magick = imagemagick_cmd().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "ImageMagick is required but not found in PATH. Install ImageMagick (magick or convert command).",
        )
    })?;

    let duration_secs = parse_duration(flags.get("duration").unwrap_or(&FlagResult::default()));
    let (width, height) =
        parse_resolution(flags.get("resolution").unwrap_or(&FlagResult::default()));
    let output_path = output_path(&base_dir, flags.get("output"));
    let dry = flags.get("dry").map_or(false, |f| f.is_set);
    let logging = flags.get("logging").map_or(false, |f| f.is_set);
    let fps = parse_fps(flags.get("fps").unwrap_or(&FlagResult::default()));
    let fade_mode = parse_fade(flags.get("fade"));
    let show_number = flags.get("number").map_or(false, |f| f.is_set);

    report::scanning(&base_dir);
    report::info(&format!(
        "Settings: {}x{}, {}s per image, {} fps, output: {}{}",
        width,
        height,
        duration_secs,
        fps,
        output_path.display(),
        if show_number {
            ", segment numbers on"
        } else {
            ""
        }
    ));
    if dry {
        report::info("(dry run – no output file will be written)");
    }

    let media = collect_media(&base_dir, &output_path)?;
    let heic_paths = collect_heic_heif(&base_dir)?;
    if media.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "No image or video files found in directory.",
        ));
    }
    let n_images = media.iter().filter(|(_, is_video)| !is_video).count();
    let n_videos = media.iter().filter(|(_, is_video)| *is_video).count();
    report::info(&format!(
        "Found {} image(s), {} video(s).",
        n_images, n_videos
    ));
    if !heic_paths.is_empty() {
        report::warn(&format!(
            "Skipped {} HEIC/HEIF image(s) (not supported by this FFmpeg build):",
            heic_paths.len()
        ));
        for p in &heic_paths {
            report::warn(&format!(
                "  {}",
                p.file_name().unwrap_or(p.as_os_str()).to_string_lossy()
            ));
        }
        report::warn(
            "Convert to JPEG or another supported format to include them in the slideshow.",
        );
    }

    if dry {
        report::info(&format!(
            "Would create slideshow from {} image(s) and {} video(s).",
            n_images, n_videos
        ));
        return Ok(());
    }

    if n_videos > 0 {
        check_dependencies(&["ffprobe"], None)?;
    }

    let keep_pngs =
        n_images > 0 && user_prompt("Keep converted PNGs after run (for quicker iteration)?");

    // Build segment list: (path, duration_secs, is_video). Images -> PNG with duration_secs; videos -> as-is with real duration.
    let png_dir = base_dir.join(".clipshow_png");
    fs::create_dir_all(&png_dir)?;
    let duration_secs_f = duration_secs as f64;
    let mut segments: Vec<(PathBuf, f64, bool)> = Vec::with_capacity(media.len());
    let mut png_index = 0usize;
    report::info("Converting images to PNG…");
    for (path, is_video) in &media {
        if *is_video {
            let dur = get_video_duration(path)?;
            segments.push((path.clone(), dur, true));
        } else {
            let png_name = format!("{:05}.png", png_index);
            png_index += 1;
            let dest = png_dir.join(&png_name);
            if dest.exists() {
                segments.push((dest, duration_secs_f, false));
            } else {
                run_magick_auto_orient(&magick, path, &dest).map_err(|e| {
                    io::Error::new(io::ErrorKind::Other, format!("{}: {}", path.display(), e))
                })?;
                segments.push((dest, duration_secs_f, false));
                if (png_index) % 50 == 0 || png_index == n_images {
                    report::info(&format!("  {} / {} images …", png_index, n_images));
                }
            }
        }
    }
    report::info(&format!("Processed {} images.", n_images));

    let mixed = n_images > 0 && n_videos > 0;
    // setsar=1 normalizes SAR so concat filter receives matching parameters (avoids "parameters do not match").
    let scale_pad = format!(
        "scale={}:{}:force_original_aspect_ratio=decrease:out_range=tv,pad={}:{}:(ow-iw)/2:(oh-ih)/2,setsar=1",
        width, height, width, height
    );
    // Audio is baked in during encoding (silence for images, real audio for videos).
    let status = if mixed {
        // Concat demuxer can't mix images and video (one decoder for whole list). So we encode each
        // segment individually (one FFmpeg per segment, 1 input = minimal memory), then concat demuxer.
        run_ffmpeg_encode_segments_then_concat(
            &base_dir,
            &segments,
            &scale_pad,
            fps,
            &output_path,
            logging,
            fade_mode,
            show_number,
        )?
    } else {
        // Images-only or videos-only: concat demuxer works (one stream type).
        // For images-only with Cross and small count, use xfade.
        let use_crossfade =
            n_images > 0 && fade_mode == FadeMode::Cross && segments.len() <= CROSSFADE_MAX_IMAGES;
        let s = if use_crossfade {
            let dir = base_dir.join(".clipshow_intermediates");
            fs::create_dir_all(&dir)?;
            let out = dir.join("crossfade_group.mp4");
            let status = run_ffmpeg_image_group_crossfade(
                &segments,
                &scale_pad,
                fps,
                &out,
                &base_dir,
                logging,
                show_number,
                0,
            )?;
            if status.success() {
                fs::rename(&out, &output_path)
                    .or_else(|_| fs::copy(&out, &output_path).map(|_| ()))?;
                let _ = fs::remove_dir_all(&dir);
            }
            status
        } else {
            if n_images > 0 && fade_mode == FadeMode::Cross && segments.len() > CROSSFADE_MAX_IMAGES
            {
                report::warn(&format!(
                    "Crossfade skipped ({} images > max {}); using no fade.",
                    segments.len(),
                    CROSSFADE_MAX_IMAGES
                ));
            }
            let concat_list_path = base_dir.join(".clipshow_concat_list.txt");
            write_concat_list_segments_demuxer(&concat_list_path, &segments, &base_dir)?;
            let s = run_ffmpeg_concat_demuxer(
                &concat_list_path,
                n_images > 0,
                &scale_pad,
                fps,
                &output_path,
                logging,
                fade_mode,
                show_number,
                0,
                &segments,
            )?;
            let _ = fs::remove_file(&concat_list_path);
            s
        };
        s
    };

    if status.success() {
        if !keep_pngs {
            let _ = fs::remove_dir_all(&png_dir);
        } else {
            report::info("Left .clipshow_png (as requested)");
        }
        report::created(&output_path);
    } else {
        report::warn("ffmpeg failed to create slideshow.");
        if !keep_pngs
            && png_dir.exists()
            && user_prompt("Delete converted PNGs (.clipshow_png) for quicker retry?")
        {
            let _ = fs::remove_dir_all(&png_dir);
            report::info("Removed .clipshow_png");
        } else if keep_pngs {
            report::info("Left .clipshow_png (as requested)");
        }
        return Err(io::Error::new(
            io::ErrorKind::Other,
            "ffmpeg failed to create slideshow.",
        ));
    }

    Ok(())
}

/// Collect image and video paths in dir, sorted by path. Returns (path, is_video).
/// Skips exclude_path (e.g. the slideshow output file) so we don't probe or include it.
fn collect_media(dir: &Path, exclude_path: &Path) -> io::Result<Vec<(PathBuf, bool)>> {
    let mut entries: Vec<(PathBuf, bool)> = WalkDir::new(dir)
        .min_depth(1)
        .max_depth(1)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| {
            let path = e.path().to_path_buf();
            if path == exclude_path
                || (path.file_name() == exclude_path.file_name()
                    && path.parent() == exclude_path.parent())
            {
                return None;
            }
            let ext = path
                .extension()
                .and_then(|x| x.to_str())
                .map(|x| x.to_lowercase())?;
            if IMAGE_EXTENSIONS.contains(&ext.as_str()) {
                Some((path, false))
            } else if VIDEO_EXTENSIONS.contains(&ext.as_str()) {
                Some((path, true))
            } else {
                None
            }
        })
        .collect();
    entries.sort_by_cached_key(|(p, _)| p.to_string_lossy().to_string());
    Ok(entries)
}

/// Check if a video file has an audio stream.
fn video_has_audio(path: &Path) -> io::Result<bool> {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "a",
            "-show_entries",
            "stream=codec_type",
            "-of",
            "csv=p=0",
        ])
        .arg(path)
        .output()?;
    if !out.status.success() {
        return Ok(false);
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Ok(!s.is_empty())
}

fn get_video_duration(path: &Path) -> io::Result<f64> {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "default=noprint_wrappers=1:nokey=1",
        ])
        .arg(path)
        .output()?;
    if !out.status.success() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "ffprobe failed for {}: {}",
                path.display(),
                String::from_utf8_lossy(&out.stderr)
            ),
        ));
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    s.parse::<f64>().map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("ffprobe did not return a duration for {}", path.display()),
        )
    })
}

fn collect_heic_heif(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut paths: Vec<PathBuf> = WalkDir::new(dir)
        .min_depth(1)
        .max_depth(1)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| {
            e.file_type().is_file()
                && e.path()
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .map(|ext| UNSUPPORTED_HEIC_EXTENSIONS.contains(&ext.to_lowercase().as_str()))
                    .unwrap_or(false)
        })
        .map(|e| e.path().to_path_buf())
        .collect();
    paths.sort_by_cached_key(|p| p.to_string_lossy().to_string());
    Ok(paths)
}

/// Prefer "magick" (ImageMagick 7), fall back to "convert" (ImageMagick 6).
fn imagemagick_cmd() -> Option<String> {
    if command_available("magick") {
        return Some("magick".to_string());
    }
    if command_available("convert") {
        return Some("convert".to_string());
    }
    None
}

fn run_magick_auto_orient(magick: &str, src: &Path, dest: &Path) -> io::Result<()> {
    let status = if magick == "magick" {
        Command::new("magick")
            .arg(src)
            .arg("-auto-orient")
            .arg(dest)
            .status()?
    } else {
        Command::new("convert")
            .arg(src)
            .arg("-auto-orient")
            .arg(dest)
            .status()?
    };
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::Other,
            format!("ImageMagick exited with {}", status),
        ))
    }
}

/// Escape path for concat demuxer: single quotes in path must be doubled.
fn escape_concat_path(path: &Path) -> String {
    path.to_string_lossy().replace('\'', "'\\''")
}

/// Concat demuxer list: one "file" + "duration" per segment. Uses absolute paths for reliability.
/// The concat demuxer applies "duration" to the *preceding* file; the last file would get no duration.
/// So we duplicate the last file at the end so the last segment displays for the intended duration.
fn write_concat_list_segments_demuxer(
    path: &Path,
    segments: &[(PathBuf, f64, bool)],
    _list_dir: &Path,
) -> io::Result<()> {
    let mut f = fs::File::create(path)?;
    for (p, dur, _) in segments {
        let abs = p.canonicalize().unwrap_or_else(|_| p.clone());
        let escaped = escape_concat_path(&abs);
        writeln!(f, "file '{}'", escaped)?;
        writeln!(f, "duration {}", dur)?;
    }
    if let Some((p, _, _)) = segments.last() {
        let abs = p.canonicalize().unwrap_or_else(|_| p.clone());
        let escaped = escape_concat_path(&abs);
        writeln!(f, "file '{}'", escaped)?;
    }
    f.sync_all()?;
    Ok(())
}

/// Run FFmpeg with concat demuxer (images-only or videos-only).
/// segment_num_offset: for show_number, first segment displays this+1 (for grouped encoding).
fn run_ffmpeg_concat_demuxer(
    concat_list_path: &Path,
    use_framerate: bool,
    scale_pad: &str,
    fps: u32,
    output_path: &Path,
    logging: bool,
    _fade_mode: FadeMode,
    show_number: bool,
    segment_num_offset: usize,
    segments: &[(PathBuf, f64, bool)],
) -> io::Result<std::process::ExitStatus> {
    let mut vf = scale_pad.to_string();
    let fd = FADE_DURATION_SECS;
    let dip_color = match _fade_mode {
        FadeMode::DipBlack => "black",
        FadeMode::DipWhite => "white",
        _ => "",
    };
    if use_framerate && !dip_color.is_empty() {
        // Fade only for image segments: per-segment dip fade
        let mut cumul = 0.0f64;
        for (_, dur, _) in segments.iter() {
            let start = cumul;
            let end = cumul + dur;
            cumul = end;
            if *dur >= fd * 2.0 {
                let out_start = end - fd;
                vf.push_str(&format!(
                    ",fade=in:st={}:d={}:color={}:enable='between(t\\,{}\\,{})',fade=out:st={}:d={}:color={}:enable='between(t\\,{}\\,{})'",
                    start, fd, dip_color, start, end, out_start, fd, dip_color, start, end
                ));
            }
        }
    }
    if show_number && !segments.is_empty() {
        let font = drawtext_fontfile();
        let mut cumul = 0.0f64;
        for (i, (_, dur, _)) in segments.iter().enumerate() {
            let num = segment_num_offset + i + 1;
            let start = cumul;
            let end = cumul + dur;
            cumul = end;
            let dt = if font.is_empty() {
                format!(",drawtext=text='{}':x=20:y=20:fontcolor=white:fontsize=24:box=1:boxcolor=black:boxborderw=4:enable='between(t\\,{}\\,{})'", num, start, end)
            } else {
                format!(",drawtext={}:text='{}':x=20:y=20:fontcolor=white:fontsize=24:box=1:boxcolor=black:boxborderw=4:enable='between(t\\,{}\\,{})'", font, num, start, end)
            };
            vf.push_str(&dt);
        }
    }
    let mut ffmpeg = Command::new("ffmpeg");
    setup_ffmpeg_fontconfig_env(&mut ffmpeg);
    ffmpeg
        .arg("-nostdin")
        .arg("-y")
        .arg("-err_detect")
        .arg("ignore_err");
    if use_framerate {
        // Images: bound probing to avoid "not enough frames to estimate rate" from concat demuxer.
        // Note: -framerate is not valid for concat demuxer; duration comes from the concat list.
        ffmpeg
            .arg("-probesize")
            .arg("5M")
            .arg("-analyzeduration")
            .arg("5M");
    }
    ffmpeg
        .arg("-f")
        .arg("concat")
        .arg("-safe")
        .arg("0")
        .arg("-i")
        .arg(concat_list_path);
    if use_framerate {
        // Images have no audio; add silent track so concat output has audio (no separate mux needed).
        let total_dur: f64 = segments.iter().map(|(_, d, _)| d).sum();
        ffmpeg
            .arg("-f")
            .arg("lavfi")
            .arg("-i")
            .arg(format!("anullsrc=r={}:cl=stereo", AUDIO_SAMPLE_RATE))
            .arg("-t")
            .arg(total_dur.to_string());
    }
    ffmpeg
        .arg("-vf")
        .arg(&vf)
        .arg("-c:v")
        .arg("libx264")
        .arg("-pix_fmt")
        .arg("yuv420p")
        .arg("-r")
        .arg(fps.to_string());
    if use_framerate {
        ffmpeg
            .arg("-map")
            .arg("0:v")
            .arg("-map")
            .arg("1:a")
            .arg("-c:a")
            .arg("aac")
            .arg("-q:a")
            .arg("2")
            .arg("-shortest");
    } else {
        // Videos: keep audio, encode to AAC. Use 0:a? in case some clips lack audio.
        ffmpeg
            .arg("-map")
            .arg("0:v")
            .arg("-map")
            .arg("0:a?")
            .arg("-c:a")
            .arg("aac")
            .arg("-ar")
            .arg(AUDIO_SAMPLE_RATE.to_string())
            .arg("-ac")
            .arg(AUDIO_CHANNELS.to_string())
            .arg("-q:a")
            .arg("2");
    }
    ffmpeg.arg(output_path);
    if !logging {
        ffmpeg.arg("-hide_banner").arg("-loglevel").arg("info");
    }
    ffmpeg.stdout(std::process::Stdio::inherit());
    ffmpeg.stderr(std::process::Stdio::inherit());
    ffmpeg.status()
}

const FADE_DURATION_SECS: f64 = 0.5;
const XFADE_DURATION_SECS: f64 = 1.0;
/// Max images for crossfade (uses concat filter = memory per input).
const CROSSFADE_MAX_IMAGES: usize = 8;

/// Fontfile for drawtext. On Windows, use explicit path to avoid Fontconfig "Cannot load default config file" error.
/// Escaping: FFmpeg filter needs \\: for drive letter (second-level escape per FFmpeg docs).
#[cfg(windows)]
fn drawtext_fontfile() -> &'static str {
    "fontfile=C\\\\:/Windows/Fonts/arial.ttf"
}
#[cfg(not(windows))]
fn drawtext_fontfile() -> &'static str {
    ""
}

/// On Windows, set FONTCONFIG_FILE to a minimal config to suppress "Cannot load default config file" errors.
/// FFmpeg still uses our explicit fontfile; this just silences fontconfig's fallback attempt.
#[cfg(windows)]
fn setup_ffmpeg_fontconfig_env(cmd: &mut Command) {
    let fonts_conf = env::temp_dir().join("clipshow_fonts.conf");
    if !fonts_conf.exists() {
        let _ = fs::write(
            &fonts_conf,
            r#"<?xml version="1.0"?>
<!DOCTYPE fontconfig SYSTEM "fonts.dtd">
<fontconfig></fontconfig>"#,
        );
    }
    if fonts_conf.exists() {
        cmd.env("FONTCONFIG_FILE", &fonts_conf);
    }
}
#[cfg(not(windows))]
fn setup_ffmpeg_fontconfig_env(_cmd: &mut Command) {}

/// Group consecutive segments by type: (start_idx, end_idx, is_video).
/// e.g. [img,img,img,vid,img,img] -> [(0,3,false), (3,4,true), (4,6,false)]
fn group_segments_by_type(segments: &[(PathBuf, f64, bool)]) -> Vec<(usize, usize, bool)> {
    let mut groups = Vec::new();
    let mut i = 0;
    while i < segments.len() {
        let is_video = segments[i].2;
        let start = i;
        while i < segments.len() && segments[i].2 == is_video {
            i += 1;
        }
        groups.push((start, i, is_video));
    }
    groups
}

/// Encode groups of consecutive same-type segments (images concat together, videos encoded then concat), then merge.
/// e.g. 5 images + 1 video + 5 images → 3 clips → 1 output. Minimal memory, fewer FFmpeg calls.
fn run_ffmpeg_encode_segments_then_concat(
    base_dir: &Path,
    segments: &[(PathBuf, f64, bool)],
    scale_pad: &str,
    fps: u32,
    output_path: &Path,
    logging: bool,
    fade_mode: FadeMode,
    show_number: bool,
) -> io::Result<std::process::ExitStatus> {
    let groups = group_segments_by_type(segments);
    let dir = base_dir.join(".clipshow_intermediates");
    fs::create_dir_all(&dir)?;
    let _cleanup = IntermediatesDirCleanup(&dir);

    report::info(&format!(
        "Encoding {} groups (consecutive images/videos combined)…",
        groups.len()
    ));
    let mut group_paths: Vec<PathBuf> = Vec::with_capacity(groups.len());
    for (g, (start, end, is_video)) in groups.iter().enumerate() {
        let group_segments = &segments[*start..*end];
        let out = dir.join(format!("group_{:04}.mp4", g));
        let status = if *is_video {
            // Video group: encode each video, concat. (Videos may differ in format.)
            encode_video_group(
                group_segments,
                scale_pad,
                fps,
                &out,
                base_dir,
                logging,
                fade_mode,
                show_number,
                *start,
            )?
        } else {
            // Image group: concat demuxer, or concat filter with xfade when Cross and small.
            let use_crossfade =
                fade_mode == FadeMode::Cross && group_segments.len() <= CROSSFADE_MAX_IMAGES;
            if use_crossfade {
                run_ffmpeg_image_group_crossfade(
                    group_segments,
                    scale_pad,
                    fps,
                    &out,
                    base_dir,
                    logging,
                    show_number,
                    *start,
                )?
            } else {
                if fade_mode == FadeMode::Cross && group_segments.len() > CROSSFADE_MAX_IMAGES {
                    report::warn(&format!(
                        "Crossfade skipped for image group of {} (max {} for memory); using no fade.",
                        group_segments.len(),
                        CROSSFADE_MAX_IMAGES
                    ));
                }
                let concat_list = dir.join(format!("group_{:04}_list.txt", g));
                write_concat_list_segments_demuxer(&concat_list, group_segments, base_dir)?;
                run_ffmpeg_concat_demuxer(
                    &concat_list,
                    true,
                    scale_pad,
                    fps,
                    &out,
                    logging,
                    fade_mode,
                    show_number,
                    *start,
                    group_segments,
                )?
            }
        };
        if !status.success() || !out.exists() {
            return Err(io::Error::new(
                io::ErrorKind::Other,
                format!(
                    "ffmpeg failed for group {} (segments {}-{})",
                    g + 1,
                    start + 1,
                    end
                ),
            ));
        }
        group_paths.push(out);
    }

    report::info("Merging groups (streaming, no re-encode)…");
    let concat_list_path = dir.join("concat_list.txt");
    {
        let mut f = fs::File::create(&concat_list_path)?;
        for p in &group_paths {
            let abs = p.canonicalize().unwrap_or_else(|_| p.clone());
            let escaped = escape_concat_path(&abs);
            writeln!(f, "file '{}'", escaped)?;
        }
        f.sync_all()?;
    }

    let mut ffmpeg = Command::new("ffmpeg");
    setup_ffmpeg_fontconfig_env(&mut ffmpeg);
    ffmpeg
        .arg("-nostdin")
        .arg("-y")
        .arg("-f")
        .arg("concat")
        .arg("-safe")
        .arg("0")
        .arg("-i")
        .arg(&concat_list_path)
        .arg("-c")
        .arg("copy")
        .arg(output_path);
    if !logging {
        ffmpeg.arg("-hide_banner").arg("-loglevel").arg("info");
    }
    ffmpeg.stdout(std::process::Stdio::inherit());
    ffmpeg.stderr(std::process::Stdio::inherit());
    ffmpeg.status()
}

/// Encode an image group with xfade crossfade (concat filter). Limited to CROSSFADE_MAX_IMAGES for memory.
fn run_ffmpeg_image_group_crossfade(
    segments: &[(PathBuf, f64, bool)],
    scale_pad: &str,
    fps: u32,
    output_path: &Path,
    _base_dir: &Path,
    logging: bool,
    show_number: bool,
    segment_num_offset: usize,
) -> io::Result<std::process::ExitStatus> {
    let n = segments.len();
    let mut ffmpeg = Command::new("ffmpeg");
    setup_ffmpeg_fontconfig_env(&mut ffmpeg);
    ffmpeg
        .arg("-nostdin")
        .arg("-y")
        .arg("-err_detect")
        .arg("ignore_err");
    for (path, dur, _) in segments {
        ffmpeg
            .arg("-f")
            .arg("image2")
            .arg("-loop")
            .arg("1")
            .arg("-framerate")
            .arg(fps.to_string())
            .arg("-t")
            .arg(dur.to_string())
            .arg("-i")
            .arg(path);
    }
    let font = drawtext_fontfile();
    let font_prefix = if font.is_empty() {
        String::new()
    } else {
        format!("{}:", font)
    };
    let mut filter_parts: Vec<String> = Vec::with_capacity(n + 5);
    for (i, (_path, dur, _)) in segments.iter().enumerate() {
        let mut chain = format!("[{}:v]{},trim=0:{},setpts=PTS-STARTPTS", i, scale_pad, dur);
        if show_number {
            let num = segment_num_offset + i + 1;
            chain.push_str(&format!(
                ",drawtext={}text='{}':x=20:y=20:fontcolor=white:fontsize=24:box=1:boxcolor=black:boxborderw=4",
                font_prefix, num
            ));
        }
        chain.push_str(&format!("[v{}]", i));
        filter_parts.push(chain);
    }
    let durations: Vec<f64> = segments.iter().map(|(_, d, _)| *d).collect();
    let xd = XFADE_DURATION_SECS;
    let mut cumul = durations[0];
    for i in 1..n {
        let offset = cumul - xd;
        let next_label = if i == n - 1 {
            "[outv]".to_string()
        } else {
            format!("[vx{}]", i)
        };
        let first_input = if i == 1 {
            "[v0]".to_string()
        } else {
            format!("[vx{}]", i - 1)
        };
        filter_parts.push(format!(
            "{}[v{}]xfade=transition=fade:duration={}:offset={}{}",
            first_input, i, xd, offset, next_label
        ));
        cumul += durations[i] - xd;
    }
    let total_dur: f64 = durations.iter().sum();
    let filter_complex = format!(
        "{};anullsrc=r={}:cl=stereo,atrim=0:{},asetpts=PTS-STARTPTS[outa];[outv][outa]concat=n=1:v=1:a=1[final]",
        filter_parts.join(";"),
        AUDIO_SAMPLE_RATE,
        total_dur
    );
    let filter_script_path = env::temp_dir().join("clipshow_xfade_filter.txt");
    fs::write(&filter_script_path, &filter_complex)?;
    let _cleanup = XfadeFilterCleanup(&filter_script_path);
    ffmpeg
        .arg("-filter_complex_script")
        .arg(&filter_script_path)
        .arg("-map")
        .arg("[final]")
        .arg("-c:v")
        .arg("libx264")
        .arg("-pix_fmt")
        .arg("yuv420p")
        .arg("-r")
        .arg(fps.to_string())
        .arg("-c:a")
        .arg("aac")
        .arg("-q:a")
        .arg("2")
        .arg(output_path);
    if !logging {
        ffmpeg.arg("-hide_banner").arg("-loglevel").arg("info");
    }
    ffmpeg.stdout(std::process::Stdio::inherit());
    ffmpeg.stderr(std::process::Stdio::inherit());
    ffmpeg.status()
}

struct XfadeFilterCleanup<'a>(&'a Path);
impl Drop for XfadeFilterCleanup<'_> {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.0);
    }
}

/// Encode a group of consecutive videos: each to intermediate, then concat demuxer.
fn encode_video_group(
    segments: &[(PathBuf, f64, bool)],
    scale_pad: &str,
    fps: u32,
    output_path: &Path,
    base_dir: &Path,
    logging: bool,
    fade_mode: FadeMode,
    show_number: bool,
    segment_num_offset: usize,
) -> io::Result<std::process::ExitStatus> {
    let dir = base_dir.join(".clipshow_intermediates");
    let mut video_paths: Vec<PathBuf> = Vec::with_capacity(segments.len());
    for (i, (path, dur, _)) in segments.iter().enumerate() {
        let out = dir.join(format!("vid_{:05}.mp4", segment_num_offset + i));
        let status = encode_one_segment(
            path,
            *dur,
            true,
            scale_pad,
            fps,
            &out,
            logging,
            fade_mode,
            show_number,
            segment_num_offset + i + 1,
        )?;
        if !status.success() || !out.exists() {
            return Err(io::Error::new(
                io::ErrorKind::Other,
                format!("ffmpeg failed for video {}", path.display()),
            ));
        }
        video_paths.push(out);
    }
    let concat_list = dir.join(format!("vid_{:05}_list.txt", segment_num_offset));
    {
        let mut f = fs::File::create(&concat_list)?;
        for p in &video_paths {
            let abs = p.canonicalize().unwrap_or_else(|_| p.clone());
            let escaped = escape_concat_path(&abs);
            writeln!(f, "file '{}'", escaped)?;
        }
        f.sync_all()?;
    }
    let mut ffmpeg = Command::new("ffmpeg");
    setup_ffmpeg_fontconfig_env(&mut ffmpeg);
    ffmpeg
        .arg("-nostdin")
        .arg("-y")
        .arg("-f")
        .arg("concat")
        .arg("-safe")
        .arg("0")
        .arg("-i")
        .arg(&concat_list)
        .arg("-c")
        .arg("copy")
        .arg(output_path);
    if !logging {
        ffmpeg.arg("-hide_banner").arg("-loglevel").arg("error");
    }
    ffmpeg.stdout(std::process::Stdio::null());
    ffmpeg.stderr(if logging {
        std::process::Stdio::inherit()
    } else {
        std::process::Stdio::null()
    });
    ffmpeg.status()
}

/// Encode a single segment (image or video) to MP4 with audio. One input = minimal memory.
/// Images get silent audio; videos keep their audio (or silence if none).
fn encode_one_segment(
    path: &Path,
    dur: f64,
    is_video: bool,
    scale_pad: &str,
    fps: u32,
    output_path: &Path,
    logging: bool,
    fade_mode: FadeMode,
    show_number: bool,
    segment_num: usize,
) -> io::Result<std::process::ExitStatus> {
    let fd = FADE_DURATION_SECS;
    let dip_color = match fade_mode {
        FadeMode::DipBlack => "black",
        FadeMode::DipWhite => "white",
        _ => "",
    };

    let mut vf = format!("{},trim=0:{},setpts=PTS-STARTPTS", scale_pad, dur);
    // Fade only for image segments (not videos)
    if !is_video && !dip_color.is_empty() && dur >= fd * 2.0 {
        let out_start = dur - fd;
        vf.push_str(&format!(
            ",fade=in:st=0:d={}:color={},fade=out:st={}:d={}:color={}",
            fd, dip_color, out_start, fd, dip_color
        ));
    }
    if show_number {
        let font = drawtext_fontfile();
        let font_part = if font.is_empty() {
            format!("drawtext=text='{}':x=20:y=20:fontcolor=white:fontsize=24:box=1:boxcolor=black:boxborderw=4", segment_num)
        } else {
            format!("drawtext={}:text='{}':x=20:y=20:fontcolor=white:fontsize=24:box=1:boxcolor=black:boxborderw=4", font, segment_num)
        };
        vf.push_str(&format!(",{}", font_part));
    }

    let mut ffmpeg = Command::new("ffmpeg");
    setup_ffmpeg_fontconfig_env(&mut ffmpeg);
    ffmpeg
        .arg("-nostdin")
        .arg("-y")
        .arg("-err_detect")
        .arg("ignore_err");
    if is_video {
        ffmpeg.arg("-i").arg(path);
    } else {
        ffmpeg
            .arg("-f")
            .arg("image2")
            .arg("-loop")
            .arg("1")
            .arg("-framerate")
            .arg(fps.to_string())
            .arg("-t")
            .arg(dur.to_string())
            .arg("-i")
            .arg(path);
    }
    let has_audio = is_video && video_has_audio(path).unwrap_or(false);
    if !has_audio {
        // Image or video without audio: add silent track.
        ffmpeg
            .arg("-f")
            .arg("lavfi")
            .arg("-i")
            .arg(format!("anullsrc=r={}:cl=stereo", AUDIO_SAMPLE_RATE))
            .arg("-t")
            .arg(dur.to_string());
    }
    ffmpeg
        .arg("-vf")
        .arg(&vf)
        .arg("-c:v")
        .arg("libx264")
        .arg("-pix_fmt")
        .arg("yuv420p")
        .arg("-r")
        .arg(fps.to_string());
    if has_audio {
        ffmpeg
            .arg("-map")
            .arg("0:v")
            .arg("-map")
            .arg("0:a")
            .arg("-c:a")
            .arg("aac")
            .arg("-ar")
            .arg(AUDIO_SAMPLE_RATE.to_string())
            .arg("-ac")
            .arg(AUDIO_CHANNELS.to_string())
            .arg("-q:a")
            .arg("2");
    } else {
        ffmpeg
            .arg("-map")
            .arg("0:v")
            .arg("-map")
            .arg("1:a")
            .arg("-c:a")
            .arg("aac")
            .arg("-q:a")
            .arg("2")
            .arg("-shortest");
    }
    ffmpeg.arg(output_path);
    if !logging {
        ffmpeg.arg("-hide_banner").arg("-loglevel").arg("error");
    }
    ffmpeg.stdout(std::process::Stdio::null());
    ffmpeg.stderr(if logging {
        std::process::Stdio::inherit()
    } else {
        std::process::Stdio::null()
    });
    ffmpeg.status()
}

/// Remove intermediates directory on drop.
struct IntermediatesDirCleanup<'a>(&'a Path);
impl Drop for IntermediatesDirCleanup<'_> {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.0);
    }
}

const AUDIO_CHANNELS: u32 = 2;

fn parse_fade(flag: Option<&FlagResult>) -> FadeMode {
    let set = flag.map_or(false, |f| f.is_set);
    let s = flag
        .and_then(|f| f.value.as_ref())
        .map(|s| s.trim().to_lowercase())
        .unwrap_or_default();
    if s.is_empty() {
        return if set { FadeMode::Cross } else { FadeMode::None };
    }
    match s.as_str() {
        "cross" => FadeMode::Cross,
        "black" => FadeMode::DipBlack,
        "white" => FadeMode::DipWhite,
        _ => FadeMode::Cross,
    }
}

fn parse_duration(flag: &FlagResult) -> u32 {
    flag.value
        .as_ref()
        .and_then(|s| s.trim().parse::<u32>().ok())
        .filter(|&n| n > 0)
        .unwrap_or(DEFAULT_DURATION_SECS)
}

fn parse_fps(flag: &FlagResult) -> u32 {
    flag.value
        .as_ref()
        .and_then(|s| s.trim().parse::<u32>().ok())
        .filter(|&n| n > 0 && n <= 120)
        .unwrap_or(DEFAULT_FPS)
}

fn parse_resolution(flag: &FlagResult) -> (u32, u32) {
    let s = match flag.value.as_deref() {
        Some(s) => s.trim(),
        None => return (DEFAULT_WIDTH, DEFAULT_HEIGHT),
    };
    let lower = s.to_lowercase();
    if lower == "1080p" || lower == "1080" {
        return (1920, 1080);
    }
    if lower == "720p" || lower == "720" {
        return (1280, 720);
    }
    if lower == "4k" || lower == "2160p" {
        return (3840, 2160);
    }
    let parts: Vec<&str> = s.split('x').collect();
    if parts.len() == 2 {
        if let (Ok(w), Ok(h)) = (
            parts[0].trim().parse::<u32>(),
            parts[1].trim().parse::<u32>(),
        ) {
            if w > 0 && h > 0 {
                return (w, h);
            }
        }
    }
    (DEFAULT_WIDTH, DEFAULT_HEIGHT)
}

fn output_path(base_dir: &Path, output_flag: Option<&FlagResult>) -> PathBuf {
    let name = output_flag
        .and_then(|f| f.value.as_ref())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_OUTPUT_NAME.to_string());
    let p = PathBuf::from(&name);
    if p.is_absolute() {
        p
    } else {
        base_dir.join(name)
    }
}
