---
type: Agent Instructions
title: AGENTS
---

# AGENTS

## Introduction

- Hodoku is a Windows archive extraction utility (Rust core, windowless CLI, and Tauri 2 + React 19 desktop window) using violet (`#5b50d6` fill, `#aaa3ff` text, the same as Karakuri) and shared Fuzen design rules.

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
| `Scripts/Check.cmd` | Runs `cargo fmt --check`, Clippy, `cargo test`, and `npm run check`, then, passed or not, `Prune-Build.ps1`, keeping the checks' exit code. |
| `Scripts/Prune-Build.ps1` | Deletes old builds of our own crates from the build folder (copied from Tsundoku's). `-WhatIf` only lists. The daily Cap Build Folders task runs it too. |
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
- Structure agent comments for quick scanning: lead with a plain-English `> [!abstract] TL;DR` callout (1–2 sentences, no file paths or code symbols), follow with short plain-English bullets, tuck file paths, symbols and commands inside a collapsed `> [!note]- Technical Details` callout, and end with a single-line status strip (`> [!tip] **Now:** ...` for ready/done, `> [!info] **Now:** ...` for review, `> [!warning] **Now:** ...` for blocked/partial). Preserve `**Pass**` and `**Deferred**` first-line headings when applicable.
- Sign comments and check runs with your model name, not your harness name (`Gemini`, not `Antigravity`). Include the version only if your system prompt or environment states it (`Claude Opus 5.6`); otherwise use the family name alone (`Claude`). Never guess a version.
- Record your reasoning effort with each comment (`comment_reasoning_effort` on `koma_update_task`, `reasoning_effort` on `koma_add_comment`) only when your environment or system prompt states it. In Claude Code, run `echo $CLAUDE_EFFORT` in the Bash tool (the `koma` CLI reads it by itself there). Leave it out when unknown; never guess.
- Move verified work into `review` unless `AGENTS.md` asks to move directly to `done`.
- Change tasks, comments, checks, and releases only through Koma (MCP or CLI); `koma.db` is the sole source of truth (never create or edit legacy `.tasks/` files).
- Before committing, check all staged files (code, docs, and attachments) for secrets and identifying information (local user paths such as `C:\Users\<name>\...`, emails, real names, private URLs) and replace with repo-relative paths or placeholders.
- **Track all work in Koma**, including work outside /koma-grill and /koma-work. Before you change any files, search for an existing task and use it. If there is none and the work is clear enough to start, create the task without asking. If it isn't clear enough, create it in Triage with what is known, then ask only for what's missing. Creating a task is not approval to write code. Questions and read-only lookups don't need a task.
- **Choose where to ask grill questions.** Once /koma-grill or /koma-cycle has ordered its queue, count the questions for the whole queue. If there are 1 to 3 and each is quick to answer, ask them in chat as cards. Otherwise, read the koma-grill-page skill and put them all on one Fuzen-Lab page. If I ask for the page or the chat, that always wins.
- **Check the title of every task you grill.** If an agent couldn't tell what the task is about from the title alone, rewrite it. Name the feature and the change or problem, in one short line. If the old title held details the new one drops, keep them in the description. Report each rename as "old title → new title".
<!-- koma:end -->
