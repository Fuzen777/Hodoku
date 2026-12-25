---
type: Agent Instructions
title: AGENTS
---

# AGENTS

## Introduction

- Hodoku is a Windows archive extraction utility (Rust core, windowless CLI, and Tauri 2 + React 19 desktop window) using Murasaki purple (`#7e4a9e` fill, `#c9a0e0` text) and shared Fuzen design rules.

## Layout

| Path | Contents |
| --- | --- |
| `hodoku/Cargo.toml` | Rust workspace root (edition 2024, resolver 3). |
| `hodoku/core` | `hodoku-core`: UI-free library (atomic writes, shared archive passwords list, cancel/pause tokens, disk space checks, 7-Zip process runner, unpacking engine, settings, data folder, window delay policy, and per-drive extraction queue). |
| `hodoku/cli` | `hodoku-cli`: windowless `hodoku` command-line program over `hodoku-core`. |
| `hodoku/src-tauri` | `hodoku-desktop`: Tauri 2 desktop shell (`Hodoku.exe`), single-instance handoff, window delay monitor, theme/backdrop switching, and commands. |
| `hodoku/src` | React 19 + TypeScript + Tailwind 4 + `@fuzen/ui` interface (`App.tsx`, `components/`, `strings.ts`, `api.ts`, `format.ts`). |
| `hodoku/resources/7z` | Bundled `7z.exe` and `7z.dll` (26.04 x64). |
| `hodoku/public/favicon.svg` | Web/UI app icon SVG. |
| `hodoku/src-tauri/icons` | Generated multi-size ICO, PNG, and Windows Store logo assets (`source.svg` canonical source). |
| `Scripts/Check.cmd` | Runs `cargo fmt --check`, Clippy, `cargo test`, and `npm run check`. |
| `Scripts/Generate-Icons.mjs` | Zero-dependency headless Chrome/Edge icon generator. |
| `Scripts/Hodoku - Build-Portable.cmd` | Builds and publishes portable Hodoku to `D:\Apps\Fuzen\Hodoku` via `Apps/Publish-Portable.ps1`. |
| `Scripts/Hodoku - TopUp-TestGround.cmd` | Creates or tops up the full v1 test archive matrix in `D:\Dev\hodoku\test-ground` (pass `-Reset` to rebuild clean). |

## Building and Testing

- **This PC**: git-ignored `.cargo/config.toml` at the repo root sends Cargo output to `D:/Dev/hodoku/target` so Google Drive does not lock build files.
- Run all checks via `Scripts\Check.cmd`, or from `hodoku/`:
  ```pwsh
  cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace && npm run check
  ```
- Never suppress Clippy, TypeScript, or ESLint warnings; fix the root cause.

## Data Storage

- Settings live in `<data_folder>/settings.json` (`%LocalAppData%\Hodoku` for installed copies, `<exe_dir>\data` when `.portable.txt` sits beside `Hodoku.exe`, overrideable in debug via `HODOKU_DATA_DIR`).
- The shared archive passwords list always sits at `%LocalAppData%\Hodoku\archive-passwords.txt` (even for portable copies), plain text, one password per line, most recently used first.
- Override passwords path with `HODOKU_PASSWORDS_FILE` and `7z.exe` with `HODOKU_7Z_PATH`.

## Versioning and Issue Tracking

- Hybrid dev/release workflow: bump the patch version in `hodoku/Cargo.toml` (keeping `hodoku/Cargo.lock`), `hodoku/package.json`, and `hodoku/package-lock.json` together during day-to-day dev commits, record `changelog_entry` on the Koma task, and leave `CHANGELOG.md` and `v*` tags to `/release`.
- Never edit `.tasks/` files by hand; always use Koma MCP or the `koma` CLI.
