# Pegboard

Small command-line tools for sorting and converting media. Each tool is its own program. `pegboard` is a menu that runs any of them.

## Tools

| Tool | What it does |
| --- | --- |
| `audioextract` | Extract each audio stream to a WAV |
| `clipcut` | Cut a clip after previewing a proxy |
| `clipshow` | Build a slideshow from images and video clips |
| `clipsort` | Sort video clips by date, resolution, and duration |
| `defolder` | Move nested files up and clear empty folders |
| `flac2mp3` | Convert FLAC and WAV files to MP3 |
| `pic2png` | Convert images to PNG |
| `picsort` | Sort photos by date and location |
| `quickgif` | Convert a video to a GIF |
| `quickhevc` | Encode MP4 to HEVC and remux it to MP4. Skips clips that are already H.265, copies metadata the encode dropped, and flattens a mid-clip timeline first |
| `redact` | Blank out words and copy the result to the clipboard |
| `songsort` | Sort music by artist and album |
| `unbox` | Extract RAR, ZIP, and 7Z archives |

Run `pegboard` with no arguments and it asks which tool to use. `pegboard songsort` (and the same for the other names) skips the menu. Arguments after the tool name are passed through, so `pegboard quickgif clip.mp4 --fps 15` behaves like `quickgif clip.mp4 --fps 15`.

`pegboard -d` (also `-deps` or `--dependencies`) checks the external commands those tools call and lists which ones are missing.

## Requirements

- Rust 1.70+ to build
- [ffmpeg](https://ffmpeg.org/) (includes `ffprobe` and `ffplay`) for `audioextract`, `clipcut`, `clipshow`, `clipsort`, `flac2mp3`, `quickgif`, `quickhevc`, and parts of `songsort`. `quickhevc` needs an NVIDIA GPU because it encodes with `hevc_nvenc`.
- [ImageMagick](https://imagemagick.org/) for `clipshow` and `pic2png`
- [gifski](https://github.com/ImageOptim/gifski) for `quickgif`
- [7-Zip](https://www.7-zip.org/) (`7z` on your PATH) for `unbox`
- [beets](https://beets.io/) is optional, for one `songsort` stage

## Build

```bash
cargo build --release
```

The executables are in `target/release/`. On Windows each one ends in `.exe`.

A single tool, without compiling the rest:

```bash
cargo build --release --bin songsort --no-default-features --features songsort
```

## Releases

Push a version tag, or publish a GitHub release. The release workflow builds every tool on Windows and attaches a separate executable for each one, including `pegboard.exe`.

```bash
git tag v0.2.0
git push origin v0.2.0
```

## License

MIT
