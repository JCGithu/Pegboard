// Encode each MP4 to HEVC with NVENC, then remux every MKV in the folder back to MP4.
//
// LosslessCut clips taken from the middle of a file keep an edit list that hides
// the frames between the previous keyframe and the cut. The MKV step cannot store
// that list, so those frames reappear with the wrong timeline. When the edit-list
// timeline and the raw timeline disagree, flatten the file first:
//   ffmpeg -i INPUT -map 0 -c copy -avoid_negative_ts make_zero -use_editlist 0 OUTPUT

use crate::report;
use crate::utils::{self, check_dependencies, FlagSpec};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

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

    check_dependencies(&["ffmpeg", "ffprobe"], None)?;

    report::title("QuickHEVC: MP4 → HEVC, then back to MP4");
    report::scanning(&dir);
    if delete {
        report::info("Originals are deleted after a successful convert.");
    }

    report::info("Step 1: MP4 to HEVC MKV");
    let saved = convert_mp4s(&dir, delete)?;

    report::info("Step 2: MKV to MP4");
    remux_mkvs(&dir, delete, &saved)?;

    if delete {
        report::info("Delete mode was on.");
    } else {
        report::info("Original files were kept. Pass -del to delete them.");
    }
    report::done();
    Ok(())
}

fn convert_mp4s(dir: &Path, delete: bool) -> io::Result<Vec<SavedMeta>> {
    let files = files_with_ext(dir, "mp4")?
        .into_iter()
        .filter(|path| !is_work_temp(path))
        .collect::<Vec<_>>();
    if files.is_empty() {
        report::info("No MP4 files.");
        return Ok(Vec::new());
    }
    report::found_count("MP4 file", files.len());

    let mut saved = Vec::new();
    for input in files {
        let source = match probe_clip(&input) {
            Ok(meta) => meta,
            Err(err) => {
                report::warn(&format!(
                    "Could not probe {}: {err}. Encoding it without a metadata check.",
                    input.display()
                ));
                ClipMeta::default()
            }
        };
        if is_hevc(&source) {
            report::skipped(&format!("Already H.265: {}", input.display()));
            continue;
        }

        let output = h265_mkv(&input);
        report::info(&format!("Converting {}", input.display()));
        let flattened = match flatten_if_needed(&input) {
            Ok(path) => path,
            Err(err) => {
                report::error_path("flatten timestamps", &input, Some(&err));
                continue;
            }
        };
        let encode_input = flattened.as_ref().unwrap_or(&input);
        if !ffmpeg_to_hevc(encode_input, &output)? {
            report::error_action("convert", &input.display().to_string());
            remove_temp(flattened.as_deref());
            continue;
        }
        remove_temp(flattened.as_deref());
        report::converted(&output.display().to_string());
        saved.push(SavedMeta {
            output: output.with_extension("mp4"),
            source,
        });
        if delete {
            delete_original(&input);
        }
    }
    Ok(saved)
}

fn remux_mkvs(dir: &Path, delete: bool, saved: &[SavedMeta]) -> io::Result<()> {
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
        if let Err(err) = flatten_in_place(&output) {
            report::error_path("flatten timestamps", &output, Some(&err));
        }
        if let Some(source) = saved.iter().find(|item| item.output == output) {
            if let Err(err) = restore_missing_metadata(&output, &source.source) {
                report::error_path("restore metadata", &output, Some(&err));
            }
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

/// More than a couple of frames. One-frame B-frame delay is normal and is left alone.
const TIMELINE_EPSILON: f64 = 0.05;
const START_OFFSET: f64 = 0.1;

struct Timeline {
    format_start: Option<f64>,
    format_duration: Option<f64>,
    video_start: Option<f64>,
    video_duration: Option<f64>,
}

fn flatten_if_needed(input: &Path) -> io::Result<Option<PathBuf>> {
    if !needs_timeline_fix(input)? {
        return Ok(None);
    }
    report::info(
        "This clip was cut from the middle of a file. Rewriting timestamps so it starts at zero.",
    );
    let temp = timeline_fix_path(input);
    if !ffmpeg_flatten(input, &temp)? {
        let _ = fs::remove_file(&temp);
        return Err(io::Error::new(
            io::ErrorKind::Other,
            "ffmpeg could not rewrite timestamps",
        ));
    }
    Ok(Some(temp))
}

fn flatten_in_place(path: &Path) -> io::Result<()> {
    let Some(temp) = flatten_if_needed(path)? else {
        return Ok(());
    };
    if let Err(err) = replace_with(path, &temp) {
        let _ = fs::remove_file(&temp);
        return Err(err);
    }
    Ok(())
}

fn replace_with(destination: &Path, source: &Path) -> io::Result<()> {
    if destination.exists() {
        fs::remove_file(destination)?;
    }
    fs::rename(source, destination)
}

fn needs_timeline_fix(path: &Path) -> io::Result<bool> {
    let presented = probe_timeline(path, false)?;
    let raw = probe_timeline(path, true)?;
    Ok(timeline_needs_fix(&presented, &raw))
}

fn timeline_needs_fix(presented: &Timeline, raw: &Timeline) -> bool {
    if is_negative(presented.video_start)
        || is_negative(presented.format_start)
        || is_negative(raw.video_start)
        || is_negative(raw.format_start)
    {
        return true;
    }
    if presented
        .video_start
        .is_some_and(|start| start > START_OFFSET)
        || presented
            .format_start
            .is_some_and(|start| start > START_OFFSET)
    {
        return true;
    }
    match (presented.video_duration, raw.video_duration) {
        (Some(presented_duration), Some(raw_duration)) => {
            (presented_duration - raw_duration).abs() > TIMELINE_EPSILON
        }
        _ => match (presented.format_duration, raw.format_duration) {
            (Some(presented_duration), Some(raw_duration)) => {
                (presented_duration - raw_duration).abs() > TIMELINE_EPSILON
            }
            _ => false,
        },
    }
}

fn is_negative(value: Option<f64>) -> bool {
    value.is_some_and(|time| time < -0.001)
}

fn probe_timeline(path: &Path, ignore_editlist: bool) -> io::Result<Timeline> {
    let streams = ffprobe_entries(
        path,
        ignore_editlist,
        "stream=codec_type,start_time,duration",
    )?;
    let format = ffprobe_entries(path, ignore_editlist, "format=start_time,duration")?;
    let (video_start, video_duration) = first_video_times(&streams);
    let (format_start, format_duration) = format_times(&format);
    Ok(Timeline {
        format_start,
        format_duration,
        video_start,
        video_duration,
    })
}

fn ffprobe_entries(path: &Path, ignore_editlist: bool, entries: &str) -> io::Result<String> {
    let mut cmd = Command::new("ffprobe");
    cmd.arg("-v").arg("error");
    if ignore_editlist {
        cmd.arg("-ignore_editlist").arg("1");
    }
    let output = cmd
        .args(["-show_entries", entries, "-of", "csv=p=0"])
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr);
        let detail = detail.trim();
        let message = if detail.is_empty() {
            format!("ffprobe failed for {}", path.display())
        } else {
            format!("ffprobe failed for {}: {detail}", path.display())
        };
        return Err(io::Error::new(io::ErrorKind::InvalidData, message));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn first_video_times(csv: &str) -> (Option<f64>, Option<f64>) {
    for line in csv.lines() {
        let mut parts = line.split(',');
        let Some(codec) = parts.next() else {
            continue;
        };
        if !codec.eq_ignore_ascii_case("video") {
            continue;
        }
        let start = parts.next().and_then(parse_time);
        let duration = parts.next().and_then(parse_time);
        return (start, duration);
    }
    (None, None)
}

fn format_times(csv: &str) -> (Option<f64>, Option<f64>) {
    let line = csv
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("");
    let mut parts = line.split(',');
    let start = parts.next().and_then(parse_time);
    let duration = parts.next().and_then(parse_time);
    (start, duration)
}

fn parse_time(value: &str) -> Option<f64> {
    let value = value.trim();
    if value.is_empty() || value.eq_ignore_ascii_case("N/A") {
        None
    } else {
        value.parse().ok()
    }
}

fn ffmpeg_flatten(input: &Path, output: &Path) -> io::Result<bool> {
    let status = Command::new("ffmpeg")
        .arg("-nostdin")
        .arg("-i")
        .arg(input)
        .args([
            "-map",
            "0",
            "-c",
            "copy",
            "-avoid_negative_ts",
            "make_zero",
            "-use_editlist",
            "0",
            "-y",
        ])
        .arg(output)
        .status()?;
    Ok(status.success())
}

fn timeline_fix_path(input: &Path) -> PathBuf {
    let stem = input
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("video");
    let name = format!(".{stem}.pegboard-timeline.mp4");
    match input.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.join(name),
        _ => PathBuf::from(name),
    }
}

fn is_timeline_temp(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.contains(".pegboard-timeline."))
}

fn is_work_temp(path: &Path) -> bool {
    is_timeline_temp(path)
        || path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.contains(".pegboard-meta."))
}

/// Tags the muxer writes for the new file. Copying them from the H.264 source
/// would mislabel the H.265 result.
const SKIP_TAGS: &[&str] = &[
    "encoder",
    "major_brand",
    "minor_version",
    "compatible_brands",
];

#[derive(Clone, Debug, Default, PartialEq)]
struct SavedMeta {
    output: PathBuf,
    source: ClipMeta,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct ClipMeta {
    format_tags: Vec<Tag>,
    streams: Vec<StreamMeta>,
}

#[derive(Clone, Debug, PartialEq)]
struct Tag {
    key: String,
    value: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum StreamKind {
    Video,
    Audio,
    Other,
}

#[derive(Clone, Debug, PartialEq)]
struct StreamMeta {
    kind: StreamKind,
    codec_name: String,
    tags: Vec<Tag>,
}

fn probe_clip(path: &Path) -> io::Result<ClipMeta> {
    Ok(parse_clip_probe(&ffprobe_default(path)?))
}

fn ffprobe_default(path: &Path) -> io::Result<String> {
    let output = Command::new("ffprobe")
        .arg("-v")
        .arg("error")
        .args(["-show_streams", "-show_format", "-of", "default"])
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr);
        let detail = detail.trim();
        let message = if detail.is_empty() {
            format!("ffprobe failed for {}", path.display())
        } else {
            format!("ffprobe failed for {}: {detail}", path.display())
        };
        return Err(io::Error::new(io::ErrorKind::InvalidData, message));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn parse_clip_probe(text: &str) -> ClipMeta {
    let mut meta = ClipMeta::default();
    let mut stream: Option<StreamMeta> = None;
    let mut in_format = false;

    for raw in text.lines() {
        let line = raw.trim();
        if line == "[STREAM]" {
            if let Some(done) = stream.take() {
                meta.streams.push(done);
            }
            stream = Some(StreamMeta {
                kind: StreamKind::Other,
                codec_name: String::new(),
                tags: Vec::new(),
            });
            in_format = false;
            continue;
        }
        if line == "[/STREAM]" {
            if let Some(done) = stream.take() {
                meta.streams.push(done);
            }
            continue;
        }
        if line == "[FORMAT]" {
            in_format = true;
            continue;
        }
        if line == "[/FORMAT]" {
            in_format = false;
            continue;
        }
        if let Some(tag) = line.strip_prefix("TAG:") {
            let Some(tag) = parse_tag(tag) else {
                continue;
            };
            if in_format {
                meta.format_tags.push(tag);
            } else if let Some(current) = stream.as_mut() {
                current.tags.push(tag);
            }
            continue;
        }
        if let Some(current) = stream.as_mut() {
            if let Some(value) = line.strip_prefix("codec_name=") {
                current.codec_name = value.to_string();
            } else if let Some(value) = line.strip_prefix("codec_type=") {
                current.kind = match value {
                    "video" => StreamKind::Video,
                    "audio" => StreamKind::Audio,
                    _ => StreamKind::Other,
                };
            }
        }
    }
    if let Some(done) = stream.take() {
        meta.streams.push(done);
    }
    meta
}

fn parse_tag(text: &str) -> Option<Tag> {
    let (key, value) = text.split_once('=')?;
    let key = key.trim();
    if key.is_empty() {
        return None;
    }
    Some(Tag {
        key: key.to_string(),
        value: value.to_string(),
    })
}

fn is_hevc(meta: &ClipMeta) -> bool {
    meta.streams.iter().any(|stream| {
        stream.kind == StreamKind::Video && stream.codec_name.eq_ignore_ascii_case("hevc")
    })
}

fn missing_metadata(source: &ClipMeta, output: &ClipMeta) -> ClipMeta {
    ClipMeta {
        format_tags: tags_to_copy(&source.format_tags, &output.format_tags),
        streams: paired_stream_tags(&source.streams, &output.streams),
    }
}

fn paired_stream_tags(source: &[StreamMeta], output: &[StreamMeta]) -> Vec<StreamMeta> {
    let mut video_index = 0;
    let mut audio_index = 0;
    let mut paired = Vec::new();
    for src in source {
        let position = match src.kind {
            StreamKind::Video => {
                let position = video_index;
                video_index += 1;
                position
            }
            StreamKind::Audio => {
                let position = audio_index;
                audio_index += 1;
                position
            }
            StreamKind::Other => continue,
        };
        let Some(out) = output
            .iter()
            .filter(|stream| stream.kind == src.kind)
            .nth(position)
        else {
            continue;
        };
        paired.push(StreamMeta {
            kind: src.kind,
            codec_name: out.codec_name.clone(),
            tags: tags_to_copy(&src.tags, &out.tags),
        });
    }
    paired
}

fn tags_to_copy(source: &[Tag], output: &[Tag]) -> Vec<Tag> {
    source
        .iter()
        .filter(|tag| !skip_tag(&tag.key))
        .filter(|tag| {
            !output.iter().any(|existing| {
                existing.key.eq_ignore_ascii_case(&tag.key) && existing.value == tag.value
            })
        })
        .cloned()
        .collect()
}

fn skip_tag(key: &str) -> bool {
    SKIP_TAGS
        .iter()
        .any(|skipped| key.eq_ignore_ascii_case(skipped))
}

fn has_tags(meta: &ClipMeta) -> bool {
    !meta.format_tags.is_empty() || meta.streams.iter().any(|stream| !stream.tags.is_empty())
}

fn restore_missing_metadata(output: &Path, source: &ClipMeta) -> io::Result<()> {
    let current = probe_clip(output)?;
    let missing = missing_metadata(source, &current);
    if !has_tags(&missing) {
        return Ok(());
    }
    report::info("Restoring metadata missing from the H.265 file.");
    let temp = metadata_fix_path(output);
    if !ffmpeg_restore_metadata(output, &temp, &missing)? {
        let _ = fs::remove_file(&temp);
        return Err(io::Error::new(
            io::ErrorKind::Other,
            "ffmpeg could not restore metadata",
        ));
    }
    if let Err(err) = replace_with(output, &temp) {
        let _ = fs::remove_file(&temp);
        return Err(err);
    }
    Ok(())
}

fn ffmpeg_restore_metadata(input: &Path, output: &Path, missing: &ClipMeta) -> io::Result<bool> {
    let mut cmd = Command::new("ffmpeg");
    cmd.arg("-nostdin")
        .arg("-i")
        .arg(input)
        .args(["-map", "0", "-c", "copy"]);
    for tag in &missing.format_tags {
        cmd.arg("-metadata")
            .arg(format!("{}={}", tag.key, tag.value));
    }
    let mut video_index = 0;
    let mut audio_index = 0;
    for stream in &missing.streams {
        let spec = match stream.kind {
            StreamKind::Video => {
                let spec = format!("v:{video_index}");
                video_index += 1;
                spec
            }
            StreamKind::Audio => {
                let spec = format!("a:{audio_index}");
                audio_index += 1;
                spec
            }
            StreamKind::Other => continue,
        };
        for tag in &stream.tags {
            cmd.arg(format!("-metadata:s:{spec}"))
                .arg(format!("{}={}", tag.key, tag.value));
        }
    }
    let status = cmd.arg("-y").arg(output).status()?;
    Ok(status.success())
}

fn metadata_fix_path(input: &Path) -> PathBuf {
    let stem = input
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("video");
    let name = format!(".{stem}.pegboard-meta.mp4");
    match input.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.join(name),
        _ => PathBuf::from(name),
    }
}

fn remove_temp(path: Option<&Path>) {
    let Some(path) = path else {
        return;
    };
    if let Err(err) = fs::remove_file(path) {
        if err.kind() != io::ErrorKind::NotFound {
            report::error_path("delete temporary file", path, Some(&err));
        }
    }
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

    fn timeline(
        format_start: f64,
        format_duration: f64,
        video_start: f64,
        video_duration: f64,
    ) -> Timeline {
        Timeline {
            format_start: Some(format_start),
            format_duration: Some(format_duration),
            video_start: Some(video_start),
            video_duration: Some(video_duration),
        }
    }

    #[test]
    fn a_normal_clip_does_not_need_a_rewrite() {
        let clip = timeline(0.0, 4.0, 0.0, 4.0);
        let raw = timeline(0.0, 4.066, 0.066, 4.0);
        assert!(!timeline_needs_fix(&clip, &raw));
    }

    #[test]
    fn a_mid_clip_edit_list_needs_a_rewrite() {
        let presented = timeline(0.0, 1.066, 0.0, 1.066);
        let raw = timeline(0.0, 1.633, 0.066, 1.566);
        assert!(timeline_needs_fix(&presented, &raw));
    }

    #[test]
    fn negative_or_late_start_times_need_a_rewrite() {
        let mut late = timeline(1.5, 2.0, 1.5, 2.0);
        assert!(timeline_needs_fix(&late, &late));
        late.video_start = Some(-0.4);
        late.format_start = Some(-0.4);
        late.video_duration = Some(2.0);
        assert!(timeline_needs_fix(&late, &late));
    }

    #[test]
    fn ffprobe_csv_reads_the_first_video_stream() {
        let csv = "video,0.000000,1.066667\naudio,N/A,1.002667\n";
        assert_eq!(first_video_times(csv), (Some(0.0), Some(1.066667)));
        assert_eq!(
            format_times("0.000000,1.066667\n"),
            (Some(0.0), Some(1.066667))
        );
        assert_eq!(format_times("N/A,N/A\n"), (None, None));
    }

    #[test]
    fn hevc_clips_are_detected_from_the_video_codec() {
        let hevc = ClipMeta {
            streams: vec![StreamMeta {
                kind: StreamKind::Video,
                codec_name: "hevc".to_string(),
                tags: Vec::new(),
            }],
            ..ClipMeta::default()
        };
        let h264 = ClipMeta {
            streams: vec![StreamMeta {
                kind: StreamKind::Video,
                codec_name: "h264".to_string(),
                tags: Vec::new(),
            }],
            ..ClipMeta::default()
        };
        assert!(is_hevc(&hevc));
        assert!(!is_hevc(&h264));
    }

    #[test]
    fn missing_metadata_keeps_source_tags_the_output_lost() {
        let source = parse_clip_probe(
            "\
[STREAM]
codec_name=h264
codec_type=video
TAG:creation_time=2026-07-17T12:00:00.000000Z
TAG:encoder=Lavc libx264
[/STREAM]
[FORMAT]
TAG:title=Joelle
TAG:creation_time=2026-07-17T12:00:00.000000Z
TAG:encoder=Lavf
TAG:major_brand=isom
[/FORMAT]
",
        );
        let output = parse_clip_probe(
            "\
[STREAM]
codec_name=hevc
codec_type=video
TAG:creation_time=2026-12-06T19:00:00.000000Z
TAG:encoder=hevc_nvenc
[/STREAM]
[FORMAT]
TAG:encoder=Lavf
TAG:major_brand=isom
[/FORMAT]
",
        );
        let missing = missing_metadata(&source, &output);
        assert_eq!(
            missing.format_tags,
            vec![
                Tag {
                    key: "title".to_string(),
                    value: "Joelle".to_string(),
                },
                Tag {
                    key: "creation_time".to_string(),
                    value: "2026-07-17T12:00:00.000000Z".to_string(),
                },
            ]
        );
        assert_eq!(missing.streams.len(), 1);
        assert_eq!(
            missing.streams[0].tags,
            vec![Tag {
                key: "creation_time".to_string(),
                value: "2026-07-17T12:00:00.000000Z".to_string(),
            }]
        );
        assert!(!is_hevc(&source));
        assert!(is_hevc(&output));
    }

    #[test]
    fn timeline_temp_names_stay_beside_the_source() {
        assert_eq!(
            timeline_fix_path(Path::new("D:/clips/C2345.MP4")),
            PathBuf::from("D:/clips/.C2345.pegboard-timeline.mp4")
        );
        assert!(is_timeline_temp(Path::new(
            "D:/clips/.C2345.pegboard-timeline.mp4"
        )));
        assert!(!is_timeline_temp(Path::new("D:/clips/C2345.MP4")));
    }

    #[test]
    fn a_real_mid_gop_cut_is_flattened_and_a_start_cut_is_not() {
        if !crate::utils::command_available("ffmpeg") || !crate::utils::command_available("ffprobe")
        {
            return;
        }
        let dir =
            std::env::temp_dir().join(format!("pegboard-quickhevc-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let full = dir.join("full.mp4");
        let start = dir.join("start.mp4");
        let mid = dir.join("mid.mp4");
        let fixed = dir.join("mid-fixed.mp4");
        let encoded = Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-nostdin",
                "-f",
                "lavfi",
                "-i",
                "testsrc=duration=4:size=320x240:rate=30",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=4:sample_rate=48000",
                "-c:v",
                "libx264",
                "-g",
                "30",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-shortest",
                "-y",
            ])
            .arg(&full)
            .status()
            .is_ok_and(|status| status.success());
        if !encoded {
            let _ = fs::remove_dir_all(&dir);
            return;
        }

        for (offset, output) in [("0", &start), ("1.5", &mid)] {
            let status = Command::new("ffmpeg")
                .args(["-hide_banner", "-nostdin", "-ss", offset, "-i"])
                .arg(&full)
                .args(["-t", "1", "-c", "copy", "-y"])
                .arg(output)
                .status()
                .unwrap();
            assert!(status.success());
        }

        assert!(!needs_timeline_fix(&full).unwrap());
        assert!(!needs_timeline_fix(&start).unwrap());
        assert!(needs_timeline_fix(&mid).unwrap());
        assert!(ffmpeg_flatten(&mid, &fixed).unwrap());
        assert!(!needs_timeline_fix(&fixed).unwrap());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn dropped_title_is_written_back_onto_the_file() {
        if !crate::utils::command_available("ffmpeg") || !crate::utils::command_available("ffprobe")
        {
            return;
        }
        let dir = std::env::temp_dir().join(format!(
            "pegboard-quickhevc-meta-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let source = dir.join("source.mp4");
        let stripped = dir.join("stripped.mp4");
        let encoded = Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-nostdin",
                "-f",
                "lavfi",
                "-i",
                "color=c=black:s=160x120:d=0.2",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-metadata",
                "title=Joelle",
                "-metadata",
                "creation_time=2026-07-17T12:00:00.000000Z",
                "-y",
            ])
            .arg(&source)
            .status()
            .is_ok_and(|status| status.success());
        if !encoded {
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        let status = Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-i"])
            .arg(&source)
            .args(["-map", "0", "-c", "copy", "-map_metadata", "-1", "-y"])
            .arg(&stripped)
            .status()
            .unwrap();
        assert!(status.success());

        let original = probe_clip(&source).unwrap();
        assert!(restore_missing_metadata(&stripped, &original).is_ok());
        let restored = probe_clip(&stripped).unwrap();
        assert!(restored
            .format_tags
            .iter()
            .any(|tag| { tag.key == "title" && tag.value == "Joelle" }));
        assert!(restored.format_tags.iter().any(|tag| {
            tag.key == "creation_time" && tag.value == "2026-07-17T12:00:00.000000Z"
        }));

        let _ = fs::remove_dir_all(&dir);
    }
}
