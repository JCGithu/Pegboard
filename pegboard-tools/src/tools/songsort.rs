use colored::Colorize;
use id3::{Tag, TagLike};
use inquire::{error::InquireError, MultiSelect, Select};
use pegboard_tools::report;
use pegboard_tools::utils::{detect_pattern, remove_empty_folders, PatternToken};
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

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum SongsortStage {
    BeetImport,
    BasicTagFormattingAndCorrecting,
    ExtractTagsFromUntaggedFiles,
    FileOrganization,
    EmptyFolderCleanup,
}

struct SongsortState {
    base_dir: PathBuf,
    selected_stages: HashSet<SongsortStage>,
    moved_from: HashSet<(PathBuf, PathBuf)>,
    files_by_folder: HashMap<PathBuf, Vec<(PathBuf, HashMap<String, String>)>>,
    tags_extracted_from_untagged: bool,
}

impl SongsortState {
    fn new(base_dir: PathBuf, selected_stages: HashSet<SongsortStage>) -> Self {
        Self {
            base_dir,
            selected_stages,
            moved_from: HashSet::new(),
            files_by_folder: HashMap::new(),
            tags_extracted_from_untagged: false,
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

fn main() -> io::Result<()> {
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

    // Execute stages in order
    let mut state = SongsortState::new(base_dir, selected_stages);
    stage_beet_import(&mut state)?;
    stage_collect_audio_files(&mut state)?;
    stage_basic_tag_formatting_and_correcting(&mut state)?;
    stage_extract_tags_from_untagged_files(&mut state)?;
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

    // Group by folder
    let mut map = HashMap::new();
    for (path, tags) in files_with_tags {
        if let Some(parent) = path.parent() {
            map.entry(parent.to_path_buf())
                .or_insert_with(Vec::new)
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
            let has_artist = tags.get("artist").is_some();
            let has_album = tags.get("album").is_some();
            let has_title = tags.get("title").is_some();

            if has_artist && has_album && has_title {
                files_with_tags.push((path.clone(), tags.clone()));
            } else {
                let filename = path.file_name().unwrap();

                if !untagged_folder.exists() {
                    fs::create_dir_all(&untagged_folder)?;
                }

                let dest = untagged_folder.join(filename);
                fs::rename(path, &dest)?;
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

fn stage_extract_tags_from_untagged_files(state: &mut SongsortState) -> io::Result<()> {
    check_stage!(state, SongsortStage::ExtractTagsFromUntaggedFiles);

    let untagged_dir = state.base_dir.join("UNTAGGED");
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
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    }

    let process_subfolder = |subfolder_path: &PathBuf,
                             untagged_files: Vec<PathBuf>|
     -> io::Result<usize> {
        let subfolder_name = if subfolder_path == &untagged_dir {
            "UNTAGGED (root)".to_string()
        } else {
            subfolder_path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_string()
        };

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
                .filter(|(token, _)| {
                    matches!(token, PatternToken::Word(_) | PatternToken::Number(_))
                })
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
            return Ok(0);
        }

        // User prompts - map token positions to tag types
        let mut position_tags: HashMap<usize, String> = HashMap::new(); // position -> tag_type

        for (pos, token_value, count, is_duplicate) in &common_positions {
            // Collect example files that have a token at this position
            let example_files: Vec<String> = file_patterns
                .iter()
                .filter(|(_, pattern)| pattern.len() > *pos)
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
            return Ok(0);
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

        Ok(files_updated)
    };

    for subfolder_path in subfolders {
        let mut subfolder_files = Vec::new();
        for entry in fs::read_dir(&subfolder_path)? {
            let entry = entry?;
            if entry.file_type()?.is_file() {
                subfolder_files.push(entry.path());
            }
        }

        if subfolder_files.is_empty() {
            continue;
        }

        total_files_updated += process_subfolder(&subfolder_path, subfolder_files)?;
    }

    if !root_files.is_empty() {
        total_files_updated += process_subfolder(&untagged_dir, root_files)?;
    }

    if total_files_updated > 0 {
        state.tags_extracted_from_untagged = true;
        report::done_summary(&format!(
            "✓ Successfully extracted and applied tags to {} files",
            total_files_updated
        ));
    }

    Ok(())
}

fn stage_file_organization(state: &mut SongsortState) -> io::Result<()> {
    check_stage!(state, SongsortStage::FileOrganization);

    for (folder, files) in state.files_by_folder.drain().collect::<Vec<_>>() {
        for (file_path, tags) in &files {
            let artist = tags.get("artist");
            let album = tags.get("album");

            if let (Some(artist), Some(album)) = (artist, album) {
                let artist_clean = sanitize(artist);
                let album_clean = sanitize(album);

                let relative_target_dir = Path::new(&artist_clean).join(&album_clean);
                let absolute_target_dir = state.base_dir.join(&relative_target_dir);

                let filename = file_path.file_name().unwrap();
                let expected_path = absolute_target_dir.join(filename);

                if file_path.as_path() == expected_path.as_path() {
                    continue;
                }

                fs::create_dir_all(&absolute_target_dir)?;
                fs::rename(file_path, &expected_path)?;
                report::moved(&expected_path);

                state
                    .moved_from
                    .insert((folder.clone(), absolute_target_dir));
            }
        }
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
                .map(|v| tags.insert("artist".to_string(), v.to_string()));
            tag.album()
                .map(|v| tags.insert("album".to_string(), v.to_string()));
            tag.title()
                .map(|v| tags.insert("title".to_string(), v.to_string()));
            tag.year()
                .map(|v| tags.insert("year".to_string(), v.to_string()));
            tag.genre()
                .map(|v| tags.insert("genre".to_string(), v.to_string()));
            tag.track()
                .map(|v| tags.insert("track".to_string(), v.to_string()));
            tag.disc()
                .map(|v| tags.insert("discnumber".to_string(), v.to_string()));

            if let Some(composer) = tag.get("TCOM").and_then(|f| f.content().text()) {
                tags.insert("composer".to_string(), composer.to_string());
            }
            if let Some(album_artist) = tag.get("TPE2").and_then(|f| f.content().text()) {
                tags.insert("albumartist".to_string(), album_artist.to_string());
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
                            let cleaned = value.trim();
                            if !cleaned.is_empty() {
                                tags.insert(tag_name.to_string(), cleaned.to_string());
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
                    tags.insert(tag_name.to_string(), value);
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
    let re = Regex::new(r#"[:*?"<>|\\/\r\n]"#).unwrap();
    re.replace_all(name, "_").to_string()
}
