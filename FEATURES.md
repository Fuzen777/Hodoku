# Features

## Shared Archive Passwords List

- Plain-text password list stored at `%LocalAppData%\Hodoku\archive-passwords.txt` (also for portable copies), marked as archive passwords only.
- Preserves spaces verbatim, preserves passwords starting with `#`, ignores blank lines, and skips exact duplicates.
- Most recently used password is moved to the top and tried first.
- Safe against concurrent updates across windows or processes using an exclusive lock file and atomic replacement.
- Supports merging concurrent additions when saving edits from a multiline Settings box.

## Unpacking Engine and Command Line

- Extracts ZIP/CBZ via `zip`, RAR/CBR (RAR 4 and 5) via `unrar_sys`, and 7z, compressed tarballs (`.tar.gz`, `.tgz`, `.tar.bz2`, `.tar.xz`, `.tar.zst`, …), ISO, CAB, WIM, spanned ZIPs (`.z01` + `.zip`), and other formats via bundled `7z.exe`.
- Refuses non-archive executables and container documents (`.exe`, `.dll`, `.docx`, `.epub`, `.jar`, …).
- Groups split archive parts automatically (`.part1.rar`, `.rar` + `.r00`, `.7z.001`, `.zip.001`, `.z01` + `.zip`).
- Automatically detects and decodes legacy Japanese Shift-JIS (CP932) ZIP filenames, including `0x5C` trail bytes.
- Skips OS metadata clutter (`Thumbs.db`, `.DS_Store`, `__MACOSX`) while preserving `desktop.ini` and leaving nested archives packed.
- Checks free disk space (with margin) and unpacks into a temporary folder on the destination drive before moving into place, leaving nothing behind on failure or cancel.
- Supports `Smart`, `Folder`, and `Here` placement modes, explicit conflict handling (`Replace` via Recycle Bin without merging, `Skip` preserving the archive, `Keep Both`, and `Apply to All`), pause/resume (including 7-Zip thread suspend/resume), cancellation, and byte + file progress reporting.
- Windowless `hodoku` CLI (`extract`, `list`, `passwords`) with `--place`, `--output`, `--delete`, `--conflict`, `--password`, `--save-password`, `--json`, and distinct exit codes (`0`, `1`, `3`–`8`, `130`).

## Branding and App Icon

- Murasaki purple signature color (`#7e4a9e` Fill, `#c9a0e0` Text), matching the shared Fuzen design reference.
- Unfolded furoshiki cloth with rising arrow icon on the shared dark rounded tile (`#111111` fill, `#404040` border), optically tuned at 16 px, 24 px, and 32 px.
