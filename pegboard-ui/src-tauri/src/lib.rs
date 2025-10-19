// Learn more about Tauri commands at https://tauri.app/develop/calling-rust/

#[tauri::command]
fn greet(name: &str) -> String {
    format!("Hello, {}! You've been greeted from Rust!", name)
}

#[tauri::command]
fn sort_clips(directory: String) -> Result<String, String> {
    pegboard_tools::sort_clips(&directory).map_err(|e| e.to_string())
}

#[tauri::command]
fn sort_songs(directory: String) -> Result<String, String> {
    pegboard_tools::sort_songs(&directory).map_err(|e| e.to_string())
}

#[tauri::command]
fn convert_flac(directory: String, delete_originals: bool) -> Result<String, String> {
    pegboard_tools::convert_flac_to_mp3(&directory, delete_originals).map_err(|e| e.to_string())
}

#[tauri::command]
fn extract_archives(
    directory: String,
    overwrite: bool,
    delete_after: bool,
) -> Result<String, String> {
    pegboard_tools::extract_archives(&directory, overwrite, delete_after).map_err(|e| e.to_string())
}

#[tauri::command]
fn sort_films(directory: String) -> Result<String, String> {
    pegboard_tools::sort_films(&directory).map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            greet,
            sort_clips,
            sort_songs,
            convert_flac,
            extract_archives,
            sort_films
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
