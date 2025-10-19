# Pegboard UI

A beautiful graphical user interface for the Pegboard media organization tools, built with Tauri + Svelte 5.

## Getting Started

### Prerequisites

- [Bun](https://bun.sh/) (JavaScript runtime and package manager)
- Rust and Cargo (for Tauri backend)
- The Pegboard tools library (`pegboard-tools`)

### Development

1. Install dependencies:

```bash
bun install
```

2. Run in development mode:

```bash
bun run tauri dev
```

This will:

- Start the Vite dev server with hot-reload
- Compile the Rust backend
- Launch the Tauri application window

### Build

Build the production application:

```bash
bun run tauri build
```

The compiled app will be in `src-tauri/target/release/`.

## Features

The UI provides access to all Pegboard tools:

- **🎬 Sort Clips**: Organize video clips by date, resolution, and duration
- **🎵 Sort Songs**: Organize music files by artist and album
- **🎧 Convert FLAC**: Batch convert FLAC/WAV files to MP3 (320kbps)
- **📦 Extract Archives**: Extract RAR, ZIP, and 7Z archives
- **🎞️ Sort Films**: Organize film files (Work in Progress)

## Architecture

This Tauri app uses the `pegboard-tools` Rust library as a dependency, allowing the GUI to call the exact same functions used by the CLI tools. This ensures:

- **Code Reuse**: No duplication between CLI and GUI
- **Consistency**: Both interfaces use identical logic
- **Maintainability**: Updates to core functionality benefit both interfaces

## Tech Stack

- **Frontend**: Svelte 5 (with Runes API) + TypeScript + Vite
- **Backend**: Rust + Tauri 2
- **Package Manager**: Bun
- **Build Tool**: Vite

## Project Structure

```
pegboard-ui/
├── src/                    # Svelte frontend
│   ├── routes/
│   │   └── +page.svelte   # Main UI page
│   └── app.html           # HTML template
├── src-tauri/             # Rust backend
│   ├── src/
│   │   ├── main.rs        # Entry point
│   │   └── lib.rs         # Tauri commands
│   ├── Cargo.toml         # Rust dependencies
│   └── tauri.conf.json    # Tauri configuration
├── package.json
└── vite.config.js
```

## Recommended IDE Setup

[VS Code](https://code.visualstudio.com/) + [Svelte](https://marketplace.visualstudio.com/items?itemName=svelte.svelte-vscode) + [Tauri](https://marketplace.visualstudio.com/items?itemName=tauri-apps.tauri-vscode) + [rust-analyzer](https://marketplace.visualstudio.com/items?itemName=rust-lang.rust-analyzer)
