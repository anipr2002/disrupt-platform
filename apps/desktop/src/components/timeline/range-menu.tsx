"use client";

import type { RangeAction, RangeActionId } from "@/lib/timeline/range-actions";
import { MoreIcon } from "../icons/bulk/more";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuShortcut,
  DropdownMenuTrigger,
} from "../ui/dropdown-menu";
import { ICON_BUTTON } from "../ui/styles";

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
      <DropdownMenuTrigger
        data-testid={`${testId}-menu`}
        aria-label="What to do with the range"
        className={ICON_BUTTON}
      >
        <MoreIcon className="size-4" />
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
