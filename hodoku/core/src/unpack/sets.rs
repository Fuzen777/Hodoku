//! Identifying supported archives and grouping split archive parts in the same folder.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

/// Engine backend selected for an archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    Zip,
    Rar,
    SevenZip,
    TarCompressed,
}

impl Format {
    pub fn label(self) -> &'static str {
        match self {
            Self::Zip => "ZIP",
            Self::Rar => "RAR",
            Self::SevenZip => "7-Zip",
            Self::TarCompressed => "TAR",
        }
    }
}

/// How an archive's parts are named on disk.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Naming {
    /// One file (`Album.zip`, `Album.7z`, `Album.tar.gz`, `Album.iso`, …).
    Single { ext: String },
    /// `Album.part1.rar`, `Album.part01.rar`…
    RarParts { width: usize },
    /// `Album.rar`, optionally followed by `Album.r00`..`r99`, `Album.s00`…
    RarOld,
    /// `Album.7z.001`, `Album.zip.001`, `Album.tar.001`, `Album.iso.001`…
    Pieces { ext: String, width: usize },
    /// Spanned zip (`Album.z01`, `Album.z02`…, ending in `Album.zip`). Opened via 7-Zip.
    ZipSpanned,
}

/// One archive and all of its sibling parts found in the same folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveSet {
    pub format: Format,
    folder: PathBuf,
    /// Archive name without extension or part suffix (`"Album"` for `"Album.part01.rar"` or `"Album.tar.gz"`).
    pub stem: String,
    naming: Naming,
    /// Parts sorted by part number (1-based; spanned `.zip` tail is `u32::MAX`).
    parts: Vec<(u32, PathBuf)>,
}

/// Whether all parts of an archive are present.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Completeness {
    /// All parts visible from filenames are present (RAR headers may still reveal a missing volume).
    Complete,
    /// The named part is missing.
    Missing(String),
    /// A split format variant that is unsupported.
    Unsupported(String),
}

struct Part {
    format: Format,
    stem: String,
    naming: Naming,
    number: u32,
}

/// Extensions handled by Hodoku (also reusable for context-menu registration).
const SUPPORTED_EXTENSIONS: &[&str] = &[
    ".zip",
    ".cbz",
    ".rar",
    ".cbr",
    ".7z",
    ".tar",
    ".tar.gz",
    ".tgz",
    ".tar.bz2",
    ".tbz2",
    ".tbz",
    ".tar.xz",
    ".txz",
    ".tar.zst",
    ".tzst",
    ".tar.lzma",
    ".tlz",
    ".gz",
    ".bz2",
    ".xz",
    ".zst",
    ".lzma",
    ".iso",
    ".cab",
    ".wim",
    ".arj",
    ".lzh",
    ".lha",
    ".cpio",
    ".rpm",
    ".deb",
    ".xar",
    ".z",
];

/// Compound compressed-tar extensions checked before single extensions.
const TAR_COMPRESSED_EXTS: &[&str] = &[
    ".tar.gz",
    ".tgz",
    ".tar.bz2",
    ".tbz2",
    ".tbz",
    ".tar.xz",
    ".txz",
    ".tar.zst",
    ".tzst",
    ".tar.lzma",
    ".tlz",
];

/// Single-file extensions routed to 7-Zip.
const SEVENZ_SINGLE_EXTS: &[&str] = &[
    ".7z", ".tar", ".gz", ".bz2", ".xz", ".zst", ".lzma", ".iso", ".cab", ".wim", ".arj", ".lzh",
    ".lha", ".cpio", ".rpm", ".deb", ".xar", ".z",
];

static RAR_PART: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(.+)\.part(\d{1,4})\.rar$").expect("valid regex"));
static RAR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(.+)\.rar$").expect("valid regex"));
static RAR_OLD_PART: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(.+)\.([rs])(\d{2})$").expect("valid regex"));
static PIECE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(.+)\.(7z|zip|tar|iso)\.(\d{3,4})$").expect("valid regex"));
static ZIP_SPAN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(.+)\.z(\d{2})$").expect("valid regex"));

/// Returns the list of archive file extensions supported by Hodoku (including leading dots).
pub fn supported_extensions() -> &'static [&'static str] {
    SUPPORTED_EXTENSIONS
}

/// Returns single-dot file extensions for Windows `SystemFileAssociations` context-menu registration,
/// including first-volume split archive extensions (`.001`, `.r00`, `.z01`).
pub fn context_menu_extensions() -> Vec<&'static str> {
    let mut exts: Vec<&'static str> = SUPPORTED_EXTENSIONS
        .iter()
        .copied()
        .filter(|ext| ext.matches('.').count() == 1)
        .collect();
    for split_ext in [".001", ".r00", ".z01"] {
        if !exts.contains(&split_ext) {
            exts.push(split_ext);
        }
    }
    exts.sort_unstable();
    exts
}

/// Returns `true` when `path` has a supported archive filename (including split parts).
/// Refuses executables, documents, and container files such as `.exe`, `.docx`, `.epub`, `.jar`.
pub fn is_supported_archive_path(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| part_of(&name.to_string_lossy()).is_some())
}

fn part_of(name: &str) -> Option<Part> {
    let make = |format, stem: &str, naming, number| {
        Some(Part {
            format,
            stem: stem.to_owned(),
            naming,
            number,
        })
    };

    if let Some(found) = RAR_PART.captures(name) {
        let digits = &found[2];
        let number = digits.parse().ok()?;
        return make(
            Format::Rar,
            &found[1],
            Naming::RarParts {
                width: digits.len(),
            },
            number,
        );
    }
    if let Some(found) = RAR.captures(name) {
        return make(Format::Rar, &found[1], Naming::RarOld, 1);
    }
    if let Some(found) = RAR_OLD_PART.captures(name) {
        let number: u32 = found[3].parse().ok()?;
        let base = if found[2].eq_ignore_ascii_case("r") {
            2
        } else {
            102
        };
        return make(Format::Rar, &found[1], Naming::RarOld, base + number);
    }
    if let Some(found) = PIECE.captures(name) {
        let ext = found[2].to_ascii_lowercase();
        let format = if ext == "zip" {
            Format::Zip
        } else {
            Format::SevenZip
        };
        let digits = &found[3];
        let number = digits.parse().ok()?;
        return make(
            format,
            &found[1],
            Naming::Pieces {
                ext,
                width: digits.len(),
            },
            number,
        );
    }
    if let Some(found) = ZIP_SPAN.captures(name) {
        let number = found[2].parse().ok()?;
        return make(Format::SevenZip, &found[1], Naming::ZipSpanned, number);
    }

    let lower = name.to_ascii_lowercase();
    for ext in TAR_COMPRESSED_EXTS {
        if lower.ends_with(ext) && name.len() > ext.len() {
            let stem = &name[..name.len() - ext.len()];
            return make(
                Format::TarCompressed,
                stem,
                Naming::Single {
                    ext: ext[1..].to_owned(),
                },
                1,
            );
        }
    }
    for ext in [".zip", ".cbz"] {
        if lower.ends_with(ext) && name.len() > ext.len() {
            let stem = &name[..name.len() - ext.len()];
            return make(
                Format::Zip,
                stem,
                Naming::Single {
                    ext: ext[1..].to_owned(),
                },
                1,
            );
        }
    }
    if lower.ends_with(".cbr") && name.len() > 4 {
        let stem = &name[..name.len() - 4];
        return make(
            Format::Rar,
            stem,
            Naming::Single {
                ext: "cbr".to_owned(),
            },
            1,
        );
    }
    for ext in SEVENZ_SINGLE_EXTS {
        if lower.ends_with(ext) && name.len() > ext.len() {
            let stem = &name[..name.len() - ext.len()];
            return make(
                Format::SevenZip,
                stem,
                Naming::Single {
                    ext: ext[1..].to_owned(),
                },
                1,
            );
        }
    }
    None
}

/// Groups `files` into deduplicated `ArchiveSet`s in first-seen order, pulling in sibling parts from
/// each file's folder. A `.zip` sitting beside `.z01` parts is treated as a spanned zip (7-Zip).
pub fn sets_among(files: &[PathBuf]) -> Vec<ArchiveSet> {
    let mut seen = HashSet::new();
    let mut sets = Vec::new();
    for file in files {
        let Some(set) = ArchiveSet::from_path(file) else {
            continue;
        };
        let key = (
            set.folder.clone(),
            set.format,
            set.stem.to_lowercase(),
            set.naming.clone(),
        );
        if seen.insert(key) {
            sets.push(set);
        }
    }
    sets
}

fn same_stem(one: &str, other: &str) -> bool {
    one.to_lowercase() == other.to_lowercase()
}

fn names_in(folder: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect()
}

impl ArchiveSet {
    /// Builds an `ArchiveSet` for a single archive path (pulling in sibling split parts if present).
    pub fn from_path(path: &Path) -> Option<Self> {
        let (folder, name) = (path.parent()?, path.file_name()?);
        let folder = if folder.as_os_str().is_empty() {
            Path::new(".")
        } else {
            folder
        };
        let mut part = part_of(&name.to_string_lossy())?;
        let siblings = names_in(folder);

        // Promote `Album.zip` to a spanned zip when `Album.z01` (etc.) sits beside it.
        if matches!(part.naming, Naming::Single { ref ext } if ext == "zip")
            && siblings.iter().any(|sibling| {
                part_of(sibling).is_some_and(|other| {
                    other.naming == Naming::ZipSpanned && same_stem(&other.stem, &part.stem)
                })
            })
        {
            part.format = Format::SevenZip;
            part.naming = Naming::ZipSpanned;
        }

        let mut parts: Vec<(u32, PathBuf)> = if matches!(
            part.naming,
            Naming::Single { ref ext } if ext == "cbz" || ext == "cbr"
        ) {
            vec![(1, path.to_path_buf())]
        } else {
            siblings
                .iter()
                .filter_map(|sibling| {
                    let other = part_of(sibling)?;
                    let spanned_tail = part.naming == Naming::ZipSpanned
                        && matches!(other.naming, Naming::Single { ref ext } if ext == "zip")
                        && same_stem(&other.stem, &part.stem);
                    let same_group = other.format == part.format
                        && other.naming == part.naming
                        && same_stem(&other.stem, &part.stem);
                    if !same_group && !spanned_tail {
                        return None;
                    }
                    let number = if spanned_tail { u32::MAX } else { other.number };
                    Some((number, folder.join(sibling)))
                })
                .collect()
        };

        if parts.is_empty() && path.is_file() {
            parts.push((part.number, path.to_path_buf()));
        }
        parts.sort_by_key(|(number, _)| *number);

        Some(Self {
            format: part.format,
            folder: folder.to_path_buf(),
            stem: part.stem,
            naming: part.naming,
            parts,
        })
    }

    /// Folder containing the archive parts.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Primary file to open for extraction/listing.
    ///
    /// For spanned zips (`.z01` + `.zip`), returns the `.zip` tail file as required by 7-Zip.
    pub fn first(&self) -> Option<&Path> {
        if self.naming == Naming::ZipSpanned {
            return self
                .parts
                .iter()
                .find(|(number, _)| *number == u32::MAX)
                .map(|(_, path)| path.as_path());
        }
        self.parts
            .first()
            .filter(|(number, _)| *number == 1)
            .map(|(_, path)| path.as_path())
    }

    /// Human-readable archive name (primary filename, or expected first part name when missing).
    pub fn name(&self) -> String {
        self.first().and_then(Path::file_name).map_or_else(
            || self.part_name(1),
            |name| name.to_string_lossy().into_owned(),
        )
    }

    /// Every sibling part found on disk, in order.
    pub fn parts(&self) -> impl Iterator<Item = &Path> {
        self.parts.iter().map(|(_, path)| path.as_path())
    }

    /// Whether `path` is one of this archive's parts.
    pub fn holds(&self, path: &Path) -> bool {
        self.parts.iter().any(|(_, part)| part == path)
    }

    /// Whether this set represents a split multi-volume archive.
    pub fn is_split(&self) -> bool {
        !matches!(self.naming, Naming::Single { .. }) && self.parts.len() > 1
    }

    /// Contiguous leading parts starting at #1.
    pub(super) fn leading_parts(&self) -> Vec<&Path> {
        self.parts
            .iter()
            .enumerate()
            .take_while(|(index, (number, _))| *number as usize == index + 1)
            .map(|(_, (_, path))| path.as_path())
            .collect()
    }

    /// Checks whether all parts implied by the naming scheme are present.
    pub fn completeness(&self) -> Completeness {
        if self.naming == Naming::ZipSpanned {
            let has_tail = self.parts.iter().any(|(number, _)| *number == u32::MAX);
            if !has_tail {
                return Completeness::Missing(format!("{}.zip", self.stem));
            }
            let z_parts: Vec<u32> = self
                .parts
                .iter()
                .filter_map(|(number, _)| (*number != u32::MAX).then_some(*number))
                .collect();
            for (index, number) in z_parts.iter().enumerate() {
                let expected = index as u32 + 1;
                if *number != expected {
                    return Completeness::Missing(format!("{}.z{expected:02}", self.stem));
                }
            }
            return Completeness::Complete;
        }

        if self.first().is_none() {
            return Completeness::Missing(self.part_name(1));
        }

        let Naming::Pieces { ref ext, .. } = self.naming else {
            return Completeness::Complete;
        };
        let leading = self.leading_parts();
        let next = || Completeness::Missing(self.part_name(leading.len() as u32 + 1));
        let size: u64 = leading
            .iter()
            .map(|part| fs::metadata(part).map_or(0, |meta| meta.len()))
            .sum();
        match (self.format, ext.as_str()) {
            (Format::SevenZip, "7z") => match seven_zip_size(leading[0]) {
                Some(whole) if size >= whole => Completeness::Complete,
                _ => next(),
            },
            (Format::Zip, "zip") => {
                if super::zips::opens(&leading) {
                    Completeness::Complete
                } else {
                    next()
                }
            }
            _ => {
                // Ensure there are no gaps among detected pieces.
                if leading.len() == self.parts.len() {
                    Completeness::Complete
                } else {
                    next()
                }
            }
        }
    }

    pub(super) fn part_name(&self, number: u32) -> String {
        let stem = &self.stem;
        match &self.naming {
            Naming::RarParts { width } => format!("{stem}.part{number:0width$}.rar"),
            Naming::RarOld => match number {
                0 | 1 => format!("{stem}.rar"),
                2..=101 => format!("{stem}.r{:02}", number - 2),
                _ => format!("{stem}.s{:02}", number - 102),
            },
            Naming::Pieces { ext, width } => format!("{stem}.{ext}.{number:0width$}"),
            Naming::ZipSpanned => {
                if number == u32::MAX {
                    format!("{stem}.zip")
                } else {
                    format!("{stem}.z{number:02}")
                }
            }
            Naming::Single { ext } => format!("{stem}.{ext}"),
        }
    }
}

/// Reads total size of a `.7z` archive from its 32-byte start header.
fn seven_zip_size(first: &Path) -> Option<u64> {
    let mut header = [0_u8; 32];
    File::open(first).ok()?.read_exact(&mut header).ok()?;
    if header[..6] != [b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C] {
        return None;
    }
    let read =
        |range: std::ops::Range<usize>| header[range].try_into().ok().map(u64::from_le_bytes);
    let offset = read(12..20)?;
    let size = read(20..28)?;
    32_u64.checked_add(offset)?.checked_add(size)
}
