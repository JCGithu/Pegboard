# Pegboard

A collection of media organization tools for sorting and managing video clips, music files, and archives.

## Project Structure

This is a Cargo workspace monorepo containing:

- **`pegboard-tools/`**: Core Rust library and CLI tools
  - CLI binaries: `songsort`, `clipsort`, `flac2mp3`, `unbox`
  - Shared library functionality for use by the GUI
- **`pegboard-ui/`**: Tauri-based graphical user interface
  - Frontend: TypeScript + Vite
  - Backend: Rust using `pegboard-tools` library

## Tools

### 1. ClipSort

Organizes video clips into folders by:

- Date (creation/modification date)
- Resolution (e.g., 1920x1080)
- Duration brackets (Under 30s, Under 1min, 2-5min, etc.)

### 2. SongSort

Organizes music files by artist and album using metadata tags.
Supports: MP3, FLAC, WAV, M4A, OGG, Opus, WMA, AAC

### 3. FLAC2MP3

Batch converts FLAC and WAV files to MP3 (320kbps) while preserving metadata.
Uses parallel processing for speed.

### 4. Unbox

Extracts archives (RAR, ZIP, 7Z) using 7zip.
Supports batch extraction with optional cleanup.

## Getting Started

### Prerequisites

- Rust 1.70+
- Cargo
- ffmpeg and ffprobe (for video/audio processing)
- 7zip (for archive extraction)

### CLI Tools

Build all CLI tools:

```bash
cargo build --release
```

Run a specific tool:

```bash
cargo run --release --bin songsort
cargo run --release --bin clipsort
cargo run --release --bin flac2mp3
cargo run --release --bin unbox
```

### GUI Application

The Tauri-based GUI provides a visual interface for all tools:

```bash
cd pegboard-ui
bun install
bun run tauri dev
```

See [`pegboard-ui/README.md`](pegboard-ui/README.md) for more details.

## Development

This workspace uses shared dependencies defined in the root `Cargo.toml`.

To add new tools:

1. Add the binary to `pegboard-tools/Cargo.toml`
2. Create the source file in `pegboard-tools/src/`
3. Export functionality in `pegboard-tools/src/lib.rs`
4. Add Tauri commands in `pegboard-ui/src-tauri/src/lib.rs`
5. Add UI elements in `pegboard-ui/src/`

## License

[Add your license here]
