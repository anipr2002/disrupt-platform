"use client";

import { clsx } from "clsx";
import { useRef, useState } from "react";
import { type Dashboard, LONGEST_NAME } from "@/lib/dashboard/layout";
import { ArrowDown2Icon } from "../icons/bulk/arrow-down-2";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from "../ui/dropdown-menu";
import { FOCUS, HAIRLINE, PILL_BUTTON } from "../ui/styles";

/**
 * The machine's dashboards, the one shown named on its button: switch to another, make
 * a new one, and rename, copy or delete the one shown; where given, open a Foxglove
 * layout as a new one and save the one shown as one. Renaming turns the button into
 * the name to type, in place; deleting asks once more, in a submenu.
 */
export function DashboardSwitcher({
  dashboards,
  shown,
  onShow,
  onNew,
  onRename,
  onDuplicate,
  onDelete,
  onImport,
  onExport,
}: {
  dashboards: readonly Dashboard[];
  shown: Dashboard | null;
  onShow: (id: string) => void;
  onNew: () => void;
  onRename: (name: string) => void;
  onDuplicate: () => void;
  onDelete: () => void;
  /** Opens a Foxglove layout file as a new dashboard. */
  onImport?: () => void;
  /** Saves the dashboard shown as a Foxglove layout file. */
  onExport?: () => void;
}) {
  const [renaming, setRenaming] = useState(false);
  const [name, setName] = useState("");
  // Rename is chosen in the menu, but the field takes the button's place only once the
  // menu has shut and given focus back, or the field would lose it at once.
  const renameNext = useRef(false);
  // Nor may the menu hand focus back to where it was once the field has it.
  const keepFocus = useRef(false);

  if (renaming && shown) {
    const keep = () => {
      const trimmed = name.trim();
      if (trimmed && trimmed !== shown.name) onRename(trimmed);
      setRenaming(false);
    };
    return (
      <form
        className="flex min-w-0"
        onSubmit={(event) => {
          event.preventDefault();
          keep();
        }}
      >
        <input
          // biome-ignore lint/a11y/noAutofocus: asked for by choosing Rename
          autoFocus
          aria-label="Dashboard name"
          value={name}
          maxLength={LONGEST_NAME}
          onChange={(event) => setName(event.target.value)}
          onFocus={(event) => event.currentTarget.select()}
          onBlur={keep}
          onKeyDown={(event) => {
            if (event.key === "Escape") {
              event.preventDefault();
              event.stopPropagation();
              setRenaming(false);
            }
          }}
          className={clsx(
            "h-7 w-48 min-w-0 rounded-full bg-white px-3 text-[13px] font-medium tracking-tight text-zinc-900",
            HAIRLINE,
            FOCUS,
          )}
        />
      </form>
    );
  }

  return (
    <DropdownMenu
      onOpenChange={(open) => {
        if (open) keepFocus.current = false;
      }}
      onOpenChangeComplete={(open) => {
        if (!open && renameNext.current) {
          renameNext.current = false;
          setRenaming(true);
        }
      }}
    >
      <DropdownMenuTrigger
        data-testid="dashboard-switcher"
        className={clsx(
          PILL_BUTTON,
          HAIRLINE,
          // Its name is cut before the bar's other controls are crowded (`live-page.tsx`).
          "min-w-0 shrink! gap-1.5 pr-2 pl-3 font-medium text-zinc-900 hover:bg-zinc-50 data-popup-open:bg-zinc-50",
        )}
      >
        <span className="truncate">{shown?.name ?? "Dashboards"}</span>
        <ArrowDown2Icon aria-hidden className="size-3.5 text-zinc-400" />
      </DropdownMenuTrigger>
      <DropdownMenuContent
        data-testid="dashboard-list"
        className="w-64"
        finalFocus={() => !keepFocus.current}
      >
        <DropdownMenuRadioGroup
          value={shown?.id ?? null}
          onValueChange={(id: string) => onShow(id)}
        >
          {dashboards.map((dashboard) => (
            <DropdownMenuRadioItem
              key={dashboard.id}
              value={dashboard.id}
              label={dashboard.name}
              data-testid="dashboard-choice"
              aria-current={dashboard.id === shown?.id || undefined}
              closeOnClick
            >
              <span className="min-w-0 flex-1 truncate">{dashboard.name}</span>
            </DropdownMenuRadioItem>
          ))}
        </DropdownMenuRadioGroup>
        <DropdownMenuSeparator />
        <DropdownMenuItem data-testid="dashboard-new" onClick={onNew}>
          New dashboard
        </DropdownMenuItem>
        {shown && (
          <>
            <DropdownMenuItem
              onClick={() => {
                setName(shown.name);
                renameNext.current = true;
                keepFocus.current = true;
              }}
            >
              Rename
            </DropdownMenuItem>
            <DropdownMenuItem onClick={onDuplicate}>Duplicate</DropdownMenuItem>
            <DropdownMenuSub>
              <DropdownMenuSubTrigger>Delete</DropdownMenuSubTrigger>
              <DropdownMenuSubContent className="w-56">
                <DropdownMenuItem
                  data-testid="dashboard-delete-confirm"
                  variant="danger"
                  onClick={onDelete}
                >
                  <span className="min-w-0 truncate">Delete {shown.name}</span>
                </DropdownMenuItem>
              </DropdownMenuSubContent>
            </DropdownMenuSub>
          </>
        )}
        {(onImport || (onExport && shown)) && <DropdownMenuSeparator />}
        {onImport && (
          <DropdownMenuItem data-testid="dashboard-import" onClick={onImport}>
            Import Foxglove layout
          </DropdownMenuItem>
        )}
        {onExport && shown && (
          <DropdownMenuItem data-testid="dashboard-export" onClick={onExport}>
            Export as Foxglove layout
          </DropdownMenuItem>
        )}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
