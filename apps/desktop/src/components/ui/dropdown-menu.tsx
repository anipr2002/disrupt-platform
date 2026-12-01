"use client";

/**
 * shadcn's DropdownMenu, on Base UI's Menu (no Radix), made this app's: a button that
 * opens a list of actions, or of settings ticked or chosen one of.
 *
 * ```tsx
 * <DropdownMenu>
 *   <DropdownMenuTrigger aria-label="Panel menu" className={ICON_BUTTON}>…</DropdownMenuTrigger>
 *   <DropdownMenuContent>
 *     <DropdownMenuItem onClick={split}>Split right<DropdownMenuShortcut>⌘D</DropdownMenuShortcut></DropdownMenuItem>
 *     <DropdownMenuSeparator />
 *     <DropdownMenuItem onClick={remove}>Remove</DropdownMenuItem>
 *   </DropdownMenuContent>
 * </DropdownMenu>
 * ```
 *
 * The arrows, Home and End, typing a row's first letters, Enter and Escape work; a
 * submenu opens with the right arrow. Opened from the keyboard it appears at once
 * (Base UI sets `data-instant`).
 */

import { Menu as Base } from "@base-ui/react/menu";
import { clsx } from "clsx";
import type { ComponentProps, ReactNode } from "react";
import { ArrowRight2Icon } from "../icons/bulk/arrow-right-2";
import { CheckIcon } from "../icons/bulk/check";
import {
  DROPDOWN_ITEM,
  DROPDOWN_LABEL,
  DROPDOWN_POPUP,
  DROPDOWN_SEPARATOR,
} from "./styles";

type Classed<T> = Omit<T, "className"> & { className?: string };

/** The whole menu: holds whether it is open. */
export function DropdownMenu(props: ComponentProps<typeof Base.Root>) {
  return <Base.Root {...props} />;
}

/**
 * The button that opens the menu. It is unstyled, so it looks like whatever button it
 * replaces: give it the app's `ICON_BUTTON` or `PILL_BUTTON`.
 */
export function DropdownMenuTrigger(
  props: ComponentProps<typeof Base.Trigger>,
) {
  return <Base.Trigger {...props} />;
}

/** The list, under its trigger, flipped above or beside it where the window has no room. */
export function DropdownMenuContent({
  className,
  side = "bottom",
  align = "start",
  sideOffset = 4,
  alignOffset,
  anchor,
  ...props
}: Classed<ComponentProps<typeof Base.Popup>> &
  Pick<
    ComponentProps<typeof Base.Positioner>,
    "side" | "align" | "sideOffset" | "alignOffset" | "anchor"
  >) {
  return (
    <Base.Portal>
      <Base.Positioner
        side={side}
        align={align}
        sideOffset={sideOffset}
        alignOffset={alignOffset}
        anchor={anchor}
        collisionPadding={8}
        className="isolate z-50 outline-none"
      >
        <Base.Popup
          {...props}
          className={clsx(DROPDOWN_POPUP, "min-w-40", className)}
        />
      </Base.Positioner>
    </Base.Portal>
  );
}

/** An action. `variant="danger"` for one that cannot be taken back, in red. */
export function DropdownMenuItem({
  className,
  variant,
  ...props
}: Classed<ComponentProps<typeof Base.Item>> & { variant?: "danger" }) {
  return (
    <Base.Item
      {...props}
      className={clsx(
        DROPDOWN_ITEM,
        variant === "danger" &&
          "text-red-600 data-highlighted:bg-red-50 data-highlighted:text-red-700",
        className,
      )}
    />
  );
}

/** The keys that do the same as a row, at its right. */
export function DropdownMenuShortcut({
  className,
  ...props
}: ComponentProps<"kbd">) {
  return (
    <kbd
      {...props}
      className={clsx(
        "ml-auto pl-4 font-sans text-[12px] tracking-normal text-zinc-400",
        className,
      )}
    />
  );
}

/** A setting turned on or off; ticked while on. */
export function DropdownMenuCheckboxItem({
  className,
  children,
  ...props
}: Classed<ComponentProps<typeof Base.CheckboxItem>> & {
  children?: ReactNode;
}) {
  return (
    <Base.CheckboxItem
      {...props}
      className={clsx(DROPDOWN_ITEM, "pr-7", className)}
    >
      {children}
      <Base.CheckboxItemIndicator className="absolute right-2 flex text-indigo-500">
        <CheckIcon className="size-3.5" />
      </Base.CheckboxItemIndicator>
    </Base.CheckboxItem>
  );
}

/** Rows of which one is chosen. */
export function DropdownMenuRadioGroup(
  props: ComponentProps<typeof Base.RadioGroup>,
) {
  return <Base.RadioGroup {...props} />;
}

/** One of a `DropdownMenuRadioGroup`; ticked and indigo while chosen. */
export function DropdownMenuRadioItem({
  className,
  children,
  ...props
}: Classed<ComponentProps<typeof Base.RadioItem>> & {
  children?: ReactNode;
}) {
  return (
    <Base.RadioItem
      {...props}
      className={clsx(
        DROPDOWN_ITEM,
        "pr-7 data-checked:text-indigo-600",
        className,
      )}
    >
      {children}
      <Base.RadioItemIndicator className="absolute right-2 flex text-indigo-500">
        <CheckIcon className="size-3.5" />
      </Base.RadioItemIndicator>
    </Base.RadioItem>
  );
}

/** Rows kept together, under a `DropdownMenuLabel`. */
export function DropdownMenuGroup(props: ComponentProps<typeof Base.Group>) {
  return <Base.Group {...props} />;
}

/** A quiet heading over a group. */
export function DropdownMenuLabel({
  className,
  ...props
}: Classed<ComponentProps<typeof Base.GroupLabel>>) {
  return (
    <Base.GroupLabel {...props} className={clsx(DROPDOWN_LABEL, className)} />
  );
}

/** A hairline between groups. */
export function DropdownMenuSeparator({
  className,
  ...props
}: Classed<ComponentProps<typeof Base.Separator>>) {
  return (
    <Base.Separator
      {...props}
      className={clsx(DROPDOWN_SEPARATOR, className)}
    />
  );
}

/** A menu within the menu. */
export function DropdownMenuSub(
  props: ComponentProps<typeof Base.SubmenuRoot>,
) {
  return <Base.SubmenuRoot {...props} />;
}

/** The row that opens a submenu, with an arrow at its right. */
export function DropdownMenuSubTrigger({
  className,
  children,
  ...props
}: Classed<ComponentProps<typeof Base.SubmenuTrigger>> & {
  children?: ReactNode;
}) {
  return (
    <Base.SubmenuTrigger
      {...props}
      className={clsx(DROPDOWN_ITEM, "data-popup-open:bg-zinc-100", className)}
    >
      {children}
      <ArrowRight2Icon className="ml-auto size-3.5 text-zinc-400" />
    </Base.SubmenuTrigger>
  );
}

/** A submenu's list, beside the row that opened it. */
export function DropdownMenuSubContent({
  side = "right",
  align = "start",
  sideOffset = 2,
  alignOffset = -4,
  ...props
}: ComponentProps<typeof DropdownMenuContent>) {
  return (
    <DropdownMenuContent
      side={side}
      align={align}
      sideOffset={sideOffset}
      alignOffset={alignOffset}
      {...props}
    />
  );
}
