# Third-Party Notices

Hodoku bundles or links the following third-party software and test assets.

## 7-Zip (`hodoku/resources/7z/7z.exe`, `7z.dll`)

- Copyright (C) 1999-2026 Igor Pavlov.
- Licensed under the GNU LGPL with the unRAR restriction (you may not use the unRAR code to re-create the RAR compression algorithm).
- Source code and full license text: https://www.7-zip.org/

## UnRAR (`unrar_sys`)

- Linked for reading RAR 4 and RAR 5 archives (single and multi-volume).
- Distributed under the freeware unRAR license by Alexander Roshal (permits reading/extracting RAR archives in any software; prohibits using the code to create RAR archives or re-create the RAR compression algorithm).
- Source and license: https://www.rarlab.com/rar_add.htm

## RAR Test Fixtures (`hodoku/core/tests/fixtures/archives/`)

- `rar5-vols.part1.rar`–`part3.rar`, `rar3-old.rar`/`.r00`/`.r01`, `rar5-psw.rar`, `rar5-hpsw.rar`, `rar3-comment-hpsw.rar` are from [rarfile](https://github.com/markokr/rarfile)'s `test/files` under the ISC license (Copyright (c) 2005-2024 Marko Kreen).
- `missing.part1.rar` is `data/archive.part1.rar` from [unrar.rs](https://github.com/muja/unrar.rs) under MIT / Apache-2.0.
- Full fixture attribution and license text are included in `hodoku/core/tests/fixtures/archives/README.md`.
