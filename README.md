# Hodoku (解く)

*Unpacking a file shouldn’t come with ads or a password pop quiz.*

I used Bandizip for years and it had most of what I wanted. Then it decided to turn evil and start showing ads inside the app.

Having to type the same passwords over and over was already a daily annoyance, and something as basic as Extract & Delete is in surprisingly short supply. Hodoku (解く : untie, unpack) is my answer to both – an ad-free Windows archive extractor built around the things I actually reach for, plus a few extras while I’m at it.

Drop an archive on the window or right-click one in Explorer, and explore from there. Below is a quick tour of what it covers ; [FEATURES.md](FEATURES.md) has the full breakdown if you want every detail.

*Hodoku is still in very early development, with no outside user reports yet. Extraction is the part I’ve tested thoroughly on Windows 11 ; the archive browser is under heavy development and the CLI hasn’t been tested yet.*

## Extracting Archives

ZIP/CBZ, RAR/CBR (RAR 4 and 5), 7z, compressed tarballs (`.tar.gz`, `.tgz`, `.tar.bz2`, `.tar.xz`, `.tar.zst`…), ISO, CAB and WIM are all supported, along with split archives (`.part1.rar`, `.rar` + `.r00`, `.7z.001`, `.zip.001`, `.z01` + `.zip`). Dropping any single part of a split set pulls in the rest automatically. Non-archive containers like `.exe`, `.docx`, `.epub` and `.jar` are skipped on purpose.

Placement comes in three modes :

- **Smart** - A single top-level item extracts as-is ; multiple items go inside a folder named after the archive instead of spilling everywhere.
- **Folder** - Always extracts into a folder named after the archive.
- **Here** - Always unpacks straight into the destination folder.

A few safeguards stay on in the background :

- **Extract & Delete** - Moves the archive (and all of its split parts) to the Recycle Bin once everything extracts cleanly. If you skip any file during a conflict, the archive is kept.
- **Staging and Conflicts** - Checks free disk space first and unpacks into a temporary folder on the destination drive before moving files into place. A failed or cancelled run leaves nothing half-extracted behind. When something already exists at the destination, you can **Replace** (sends the old file or folder to the Recycle Bin instead of merging), **Skip** or **Keep Both**, with **Apply to All**.
- **Clean Output** - Skips OS clutter (`Thumbs.db`, `.DS_Store`, `__MACOSX`), leaves nested archives packed, and detects legacy Japanese Shift-JIS (CP932) ZIP filenames automatically instead of turning them into gibberish.

## Passwords

Your saved list lives in one plain-text file at `%LocalAppData%\Hodoku\archive-passwords.txt` (even for portable copies), one entry per line. Hodoku is meant to work alongside [Tsundoku](https://github.com/Fuzen777/Tsundoku) and [Kotodama](https://github.com/Fuzen777/Kotodama) eventually, so keeping the list in one shared spot avoids juggling duplicates.

Whenever an archive unlocks, that password moves to the top and gets tried first next time. You can reorder, edit or bulk-paste passwords in **Settings**, or click **Open Folder** to edit the file yourself.

When a batch includes locked archives, Hodoku checks them upfront and tests any password you type against the whole batch. Walk away and a timeout (15s by default, or `0` to wait indefinitely) starts the unlocked archives and moves the locked ones aside so the rest of the queue keeps going. Passwords you don’t save stay in memory for the current session only.

## Queue and Quick Jobs

Right-click extractions start hidden. Fast jobs finish without flashing a window ; longer ones (over 3s by default, or `0` to always show) or anything that needs your input brings the window up.

- **Per-Drive Queue** - Checks whether each destination is an SSD or a spinning drive. **Auto** runs 2 extractions at once on SSDs and 1 on HDDs, while different drives run in parallel. Shorter archives start first so a huge file doesn’t block small ones ; you can also pick a fixed cap from 1 to 4 per drive in **Settings**.
- **Pause and Progress** - Pause and resume work across all backends, including 7-Zip. Windows’ taskbar button tracks the queue (green while extracting, yellow when paused or waiting on you, red on error), and **Settings** lets you pick how Hodoku asks for attention (**Notify Only**, **Show & Flash** or **Bring to Front**, falling back to a taskbar flash over fullscreen apps).

## Right-Click Menu

Adds a `Hodoku` submenu for your Windows account (no admin rights) on supported archives and first-volume split files (`.001`, `.r00`, `.z01`), with **Extract Smart**, **Extract to Folder**, **Extract Here** and their **& Delete** variants.

Works in Windows 11 Explorer (under **Show more options**) and RustyFiles. Selecting several archives or split parts at once merges them into the same queue instead of opening a stack of windows. On by default for installed copies and off for portable ones ; toggle it anytime in **Settings**.

## Archive Browser

*Still under heavy development – expect rough edges and layout changes.*

Dropping or opening a single archive opens the **Browse** tab. From there you can walk through its folders, inspect metadata, open a file with its default app (extracted into a temporary folder cleaned up on exit) or extract only the items you pick. Compressed tarballs show their real inner contents instead of a single `.tar` entry.

## Command Line

*Untested so far – please report if anything misbehaves.*

A windowless `hodoku` CLI (`extract`, `list`, `passwords`) sits on top of the same engine and shared passwords list. It supports `--place`, `--output`, `--delete`, `--conflict`, `--password`, `--save-password`, `--json` output and distinct exit codes for scripting.

## Technical

### Install

Grab either build from the [latest release](https://github.com/Fuzen777/Hodoku/releases/latest) :

- **Installer (`-setup.exe`)** - Installs for your account only (no admin rights), enables the right-click menu by default and updates itself from GitHub releases.
- **Portable (`-portable.zip`)** - Extract anywhere and run `Hodoku.exe`. You can keep settings in a local `data` folder beside the app (from Settings → **About** or by placing an empty `.portable.txt` next to `Hodoku.exe`) ; the shared archive passwords list stays in `%LocalAppData%\Hodoku\archive-passwords.txt`.

The app isn’t code-signed, so Windows SmartScreen warns on first run : choose **More info**, then **Run anyway**.

### Requirements

Windows 11, 64-bit. Windows 10 should work, though I haven’t tested it.

### Known Limitations

- Extraction and browsing only ; Hodoku doesn’t create or edit archives.
- Opening a file from **Browse** extracts a temporary copy – any edits you save aren’t written back to the archive.
- Symbolic links inside archives aren’t extracted.
- Windows 11 Explorer places the `Hodoku` submenu under **Show more options** rather than the top-level menu.

### Building

Requires [Rust](https://rustup.rs/) (MSVC), [Node.js](https://nodejs.org/) and Visual Studio’s C++ build tools.

```powershell
cd hodoku
npm install
npm run tauri dev
```

`Scripts\Check.cmd` runs formatting, Clippy, Rust tests, TypeScript, ESLint and Vitest ; `Scripts\Hodoku - Build-Portable.cmd` builds a portable copy.

## Credits and License

Built with [Tauri](https://tauri.app/), [React](https://react.dev/) and [lucide](https://lucide.dev/).

Archives unpack with [zip](https://github.com/zip-rs/zip2), bundled [7-Zip](https://www.7-zip.org/) (`7z.exe` and `7z.dll`, GNU LGPL with the unRAR restriction) and RARLAB’s [UnRAR](https://www.rarlab.com/rar_add.htm) source through `unrar_sys`, read-only and unmodified. Full third-party notices and license terms are in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

Hodoku is licensed under [MIT](LICENSE).
