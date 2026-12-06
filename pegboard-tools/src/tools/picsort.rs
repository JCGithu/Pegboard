use chrono::{DateTime, Datelike, NaiveDateTime, Utc};
use country_boundaries::{CountryBoundaries, LatLon, BOUNDARIES_ODBL_360X180};
use inquire::Confirm;
use nom_exif::{EntryValue, Exif, ExifIter, ExifTag, MediaParser, MediaSource};
use pegboard_tools::report;
use pegboard_tools::utils;
use pegboard_tools::utils::remove_empty_folders;
use regex::Regex;
use rust_iso3166;
use std::collections::{HashMap, VecDeque};
use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use walkdir::WalkDir;

// Constants
const IMAGE_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "png", "gif", "bmp", "tiff", "tif", "webp", "heic", "heif",
];

const RAW_EXTENSIONS: &[&str] = &[
    "raw", "cr2", "nef", "orf", "arw", "dng", "raf", "rw2", "pef", "srw", "x3f",
];

// Month names for folder organization
const MONTH_NAMES: &[&str] = &[
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

const GPS_BUCKET_SCALE: f64 = 1000.0; // ~0.001° buckets
const BOUNDARY_CACHE_SIZE: usize = 64;

type LocationCache = HashMap<(i32, i32), Option<String>>;

struct BoundaryCache {
    entries: HashMap<String, String>,
    order: VecDeque<String>,
    capacity: usize,
}

impl Default for BoundaryCache {
    fn default() -> Self {
        Self::new(BOUNDARY_CACHE_SIZE)
    }
}

impl BoundaryCache {
    fn new(capacity: usize) -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::with_capacity(capacity),
            capacity,
        }
    }

    fn lookup(&mut self, boundaries: &CountryBoundaries, position: LatLon) -> Option<String> {
        let mut hit_id = None;
        for id in self.order.iter() {
            if boundaries.is_in(position, id) {
                hit_id = Some(id.clone());
                break;
            }
        }

        if let Some(id) = hit_id {
            self.promote(&id);
            return self.entries.get(&id).cloned();
        }

        None
    }

    fn insert(&mut self, id: String, location: String) {
        if self.entries.contains_key(&id) {
            self.entries.insert(id.clone(), location);
            self.promote(&id);
            return;
        }

        self.order.push_front(id.clone());
        self.entries.insert(id.clone(), location);
        self.trim();
    }

    fn promote(&mut self, id: &str) {
        if let Some(position) = self.order.iter().position(|existing| existing == id) {
            if let Some(entry) = self.order.remove(position) {
                self.order.push_front(entry);
            }
        }
    }

    fn trim(&mut self) {
        while self.order.len() > self.capacity {
            if let Some(removed) = self.order.pop_back() {
                self.entries.remove(&removed);
            }
        }
    }
}

fn location_name_for_id(id: &str) -> String {
    let country_code = id.split('-').next().unwrap_or(id);
    rust_iso3166::from_alpha2(country_code)
        .map(|country| country.name.to_string())
        .unwrap_or_else(|| id.to_string())
}

struct PicSortState {
    base_dir: PathBuf,
    files_by_year:
        HashMap<u32, Vec<(PathBuf, Option<String>, DateTime<Utc>, bool, Option<String>)>>, // year -> (file_path, location, date_time, is_raw, camera)
}

impl PicSortState {
    fn new(base_dir: PathBuf) -> Self {
        Self {
            base_dir,
            files_by_year: HashMap::new(),
        }
    }
}

#[derive(Default)]
struct ExtractionStats {
    date_total: Duration,
    camera_total: Duration,
    location_total: Duration,
    gps_info_total: Duration,
    count: usize,
}

impl ExtractionStats {
    fn record_date(&mut self, duration: Duration) {
        self.date_total += duration;
    }

    fn record_camera(&mut self, duration: Duration) {
        self.camera_total += duration;
    }

    fn record_location(&mut self, duration: Duration) {
        self.location_total += duration;
    }

    fn record_gps_info(&mut self, duration: Duration) {
        self.gps_info_total += duration;
    }

    fn increment(&mut self) {
        self.count += 1;
    }

    fn print_summary(&self) {
        if self.count == 0 {
            report::info("Extraction profiling: no files processed.");
            return;
        }

        let count = self.count as f64;
        let date_avg = self.date_total.as_secs_f64() * 1000.0 / count;
        let camera_avg = self.camera_total.as_secs_f64() * 1000.0 / count;
        let location_avg = self.location_total.as_secs_f64() * 1000.0 / count;
        let gps_info_avg = self.gps_info_total.as_secs_f64() * 1000.0 / count;

        report::info(&format!("Extraction profiling over {} files:", self.count));
        report::info_indent(&format!("Date extraction avg: {:.3} ms", date_avg));
        report::info_indent(&format!("Camera extraction avg: {:.3} ms", camera_avg));
        report::info_indent(&format!("Location extraction avg: {:.3} ms", location_avg));
        report::info_indent(&format!("GPS info extraction avg: {:.3} ms", gps_info_avg));
    }
}

fn main() -> io::Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();

    let (base_dir, flags) = utils::parse_args(&args, utils::PEGBOARD_FLAGS)?;
    let dry_run = flags.get("dry").map_or(false, |flag| flag.is_set);
    let profile = flags.get("profile").map_or(false, |flag| flag.is_set);
    let ignore_pre_existing_folders =
        Confirm::new("Ignore pre-existing year folders (e.g. 2025) that already appear organized?")
            .with_default(true)
            .prompt()
            .unwrap_or(false);
    if ignore_pre_existing_folders {
        report::info_indent("Ignoring folders that match the organized year pattern.");
    }
    let boundaries = CountryBoundaries::from_reader(BOUNDARIES_ODBL_360X180).map_err(|e| {
        io::Error::new(
            io::ErrorKind::Other,
            format!("Failed to load country boundaries: {}", e),
        )
    })?;

    let mut state = PicSortState::new(base_dir);
    let scan_start = Instant::now();

    let files: Vec<(PathBuf, bool)> = {
        let year_folder_regex =
            Regex::new(r"^(19\d{2}|20\d{2})$").expect("Valid year regex for organized folders");
        let ignore_pre_existing_folders = ignore_pre_existing_folders;
        WalkDir::new(&state.base_dir)
            .into_iter()
            .filter_entry({
                let year_folder_regex = year_folder_regex.clone();
                move |entry| {
                    if !ignore_pre_existing_folders {
                        return true;
                    }

                    let file_type = entry.file_type();
                    if !file_type.is_dir() || entry.depth() != 1 {
                        return true;
                    }

                    let Some(name) = entry.file_name().to_str() else {
                        return true;
                    };

                    !year_folder_regex.is_match(name)
                }
            })
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_file())
            .filter_map(|e| {
                let path = e.path();
                let ext_lower = path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .map(|ext| ext.to_lowercase())?;
                let is_image = IMAGE_EXTENSIONS.contains(&ext_lower.as_str());
                let is_raw = RAW_EXTENSIONS.contains(&ext_lower.as_str());
                if is_image || is_raw {
                    Some((path.to_path_buf(), is_raw))
                } else {
                    None
                }
            })
            .collect()
    };

    report::info_indent(&format!("Found {} image files", files.len()));

    let total_files = files.len();

    let mut parser = MediaParser::new();
    let mut stats = if profile {
        Some(ExtractionStats::default())
    } else {
        None
    };
    let mut location_cache: LocationCache = HashMap::new();
    let mut boundary_cache = BoundaryCache::default();
    let mut files_with_metadata: Vec<(
        PathBuf,
        Option<DateTime<Utc>>,
        Option<String>,
        bool,
        Option<String>,
    )> = Vec::new();

    for (index, (file, is_raw)) in files.iter().enumerate() {
        if index >= total_files {
            break;
        }
        // Log progress every 100 files
        if (index + 1) % 100 == 0 || index + 1 == total_files {
            report::progress(index + 1, total_files);
        }

        let (date_taken, location, camera) = extract_exif_metadata(
            file,
            &mut parser,
            &boundaries,
            &mut location_cache,
            &mut boundary_cache,
            stats.as_mut(),
        );
        let date_taken = date_taken.or_else(|| get_file_date_fallback(file));
        files_with_metadata.push((file.clone(), date_taken, location, *is_raw, camera));
    }

    let processed_count = files_with_metadata.len();

    for (file_path, date_time, location, is_raw, camera) in files_with_metadata.into_iter() {
        if let Some(dt) = date_time {
            let year = dt.year() as u32;
            state
                .files_by_year
                .entry(year)
                .or_insert_with(Vec::new)
                .push((file_path, location, dt, is_raw, camera));
        }
    }

    report::info_indent(&format!(
        "Processed {} files in {:.2}s",
        processed_count,
        scan_start.elapsed().as_secs_f64()
    ));

    if !dry_run {
        stage_organize_by_year_and_month(&mut state)?;
        remove_empty_folders(&state.base_dir, &state.base_dir)?;
    }

    if let Some(stats) = stats {
        stats.print_summary();
    }

    report::done();
    Ok(())
}

fn stage_organize_by_year_and_month(state: &mut PicSortState) -> io::Result<()> {
    for (year, files) in state.files_by_year.iter() {
        let mut files_by_location: HashMap<
            Option<String>,
            Vec<(&PathBuf, DateTime<Utc>, bool, Option<String>)>,
        > = HashMap::new();
        for (file_path, location, date_time, is_raw, camera) in files {
            files_by_location
                .entry(location.clone())
                .or_insert_with(Vec::new)
                .push((file_path, *date_time, *is_raw, camera.clone()));
        }

        for (location, files_with_dates) in files_by_location {
            let year_folder = state.base_dir.join(year.to_string());

            let parent_folder = if let Some(ref loc) = location {
                year_folder.join(loc)
            } else {
                year_folder.clone()
            };

            let mut files_by_month: HashMap<
                u32,
                Vec<(&PathBuf, DateTime<Utc>, bool, Option<String>)>,
            > = HashMap::new();
            for (file_path, date_time, is_raw, camera) in files_with_dates {
                let month = date_time.month();
                files_by_month
                    .entry(month)
                    .or_insert_with(Vec::new)
                    .push((file_path, date_time, is_raw, camera));
            }

            for (month, month_files) in files_by_month {
                let month_name = MONTH_NAMES[(month - 1) as usize];
                let month_folder = parent_folder.join(month_name);

                for (file_path, _, is_raw, camera) in month_files {
                    let filename = file_path.file_name().unwrap();
                    let mut target_folder = month_folder.clone();

                    // Add camera folder if available
                    if let Some(ref camera_name) = camera {
                        target_folder = target_folder.join(sanitize_folder_name(camera_name));
                    }

                    if is_raw {
                        target_folder = target_folder.join("RAWs");
                    }

                    if !target_folder.exists() {
                        fs::create_dir_all(&target_folder)?;
                    }

                    let expected_path = target_folder.join(filename);

                    // Skip if already in correct location
                    if file_path.as_path() == expected_path.as_path() {
                        continue;
                    }

                    let final_path = find_available_filename(&expected_path, 50)?;

                    if final_path.is_none() {
                        continue;
                    }

                    let final_path = final_path.unwrap();

                    fs::rename(file_path, &final_path)?;
                }
            }
        }
    }

    Ok(())
}

fn extract_exif_metadata(
    file: &Path,
    parser: &mut MediaParser,
    boundaries: &CountryBoundaries,
    cache: &mut LocationCache,
    boundary_cache: &mut BoundaryCache,
    mut stats: Option<&mut ExtractionStats>,
) -> (Option<DateTime<Utc>>, Option<String>, Option<String>) {
    let ms = match MediaSource::file_path(file) {
        Ok(ms) => ms,
        Err(_) => return (None, None, None),
    };

    if !ms.has_exif() {
        return (None, None, None);
    }

    let iter: ExifIter = match parser.parse(ms) {
        Ok(iter) => iter,
        Err(_) => return (None, None, None),
    };

    let exif: Exif = iter.clone().into();
    if let Some(stats) = stats.as_mut() {
        stats.increment();
    }
    let date = if let Some(stats) = stats.as_mut() {
        let start = Instant::now();
        let result = extract_date_from_exif(&exif);
        stats.record_date(start.elapsed());
        result
    } else {
        extract_date_from_exif(&exif)
    };
    let camera = if let Some(stats) = stats.as_mut() {
        let start = Instant::now();
        let result = extract_camera(&exif);
        stats.record_camera(start.elapsed());
        result
    } else {
        extract_camera(&exif)
    };
    let has_latitude = exif.get(ExifTag::GPSLatitude).is_some();

    let location = if has_latitude {
        if let Some(stats) = stats.as_mut() {
            let start = Instant::now();
            let result = extract_location_from_exif_iter(
                iter,
                &exif,
                boundaries,
                cache,
                boundary_cache,
                Some(stats),
            );
            stats.record_location(start.elapsed());
            result
        } else {
            extract_location_from_exif_iter(iter, &exif, boundaries, cache, boundary_cache, None)
        }
    } else {
        None
    };

    (date, location, camera)
}

fn extract_datetime_from_entry_value(value: &EntryValue) -> Option<DateTime<Utc>> {
    match value {
        EntryValue::NaiveDateTime(naive_dt) => {
            Some(DateTime::from_naive_utc_and_offset(*naive_dt, Utc))
        }
        EntryValue::Time(dt) => Some(dt.with_timezone(&Utc)),
        _ => {
            if let Some(datetime_str) = value.as_str() {
                parse_exif_datetime(datetime_str).ok()
            } else {
                None
            }
        }
    }
}

fn extract_date_from_exif(exif: &Exif) -> Option<DateTime<Utc>> {
    for tag in [
        ExifTag::DateTimeOriginal,
        ExifTag::CreateDate,
        ExifTag::ModifyDate,
    ] {
        if let Some(value) = exif.get(tag) {
            if let Some(dt) = extract_datetime_from_entry_value(value) {
                return Some(dt);
            }
        }
    }
    None
}

fn extract_camera(exif: &Exif) -> Option<String> {
    let tags_to_try = [
        ExifTag::Model, // Put Model over Make as they often contain brand name.
        ExifTag::Make,
    ];

    for tag in tags_to_try {
        if let Some(value) = exif.get(tag) {
            if let Some(tag_str) = value.as_str() {
                let trimmed = tag_str.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
        }
    }
    None
}

fn sanitize_folder_name(name: &str) -> String {
    // Replace invalid filesystem characters with underscores
    name.chars()
        .map(|c| {
            if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect::<String>()
        .trim()
        .replace("  ", " ") // Replace double spaces with single
        .replace(" ", "_") // Replace spaces with underscores
        .trim_start_matches('_')
        .trim_end_matches('_')
        .to_string()
}

fn parse_exif_datetime(datetime_str: &str) -> Result<DateTime<Utc>, chrono::ParseError> {
    let trimmed = datetime_str.trim();

    // Try EXIF format first: "YYYY:MM:DD HH:MM:SS"
    if let Ok(naive) = NaiveDateTime::parse_from_str(trimmed, "%Y:%m:%d %H:%M:%S") {
        return Ok(DateTime::from_naive_utc_and_offset(naive, Utc));
    }

    // Try ISO8601 format
    if let Ok(dt) = DateTime::parse_from_rfc3339(trimmed) {
        return Ok(dt.with_timezone(&Utc));
    }

    // Try simpler ISO format: "YYYY-MM-DD HH:MM:SS"
    if let Ok(naive) = NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%d %H:%M:%S") {
        return Ok(DateTime::from_naive_utc_and_offset(naive, Utc));
    }

    // Try date-only formats by appending time
    let with_time = format!("{} 00:00:00", trimmed);
    NaiveDateTime::parse_from_str(&with_time, "%Y:%m:%d %H:%M:%S")
        .or_else(|_| NaiveDateTime::parse_from_str(&with_time, "%Y-%m-%d %H:%M:%S"))
        .map(|naive| DateTime::from_naive_utc_and_offset(naive, Utc))
}

fn extract_location_from_exif_iter(
    iter: ExifIter,
    _exif: &Exif,
    boundaries: &CountryBoundaries,
    cache: &mut LocationCache,
    boundary_cache: &mut BoundaryCache,
    mut stats: Option<&mut ExtractionStats>,
) -> Option<String> {
    let start = Instant::now();
    let gps_info = iter.parse_gps_info().ok()??;
    let duration = start.elapsed();
    if let Some(stats) = stats.as_mut() {
        stats.record_gps_info(duration);
    }

    let lat = gps_info.latitude.0.as_float()
        + gps_info.latitude.1.as_float() / 60.0
        + gps_info.latitude.2.as_float() / 3600.0;
    let lon = gps_info.longitude.0.as_float()
        + gps_info.longitude.1.as_float() / 60.0
        + gps_info.longitude.2.as_float() / 3600.0;

    let lat = if gps_info.latitude_ref == 'S' {
        -lat
    } else {
        lat
    };
    let lon = if gps_info.longitude_ref == 'W' {
        -lon
    } else {
        lon
    };

    let key = (bucket_coordinate(lat), bucket_coordinate(lon));

    if let Some(cached) = cache.get(&key) {
        return cached.clone();
    }

    let lat_lon = LatLon::new(lat, lon).ok()?;

    if let Some(location) = boundary_cache.lookup(boundaries, lat_lon) {
        cache.insert(key, Some(location.clone()));
        return Some(location);
    }

    let country_ids = boundaries.ids(lat_lon);
    if country_ids.is_empty() {
        cache.insert(key, None);
        return None;
    }

    let mut first_location: Option<String> = None;

    for id in country_ids {
        let location = location_name_for_id(id);
        if first_location.is_none() {
            first_location = Some(location.clone());
        }
        boundary_cache.insert(id.to_string(), location);
    }

    if let Some(location) = first_location {
        cache.insert(key, Some(location.clone()));
        Some(location)
    } else {
        cache.insert(key, None);
        None
    }
}

fn bucket_coordinate(value: f64) -> i32 {
    (value * GPS_BUCKET_SCALE).round() as i32
}

fn get_file_date_fallback(file: &Path) -> Option<DateTime<Utc>> {
    let metadata = fs::metadata(file).ok()?;

    if let Ok(created) = metadata.created() {
        return Some(DateTime::from(created));
    }

    // Fallback: Modification date
    if let Ok(modified) = metadata.modified() {
        return Some(DateTime::from(modified));
    }

    None
}

fn find_available_filename(path: &Path, max_attempts: u32) -> io::Result<Option<PathBuf>> {
    if !path.exists() {
        return Ok(Some(path.to_path_buf()));
    }
    let parent = path.parent().unwrap();
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let extension = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| format!(".{}", s))
        .unwrap_or_else(|| "".to_string());
    for counter in 1..=max_attempts {
        let new_name = format!("{}_{:02}{}", stem, counter, extension);
        let new_path = parent.join(new_name);

        if !new_path.exists() {
            return Ok(Some(new_path));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    struct DirGuard {
        original: PathBuf,
    }

    impl DirGuard {
        fn change_to(target: &Path) -> io::Result<Self> {
            let original = env::current_dir()?;
            env::set_current_dir(target)?;
            Ok(Self { original })
        }
    }

    impl Drop for DirGuard {
        fn drop(&mut self) {
            let _ = env::set_current_dir(&self.original);
        }
    }

    #[test]
    #[ignore]
    fn benchmark_first_thousand_images() -> io::Result<()> {
        let base_path = PathBuf::from(r"Z:\01. Photos\Phone");
        if !base_path.exists() {
            report::warn(&format!(
                "Benchmark skipped: base path {} does not exist.",
                base_path.display()
            ));
            return Ok(());
        }

        let _guard = DirGuard::change_to(&base_path)?;

        let result = super::main();

        result
    }
}
