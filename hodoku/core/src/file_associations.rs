//! Hodoku's archive formats for Windows Default Apps, registered per user by the shared
//! `fuzen-launch` engine. This module says which formats exist, how they are grouped, and which
//! are ticked; the engine owns every registry key and what Windows answers for it.

use std::collections::BTreeSet;
use std::io;
use std::path::Path;

use fuzen_launch::{
    AppAssociationsSpec, AssociationEntrySpec, FileAssociationsStatus, ProgIdSpec, Registry,
    apply_file_associations, file_associations_status, refresh_file_associations,
    resolve_selected_ids, unregister_file_associations,
};

use crate::settings::FileAssociationsSettings;
use crate::unpack::context_menu_extensions;

/// Name Hodoku is listed under in Windows Default Apps.
pub const REGISTERED_APP_NAME: &str = "Hodoku";
const PROG_ID: &str = "Hodoku.Archive";
const APP_KEY: &str = r"Software\Hodoku";
/// Named the registered copy before the shared engine, which has a value of its own for it.
const LEGACY_OWNER_VALUE: &str = "FileAssociationsExe";

/// Everyday archive and first-volume split formats pre-selected by the **Common** preset.
pub const COMMON_EXTENSIONS: &[&str] = &[".zip", ".rar", ".7z", ".001", ".r00", ".z01"];

/// Unix and compressed tarball formats included in the **Extended** preset alongside **Common**.
pub const UNIX_COMPRESSED_EXTENSIONS: &[&str] = &[
    ".tar", ".gz", ".tgz", ".bz2", ".tbz2", ".xz", ".txz", ".zst", ".tzst",
];

/// Comic-archive and disk-image formats grouped separately from everyday archives.
pub const COMICS_AND_IMAGES_EXTENSIONS: &[&str] = &[".cbz", ".cbr", ".iso", ".cab"];

const RARE_GROUP: &str = "rare";

/// Group IDs of the Settings picker, in its order. Formats in none of these lists are rare ones.
const GROUPS: [(&str, &[&str]); 3] = [
    ("common", COMMON_EXTENSIONS),
    ("unixCompressed", UNIX_COMPRESSED_EXTENSIONS),
    ("comicsAndImages", COMICS_AND_IMAGES_EXTENSIONS),
];

/// Every supported format with its group ID, each exactly once.
pub fn grouped_extensions() -> Vec<(&'static str, &'static str)> {
    let supported = context_menu_extensions();
    let listed: Vec<(&str, &str)> = GROUPS
        .iter()
        .flat_map(|(group, extensions)| extensions.iter().map(|ext| (*ext, *group)))
        .filter(|(ext, _)| supported.contains(ext))
        .collect();
    let listed_extensions: BTreeSet<&str> = listed.iter().map(|(ext, _)| *ext).collect();
    let rare = supported
        .into_iter()
        .filter(|ext| !listed_extensions.contains(ext))
        .map(|ext| (ext, RARE_GROUP));
    listed.iter().copied().chain(rare).collect()
}

/// What Hodoku registers in Windows.
pub fn associations_spec() -> AppAssociationsSpec {
    let mut spec = AppAssociationsSpec::new(
        REGISTERED_APP_NAME,
        "Fast archive extractor and browser for Windows.",
    );
    spec.exe_name = Some("Hodoku.exe".to_owned());
    spec.owner_value_name = "HodokuExe".to_owned();
    spec.prog_ids = vec![ProgIdSpec::new(PROG_ID, "Hodoku Archive")];
    spec.entries = grouped_extensions()
        .into_iter()
        .map(|(ext, group)| {
            AssociationEntrySpec::file_ext(ext, PROG_ID)
                .with_group(group)
                .with_default_selected(COMMON_EXTENSIONS.contains(&ext))
        })
        .collect();
    spec
}

/// Registers the ticked formats for `exe` and lets go of the others. For when the user changes
/// them in Settings: it also takes over formats that open with another app or copy.
pub fn apply(
    registry: &dyn Registry,
    exe: &Path,
    settings: &FileAssociationsSettings,
    portable: bool,
) -> io::Result<()> {
    drop_legacy_owner(registry, exe)?;
    let spec = associations_spec();
    let settings = settings.clone().normalized();
    let selected = resolve_selected_ids(
        registry,
        &spec,
        exe,
        settings.extensions.as_deref(),
        settings.enabled,
        portable,
    );
    apply_file_associations(registry, &spec, exe, &selected)
}

/// Repairs or creates the registration at startup, without taking anything from another app or
/// from another copy that still exists. Returns whether something was written.
pub fn refresh(
    registry: &dyn Registry,
    exe: &Path,
    settings: &FileAssociationsSettings,
    portable: bool,
) -> io::Result<bool> {
    drop_legacy_owner(registry, exe)?;
    let settings = settings.clone().normalized();
    refresh_file_associations(
        registry,
        &associations_spec(),
        exe,
        settings.extensions.as_deref(),
        settings.enabled,
        portable,
    )
}

/// Removes what `exe` registered, leaving another copy's registration and other apps alone.
pub fn unregister(registry: &dyn Registry, exe: &Path) -> io::Result<()> {
    drop_legacy_owner(registry, exe)?;
    unregister_file_associations(registry, &associations_spec(), exe)
}

/// Who opens each format right now, for the Settings picker.
pub fn status(
    registry: &dyn Registry,
    exe: &Path,
    settings: &FileAssociationsSettings,
    portable: bool,
) -> FileAssociationsStatus {
    let settings = settings.clone().normalized();
    file_associations_status(
        registry,
        &associations_spec(),
        exe,
        settings.extensions.as_deref(),
        settings.enabled,
        portable,
    )
}

fn drop_legacy_owner(registry: &dyn Registry, exe: &Path) -> io::Result<()> {
    let is_stale = registry
        .get(APP_KEY, LEGACY_OWNER_VALUE)
        .is_some_and(|holder| Path::new(&holder) == exe || !Path::new(&holder).is_file());
    if is_stale {
        registry.remove_value(APP_KEY, LEGACY_OWNER_VALUE)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use fuzen_launch::{AssociationOwnerKind, FakeRegistry};

    use super::*;

    const INSTALLED: &str = r"C:\Apps\Hodoku\Hodoku.exe";
    const PORTABLE: &str = r"D:\Portable\Hodoku\Hodoku.exe";

    fn class_default(registry: &FakeRegistry, ext: &str) -> Option<String> {
        registry.get(&format!(r"Software\Classes\{ext}"), "")
    }

    fn choose_in_windows(registry: &FakeRegistry, ext: &str, prog_id: &str) {
        registry
            .set(
                &format!(
                    r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{ext}\UserChoiceLatest\ProgId"
                ),
                "ProgId",
                prog_id,
            )
            .unwrap();
    }

    fn ticked(extensions: &[&str]) -> FileAssociationsSettings {
        FileAssociationsSettings {
            enabled: Some(!extensions.is_empty()),
            extensions: Some(extensions.iter().map(|ext| (*ext).to_owned()).collect()),
        }
    }

    fn owner_kind(
        registry: &FakeRegistry,
        exe: &Path,
        settings: &FileAssociationsSettings,
        ext: &str,
    ) -> AssociationOwnerKind {
        status(registry, exe, settings, false)
            .entries
            .into_iter()
            .find(|entry| entry.id == ext)
            .unwrap()
            .owner_kind
    }

    /// The registration that Hodoku 0.2.1 and earlier wrote: one ProgID for every format.
    fn write_legacy_registration(registry: &FakeRegistry, exe: &str, extensions: &[&str]) {
        let command = format!("\"{exe}\" \"%1\"");
        for key in [
            r"Software\Classes\Hodoku.Archive",
            r"Software\Classes\Applications\Hodoku.exe",
        ] {
            registry.set(key, "HodokuExe", exe).unwrap();
            registry
                .set(&format!(r"{key}\shell\open\command"), "", &command)
                .unwrap();
        }
        for ext in extensions {
            let class_key = format!(r"Software\Classes\{ext}");
            registry.set(&class_key, "", PROG_ID).unwrap();
            registry
                .set(&format!(r"{class_key}\OpenWithProgids"), PROG_ID, "")
                .unwrap();
            registry
                .set(
                    r"Software\Hodoku\Capabilities\FileAssociations",
                    ext,
                    PROG_ID,
                )
                .unwrap();
        }
        registry
            .set(r"Software\Hodoku\Capabilities", "HodokuExe", exe)
            .unwrap();
        registry
            .set(
                r"Software\RegisteredApplications",
                "Hodoku",
                r"Software\Hodoku\Capabilities",
            )
            .unwrap();
        registry.set(APP_KEY, LEGACY_OWNER_VALUE, exe).unwrap();
    }

    #[test]
    fn groups_every_supported_format_once() {
        let grouped = grouped_extensions();
        let count_in = |group: &str| grouped.iter().filter(|(_, name)| *name == group).count();
        assert_eq!(
            [
                count_in("common"),
                count_in("unixCompressed"),
                count_in("comicsAndImages"),
                count_in(RARE_GROUP)
            ],
            [6, 9, 4, 12]
        );

        let unique: BTreeSet<&str> = grouped.iter().map(|(ext, _)| *ext).collect();
        let supported: BTreeSet<&str> = context_menu_extensions().into_iter().collect();
        assert_eq!(grouped.len(), unique.len());
        assert_eq!(unique, supported);
    }

    #[test]
    fn installed_copies_start_with_the_common_formats_and_portable_ones_with_none() {
        let registry = FakeRegistry::default();
        let defaults = FileAssociationsSettings::default();

        assert!(!refresh(&registry, Path::new(PORTABLE), &defaults, true).unwrap());
        assert!(!status(&registry, Path::new(PORTABLE), &defaults, true).registered);

        let exe = Path::new(INSTALLED);
        assert!(refresh(&registry, exe, &defaults, false).unwrap());
        for (ext, group) in grouped_extensions() {
            let own_id = format!("{PROG_ID}{ext}");
            let expected = (group == "common").then_some(own_id);
            assert_eq!(class_default(&registry, ext), expected, "{ext}");
        }
        let current = status(&registry, exe, &defaults, false);
        assert!(current.registered && current.owned_by_this_copy);
        assert_eq!(current.effective_ids.len(), COMMON_EXTENSIONS.len());
        assert_eq!(current.entries.len(), 31);
        assert!(!refresh(&registry, exe, &defaults, false).unwrap());
    }

    #[test]
    fn starting_up_takes_no_format_from_another_app() {
        let registry = FakeRegistry::default();
        let exe = Path::new(INSTALLED);
        registry
            .set(r"Software\Classes\PeaZip.ZIP", "", "PeaZip ZIP")
            .unwrap();
        registry
            .set(r"Software\Classes\.zip", "", "PeaZip.ZIP")
            .unwrap();

        refresh(&registry, exe, &FileAssociationsSettings::default(), false).unwrap();
        assert_eq!(
            class_default(&registry, ".zip").as_deref(),
            Some("PeaZip.ZIP")
        );

        apply(&registry, exe, &ticked(&[".zip"]), false).unwrap();
        assert_eq!(
            class_default(&registry, ".zip").as_deref(),
            Some("Hodoku.Archive.zip")
        );
        apply(&registry, exe, &ticked(&[]), false).unwrap();
        assert_eq!(
            class_default(&registry, ".zip").as_deref(),
            Some("PeaZip.ZIP")
        );
    }

    #[test]
    fn moves_an_older_registration_over_at_startup() {
        let registry = FakeRegistry::default();
        let exe = Path::new(INSTALLED);
        let settings = ticked(&[".zip", ".7z", ".rar"]);
        write_legacy_registration(&registry, INSTALLED, &[".zip", ".7z", ".rar"]);
        choose_in_windows(&registry, ".rar", PROG_ID);

        assert!(refresh(&registry, exe, &settings, false).unwrap());
        assert_eq!(
            class_default(&registry, ".zip").as_deref(),
            Some("Hodoku.Archive.zip")
        );
        assert_eq!(registry.get(APP_KEY, LEGACY_OWNER_VALUE), None);
        // Chosen in Windows for the shared entry, which stays for as long as it is ticked.
        assert_eq!(
            owner_kind(&registry, exe, &settings, ".rar"),
            AssociationOwnerKind::ThisApp
        );

        let without_rar = ticked(&[".zip", ".7z"]);
        apply(&registry, exe, &without_rar, false).unwrap();
        assert!(!registry.key_exists(r"Software\Classes\Hodoku.Archive"));
        assert_ne!(
            owner_kind(&registry, exe, &without_rar, ".rar"),
            AssociationOwnerKind::ThisApp
        );
    }

    #[test]
    fn uninstalling_removes_everything_this_copy_registered_and_nothing_else() {
        let registry = FakeRegistry::default();
        let (installed, portable) = (Path::new(INSTALLED), Path::new(PORTABLE));
        write_legacy_registration(&registry, INSTALLED, &[".zip"]);
        registry.set(APP_KEY, "ContextMenuExe", INSTALLED).unwrap();
        registry
            .set(
                r"Software\Classes\.zip\OpenWithProgids",
                "OtherApp.Archive",
                "",
            )
            .unwrap();
        apply(&registry, installed, &ticked(&[".zip", ".iso"]), false).unwrap();
        choose_in_windows(&registry, ".iso", "Hodoku.Archive.iso");

        unregister(&registry, portable).unwrap();
        assert!(status(&registry, installed, &ticked(&[".zip"]), false).owned_by_this_copy);

        unregister(&registry, installed).unwrap();
        assert!(!status(&registry, installed, &ticked(&[]), false).registered);
        for key in [
            r"Software\Classes\Hodoku.Archive",
            r"Software\Classes\Hodoku.Archive.zip",
            r"Software\Classes\Hodoku.Archive.iso",
            r"Software\Classes\Applications\Hodoku.exe",
            r"Software\Classes\.iso",
            r"Software\Hodoku\Capabilities",
        ] {
            assert!(!registry.key_exists(key), "{key}");
        }
        assert_eq!(class_default(&registry, ".zip"), None);
        assert!(
            registry
                .get(r"Software\Classes\.zip\OpenWithProgids", "OtherApp.Archive")
                .is_some()
        );
        assert_eq!(
            registry.get(APP_KEY, "ContextMenuExe").as_deref(),
            Some(INSTALLED)
        );
    }
}
