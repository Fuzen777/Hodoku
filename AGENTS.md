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
| `Scripts/Hodoku Dev - Build-Portable.cmd` | Builds the optimized Hodoku Dev into `D:\Dev\Apps\Hodoku Dev` and opens it, leaving the daily app alone. |
| `Scripts/Dev.cmd` | Runs Hodoku Dev with live reload. |
| `Scripts/Hodoku - TopUp-TestGround.cmd` | Creates or tops up the full v1 test archive matrix in `D:\Dev\hodoku\test-ground` (pass `-Reset` to rebuild clean). |

## Building and Testing

- **This PC**: git-ignored `.cargo/config.toml` at the repo root sends Cargo output to `D:/Dev/hodoku/target` so Google Drive does not lock build files.
- Run all checks via `Scripts\Check.cmd`, or from `hodoku/`:
  ```pwsh
  cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace && npm run check
  ```
- Never suppress Clippy, TypeScript, or ESLint warnings; fix the root cause.

## Data Storage

- Settings live in `<data_folder>/settings.json` (`%LocalAppData%\Hodoku` for installed copies, `<exe_dir>\data` when `.meta.json` selects `local` or legacy `.portable.txt` sits beside `Hodoku.exe`, overrideable in debug via `HODOKU_DATA_DIR`).
- The shared archive passwords list always sits at `%LocalAppData%\Hodoku\archive-passwords.txt` (even for portable copies), plain text, one password per line, most recently used first.
- **Hodoku Dev is a separate app** (`io.github.fuzen777.hodoku.dev`) with its own data and passwords in `%LocalAppData%\io.github.fuzen777.hodoku.dev`. Every debug build is Dev, and so is an optimized one compiled with `FUZEN_CHANNEL=dev`. Ask `hodoku_core::channel::IS_DEV_BUILD`, never `debug_assertions`, before touching data or the registry: Dev registers no right-click entries or file types and never updates itself.
- After changing the app icon, redraw Dev's with Fuzen-Kit's `scripts/dev-icon.mjs` into `hodoku/src-tauri/icons/dev/` and `hodoku/public/icon-dev.svg`.
- Override passwords path with `HODOKU_PASSWORDS_FILE` and `7z.exe` with `HODOKU_7Z_PATH`.

## Versioning and Issue Tracking

- Hybrid dev/release workflow: bump the patch version in `hodoku/Cargo.toml` (keeping `hodoku/Cargo.lock`), `hodoku/package.json`, and `hodoku/package-lock.json` together during day-to-day dev commits, record `changelog_entry` on the Koma task, and leave `CHANGELOG.md` and `v*` tags to `/release`.
- Never edit `.tasks/` files by hand; always use Koma MCP or the `koma` CLI.

<!-- koma:start -->
## Issue Tracking (Koma)

- Prefer the `koma` MCP server when connected (`koma_prime` and `koma_ready_tasks`), and fall back to the CLI (`koma prime` or `koma ready --json`) otherwise.
- Log implementation notes as agent comments (`koma_update_task` with `comment`, or `koma_add_comment` with `author_type: "agent"`) instead of overwriting descriptions.
- Move verified work into `review` unless `AGENTS.md` asks to move directly to `done`.
- Change tasks, comments and checks only through Koma (MCP or CLI); never edit `.tasks/` files by hand, as that causes sync divergences.
- Stage and commit only `.tasks/` files for tasks you worked on (`agent-ready`, active, `review`, or `done`); never commit unready backlog drafts (`triage`/`pending` without `agent-ready`) or unrelated `.tasks/` files.
- Before committing, check all staged files (code, docs, `.tasks/`, and attachments) for secrets and identifying information (local user paths such as `C:\Users\<name>\...`, emails, real names, private URLs) and replace with repo-relative paths or placeholders; if identifying info is inside a `.tasks/` file, update it through Koma or leave that `.tasks/` file unstaged and tell the user rather than editing `.tasks/` by hand.
- Use your model name when commenting (Claude, Gemini, Deepseek…) instead of your harness name when commenting.
- Tasks with paths like C:\Users\Fuzen\ with no actual identifying information are fine to commit.
- Run Build-Portable after a koma-work session.
<!-- koma:end -->
