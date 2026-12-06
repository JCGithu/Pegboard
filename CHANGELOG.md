# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- `pegboard` launcher that asks which tool to run, or runs one by name
- Windows release builds that attach one `.exe` per tool
- `audioextract` pulls each audio stream out to a WAV file
- `clipcut` previews a time range, then copies that range from the original
- `quickhevc` encodes MP4 files to HEVC and remuxes them back to MP4
- `quickhevc` flattens a mid-clip edit list (`-avoid_negative_ts make_zero -use_editlist 0`) before encoding, and again on the finished MP4 when that file still needs it
- `quickhevc` probes the source metadata, writes back anything missing from the H.265 file, and skips clips that are already H.265
- `pegboard -d` lists external commands, including any that are not installed and the tools that call them

### Removed
- `beet` import stage from `songsort`
- Tauri / Svelte UI. The screens called placeholder functions and never ran the tools
- `filmsort`, which was only notes
- `songsort_V1`, an earlier copy of `songsort`

## [0.1.0] - Initial structure

### Added
- CLI tools for sorting and converting media

[Unreleased]: https://github.com/yourusername/pegboard/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/yourusername/pegboard/releases/tag/v0.1.0
