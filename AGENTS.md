---
type: Agent Instructions
title: AGENTS
---

# AGENTS

## Introduction

- Hodoku is a Windows archive extraction utility (Rust core, windowless CLI, and planned Tauri + React UI) using Murasaki purple (`#7e4a9e` fill, `#c9a0e0` text) and shared Fuzen design rules.

## Layout

| Path | Contents |
| --- | --- |
| `hodoku/Cargo.toml` | Rust workspace root (edition 2024, resolver 3). |
| `hodoku/core` | `hodoku-core`: UI-free library (atomic writes, shared archive passwords list, cancel/pause tokens, disk space checks, 7-Zip process runner, and unpacking engine). |
| `hodoku/cli` | `hodoku-cli`: windowless `hodoku` command-line program over `hodoku-core`. |
| `hodoku/resources/7z` | Bundled `7z.exe` and `7z.dll` (26.04 x64). |
| `hodoku/public/favicon.svg` | Web/UI app icon SVG. |
| `hodoku/src-tauri/icons` | Generated multi-size ICO, PNG, and Windows Store logo assets (`source.svg` canonical source). |
| `Scripts/Generate-Icons.mjs` | Zero-dependency headless Chrome/Edge icon generator. |

## Building and Testing

- **This PC**: git-ignored `.cargo/config.toml` at the repo root sends Cargo output to `D:/Dev/hodoku/target` so Google Drive does not lock build files.
- Run checks from `hodoku/`:
  ```pwsh
  cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
  ```
- Never suppress Clippy or compiler warnings; fix the root cause.

## Data Storage

- The shared archive passwords list sits at `%LocalAppData%\Hodoku\archive-passwords.txt` (even for portable copies), plain text, one password per line, most recently used first.
- Override for tests or scripts with `HODOKU_PASSWORDS_FILE` and `7z.exe` with `HODOKU_7Z_PATH`.

## Versioning and Issue Tracking

- Hybrid dev/release workflow: bump the patch version in `hodoku/Cargo.toml` (keeping `hodoku/Cargo.lock` synced) during day-to-day dev commits, record `changelog_entry` on the Koma task, and leave `CHANGELOG.md` and `v*` tags to `/release`.
- Never edit `.tasks/` files by hand; always use Koma MCP or the `koma` CLI.
