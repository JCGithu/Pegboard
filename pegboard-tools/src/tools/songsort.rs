use crate::report;
use crate::utils::{confirm_file_exists, detect_pattern, remove_empty_folders, PatternToken};
use colored::Colorize;
use id3::{Tag, TagLike};
use inquire::{error::InquireError, MultiSelect, Select};
use rayon::prelude::*;
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, BufRead};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;
use walkdir::WalkDir;

macro_rules! check_stage {
    ($state:expr, $stage:expr) => {
        if !$state.selected_stages.contains(&$stage) {
            return Ok(());
        }
    };
}

// Constants
const AUDIO_EXTENSIONS: &[&str] = &["mp3", "flac", "wav", "m4a", "ogg", "opus", "wma", "aac"];
const TAG_FIELDS: &[&str] = &[
    "artist",
    "album",
    "title",
    "genre",
    "track",
    "discnumber",
    "year",
    "composer",
    "albumartist",
];
const INHERITABLE_TAGS: &[&str] = &[
    "artist",
    "album",
    "albumartist",
    "year",
    "genre",
    "composer",
];
const SECTION_TAG_OPTIONS: &[&str] = &["Skip", "Artist", "Album", "Disc-Number"];

/// Track index from tag: `2`, `02`, `2/12` → use the part before `/` (track number in `track/total`).
fn parse_track_number(raw: &str) -> Option<u32> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let first = s.split('/').next()?.trim();
    first.parse().ok()
}

// Helper: Check if a file has an audio extension
fn is_audio_file(file: &Path) -> bool {
    file.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| AUDIO_EXTENSIONS.contains(&ext.to_lowercase().as_str()))
        .unwrap_or(false)
}

// Helper: Map section tag selection to tag name
fn tag_name_from_option(option: &str) -> Option<&str> {
    match option {
        "Artist" => Some("artist"),
        "Album" => Some("album"),
        "Disc-Number" => Some("discnumber"),
        _ => None,
    }
}

fn tags_are_complete(tags: &HashMap<String, String>) -> bool {
    tags.get("artist").is_some() && tags.get("album").is_some() && tags.get("title").is_some()
}

fn sync_files_by_folder_tags_from_disk(state: &mut SongsortState) {
    for (_folder, files) in state.files_by_folder.iter_mut() {
        for (path, tags) in files.iter_mut() {
            *tags = get_all_tags(path);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum SongsortStage {
    BeetImport,
    BasicTagFormattingAndCorrecting,
    ExtractTagsFromUntaggedFiles,
    FileOrganization,
    EmptyFolderCleanup,
}

/// Sanitized artist → album → track numbers seen on files (from tags).
#[derive(Default, Clone)]
struct Longterm {
    inner: HashMap<String, HashMap<String, HashSet<u32>>>,
}

impl Longterm {
    fn add_from_tags(&mut self, tags: &HashMap<String, String>) {
        let Some(artist) = tags.get("artist") else {
            return;
        };
        let Some(album) = tags.get("album") else {
            return;
        };
        let artist = sanitize(artist);
        let album = sanitize(album);
        let Some(track) = tags.get("track").and_then(|t| parse_track_number(t)) else {
            return;
        };
        if track == 0 {
            return;
        }
        self.inner
            .entry(artist)
            .or_default()
            .entry(album)
            .or_default()
            .insert(track);
    }
}

struct SongsortState {
    base_dir: PathBuf,
    selected_stages: HashSet<SongsortStage>,
    moved_from: HashSet<(PathBuf, PathBuf)>,
    files_by_folder: HashMap<PathBuf, Vec<(PathBuf, HashMap<String, String>)>>,
    tags_extracted_from_untagged: bool,
    /// Paths that already ran the filename token prompts this session (paths updated when quarantined).
    filename_prompted_paths: HashSet<PathBuf>,
    /// Populated once in `rebuild_longterm_for_organization` before collaboration + moves.
    longterm: Longterm,
    album_artist_redirect: HashMap<(String, String), String>,
}

impl SongsortState {
    fn new(base_dir: PathBuf, selected_stages: HashSet<SongsortStage>) -> Self {
        Self {
            base_dir,
            selected_stages,
            moved_from: HashSet::new(),
            files_by_folder: HashMap::new(),
            tags_extracted_from_untagged: false,
            filename_prompted_paths: HashSet::new(),
            longterm: Longterm::default(),
            album_artist_redirect: HashMap::new(),
        }
    }
}

impl SongsortStage {
    fn is_beet_installed() -> bool {
        Command::new("beet")
            .arg("--version")
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false)
    }

    fn selectable_stages() -> Vec<SongsortStage> {
        let mut stages = Vec::new();
        if Self::is_beet_installed() {
            stages.push(SongsortStage::BeetImport);
        }
        stages.extend(vec![
            SongsortStage::BasicTagFormattingAndCorrecting,
            SongsortStage::ExtractTagsFromUntaggedFiles,
            SongsortStage::FileOrganization,
            SongsortStage::EmptyFolderCleanup,
        ]);
        stages
    }

    fn name(&self, _beet_installed: bool) -> String {
        match self {
            SongsortStage::BeetImport => "Run 'beet' for tag checking".to_string(),
            SongsortStage::BasicTagFormattingAndCorrecting => {
                "Basic tag formatting and correcting".to_string()
            }
            SongsortStage::ExtractTagsFromUntaggedFiles => {
                "Extract tags from filenames".to_string()
            }
            SongsortStage::FileOrganization => "Organize files by artist/album".to_string(),
            SongsortStage::EmptyFolderCleanup => "Remove empty folders".to_string(),
        }
    }
}

pub fn run() -> io::Result<()> {
    let base_dir = std::env::current_dir()?;
    report::scanning(&base_dir);

    // Present multi-select menu for selectable stages
    let beet_installed = SongsortStage::is_beet_installed();
    let selectable_stages = SongsortStage::selectable_stages();
    let stage_options: Vec<String> = selectable_stages
        .iter()
        .map(|s| s.name(beet_installed))
        .collect();
    let default_selections: Vec<usize> = (0..selectable_stages.len()).collect();

    let selected_strings = MultiSelect::new(
        "Select stages to run (use ↑↓ to navigate, space to select, enter to confirm):",
        stage_options.clone(),
    )
    .with_default(&default_selections) // Select all by default
    .prompt();

    let selected_stages: HashSet<SongsortStage> = match selected_strings {
        Ok(selected) => {
            // Map selected strings back to stages by matching names
            selectable_stages
                .into_iter()
                .filter(|stage| selected.contains(&stage.name(beet_installed)))
                .collect::<HashSet<_>>()
        }
        Err(_) => {
            report::info("Selection cancelled. Exiting.");
            return Ok(());
        }
    };

    let mut state = SongsortState::new(base_dir, selected_stages);
    stage_beet_import(&mut state)?;
    stage_collect_audio_files(&mut state)?;
    stage_filename_extract_in_library(&mut state)?;
    stage_basic_tag_formatting_and_correcting(&mut state)?;
    stage_filename_extract_untagged_dir(&mut state)?;
    stage_file_organization(&mut state)?;
    stage_move_album_artwork(&mut state)?;
    stage_empty_folder_cleanup(&mut state)?;

    report::done();
    Ok(())
}

// Stage (Optional): Run beet import for tag checking
fn stage_beet_import(state: &mut SongsortState) -> io::Result<()> {
    check_stage!(state, SongsortStage::BeetImport);

    let status = Command::new("beet")
        .arg("import")
        .arg(".")
        .current_dir(&state.base_dir)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status()?;

    if status.success() {
        report::success("Beet import completed successfully");
    } else {
        report::warn(&format!("Beet import exited with status: {}", status));
    }

    Ok(())
}

// Stage (Default): Collect audio files
fn stage_collect_audio_files(state: &mut SongsortState) -> io::Result<()> {
    report::info("Scanning for audio files and reading tags...");
    let scan_start = Instant::now();

    let files: Vec<PathBuf> = WalkDir::new(&state.base_dir)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file() && is_audio_file(e.path()))
        .map(|e| e.path().to_path_buf())
        .collect();

    let files_with_tags: Vec<(PathBuf, HashMap<String, String>)> = files
        .par_iter()
        .map(|path| (path.clone(), get_all_tags(path)))
        .collect();

    // Group by folder; longterm is built later in rebuild_longterm_for_organization.
    let mut map: HashMap<PathBuf, Vec<(PathBuf, HashMap<String, String>)>> = HashMap::new();
    for (path, tags) in files_with_tags {
        if let Some(parent) = path.parent() {
            map.entry(parent.to_path_buf())
                .or_default()
                .push((path, tags));
        }
    }

    state.files_by_folder = map;
    let total_files: usize = state.files_by_folder.values().map(|v| v.len()).sum();
    report::info_indent(&format!(
        "Found {} audio files in {} folders ({:.2}s)",
        total_files,
        state.files_by_folder.len(),
        scan_start.elapsed().as_secs_f64()
    ));
    Ok(())
}

fn stage_basic_tag_formatting_and_correcting(state: &mut SongsortState) -> io::Result<()> {
    check_stage!(state, SongsortStage::BasicTagFormattingAndCorrecting);

    // Pick up ffmpeg/id3 writes from filename extract so we don't quarantine then re-prompt.
    sync_files_by_folder_tags_from_disk(state);

    let untagged_dir = state.base_dir.join("UNTAGGED");
    fs::create_dir_all(&untagged_dir)?;

    report::info("Processing tags and validating files...");
    let processing_start = Instant::now();
    let mut total_checked = 0;

    for (_folder, files) in state.files_by_folder.iter_mut() {
        total_checked += files.len();

        let folder_name = _folder.file_name().unwrap();
        let untagged_folder = untagged_dir.join(folder_name);

        // Filter files: check for essential tags (artist, album, title)
        let mut files_with_tags = Vec::new();
        for (path, tags) in files.iter() {
            if tags_are_complete(tags) {
                files_with_tags.push((path.clone(), tags.clone()));
            } else {
                let filename = path.file_name().unwrap();

                if !untagged_folder.exists() {
                    fs::create_dir_all(&untagged_folder)?;
                }

                let dest = untagged_folder.join(filename);
                fs::rename(path, &dest)?;
                if state.filename_prompted_paths.remove(path) {
                    state.filename_prompted_paths.insert(dest.clone());
                }
                let lrc_path = path.with_extension("lrc");
                if lrc_path.is_file() {
                    let lrc_dest = untagged_folder.join(lrc_path.file_name().unwrap());
                    if lrc_path != lrc_dest {
                        fs::rename(&lrc_path, &lrc_dest)?;
                    }
                }
            }
        }

        // If some of the files have tags, inherit where possible.
        if !files_with_tags.is_empty() {
            check_and_fix_year_tags(&mut files_with_tags)?;
            inherit_common_tags(&mut files_with_tags)?;
            *files = files_with_tags;
        } else {
            *files = Vec::new();
        }
    }

    report::info_indent(&format!(
        "Tag processing completed ({:.2}s) - checked {} files",
        processing_start.elapsed().as_secs_f64(),
        total_checked
    ));

    Ok(())
}

/// Returns `(files_updated, prompted)` — `prompted` is true when this batch used the token-mapping UI
/// (so we should not run the same prompts again after quarantine).
fn apply_filename_pattern_tags_for_files(
    untagged_files: Vec<PathBuf>,
) -> io::Result<(usize, bool)> {
    if untagged_files.is_empty() {
        return Ok((0, false));
    }
    // Parse filenames using detect_pattern
    let file_patterns: Vec<(PathBuf, Vec<PatternToken>)> = untagged_files
        .iter()
        .map(|path| {
            let filename = path.file_stem().unwrap().to_string_lossy().to_string();
            let pattern = detect_pattern(&filename);
            (path.clone(), pattern)
        })
        .collect();

    // Find common patterns by analyzing token positions
    // Group tokens by their position across all files
    let mut tokens_by_position: HashMap<usize, Vec<(&PatternToken, &PathBuf)>> = HashMap::new();

    for (path, pattern) in &file_patterns {
        for (pos, token) in pattern.iter().enumerate() {
            tokens_by_position
                .entry(pos)
                .or_insert_with(Vec::new)
                .push((token, path));
        }
    }

    // Find positions with common token values (non-break tokens that appear in multiple files)
    let mut common_positions: Vec<(usize, String, usize, bool)> = Vec::new();

    for (pos, tokens) in &tokens_by_position {
        // Skip break tokens (they're separators, not data)
        let non_break_tokens: Vec<_> = tokens
            .iter()
            .filter(|(token, _)| matches!(token, PatternToken::Word(_) | PatternToken::Number(_)))
            .collect();

        if non_break_tokens.len() < 2 {
            continue;
        }

        // Count occurrences of each token value at this position
        let mut value_counts: HashMap<String, usize> = HashMap::new();
        let mut duplicate_values: HashSet<String> = HashSet::new();

        for (token, _) in &non_break_tokens {
            let token_str = match token {
                PatternToken::Word(s) => s.clone(),
                PatternToken::Number(s) => s.clone(),
                _ => continue,
            };

            *value_counts.entry(token_str.clone()).or_insert(0) += 1;
            if value_counts[&token_str] > 1 {
                duplicate_values.insert(token_str);
            }
        }

        // Find the most common value at this position
        if let Some((most_common_value, count)) = value_counts
            .iter()
            .max_by_key(|(_, &count)| count)
            .filter(|(_, &count)| count >= 2)
        {
            let is_duplicate = duplicate_values.contains(most_common_value);
            common_positions.push((*pos, most_common_value.clone(), *count, is_duplicate));
        }
    }

    // Sort by position for easier user understanding
    common_positions.sort_by_key(|(pos, _, _, _)| *pos);

    if common_positions.is_empty() {
        return Ok((0, false));
    }

    // User prompts - map token positions to tag types
    let mut position_tags: HashMap<usize, String> = HashMap::new(); // position -> tag_type

    for (pos, token_value, count, is_duplicate) in &common_positions {
        let example_files: Vec<String> = file_patterns
            .iter()
            .filter(|(_, pattern)| {
                matches!(
                    pattern.get(*pos),
                    Some(PatternToken::Word(s)) | Some(PatternToken::Number(s)) if s == token_value
                )
            })
            .take(2)
            .map(|(path, _)| path.file_name().unwrap().to_string_lossy().to_string())
            .collect();

        let examples_text = match example_files.len() {
            2 => format!(
                "\n  {} {}\n  {} {}",
                "Example:".bright_black(),
                example_files[0].bright_black(),
                "         ",
                example_files[1].bright_black()
            ),
            1 => format!(
                "\n  {} {}",
                "Example:".bright_black(),
                example_files[0].bright_black()
            ),
            _ => String::new(),
        };

        let modifier = if *is_duplicate {
            " (appears multiple times)"
        } else {
            ""
        };
        let prompt_text = format!(
            "Position {}: '{}' appears {}in {} files{}{}",
            pos,
            token_value,
            if *is_duplicate { "multiple times " } else { "" },
            count,
            modifier,
            examples_text
        );

        // Use MultiSelect if token appears multiple times, otherwise SingleSelect
        if *is_duplicate {
            let ans: Result<Vec<&str>, InquireError> =
                MultiSelect::new(&prompt_text, SECTION_TAG_OPTIONS.to_vec()).prompt();

            if let Ok(selections) = ans {
                if !selections.is_empty() {
                    // For duplicates, use the first selection
                    if let Some(tag_name) = tag_name_from_option(selections[0]) {
                        position_tags.insert(*pos, tag_name.to_string());
                    }
                }
            }
        } else {
            let ans: Result<&str, InquireError> =
                Select::new(&prompt_text, SECTION_TAG_OPTIONS.to_vec()).prompt();

            if let Ok(selected) = ans {
                if let Some(tag_name) = tag_name_from_option(selected) {
                    position_tags.insert(*pos, tag_name.to_string());
                }
            }
        }
    }

    if position_tags.is_empty() {
        return Ok((0, true));
    }

    // Apply tags to files based on token positions
    let mut files_updated = 0;
    for (file_path, pattern) in &file_patterns {
        let mut tags_to_apply: HashMap<String, String> = HashMap::new();

        // Extract token values at mapped positions
        for (pos, tag_name) in &position_tags {
            if let Some(token) = pattern.get(*pos) {
                let token_value = match token {
                    PatternToken::Word(s) => s.trim().to_string(),
                    PatternToken::Number(s) => s.trim().to_string(),
                    _ => continue, // Skip break tokens
                };

                if !token_value.is_empty() {
                    tags_to_apply.insert(tag_name.clone(), token_value);
                }
            }
        }

        // Apply all tags to the file
        for (tag_name, tag_value) in &tags_to_apply {
            let _ = set_ffmpeg_tag(file_path, tag_name, tag_value);
        }

        if !tags_to_apply.is_empty() {
            files_updated += 1;
            report::success(&format!(
                "Applied tags to: {}",
                file_path.file_name().unwrap().to_string_lossy()
            ));
        }
    }

    Ok((files_updated, true))
}

fn extract_tags_in_incomplete_non_untagged_folders(state: &mut SongsortState) -> io::Result<usize> {
    let untagged_dir = state.base_dir.join("UNTAGGED");
    let mut total = 0;
    for (folder, files) in state.files_by_folder.iter_mut() {
        if folder.starts_with(&untagged_dir) {
            continue;
        }

        let incomplete: Vec<PathBuf> = files
            .iter()
            .filter(|(_, t)| !tags_are_complete(t))
            .map(|(p, _)| p.clone())
            .collect();

        if incomplete.is_empty() {
            continue;
        }

        let (n, prompted) = apply_filename_pattern_tags_for_files(incomplete.clone())?;
        total += n;
        if prompted {
            for p in &incomplete {
                state.filename_prompted_paths.insert(p.clone());
            }
        }
        let touched: HashSet<PathBuf> = incomplete.into_iter().collect();
        for (p, t) in files.iter_mut() {
            if touched.contains(p) {
                *t = get_all_tags(p);
            }
        }
    }
    Ok(total)
}

fn extract_tags_from_untagged_directory_walk(
    base_dir: &Path,
    skip_if_already_prompted: &HashSet<PathBuf>,
) -> io::Result<usize> {
    let untagged_dir = base_dir.join("UNTAGGED");
    let mut total_files_updated = 0;

    let mut root_files: Vec<PathBuf> = Vec::new();
    let mut subfolders: Vec<PathBuf> = Vec::new();

    match fs::read_dir(&untagged_dir) {
        Ok(entries) => {
            for entry in entries {
                let entry = entry?;
                let file_type = entry.file_type()?;

                if file_type.is_dir() {
                    subfolders.push(entry.path());
                } else if file_type.is_file() {
                    root_files.push(entry.path());
                }
            }
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(err) => return Err(err),
    }

    for subfolder_path in subfolders {
        let mut subfolder_files = Vec::new();
        for entry in fs::read_dir(&subfolder_path)? {
            let entry = entry?;
            let p = entry.path();
            if entry.file_type()?.is_file() && is_audio_file(&p) {
                if skip_if_already_prompted.contains(&p) {
                    continue;
                }
                if !tags_are_complete(&get_all_tags(&p)) {
                    subfolder_files.push(p);
                }
            }
        }

        if subfolder_files.is_empty() {
            continue;
        }

        let (n, _) = apply_filename_pattern_tags_for_files(subfolder_files)?;
        total_files_updated += n;
    }

    let root_audio: Vec<PathBuf> = root_files
        .into_iter()
        .filter(|p| {
            is_audio_file(p)
                && !skip_if_already_prompted.contains(p)
                && !tags_are_complete(&get_all_tags(p))
        })
        .collect();
    if !root_audio.is_empty() {
        let (n, _) = apply_filename_pattern_tags_for_files(root_audio)?;
        total_files_updated += n;
    }

    Ok(total_files_updated)
}

fn stage_filename_extract_in_library(state: &mut SongsortState) -> io::Result<()> {
    check_stage!(state, SongsortStage::ExtractTagsFromUntaggedFiles);
    let n = extract_tags_in_incomplete_non_untagged_folders(state)?;
    if n > 0 {
        state.tags_extracted_from_untagged = true;
        report::done_summary(&format!(
            "✓ Filename extract (outside UNTAGGED): {} files",
            n
        ));
    }
    Ok(())
}

fn stage_filename_extract_untagged_dir(state: &mut SongsortState) -> io::Result<()> {
    check_stage!(state, SongsortStage::ExtractTagsFromUntaggedFiles);
    let n =
        extract_tags_from_untagged_directory_walk(&state.base_dir, &state.filename_prompted_paths)?;
    if n > 0 {
        state.tags_extracted_from_untagged = true;
        report::done_summary(&format!("✓ Filename extract (UNTAGGED): {} files", n));
    }
    Ok(())
}

fn stage_file_organization(state: &mut SongsortState) -> io::Result<()> {
    check_stage!(state, SongsortStage::FileOrganization);

    rebuild_longterm_for_organization(state)?;
    plan_collaboration_merges(state)?;

    let drained = state.files_by_folder.drain().collect::<Vec<_>>();
    let mut planned: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut lrc_planned: Vec<(PathBuf, PathBuf)> = Vec::new();

    for (folder, files) in drained {
        for (file_path, tags) in files {
            let artist = tags.get("artist");
            let album = tags.get("album");

            if let (Some(artist), Some(album)) = (artist, album) {
                let artist_clean = sanitize(artist);
                let album_clean = sanitize(album);
                let dest_artist = state
                    .album_artist_redirect
                    .get(&(artist_clean.clone(), album_clean.clone()))
                    .cloned()
                    .unwrap_or(artist_clean);

                let relative_target_dir = Path::new(&dest_artist).join(&album_clean);
                let absolute_target_dir = state.base_dir.join(&relative_target_dir);

                let filename = file_path.file_name().unwrap();
                let expected_path = absolute_target_dir.join(filename);
                let lrc_src = file_path.with_extension("lrc");
                let lrc_dest = expected_path.with_extension("lrc");

                if confirm_file_exists(&file_path, &expected_path)? {
                    continue;
                }

                planned.push((file_path, expected_path));
                if lrc_src.is_file() && !confirm_file_exists(&lrc_src, &lrc_dest)? {
                    lrc_planned.push((lrc_src, lrc_dest));
                }

                state
                    .moved_from
                    .insert((folder.clone(), absolute_target_dir));
            }
        }
    }

    let dirs: HashSet<PathBuf> = planned
        .iter()
        .filter_map(|(_, d)| d.parent().map(|p| p.to_path_buf()))
        .chain(
            lrc_planned
                .iter()
                .filter_map(|(_, d)| d.parent().map(|p| p.to_path_buf())),
        )
        .collect();
    for d in &dirs {
        fs::create_dir_all(d)?;
    }

    for (src, dst) in planned {
        fs::rename(&src, &dst)?;
        report::moved(&dst);
    }
    for (lrc_src, lrc_dest) in lrc_planned {
        fs::rename(&lrc_src, &lrc_dest).map_err(|e| {
            io::Error::other(format!(
                "companion .lrc ({} → {}): {}",
                lrc_src.display(),
                lrc_dest.display(),
                e
            ))
        })?;
    }

    Ok(())
}

// Stage: Move album artwork along with the files
fn stage_move_album_artwork(state: &mut SongsortState) -> io::Result<()> {
    const ARTWORK_NAMES: &[&str] = &["cover.png", "cover.jpg", "cover.jpeg"];

    for (parent, target) in &state.moved_from {
        if *parent == state.base_dir || !parent.exists() || !parent.is_dir() {
            continue;
        }
        if let Ok(entries) = parent.read_dir() {
            for entry in entries.flatten() {
                if let Some(name_str) = entry.file_name().to_str() {
                    let name_lower = name_str.to_lowercase();
                    if ARTWORK_NAMES.contains(&name_lower.as_str()) {
                        let expected_path = target.join(&name_lower);
                        let _ = fs::rename(entry.path(), &expected_path);
                    }
                }
            }
        }
    }
    Ok(())
}

// Stage 5: Remove empty folders
fn stage_empty_folder_cleanup(state: &mut SongsortState) -> io::Result<()> {
    check_stage!(state, SongsortStage::EmptyFolderCleanup);

    remove_empty_folders(&state.base_dir, &state.base_dir)?;
    Ok(())
}

/// Runs once at the start of file organization: attach orphan `UNTAGGED/` audio into `files_by_folder`,
/// re-read every file's tags from disk, build `longterm` (artist → album → track numbers).
/// Collaboration prompts and moves use this snapshot; nothing earlier updates `longterm`.
fn rebuild_longterm_for_organization(state: &mut SongsortState) -> io::Result<()> {
    let untagged_dir = state.base_dir.join("UNTAGGED");
    if untagged_dir.is_dir() {
        let known: HashSet<PathBuf> = state
            .files_by_folder
            .values()
            .flat_map(|v| v.iter().map(|(p, _)| p.clone()))
            .collect();
        for entry in WalkDir::new(&untagged_dir)
            .into_iter()
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_file() && is_audio_file(e.path()))
        {
            let path = entry.path().to_path_buf();
            if known.contains(&path) {
                continue;
            }
            let Some(parent) = path.parent() else {
                continue;
            };
            let tags = get_all_tags(&path);
            state
                .files_by_folder
                .entry(parent.to_path_buf())
                .or_default()
                .push((path, tags));
        }
    }

    let mut lt = Longterm::default();
    for (_folder, files) in state.files_by_folder.iter_mut() {
        for (path, tags) in files.iter_mut() {
            *tags = get_all_tags(path);
            lt.add_from_tags(tags);
        }
    }
    state.longterm = lt;
    Ok(())
}

fn artist_prefix3(name: &str) -> Option<String> {
    let s: String = name.chars().take(3).collect();
    (!s.is_empty()).then_some(s)
}

/// One album where several sanitized artist names (same 3-char prefix) each have tagged tracks.
struct AlbumCluster {
    album: String,
    artists: Vec<String>,
}

/// Group by `(sanitized album, artist prefix3)` so all collaboration variants on one album appear once.
fn analyze_longterm_clusters(lt: &Longterm) -> Vec<AlbumCluster> {
    let mut buckets: HashMap<(String, String), HashSet<String>> = HashMap::new();
    for (artist, albums) in &lt.inner {
        let Some(p3) = artist_prefix3(artist) else {
            continue;
        };
        for (album, tracks) in albums {
            if tracks.is_empty() {
                continue;
            }
            buckets
                .entry((album.clone(), p3.clone()))
                .or_default()
                .insert(artist.clone());
        }
    }

    let mut clusters: Vec<AlbumCluster> = buckets
        .into_iter()
        .filter(|(_, artists)| artists.len() >= 2)
        .map(|((album, _), artists)| {
            let mut v: Vec<String> = artists.into_iter().collect();
            v.sort();
            AlbumCluster { album, artists: v }
        })
        .collect();
    clusters.sort_by(|a, b| {
        a.album
            .cmp(&b.album)
            .then(a.artists.first().cmp(&b.artists.first()))
    });
    clusters
}

/// Track numbers that appear under more than one selected artist for this album (merge unsafe).
fn duplicate_tracks_across_artists(lt: &Longterm, album: &str, artists: &[String]) -> Vec<u32> {
    let mut track_to_names: HashMap<u32, HashSet<&str>> = HashMap::new();
    for a in artists {
        if let Some(tracks) = lt.inner.get(a).and_then(|m| m.get(album)) {
            for t in tracks {
                track_to_names.entry(*t).or_default().insert(a.as_str());
            }
        }
    }
    let mut dups: Vec<u32> = track_to_names
        .into_iter()
        .filter(|(_, names)| names.len() > 1)
        .map(|(t, _)| t)
        .collect();
    dups.sort_unstable();
    dups
}

/// Prompts for collaboration merges and records folder targets in `album_artist_redirect`
/// (runs inside file organization, before any files are moved).
fn plan_collaboration_merges(state: &mut SongsortState) -> io::Result<()> {
    let clusters = analyze_longterm_clusters(&state.longterm);

    if clusters.is_empty() {
        report::info_indent(
            "No albums with multiple artist folder names (same 3-char prefix) and tagged tracks.",
        );
        return Ok(());
    }

    report::title("Possible collaboration albums");
    report::info_indent(
        "For each album, choose which artist names belong together, then pick one folder. Track numbers are checked before merging.",
    );
    report::info_indent(
        "These choices apply when organizing files (nothing is moved during this step).",
    );

    let mut any_planned = false;
    for cluster in clusters {
        let labels = cluster.artists.clone();
        let default_ix: Vec<usize> = (0..labels.len()).collect();
        let selected = match MultiSelect::new(
            &format!(
                "Album \"{}\" — toggle names that are the same collaboration (space), enter to confirm:",
                cluster.album
            ),
            labels.clone(),
        )
        .with_default(&default_ix)
        .prompt()
        {
            Ok(s) => s,
            Err(InquireError::OperationCanceled) => {
                report::info("Collaboration merge planning cancelled.");
                return Ok(());
            }
            Err(_) => continue,
        };

        if selected.len() < 2 {
            report::info_indent(&format!(
                "Skipped album \"{}\" (need at least two names selected).",
                cluster.album
            ));
            continue;
        }

        let target = match Select::new(
            &format!(
                "Album \"{}\" — consolidate under which artist folder?",
                cluster.album
            ),
            selected.clone(),
        )
        .prompt()
        {
            Ok(s) => s,
            Err(InquireError::OperationCanceled) => {
                report::info("Collaboration merge planning cancelled.");
                return Ok(());
            }
            Err(_) => continue,
        };

        let dup = duplicate_tracks_across_artists(&state.longterm, &cluster.album, &selected);
        if !dup.is_empty() {
            report::warn(&format!(
                "Skip merge for album \"{}\": selected names share track number(s) {:?} (duplicate tracks across artists). Fix tags or change selection.",
                cluster.album, dup
            ));
            continue;
        }

        for a in &selected {
            if a != &target {
                state
                    .album_artist_redirect
                    .insert((a.clone(), cluster.album.clone()), target.clone());
            }
        }
        report::success(&format!(
            "Will file tracks for {} names under album \"{}\" into \"{}\"",
            selected.len(),
            cluster.album,
            target
        ));
        any_planned = true;
    }

    if any_planned {
        report::info_indent(
            "Tag fields are not rewritten; use your tagger if you want artist names updated.",
        );
    }

    Ok(())
}

fn get_ffprobe_tag(file: &Path, tag: &str) -> Option<String> {
    let output = Command::new("ffprobe")
        .arg("-v")
        .arg("quiet")
        .arg("-show_entries")
        .arg(format!("format_tags={}", tag))
        .arg("-of")
        .arg("default=nw=1:nk=1")
        .arg(file)
        .output()
        .ok()?;

    let line = output.stdout.lines().next()?.ok()?;
    let cleaned = line.trim();
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned.to_string())
    }
}

fn is_mp3_file(file: &Path) -> bool {
    file.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.eq_ignore_ascii_case("mp3"))
        .unwrap_or(false)
}

fn get_all_tags(file: &Path) -> HashMap<String, String> {
    let mut tags = HashMap::new();

    if is_mp3_file(file) {
        if let Ok(tag) = Tag::read_from_path(file) {
            tag.artist()
                .map(|v| tags.insert("artist".to_string(), clean_tag_value(v)));
            tag.album()
                .map(|v| tags.insert("album".to_string(), clean_tag_value(v)));
            tag.title()
                .map(|v| tags.insert("title".to_string(), clean_tag_value(v)));
            tag.year()
                .map(|v| tags.insert("year".to_string(), v.to_string()));
            tag.genre()
                .map(|v| tags.insert("genre".to_string(), clean_tag_value(v)));
            tag.track()
                .map(|v| tags.insert("track".to_string(), v.to_string()));
            tag.disc()
                .map(|v| tags.insert("discnumber".to_string(), v.to_string()));

            if let Some(composer) = tag.get("TCOM").and_then(|f| f.content().text()) {
                let cleaned = clean_tag_value(composer);
                if !cleaned.is_empty() {
                    tags.insert("composer".to_string(), cleaned);
                }
            }
            if let Some(album_artist) = tag.get("TPE2").and_then(|f| f.content().text()) {
                let cleaned = clean_tag_value(album_artist);
                if !cleaned.is_empty() {
                    tags.insert("albumartist".to_string(), cleaned);
                }
            }

            if !tags.is_empty() {
                return tags;
            }
        }
    }

    // Fallback: ffprobe for non-MP3 files or failed reads
    let tag_fields = TAG_FIELDS;

    let tag_list = tag_fields.join(":");
    let output = Command::new("ffprobe")
        .arg("-v")
        .arg("quiet")
        .arg("-show_entries")
        .arg(format!("format_tags={}", tag_list))
        .arg("-of")
        .arg("flat")
        .arg(file)
        .output();

    if let Ok(output) = output {
        if output.status.success() {
            let output_str = String::from_utf8_lossy(&output.stdout);
            for line in output_str.lines() {
                if line.starts_with("format_tags.") {
                    // Parse: format_tags.artist=The Beatles
                    if let Some((key, value)) = line.split_once('=') {
                        if let Some(tag_name) = key.strip_prefix("format_tags.") {
                            let cleaned = clean_tag_value(value);
                            if !cleaned.is_empty() {
                                tags.insert(tag_name.to_string(), cleaned);
                            }
                        }
                    }
                }
            }
        }
    }

    // Fallback to individual calls if batch call failed
    if tags.is_empty() {
        for tag_name in tag_fields {
            if !tags.contains_key(*tag_name) {
                if let Some(value) = get_ffprobe_tag(file, tag_name) {
                    let cleaned = clean_tag_value(&value);
                    if !cleaned.is_empty() {
                        tags.insert(tag_name.to_string(), cleaned);
                    }
                }
            }
        }
    }

    tags
}

fn check_and_fix_year_tags(
    file_tags: &mut Vec<(PathBuf, HashMap<String, String>)>,
) -> io::Result<()> {
    let year_re = Regex::new(r"\b(19\d{2}|20\d{2})\b").unwrap();

    for (file_path, tags) in file_tags.iter_mut() {
        let Some(year_value) = tags.get("year").cloned() else {
            continue;
        };

        if let Some(year_match) = year_re.find(&year_value) {
            if let Ok(_) = set_ffmpeg_tag(file_path.as_path(), "year", year_match.as_str()) {
                tags.insert("year".to_string(), year_match.as_str().to_string());
            }
        }
    }

    Ok(())
}

fn inherit_common_tags(file_tags: &mut Vec<(PathBuf, HashMap<String, String>)>) -> io::Result<()> {
    let inheritable_tags = INHERITABLE_TAGS;
    let mut consensus_tags: HashMap<String, String> = HashMap::new();

    for tag_name in inheritable_tags.iter() {
        let mut value_counts: HashMap<&String, usize> = HashMap::new();
        for (_, tags) in file_tags.iter() {
            if let Some(value) = tags.get(*tag_name) {
                *value_counts.entry(value).or_insert(0) += 1;
            }
        }

        if !value_counts.is_empty() {
            let max_count = *value_counts.values().max().unwrap_or(&0);
            if max_count >= 2 && value_counts.len() == 1 {
                // All files with this tag have the same value - use it as consensus
                if let Some((value, _)) = value_counts.iter().next() {
                    consensus_tags.insert(tag_name.to_string(), (*value).clone());
                }
            }
        }
    }

    //TO DO: confirm this is working as expected
    for (file_path, tags) in file_tags.iter_mut() {
        for (tag_name, value) in &consensus_tags {
            if !tags.contains_key(tag_name) {
                tags.insert(tag_name.clone(), value.clone());
                set_ffmpeg_tag(file_path, tag_name, value)?;
                report::success(&format!("Inherited tag: {} = {}", tag_name, value));
            }
        }
    }

    Ok(())
}

fn set_ffmpeg_tag(file: &Path, tag: &str, value: &str) -> io::Result<()> {
    if is_mp3_file(file) {
        let mut id3_tag = match Tag::read_from_path(file) {
            Ok(tag) => tag,
            Err(_) => Tag::new(),
        };

        // Map our tag names to ID3 tag setters
        match tag {
            "artist" => {
                id3_tag.set_artist(value);
            }
            "album" => {
                id3_tag.set_album(value);
            }
            "title" => {
                id3_tag.set_title(value);
            }
            "year" => {
                if let Ok(year) = value.parse::<i32>() {
                    id3_tag.set_year(year);
                }
            }
            "genre" => {
                id3_tag.set_genre(value);
            }
            "track" => {
                if let Ok(track) = value.parse::<u32>() {
                    id3_tag.set_track(track);
                }
            }
            "discnumber" => {
                if let Ok(disc) = value.parse::<u32>() {
                    id3_tag.set_disc(disc);
                }
            }
            "composer" => {
                id3_tag.set_text("TCOM", value);
            }
            "albumartist" => {
                id3_tag.set_text("TPE2", value);
            }
            _ => {
                // Unknown tag, fall through to ffmpeg
            }
        }

        if id3_tag.write_to_path(file, id3::Version::Id3v24).is_ok() {
            return Ok(());
        }
    }

    // Use ffmpeg for non-MP3 files or if ID3 write failed
    let ext = Command::new("ffprobe")
        .arg("-v")
        .arg("quiet")
        .arg("-show_entries")
        .arg("format=format_name")
        .arg("-of")
        .arg("default=noprint_wrappers=1:nokey=1")
        .arg(file)
        .output()
        .ok()
        .and_then(|output| {
            if output.status.success() {
                let format_name = String::from_utf8_lossy(&output.stdout)
                    .trim()
                    .to_lowercase();

                if format_name.contains("mp4")
                    || format_name.contains("m4a")
                    || format_name.contains("mov")
                    || format_name == "mov,mp4,m4a,3gp,3g2,mj2"
                {
                    Some("m4a".to_string())
                } else if format_name.contains("mp3") {
                    Some("mp3".to_string())
                } else if format_name.contains("flac") {
                    Some("flac".to_string())
                } else if format_name.contains("ogg") || format_name.contains("opus") {
                    Some("ogg".to_string())
                } else if format_name.contains("wav") {
                    Some("wav".to_string())
                } else if format_name.contains("wma") {
                    Some("wma".to_string())
                } else {
                    None
                }
            } else {
                None
            }
        })
        .or_else(|| {
            file.extension()
                .and_then(|s| s.to_str())
                .map(|s| s.to_string())
        })
        .unwrap_or_else(|| "mp3".to_string());
    let temp_file = file.parent().unwrap().join(format!(".temp_ffmpeg.{}", ext));

    let status = Command::new("ffmpeg")
        .arg("-i")
        .arg(file)
        .arg("-c")
        .arg("copy")
        .arg("-metadata")
        .arg(format!("{}={}", tag, value))
        .arg("-y") // Overwrite output file
        .arg(&temp_file)
        .output()?;

    if status.status.success() {
        fs::rename(&temp_file, file)?;
        Ok(())
    } else {
        // Clean up temp file if it exists
        let _ = fs::remove_file(&temp_file);
        Err(io::Error::new(
            io::ErrorKind::Other,
            format!(
                "ffmpeg failed to write tag: {}",
                String::from_utf8_lossy(&status.stderr)
            ),
        ))
    }
}

fn sanitize(name: &str) -> String {
    // Strip NULs/control chars (common in ID3 text frames) before path use —
    // WinAPI rejects paths containing `\0`.
    let cleaned: String = name
        .chars()
        .map(|c| if c == '\0' || c.is_control() { ' ' } else { c })
        .collect();
    let re = Regex::new(r#"[:*?"<>|\\/\r\n]"#).unwrap();
    let mut s = re.replace_all(cleaned.trim(), "_").to_string();
    while s.ends_with(' ') || s.ends_with('.') {
        s.pop();
    }
    if s.is_empty() {
        return "_".to_string();
    }
    s
}

/// Drop embedded NULs from tag text (ID3 multi-value / bad encodings).
fn clean_tag_value(value: &str) -> String {
    value
        .split('\0')
        .map(str::trim)
        .find(|part| !part.is_empty())
        .unwrap_or("")
        .to_string()
}
