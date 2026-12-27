import { Check, ChevronRight, ExternalLink, RefreshCw } from "lucide-react";
import { useMemo, useState } from "react";
import { strings } from "../strings";
import type { ExtensionAssociationStatus, FileAssociationsStatus } from "../types";
import { Button } from "./Button";

export interface FileAssociationsPickerProps {
  selectedExtensions: string[];
  status: FileAssociationsStatus;
  onChangeExtensions: (next: string[]) => void;
  onRefreshStatus: () => void;
  onOpenDefaultApps: () => void;
}

function sameExtensionSet(a: ReadonlySet<string>, b: readonly string[]): boolean {
  if (a.size !== b.length) return false;
  for (const item of b) {
    if (!a.has(item)) return false;
  }
  return true;
}

function resolveBadgeAndTooltip(
  item: ExtensionAssociationStatus,
  checked: boolean,
  registered: boolean,
): {
  isActiveBadge: boolean;
  isAmber: boolean;
  showCheck: boolean;
  label: string;
  tooltip: string;
} {
  const { extension: ext, ownerKind, ownerLabel, canDirectClaim } = item;
  const fallbackOther = ownerLabel ?? strings.settings.fileAssociationsBadgeUnclaimed;

  if (!checked || !registered) {
    if (ownerKind === "hodoku" || ownerKind === "hodokuDirect") {
      return {
        isActiveBadge: false,
        isAmber: false,
        showCheck: false,
        label: strings.settings.fileAssociationsBadgeHodoku,
        tooltip: strings.settings.fileAssociationsTooltipUncheckedHodoku(ext),
      };
    }
    if (ownerKind === "other") {
      const owner = ownerLabel ?? fallbackOther;
      return {
        isActiveBadge: false,
        isAmber: false,
        showCheck: false,
        label: owner,
        tooltip: canDirectClaim
          ? strings.settings.fileAssociationsTooltipUncheckedOtherDirect(ext, owner)
          : strings.settings.fileAssociationsTooltipUncheckedOther(ext, owner),
      };
    }
    return {
      isActiveBadge: false,
      isAmber: false,
      showCheck: false,
      label: strings.settings.fileAssociationsBadgeUnclaimed,
      tooltip: strings.settings.fileAssociationsTooltipUncheckedUnclaimed(ext),
    };
  }

  if (ownerKind === "hodoku") {
    return {
      isActiveBadge: true,
      isAmber: false,
      showCheck: true,
      label: strings.settings.fileAssociationsBadgeHodoku,
      tooltip: strings.settings.fileAssociationsTooltipCheckedHodoku(ext),
    };
  }

  if (ownerKind === "hodokuDirect") {
    return {
      isActiveBadge: true,
      isAmber: false,
      showCheck: true,
      label: strings.settings.fileAssociationsBadgeInstant,
      tooltip: strings.settings.fileAssociationsTooltipCheckedInstant(ext),
    };
  }

  if (ownerKind === "unclaimed") {
    return {
      isActiveBadge: true,
      isAmber: true,
      showCheck: false,
      label: strings.settings.fileAssociationsBadgeUnclaimed,
      tooltip: strings.settings.fileAssociationsTooltipCheckedNoDefault(ext),
    };
  }

  const owner = ownerLabel ?? fallbackOther;
  return {
    isActiveBadge: true,
    isAmber: true,
    showCheck: false,
    label: owner,
    tooltip: strings.settings.fileAssociationsTooltipCheckedOther(ext, owner),
  };
}

function isNeedsWindows(
  item: ExtensionAssociationStatus,
  checked: boolean,
  registered: boolean,
): boolean {
  return (
    checked &&
    registered &&
    (item.ownerKind === "other" || item.ownerKind === "unclaimed")
  );
}

export function FileAssociationsPicker({
  selectedExtensions,
  status,
  onChangeExtensions,
  onRefreshStatus,
  onOpenDefaultApps,
}: FileAssociationsPickerProps) {
  const [filterPending, setFilterPending] = useState(false);
  const [showMore, setShowMore] = useState(false);

  const selectedSet = useMemo(() => new Set(selectedExtensions), [selectedExtensions]);
  const isRegistered = status.registered && selectedExtensions.length > 0;

  const { commonItems, unixItems, comicsItems, rareItems, allExts, commonExts, extendedExts } =
    useMemo(() => {
      const common: ExtensionAssociationStatus[] = [];
      const unix: ExtensionAssociationStatus[] = [];
      const comics: ExtensionAssociationStatus[] = [];
      const rare: ExtensionAssociationStatus[] = [];
      const all: string[] = [];
      for (const item of status.extensions) {
        all.push(item.extension);
        if (item.group === "common") common.push(item);
        else if (item.group === "unixCompressed") unix.push(item);
        else if (item.group === "comicsAndImages") comics.push(item);
        else rare.push(item);
      }
      const cExts = common.map((item) => item.extension);
      const uExts = unix.map((item) => item.extension);
      return {
        commonItems: common,
        unixItems: unix,
        comicsItems: comics,
        rareItems: rare,
        allExts: all,
        commonExts: cExts,
        extendedExts: [...cExts, ...uExts],
      };
    }, [status.extensions]);

  const summary = useMemo(() => {
    let activeCount = 0;
    let instantCount = 0;
    let needsWindowsCount = 0;
    if (isRegistered) {
      for (const item of status.extensions) {
        if (!selectedSet.has(item.extension)) continue;
        if (item.ownerKind === "hodoku") {
          activeCount += 1;
        } else if (item.ownerKind === "hodokuDirect") {
          activeCount += 1;
          instantCount += 1;
        } else {
          needsWindowsCount += 1;
        }
      }
    }
    return { activeCount, instantCount, needsWindowsCount };
  }, [isRegistered, status.extensions, selectedSet]);

  const effectiveFilterPending = filterPending && summary.needsWindowsCount > 0;
  const isCommonPreset = commonExts.length > 0 && sameExtensionSet(selectedSet, commonExts);
  const isExtendedPreset =
    extendedExts.length > 0 && sameExtensionSet(selectedSet, extendedExts);
  const isAllPreset = allExts.length > 0 && sameExtensionSet(selectedSet, allExts);
  const isNonePreset = selectedExtensions.length === 0;

  const extraSelectedCount = useMemo(() => {
    let count = 0;
    for (const item of unixItems) {
      if (selectedSet.has(item.extension)) count += 1;
    }
    for (const item of comicsItems) {
      if (selectedSet.has(item.extension)) count += 1;
    }
    for (const item of rareItems) {
      if (selectedSet.has(item.extension)) count += 1;
    }
    return count;
  }, [unixItems, comicsItems, rareItems, selectedSet]);

  const toggleExtension = (ext: string) => {
    const next = new Set(selectedSet);
    if (next.has(ext)) {
      next.delete(ext);
    } else {
      next.add(ext);
    }
    onChangeExtensions(Array.from(next).sort());
  };

  const toggleGroup = (exts: readonly string[], selectAll: boolean) => {
    const next = new Set(selectedSet);
    for (const ext of exts) {
      if (selectAll) next.add(ext);
      else next.delete(ext);
    }
    onChangeExtensions(Array.from(next).sort());
  };

  const applyPreset = (preset: "common" | "extended" | "all" | "none") => {
    if (preset === "common") {
      onChangeExtensions([...commonExts].sort());
    } else if (preset === "extended") {
      onChangeExtensions([...extendedExts].sort());
    } else if (preset === "all") {
      onChangeExtensions([...allExts].sort());
    } else {
      onChangeExtensions([]);
    }
  };

  const renderRow = (item: ExtensionAssociationStatus) => {
    const checked = selectedSet.has(item.extension);
    if (effectiveFilterPending && !isNeedsWindows(item, checked, isRegistered)) {
      return null;
    }
    const badge = resolveBadgeAndTooltip(item, checked, isRegistered);
    return (
      <label
        key={item.extension}
        data-tooltip={badge.tooltip}
        className={`flex h-[30px] items-center justify-between gap-2 rounded-[6px] border border-line-soft px-2 cursor-pointer select-none ${
          checked ? "bg-control" : "bg-transparent hover:bg-control/50"
        }`}
      >
        <span className="inline-flex min-w-0 items-center gap-[7px]">
          <input
            type="checkbox"
            checked={checked}
            onChange={() => toggleExtension(item.extension)}
            className="size-3.5 shrink-0 accent-[var(--color-accent-fill)] cursor-pointer"
          />
          <span
            className={`font-mono text-xs ${
              checked ? "font-semibold text-fg" : "font-normal text-fg-secondary"
            }`}
          >
            {item.extension}
          </span>
        </span>
        {badge.isActiveBadge ? (
          <span
            className={`inline-flex max-w-[104px] items-center gap-0.5 truncate whitespace-nowrap rounded-[4px] px-1.5 py-px text-[10.5px] font-medium ${
              badge.isAmber
                ? "bg-warning-fill text-warning"
                : "bg-success-fill text-success"
            }`}
          >
            {badge.showCheck && <Check className="size-2.5 shrink-0" strokeWidth={2.8} />}
            <span className="truncate">{badge.label}</span>
          </span>
        ) : (
          <span className="whitespace-nowrap text-[10.5px] text-fg-muted">{badge.label}</span>
        )}
      </label>
    );
  };

  const visibleCommon = commonItems.map(renderRow).filter(Boolean);
  const unixRows = unixItems.map(renderRow).filter(Boolean);
  const comicsRows = comicsItems.map(renderRow).filter(Boolean);
  const rareRows = rareItems.map(renderRow).filter(Boolean);
  const extraGroups = [
    {
      key: "unix",
      label: strings.settings.fileAssociationsGroupUnix,
      items: unixItems,
      rows: unixRows,
    },
    {
      key: "comics",
      label: strings.settings.fileAssociationsGroupComics,
      items: comicsItems,
      rows: comicsRows,
    },
    {
      key: "rare",
      label: strings.settings.fileAssociationsGroupRare,
      items: rareItems,
      rows: rareRows,
    },
  ];
  const hasVisibleExtras = extraGroups.some((group) => group.rows.length > 0);
  const openDefaultAppsDisabled = !status.registered || selectedExtensions.length === 0;

  const renderExtraGroups = (showGroupActions: boolean) => (
    <div className="flex flex-col gap-2.5">
      {extraGroups.map((group) => {
        if (group.rows.length === 0) return null;
        const groupExts = group.items.map((item) => item.extension);
        const allSelected =
          groupExts.length > 0 && groupExts.every((ext) => selectedSet.has(ext));
        const actionLabel = allSelected
          ? strings.settings.fileAssociationsGroupClear
          : strings.settings.fileAssociationsGroupSelectAll;
        return (
          <div key={group.key} className="flex flex-col gap-1.5">
            <div className="flex items-center justify-between gap-2">
              <span className="text-[11px] font-semibold text-fg-muted">{group.label}</span>
              {showGroupActions && (
                <button
                  type="button"
                  aria-label={`${actionLabel} ${group.label}`}
                  onClick={() => toggleGroup(groupExts, !allSelected)}
                  className="rounded-[4px] px-1.5 py-px text-[11px] font-medium text-fg-secondary hover:bg-control hover:text-fg cursor-pointer"
                >
                  {actionLabel}
                </button>
              )}
            </div>
            <div className="grid grid-cols-[repeat(auto-fill,minmax(168px,1fr))] gap-1.5">
              {group.rows}
            </div>
          </div>
        );
      })}
    </div>
  );

  const presetButtonClass = (active: boolean) =>
    `inline-flex h-6 items-center whitespace-nowrap rounded-[5px] border px-2 text-[11px] font-medium cursor-pointer transition-colors ${
      active
        ? "border-[var(--color-accent-fill)] bg-[color-mix(in_srgb,var(--color-accent-fill)_18%,transparent)] text-accent"
        : "border-line bg-control text-fg-secondary hover:bg-control-hover hover:text-fg"
    }`;

  const footerText = openDefaultAppsDisabled
    ? strings.settings.fileAssociationsFooterUnregistered
    : summary.needsWindowsCount > 0
      ? strings.settings.fileAssociationsFooterNeedsWindows(
          selectedExtensions.length,
          summary.needsWindowsCount,
        )
      : strings.settings.fileAssociationsFooterAllActive(selectedExtensions.length);

  return (
    <div className="flex flex-col gap-3 border-t border-line-soft pt-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        {!isRegistered ? (
          <span className="text-[11.5px] text-fg-muted">
            {strings.settings.fileAssociationsUnregisteredHint}
          </span>
        ) : (
          <span className="inline-flex flex-wrap items-center gap-1.5 text-[11.5px] tabular-nums">
            <span
              className="rounded-full border border-success-border bg-success-fill px-2 py-0.5 font-medium text-success"
              data-tooltip={strings.settings.fileAssociationsActiveTooltip(
                summary.activeCount,
                summary.instantCount,
              )}
            >
              {strings.settings.fileAssociationsActiveCount(summary.activeCount)}
            </span>
            {summary.needsWindowsCount > 0 && (
              <span
                className="rounded-full border border-warning-border bg-warning-fill px-2 py-0.5 font-medium text-warning"
                data-tooltip={strings.settings.fileAssociationsNeedsWindowsTooltip}
              >
                {strings.settings.fileAssociationsNeedsWindowsCount(summary.needsWindowsCount)}
              </span>
            )}
          </span>
        )}

        <div className="flex flex-wrap items-center gap-1.5">
          {summary.needsWindowsCount > 0 && (
            <button
              type="button"
              className={presetButtonClass(effectiveFilterPending)}
              aria-pressed={effectiveFilterPending}
              data-tooltip={strings.settings.fileAssociationsNeedsWindowsFilterTooltip}
              onClick={() => setFilterPending((prev) => !prev)}
            >
              {strings.settings.fileAssociationsNeedsWindowsFilter(summary.needsWindowsCount)}
            </button>
          )}
          <button
            type="button"
            className={presetButtonClass(isCommonPreset)}
            aria-pressed={isCommonPreset}
            data-tooltip={strings.settings.fileAssociationsPresetCommonTooltip}
            onClick={() => applyPreset("common")}
          >
            {strings.settings.fileAssociationsPresetCommon}
          </button>
          <button
            type="button"
            className={presetButtonClass(isExtendedPreset)}
            aria-pressed={isExtendedPreset}
            data-tooltip={strings.settings.fileAssociationsPresetExtendedTooltip}
            onClick={() => applyPreset("extended")}
          >
            {strings.settings.fileAssociationsPresetExtended}
          </button>
          <button
            type="button"
            className={presetButtonClass(isAllPreset)}
            aria-pressed={isAllPreset}
            data-tooltip={strings.settings.fileAssociationsPresetAllTooltip}
            onClick={() => applyPreset("all")}
          >
            {strings.settings.fileAssociationsPresetAll}
          </button>
          <button
            type="button"
            className={presetButtonClass(isNonePreset)}
            aria-pressed={isNonePreset}
            data-tooltip={strings.settings.fileAssociationsPresetNoneTooltip}
            onClick={() => applyPreset("none")}
          >
            {strings.settings.fileAssociationsPresetNone}
          </button>
          <button
            type="button"
            className="inline-flex size-7 shrink-0 items-center justify-center rounded-[6px] border border-line bg-control text-fg-secondary hover:bg-control-hover hover:text-fg cursor-pointer"
            aria-label={strings.settings.fileAssociationsRefresh}
            data-tooltip={strings.settings.fileAssociationsRefresh}
            onClick={onRefreshStatus}
          >
            <RefreshCw className="size-3.5" />
          </button>
        </div>
      </div>

      <div className="grid grid-cols-[repeat(auto-fill,minmax(168px,1fr))] gap-1.5">
        {visibleCommon.length > 0 ? (
          visibleCommon
        ) : (
          <p className="col-span-full py-1.5 text-xs text-fg-muted">
            {strings.settings.fileAssociationsEmptyPending}
          </p>
        )}
      </div>

      {!effectiveFilterPending ? (
        <>
          <button
            type="button"
            aria-expanded={showMore}
            onClick={() => setShowMore((prev) => !prev)}
            className="inline-flex items-center gap-1.5 self-start rounded-[5px] px-1.5 py-0.5 text-xs font-medium text-fg-secondary hover:bg-control hover:text-fg cursor-pointer"
          >
            <ChevronRight
              className={`size-3.5 transition-transform duration-150 ${
                showMore ? "rotate-90" : ""
              }`}
            />
            <span>
              {strings.settings.fileAssociationsMoreFormats(
                unixItems.length + comicsItems.length + rareItems.length,
              )}
            </span>
            {extraSelectedCount > 0 && (
              <span className="rounded-full bg-[color-mix(in_srgb,var(--color-accent-fill)_18%,transparent)] px-1.5 py-px text-[10.5px] font-medium tabular-nums text-accent">
                {strings.settings.fileAssociationsExtraSelected(extraSelectedCount)}
              </span>
            )}
          </button>

          {showMore && renderExtraGroups(true)}
        </>
      ) : (
        hasVisibleExtras && renderExtraGroups(false)
      )}

      <div className="flex flex-wrap items-center justify-between gap-2.5 border-t border-line-soft pt-3">
        <span className="flex-[1_1_220px] text-xs text-fg-muted">{footerText}</span>
        <span
          className="inline-flex"
          data-tooltip={
            openDefaultAppsDisabled ? strings.settings.openDefaultAppsDisabledHint : undefined
          }
        >
          <Button
            variant="secondary"
            size="sm"
            disabled={openDefaultAppsDisabled}
            onClick={onOpenDefaultApps}
          >
            <ExternalLink className="size-3.5" />
            {strings.settings.openDefaultApps}
          </Button>
        </span>
      </div>
    </div>
  );
}
