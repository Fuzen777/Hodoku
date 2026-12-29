import type {
  AssociationEntryStatus,
  AssociationGroupConfig,
  AssociationPresetConfig,
  FileAssociationsStatus,
} from "@fuzen/ui/core";
import { strings } from "./strings";

export const EMPTY_FILE_ASSOCIATIONS_STATUS: FileAssociationsStatus = {
  registered: false,
  ownedByThisCopy: false,
  defaultAppsUri: "ms-settings:defaultapps",
  effectiveIds: [],
  entries: [],
};

/** Group IDs come from `core/src/file_associations.rs`. */
export const ASSOCIATION_GROUPS: readonly AssociationGroupConfig[] = [
  { id: "common", label: strings.settings.fileAssociationsPresetCommon },
  {
    id: "unixCompressed",
    label: strings.settings.fileAssociationsGroupUnix,
    collapsible: true,
  },
  {
    id: "comicsAndImages",
    label: strings.settings.fileAssociationsGroupComics,
    collapsible: true,
  },
  { id: "rare", label: strings.settings.fileAssociationsGroupRare, collapsible: true },
];

export function buildAssociationPresets(
  entries: readonly AssociationEntryStatus[],
): AssociationPresetConfig[] {
  const idsIn = (...groups: string[]) =>
    entries.filter((entry) => groups.includes(entry.group ?? "")).map((entry) => entry.id);
  return [
    {
      id: "common",
      label: strings.settings.fileAssociationsPresetCommon,
      ids: idsIn("common"),
      tooltip: strings.settings.fileAssociationsPresetCommonTooltip,
    },
    {
      id: "extended",
      label: strings.settings.fileAssociationsPresetExtended,
      ids: idsIn("common", "unixCompressed"),
      tooltip: strings.settings.fileAssociationsPresetExtendedTooltip,
    },
    {
      id: "all",
      label: strings.settings.fileAssociationsPresetAll,
      ids: entries.map((entry) => entry.id),
      tooltip: strings.settings.fileAssociationsPresetAllTooltip,
    },
    {
      id: "none",
      label: strings.settings.fileAssociationsPresetNone,
      ids: [],
      tooltip: strings.settings.fileAssociationsPresetNoneTooltip,
    },
  ];
}
