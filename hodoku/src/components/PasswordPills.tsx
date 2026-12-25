import { useEffect, useRef, useState } from "react";
import { X } from "lucide-react";
import { strings } from "../strings";

export interface PasswordPillsProps {
  passwords: string[];
  onChange: (next: string[]) => Promise<boolean>;
}

/** Splits pasted text into non-blank lines while preserving leading/trailing spaces and `#` prefixes. */
function splitPastedPasswords(text: string): string[] {
  return text.split(/\r?\n/).filter((line) => line.trim().length > 0);
}

/** Adds entries at the top in the given order, moving any existing duplicate instead of duplicating. */
function prependUnique(current: string[], additions: string[]): string[] {
  let next = [...current];
  for (let i = additions.length - 1; i >= 0; i -= 1) {
    const entry = additions[i];
    next = [entry, ...next.filter((item) => item !== entry)];
  }
  return next;
}

export function PasswordPills({ passwords, onChange }: PasswordPillsProps) {
  const [draft, setDraft] = useState("");
  const [editingIndex, setEditingIndex] = useState<number | null>(null);
  const [editValue, setEditValue] = useState("");
  const [dragIndex, setDragIndex] = useState<number | null>(null);
  const [dropIndex, setDropIndex] = useState<number | null>(null);
  const [showSaved, setShowSaved] = useState(false);

  const editInputRef = useRef<HTMLInputElement | null>(null);
  const savedTimerRef = useRef<number | null>(null);
  const cancellingEditRef = useRef(false);

  useEffect(() => {
    if (editingIndex !== null && editInputRef.current) {
      editInputRef.current.focus();
      editInputRef.current.select();
    }
  }, [editingIndex]);

  useEffect(() => {
    return () => {
      if (savedTimerRef.current !== null) {
        window.clearTimeout(savedTimerRef.current);
      }
    };
  }, []);

  const commitList = (next: string[]) => {
    void onChange(next).then((ok) => {
      if (!ok) return;
      setShowSaved(true);
      if (savedTimerRef.current !== null) {
        window.clearTimeout(savedTimerRef.current);
      }
      savedTimerRef.current = window.setTimeout(() => {
        setShowSaved(false);
        savedTimerRef.current = null;
      }, 1500);
    });
  };

  const handleAddDraft = () => {
    if (draft.trim().length === 0) {
      setDraft("");
      return;
    }
    const next = prependUnique(passwords, [draft]);
    setDraft("");
    commitList(next);
  };

  const handlePaste = (event: React.ClipboardEvent<HTMLInputElement>) => {
    const text = event.clipboardData.getData("text");
    if (!text || !/\r?\n/.test(text)) return;
    event.preventDefault();
    const additions = splitPastedPasswords(text);
    if (additions.length === 0) return;
    setDraft("");
    commitList(prependUnique(passwords, additions));
  };

  const handleRemove = (index: number) => {
    if (editingIndex === index) {
      setEditingIndex(null);
      setEditValue("");
    }
    const next = passwords.filter((_, idx) => idx !== index);
    commitList(next);
  };

  const startEdit = (index: number) => {
    cancellingEditRef.current = false;
    setEditingIndex(index);
    setEditValue(passwords[index] ?? "");
  };

  const cancelEdit = () => {
    cancellingEditRef.current = true;
    setEditingIndex(null);
    setEditValue("");
  };

  const commitEdit = () => {
    if (cancellingEditRef.current) {
      cancellingEditRef.current = false;
      return;
    }
    if (editingIndex === null) return;
    const index = editingIndex;
    const original = passwords[index];
    setEditingIndex(null);
    setEditValue("");

    // Blank/whitespace-only edits cancel instead of silently deleting.
    if (editValue.trim().length === 0 || editValue === original) {
      return;
    }
    const next = passwords.reduce<string[]>((acc, item, idx) => {
      if (idx === index) {
        acc.push(editValue);
      } else if (item !== editValue) {
        acc.push(item);
      }
      return acc;
    }, []);
    commitList(next);
  };

  const handleDrop = (targetIndex: number) => {
    const sourceIndex = dragIndex;
    setDragIndex(null);
    setDropIndex(null);
    if (sourceIndex === null || sourceIndex === targetIndex) return;
    const next = [...passwords];
    const [moved] = next.splice(sourceIndex, 1);
    next.splice(targetIndex, 0, moved);
    commitList(next);
  };

  return (
    <div className="flex flex-col gap-2.5">
      {passwords.length === 0 ? (
        <p className="text-xs text-fg-muted py-1">{strings.settings.passwordsEmpty}</p>
      ) : (
        <div
          className="flex flex-wrap gap-1.5"
          role="list"
          aria-label={strings.settings.passwordsSection}
        >
          {passwords.map((value, index) => {
            const isEditing = editingIndex === index;
            const isDragging = dragIndex === index;
            const isDropTarget = dropIndex === index && dragIndex !== null && dragIndex !== index;

            if (isEditing) {
              return (
                <div
                  key={`${index}-${value}`}
                  role="listitem"
                  className="inline-flex items-center max-w-full"
                >
                  <input
                    ref={editInputRef}
                    type="text"
                    aria-label={strings.settings.editPasswordLabel}
                    value={editValue}
                    spellCheck={false}
                    onChange={(event) => setEditValue(event.target.value)}
                    onBlur={commitEdit}
                    onKeyDown={(event) => {
                      if (event.key === "Enter") {
                        event.preventDefault();
                        commitEdit();
                      } else if (event.key === "Escape") {
                        event.preventDefault();
                        cancelEdit();
                      }
                    }}
                    className="h-7 rounded-full border border-accent bg-control px-2.5 font-mono text-xs text-fg outline-none ring-2 ring-[var(--color-accent-fill)]/35"
                  />
                </div>
              );
            }

            return (
              <div
                key={`${index}-${value}`}
                role="listitem"
                draggable
                data-tooltip={value}
                onDoubleClick={() => startEdit(index)}
                onMouseDown={(event) => {
                  if (event.button === 1) {
                    event.preventDefault();
                  }
                }}
                onAuxClick={(event) => {
                  if (event.button === 1) {
                    event.preventDefault();
                    handleRemove(index);
                  }
                }}
                onDragStart={(event) => {
                  setDragIndex(index);
                  event.dataTransfer.effectAllowed = "move";
                  event.dataTransfer.setData("text/plain", String(index));
                }}
                onDragEnd={() => {
                  setDragIndex(null);
                  setDropIndex(null);
                }}
                onDragOver={(event) => {
                  event.preventDefault();
                  if (dragIndex !== null && dragIndex !== index) {
                    setDropIndex(index);
                  }
                }}
                onDragLeave={() => {
                  if (dropIndex === index) {
                    setDropIndex(null);
                  }
                }}
                onDrop={(event) => {
                  event.preventDefault();
                  handleDrop(index);
                }}
                className={`group relative inline-flex h-7 max-w-[260px] items-center overflow-hidden rounded-full border px-2.5 font-mono text-xs select-none cursor-grab transition-colors ${
                  isDragging
                    ? "border-accent bg-control opacity-45"
                    : isDropTarget
                      ? "border-accent bg-control-hover ring-1 ring-[var(--color-accent-fill)]"
                      : "border-line bg-control hover:bg-control-hover"
                }`}
              >
                <span className="truncate whitespace-pre text-fg">{value}</span>
                <button
                  type="button"
                  aria-label={strings.settings.removePassword(value)}
                  onMouseDown={(event) => event.stopPropagation()}
                  onClick={(event) => {
                    event.stopPropagation();
                    handleRemove(index);
                  }}
                  className="pointer-events-none absolute inset-y-0 right-0 flex items-center bg-gradient-to-l from-[var(--color-control-hover)] via-[var(--color-control-hover)] to-transparent pl-5 pr-1.5 text-fg-secondary opacity-0 transition-opacity group-hover:pointer-events-auto group-hover:opacity-100 group-focus-within:pointer-events-auto group-focus-within:opacity-100 hover:text-danger cursor-pointer"
                >
                  <X className="size-3" />
                </button>
              </div>
            );
          })}
        </div>
      )}

      <div className="flex items-center gap-2">
        <input
          type="text"
          value={draft}
          spellCheck={false}
          placeholder={strings.settings.addPasswordPlaceholder}
          aria-label={strings.settings.addPasswordPlaceholder}
          onChange={(event) => setDraft(event.target.value)}
          onPaste={handlePaste}
          onKeyDown={(event) => {
            if (event.key === "Enter") {
              event.preventDefault();
              handleAddDraft();
            }
          }}
          className="h-8 flex-1 rounded-[8px] border border-line bg-control px-2.5 font-mono text-xs text-fg outline-none focus:border-accent"
        />
        <span
          aria-live="polite"
          className={`w-12 text-right text-xs font-medium text-success transition-opacity duration-200 ${
            showSaved ? "opacity-100" : "opacity-0"
          }`}
        >
          {strings.settings.passwordsAutosaved}
        </span>
      </div>
    </div>
  );
}
