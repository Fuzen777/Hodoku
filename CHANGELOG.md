# Changelog

## 0.2.0 - 2026-12-27

### Features

- **Archive Extraction** - Extracts ZIP, CBZ, RAR, CBR, 7z, compressed tarballs, ISO, CAB, and WIM archives, including multi-part split sets, with Smart, Folder, and Here placement modes, Recycle Bin cleanup after clean extraction, and Replace, Skip, or Keep Both conflict prompts.
- **Archive Browser** - Opens an Explorer-style Browse tab with a folder sidebar, sortable List and Grid views, Group by Type, inline nested archive browsing, partial browsing for incomplete split archives, default-app file opening, selective extraction, and a Details inspector.
- **Shared Passwords** - Stores saved passwords in a plain-text file under LocalAppData, tries the most recently used first, checks locked batches upfront with an optional timeout, and manages entries as drag-and-drop pills in Settings.
- **Quick Jobs & Per-Drive Queue** - Starts right-click extractions hidden until they exceed your delay or need input, groups jobs by status, runs shorter jobs first with automatic SSD and HDD concurrency, supports pause and resume across backends, and tracks progress on the Windows taskbar.
- **Windows Integration** - Adds a per-user Hodoku Explorer right-click submenu and per-format Windows file associations with configurable double-click behavior (Browse, Stage, or Extract) in Settings.
- **Notifications & Appearance** - Adds Notify Only, Show & Flash, and Bring to Front attention modes, desktop notifications that jump straight to the right tab, Light/Dark/System themes, and Solid, Mica, Mica Alt, and Acrylic backdrops.
- **In-App Updates & Data Location** - Adds signed installer and portable updates with Manual, Notify, Download, and Auto modes, What's New notes, and a Settings → About control to keep data beside the app or in Windows AppData.
- **Command Line** - Includes a windowless `hodoku` CLI (`extract`, `list`, `passwords`) backed by the same engine and shared passwords list.
