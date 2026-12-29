import React, { useEffect, useLayoutEffect, useRef, useState } from "react";
import { Check } from "lucide-react";

export type ContextMenuEntry =
  | {
      kind?: "action";
      id: string;
      label: string;
      sublabel?: string;
      icon?: React.ReactNode;
      shortcut?: string;
      checked?: boolean;
      danger?: boolean;
      disabled?: boolean;
      keepOpen?: boolean;
      onSelect: () => void;
    }
  | {
      kind: "pills";
      id: string;
      label: string;
      options: {
        id: string;
        label: string;
        active: boolean;
        onSelect: () => void;
      }[];
    }
  | {
      kind: "header";
      id: string;
      label: string;
    }
  | {
      kind: "divider";
      id: string;
    };

interface ContextMenuProps {
  x: number;
  y: number;
  entries: ContextMenuEntry[];
  onClose: () => void;
  onPointerPresenceChange?: (inside: boolean) => void;
}

export const ContextMenu: React.FC<ContextMenuProps> = ({
  x,
  y,
  entries,
  onClose,
  onPointerPresenceChange,
}) => {
  const menuRef = useRef<HTMLDivElement | null>(null);
  const [pos, setPos] = useState<{ left: number; top: number }>({
    left: x,
    top: y,
  });

  useLayoutEffect(() => {
    const el = menuRef.current;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    const pad = 12;
    const maxLeft = Math.max(pad, window.innerWidth - rect.width - pad);
    const maxTop = Math.max(pad, window.innerHeight - rect.height - pad);
    setPos({
      left: Math.min(Math.max(pad, x), maxLeft),
      top: Math.min(Math.max(pad, y), maxTop),
    });
  }, [x, y, entries.length]);

  useEffect(() => {
    const onPointerDown = (e: PointerEvent) => {
      if (menuRef.current && !menuRef.current.contains(e.target as Node)) {
        onClose();
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        onClose();
      }
    };
    const onBlur = () => onClose();
    const onWindowScroll = (e: Event) => {
      if (
        menuRef.current &&
        e.target instanceof Node &&
        menuRef.current.contains(e.target)
      ) {
        return;
      }
      onClose();
    };

    window.addEventListener("pointerdown", onPointerDown, true);
    window.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("scroll", onWindowScroll, true);
    window.addEventListener("blur", onBlur);
    return () => {
      window.removeEventListener("pointerdown", onPointerDown, true);
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("scroll", onWindowScroll, true);
      window.removeEventListener("blur", onBlur);
      onPointerPresenceChange?.(false);
    };
  }, [onClose, onPointerPresenceChange]);

  return (
    <div
      ref={menuRef}
      style={{ left: `${pos.left}px`, top: `${pos.top}px` }}
      onClick={(e) => e.stopPropagation()}
      onDoubleClick={(e) => e.stopPropagation()}
      onContextMenu={(e) => {
        e.preventDefault();
        e.stopPropagation();
      }}
      onMouseEnter={() => onPointerPresenceChange?.(true)}
      onMouseLeave={() => onPointerPresenceChange?.(false)}
      className="fixed z-[80] min-w-[244px] max-w-[300px] select-none rounded-xl border border-white/[0.1] bg-[#141419]/94 p-1.5 text-xs text-zinc-200 shadow-[0_22px_56px_rgba(0,0,0,0.78)] backdrop-blur-2xl"
    >
      {entries.map((entry) => {
        if (entry.kind === "divider") {
          return (
            <div
              key={entry.id}
              className="my-1 border-t border-white/[0.07]"
            />
          );
        }

        if (entry.kind === "header") {
          return (
            <div
              key={entry.id}
              className="px-2.5 pt-1.5 pb-1 text-[10.5px] font-medium tracking-wide text-zinc-500"
            >
              {entry.label}
            </div>
          );
        }

        if (entry.kind === "pills") {
          return (
            <div key={entry.id} className="px-2.5 py-1.5">
              <div className="mb-1.5 text-[10.5px] text-zinc-500">
                {entry.label}
              </div>
              <div className="flex flex-wrap gap-1 rounded-lg bg-black/40 p-0.5">
                {entry.options.map((opt) => (
                  <button
                    key={opt.id}
                    type="button"
                    onClick={() => opt.onSelect()}
                    className={`flex-1 rounded-md px-2 py-1 text-[11px] font-medium tabular-nums transition-colors ${
                      opt.active
                        ? "bg-white text-zinc-950"
                        : "text-zinc-400 hover:bg-white/[0.07] hover:text-zinc-100"
                    }`}
                  >
                    {opt.label}
                  </button>
                ))}
              </div>
            </div>
          );
        }

        return (
          <button
            key={entry.id}
            type="button"
            disabled={entry.disabled}
            onClick={() => {
              if (entry.disabled) return;
              entry.onSelect();
              if (!entry.keepOpen) {
                onClose();
              }
            }}
            className={`flex w-full items-center justify-between gap-3 rounded-lg px-2.5 py-1.75 text-left transition-colors disabled:opacity-40 ${
              entry.danger
                ? "text-rose-300 hover:bg-rose-500/15 hover:text-rose-200"
                : "text-zinc-200 hover:bg-white/[0.09] hover:text-white"
            }`}
          >
            <div className="flex min-w-0 items-center gap-2.5">
              {entry.icon && (
                <span className="flex h-3.5 w-3.5 flex-shrink-0 items-center justify-center text-zinc-400">
                  {entry.icon}
                </span>
              )}
              <div className="min-w-0">
                <div className="truncate font-medium">{entry.label}</div>
                {entry.sublabel && (
                  <div className="truncate text-[10.5px] text-zinc-500">
                    {entry.sublabel}
                  </div>
                )}
              </div>
            </div>

            <div className="flex flex-shrink-0 items-center gap-1.5">
              {entry.checked && (
                <Check className="h-3.5 w-3.5 text-white" />
              )}
              {entry.shortcut && (
                <kbd className="rounded bg-white/[0.06] px-1.5 py-0.5 font-sans text-[10px] text-zinc-400">
                  {entry.shortcut}
                </kbd>
              )}
            </div>
          </button>
        );
      })}
    </div>
  );
};
