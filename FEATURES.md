# Features

## Shared Archive Passwords List

- Plain-text password list stored at `%LocalAppData%\Hodoku\archive-passwords.txt` (also for portable copies), marked as archive passwords only.
- Preserves spaces verbatim, preserves passwords starting with `#`, ignores blank lines, and skips exact duplicates.
- Most recently used password is moved to the top and tried first.
- Safe against concurrent updates across windows or processes using an exclusive lock file and atomic replacement.
- Supports merging concurrent additions when saving edits from a multiline Settings box.
