# Features

## Shared Archive Passwords List

- Plain-text password list stored at `%LocalAppData%\Hodoku\archive-passwords.txt` (also for portable copies), marked as archive passwords only.
- Preserves spaces verbatim, preserves passwords starting with `#`, ignores blank lines, and skips exact duplicates.
- Most recently used password is moved to the top and tried first.
- Safe against concurrent updates across windows or processes using an exclusive lock file and atomic replacement.
- Supports merging concurrent additions when saving edits from a multiline Settings box.

## Unpacking Engine and Command Line

For `Game.zip`, each path below is relative to the chosen destination or the archive’s parent folder.

| Contents | Smart | Folder | Here |
| --- | --- | --- | --- |
| `a.txt` | `a.txt` | `Game/a.txt` | `a.txt` |
| `Game/a.txt` | `Game/a.txt` | `Game/a.txt` | `Game/a.txt` |
| `Data/a.txt` | `Data/a.txt` | `Game/Data/a.txt` | `Data/a.txt` |
| Several top-level items | Under `Game/` | Under `Game/` | Directly in the destination |

When the destination itself is named `Game`, Smart places multiple items directly there and unwraps a single matching `Game` folder.

- Extracts ZIP/CBZ via `zip` (unpacking large entries >= 4 MiB in parallel while keeping small files sequential), RAR/CBR (RAR 4 and 5) via `unrar_sys`, and 7z, compressed tarballs (`.tar.gz`, `.tgz`, `.tar.bz2`, `.tar.xz`, `.tar.zst`, …), ISO, CAB, WIM, spanned ZIPs (`.z01` + `.zip`), and other formats via bundled `7z.exe`.
- Refuses non-archive executables and container documents (`.exe`, `.dll`, `.docx`, `.epub`, `.jar`, …).
- Groups split archive parts automatically (`.part1.rar`, `.rar` + `.r00`, `.7z.001`, `.zip.001`, `.z01` + `.zip`).
- Automatically detects and decodes legacy Japanese Shift-JIS (CP932) ZIP filenames, including `0x5C` trail bytes.
- Skips OS metadata clutter (`Thumbs.db`, `.DS_Store`, `__MACOSX`) while preserving `desktop.ini` and leaving nested archives packed.
- Checks free disk space (with margin) and unpacks into a temporary folder on the destination drive before moving into place; clean close waits up to 9 s for active workers and `7z.exe` to remove temporary folders, and an atomic active work-folder ledger silently sweeps leftover crash folders on next startup (retaining entries for offline drives until reconnected).
- Supports `Smart`, `Folder`, and `Here` placement modes, explicit conflict handling (`Merge` for folders, `Replace` via Recycle Bin, `Keep Both`, and `Apply to All`), pause/resume (including 7-Zip thread suspend/resume), cancellation, and byte + file progress reporting.
- Windowless `hodoku` CLI (`extract`, `list`, `passwords`) with `--place`, `--output`, `--delete`, `--conflict`, `--password`, `--save-password`, `--json`, and distinct exit codes (`0`, `1`, `3`–`8`, `130`).

- **Merge** preserves unrelated and byte-identical files. Choose once for differing files. Keep Existing retains the archive. Whole-folder Replace recycles the existing folder. Scripts can use `--conflict merge-replace`, `merge-skip`, or `merge-keep-both`. Plain `merge` stops before applying unresolved conflicts unattended. Legacy `--conflict skip` remains available.

## Extraction Window (v1)

- **Test Archive** verifies entries without writing them to disk. Run it beside Extract All, from the Browse context menu or a staged row. Queue tests support pause, cancel and passwords. Select the failure text to copy it. The command line accepts `hodoku test <archives...>` with optional `--password` and `--no-saved-passwords`, returning 6 for corruption.

- Frameless Tauri 2 + React 19 window with shared `@fuzen/ui` title bar, Snap Layouts, theme switcher (Auto/Light/Dark), and shared Windows backdrop picker (Off, Mica, Mica Alt, Acrylic). Dark and Light remember their effects and transparency strengths separately. Existing choices carry over to both themes at 80% strength. Floating panels remain solid.
- Single-instance handoff: archives opened or dropped join the same running instance.
- Double-clicking or dropping archives stages them with `Smart` / `Folder` / `Here`, output folder picker, and `Delete Archive After Extracting` (moves to Recycle Bin only when nothing was skipped).
- Per-drive extraction queue with SSD vs HDD auto-detection (`IOCTL_STORAGE_QUERY_PROPERTY`, running 2 concurrent extractions on SSDs and 1 on spinning hard drives or unknown volumes, unbounded across different drives), configurable **Concurrent Extractions per Drive** (`Auto`, `1`–`4`) in Settings, adaptive intra-ZIP large-entry parallelism (enabled on SSDs, disabled on HDDs), and Shortest-Job-First (SJF) batch ordering so faster-to-finish archives start first.
- Queue status groups (**Needs Attention**, **Extracting**, **Waiting**, **Finished**) with collapsible group headers (collapsing **Finished** while active work runs; hidden when all jobs share one group), live progress bars, speed, ETA, Pause/Resume, Cancel, Retry, and `Open Folder`.
- Windows taskbar progress bar showing aggregate queue progress (green while extracting, yellow when paused or waiting for input, red on errors).
- Configurable attention behavior (`Notify Only`, `Show & Flash`, `Bring to Front` with fullscreen flash fallback) and shared Fuzen-Kit desktop and in-app notifications (`Style A2`) for extraction errors when hidden or unfocused.
- Inline password prompt (parks the job so other queued archives continue, `"Save for Future"` checked by default) and upfront batch password check (probes queued archives before extraction, tests entered passwords across the whole batch, keeps unsaved passwords in RAM only for the session, and starts unlocked archives after a configurable timeout — default 15 s, 0 to wait indefinitely). Also supports inline conflict prompts (`Merge`, `Replace`, `Keep Both`, `"Apply to All"`).
- Quick-job window suppression: right-click extractions start hidden with no white flash; fast jobs finish silently, longer jobs or prompts show the window (configurable `Show Window After` delay in Settings, default 3 s, 0 to always show), and clean auto-extract runs close after at least 1 s visible.
- Settings view for extraction defaults, compact drag-and-drop Archive Passwords pill list (autosave, middle-click or hover fade-overlay `×` delete, double-click inline edit, multiline paste preserving concurrent saves), appearance, data folder shortcut, and What's New row.
- Supports NSIS installer and portable mode via `.meta.json` (auto-migrating legacy `.portable.txt`), with a **Keep Data Beside App** switcher (`DataLocationRow`), automatic de-elevation on launch, signed dual-target in-app updates (`Manual | Notify | Download | Auto`, orphaned-install `Switch to Portable` and `Repair Install`), plus `Scripts/Hodoku - Build-Portable.cmd` publishing to `D:\Apps\Fuzen\Hodoku`.

## Explorer and File Manager Context Menu

- Registers a per-user `Hodoku` submenu under `HKCU\Software\Classes\SystemFileAssociations` on supported archive extensions and first-volume split extensions (`.001`, `.r00`, `.z01`), with no administrator rights required.
- Ships six entries: `Extract Smart`, `Extract to Folder`, `Extract Here`, and `& Delete` variants (escaped for Windows menus, separated by a divider, and marked with a red-dot Hodoku badge icon; moves the archive to the Recycle Bin).
- Merges multi-selected archives and split-archive parts into one queue across single-instance launches.
- Defaults ON for installed copies and OFF for portable copies, with a Settings switch and ownership-safe cleanup on toggle-off or uninstall (`--remove-handlers`).
- Verified compatible with Windows 11 Explorer (under Show More Options) and RustyFiles (`program_commands = "both"`, `shell_submenu = true`).

## Windows File Associations

- Registers per-user Default Apps metadata under `HKCU` strictly for your selected archive extensions, with no administrator rights required, through the shared Fuzen-Kit engine (`fuzen-launch`). Each format has its own entry in Windows (`Hodoku.Archive.zip`).
- In-app **File Associations** format picker (shared Fuzen-Kit component) offering **Common** (6 everyday archive and first-volume split formats: `.zip`, `.rar`, `.7z`, `.001`, `.r00`, `.z01`), **Extended** (15 formats adding **Unix & Compressed**), **All** (all 31 formats), **None** (unregisters Hodoku), and **All Instant** (every format Windows lets Hodoku set by itself) presets, collapsible **More Formats** groups (**Unix & Compressed**, **Comics & Disk Images**, and **Rare & Legacy**) with per-group **Select All / Clear** toggles, and a **Needs Windows** filter pill.
- Shows who opens each format right now, and whether ticking it is enough (**Set at Once**) or Windows has to be asked (**Confirm in Windows**). Ticking takes a format over even when it opens with another app, unless the user chose that app in Windows.
- **Finish in Windows** lists the formats that still need Windows, with numbered steps that tick off live, next to an **Open Windows Default Apps** button filtered to Hodoku.
- Unticking a format gives it back: the previous app opens it again, or Windows asks. This also works for formats chosen in Windows. Two kinds of choices stay until changed in Windows: those made through Open With, and those made before 0.2.3 while another format chosen then is still ticked.
- Ticking a disk image format that Windows opens as a drive (`.iso`) asks first.
- Defaults to **Common** (plus any already-owned Hodoku formats) for installed copies and off (`None`) for portable copies. Starting Hodoku only repairs its own registration, moves older ones over, and never takes formats from another app or copy. When another copy holds them, **Use This Copy** switches.
- Ownership-safe cleanup on uninstall (`--remove-handlers`).
- Configurable **When Opening an Archive** action in Settings: `Open in Browse` (default; single archive opens in Browse, multiple stage in Extract), `Stage in Extract`, or `Extract Immediately` (using default placement, delete, and quick-job window delay settings).

## Branding and App Icon

- Violet signature color (`#5b50d6` Fill, `#aaa3ff` Text), the same as Karakuri and matching the shared Fuzen design reference.
- Unfolded furoshiki cloth with rising arrow icon on the shared dark rounded tile (`#111111` fill, `#404040` border), optically tuned at 16 px, 24 px, and 32 px.

## Archive Browser

- Full-bleed Explorer-style **Browse** tab with a resizable, collapsible dual-tree left sidebar (**Places** for Quick Access folders and mounted drives, lazy-loaded filtered Windows folders/archives hiding non-archive files and system folders, plus the open archive's internal folders expanded beneath it).
- Unified toolbar with **Back / Forward / Up** history, clickable breadcrumb address bar (Windows path → archive pill → internal folders), inline recursive filter, **Group by Type** toggle, **List / Tiles / Grid** views with a separate **Sort By** button, and collapsible right **Details** inspector showing `Type`, `Size`, `Packed`, `Ratio`, `Method`, `CRC32`, `Modified`, and `Encrypted` metadata.
- Sortable List columns (**Name**, **Type**, **Size**, **Packed** inside archives; **Name**, **Type**, **Size**, **Modified** in Windows folders) that hide secondary columns progressively on narrow panes so filenames stay readable, with folders pinned first, click/`Ctrl+Click`/`Shift+Click` multi-select, keyboard navigation (`Backspace`, `Enter`, `Escape`, `Alt+Left`, `Alt+Right`), and a quiet bottom status bar.
- Shared `@fuzen/ui` right-click context menu: extract selected archives directly from folder view (`Extract Smart`, `Extract to Folder`, `Extract Here`, `Extract Smart & Delete`, `Show in Explorer`), or open/extract selected items inside archives (`Open with Default App`, `Extract Selected Here`, `Extract Selected…`).
- Double-clicking or dropping a single archive opens it directly in the **Browse** tab (multi-archive drops continue staging in **Extract**, with a **Browse Contents** button on each staged row). Lists the real inner contents of compressed tarballs (`.tar.gz`, `.tgz`, `.tar.bz2`, `.tar.xz`, `.tar.zst`, …).
- Double-clicking a file (or clicking its open icon) extracts it into a session temporary folder cleaned up automatically on exit and launches it with its default Windows app (edits are not written back to the archive). Double-clicking a nested archive opens it inline with virtual breadcrumbs rooted at the outer archive's real folder (never exposing temp paths), **Up / Back** return, extraction defaulting to the outer archive's folder, and **Delete Archive After Extracting** hidden for nested archives.
- Supports partial browsing of incomplete split archives: lists readable entries from available volumes alongside a non-blocking warning banner naming the missing part, disables **Extract All**, and allows opening or selectively extracting files contained in present parts (failing cleanly if an entry spans a missing volume), while full extraction in **Extract** continues rejecting incomplete sets upfront.
- Includes an inline **Extract All** drawer (`Smart` / `Folder` / `Here`, output folder picker, and `Delete Archive After Extracting`) and inline password prompts (`Save for Future` checked by default) for both hidden-header archives and visible-header encrypted entries.
- Remembers sidebar state/width, Details inspector visibility, List/Tiles/Grid view, Group by Type, sort order, and last browsed folder across launches.
- Double-click empty space in the Browse file pane to go up one level.
- The Browse path bar reveals the current folder automatically, fades clipped edges and scrolls horizontally with the mouse wheel.
- **Archives First** pins archives above folders in grouped and ungrouped Browse views. The toggle is off by default and remembered.
- Click **Copy Path** for the Windows path or right-click for the full breadcrumb, including nested archives.
- Staging keeps Extract active and prepares Browse at the archive root or the first folder with the newly staged archives selected. Browse ignores stale temporary locations.
- Drag a rectangle from blank space in Browse to select items. Ctrl adds to the selection, Escape restores it, and dragging near an edge scrolls.
- Windows association icons appear in Browse and Details, with line icons as fallback. Looking up an icon never opens or extracts a file.
- New Browse layouts default to horizontal Tiles grouped by type. Tiles allow two lines for names and a details line. Saved layout choices stay intact.
- **Quick Look** previews PNG, JPEG, GIF, WebP, BMP, ICO, text and code in Details. Space opens a larger view, arrows browse supported files, and Escape closes it. Text stops at 1 MiB. Files over 32 MiB and large potentially solid archives require explicit loading. Images are limited to 48 MiB and 16 megapixels.
