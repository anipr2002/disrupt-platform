"use client";

import { clsx } from "clsx";
import type { RangeAction, RangeActionId } from "@/lib/timeline/range-actions";
import { ArrowDown2Icon } from "../icons/bulk/arrow-down-2";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuShortcut,
  DropdownMenuTrigger,
} from "../ui/dropdown-menu";
import { HAIRLINE, PILL_BUTTON } from "../ui/styles";

/**
 * The range's menu: what `actions` lists, each line doing what `onAction` does with its
 * id. Each line's test id is `${testId}-${id}`, the button's `${testId}-menu`.
 */
export function RangeMenu({
  actions,
  onAction,
  testId,
  side = "top",
}: {
  actions: readonly RangeAction[];
  onAction: (id: RangeActionId) => void;
  testId: string;
  side?: "top" | "bottom";
}) {
  return (
    <DropdownMenu>
      {/* Named in words, not a bare ⋮, so what can be done with a range is found
        without knowing where to look (the owner's ask, 2026-12-09). */}
      <DropdownMenuTrigger
        data-testid={`${testId}-menu`}
        title="What to do with the range: zoom, copy, mark, export, ask"
        className={clsx(
          PILL_BUTTON,
          HAIRLINE,
          "h-6 shrink-0 gap-1 pr-1.5 pl-2.5 text-xs font-medium text-zinc-700 hover:bg-zinc-50 hover:text-zinc-900 data-popup-open:bg-zinc-50",
        )}
      >
        Actions
        <ArrowDown2Icon aria-hidden className="size-3 text-zinc-400" />
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" side={side}>
        {actions.map((action) => (
          <DropdownMenuItem
            key={action.id}
            data-testid={`${testId}-${action.id}`}
            onClick={() => onAction(action.id)}
          >
            {action.label}
            {action.shortcut && (
              <DropdownMenuShortcut>{action.shortcut}</DropdownMenuShortcut>
            )}
          </DropdownMenuItem>
        ))}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
