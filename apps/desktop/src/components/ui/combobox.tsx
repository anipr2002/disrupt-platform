"use client";

/**
 * shadcn's Combobox, on Base UI (no Radix), made this app's: a choice among many,
 * found by typing, such as a topic or a frame.
 *
 * Two kinds, drawn the same:
 * - `Combobox`: the value must be one of `items` (Base UI's Combobox).
 * - `Autocomplete`: the value is the text typed, and `items` are suggestions for it,
 *   as a topic not published yet can still be named (Base UI's Autocomplete).
 *
 * ```tsx
 * <Autocomplete items={topicNames} value={topic} onValueChange={setTopic} openOnInputClick>
 *   <ComboboxInput aria-label="Topic" placeholder="/topic" />
 *   <ComboboxContent>
 *     <ComboboxEmpty>No topic matches.</ComboboxEmpty>
 *     <AutocompleteList>{(name: string) => <AutocompleteItem key={name} value={name}>{name}</AutocompleteItem>}</AutocompleteList>
 *   </ComboboxContent>
 * </Autocomplete>
 * ```
 *
 * The list filters as one types; the arrows, Home and End, Enter and Escape work.
 * It opens as one types, so it appears at once.
 */

import { Autocomplete as BaseAutocomplete } from "@base-ui/react/autocomplete";
import { Combobox as Base } from "@base-ui/react/combobox";
import { clsx } from "clsx";
import type { ComponentProps, ReactNode } from "react";
import { ArrowDown2Icon } from "../icons/bulk/arrow-down-2";
import { CheckIcon } from "../icons/bulk/check";
import {
  DROPDOWN_ITEM,
  DROPDOWN_LABEL,
  DROPDOWN_POPUP,
  DROPDOWN_SEPARATOR,
  FOCUS,
} from "./styles";

type Classed<T> = Omit<T, "className"> & { className?: string };

/** A value chosen from `items`, found by typing. */
export const Combobox = Base.Root;

/** A text typed, with `items` suggested for it as one types. */
export const Autocomplete = BaseAutocomplete.Root;

/** How a field looks: a form's (`field`), or a toolbar's grey pill (`pill`). */
export type ComboboxVariant = "field" | "pill";

const INPUT: Record<ComboboxVariant, string> = {
  field: "h-8 rounded-lg",
  pill: "h-7 rounded-full",
};

/**
 * The text field. `trigger` adds the arrow at its right that opens the whole list,
 * as a select's; leave it off where the field is only typed into.
 */
export function ComboboxInput({
  className,
  variant = "field",
  trigger = true,
  ...props
}: Classed<ComponentProps<typeof Base.Input>> & {
  variant?: ComboboxVariant;
  trigger?: boolean;
}) {
  return (
    <div
      className={clsx("relative flex w-full min-w-0 items-center", className)}
    >
      <Base.Input
        {...props}
        className={clsx(
          "w-full min-w-0 bg-zinc-100 pl-2.5 text-[13px] tracking-tight text-zinc-900 placeholder:text-zinc-400",
          trigger ? "pr-7" : "pr-2.5",
          INPUT[variant],
          FOCUS,
        )}
      />
      {trigger && (
        <Base.Trigger
          aria-label="Show all"
          className="absolute right-1 grid size-6 place-items-center rounded-md text-zinc-400 hover:text-zinc-700"
        >
          <ArrowDown2Icon className="size-3.5" />
        </Base.Trigger>
      )}
    </div>
  );
}

/** The list, under the field, flipped above it where the window has no room. */
export function ComboboxContent({
  className,
  side = "bottom",
  align = "start",
  sideOffset = 4,
  ...props
}: Classed<ComponentProps<typeof Base.Popup>> &
  Pick<
    ComponentProps<typeof Base.Positioner>,
    "side" | "align" | "sideOffset"
  >) {
  return (
    <Base.Portal>
      <Base.Positioner
        side={side}
        align={align}
        sideOffset={sideOffset}
        collisionPadding={8}
        className="isolate z-50 outline-none"
      >
        <Base.Popup
          {...props}
          // Opened by typing: it appears at once.
          className={clsx(
            DROPDOWN_POPUP,
            "scroll-py-1 transition-none empty:hidden",
            className,
          )}
        />
      </Base.Positioner>
    </Base.Portal>
  );
}

/** The rows, from `items` as filtered by what is typed: give it a function of one item. */
export function ComboboxList(props: ComponentProps<typeof Base.List>) {
  return <Base.List {...props} />;
}

/** What shows when nothing matches. Empty while something does. */
export function ComboboxEmpty({
  className,
  ...props
}: Classed<ComponentProps<typeof Base.Empty>>) {
  return (
    <Base.Empty
      {...props}
      className={clsx(
        "px-2.5 py-1.5 text-zinc-400 empty:m-0 empty:p-0",
        className,
      )}
    />
  );
}

/** One row of a `Combobox`: ticked and indigo while it is the value. */
export function ComboboxItem({
  className,
  children,
  ...props
}: Classed<ComponentProps<typeof Base.Item>> & { children?: ReactNode }) {
  return (
    <Base.Item {...props} className={clsx(DROPDOWN_ITEM, "pr-7", className)}>
      <span className="min-w-0 flex-1 truncate">{children}</span>
      <Base.ItemIndicator className="absolute right-2 flex text-indigo-500">
        <CheckIcon className="size-3.5" />
      </Base.ItemIndicator>
    </Base.Item>
  );
}

/** The rows of an `Autocomplete`. */
export const AutocompleteList = BaseAutocomplete.List;

/** One suggestion of an `Autocomplete`. */
export function AutocompleteItem({
  className,
  ...props
}: Classed<ComponentProps<typeof BaseAutocomplete.Item>>) {
  return (
    <BaseAutocomplete.Item
      {...props}
      className={clsx(DROPDOWN_ITEM, className)}
    />
  );
}

/** Rows kept together under a `ComboboxLabel`. */
export const ComboboxGroup = Base.Group;

/** The rows of one group, from the group's own items. */
export const ComboboxCollection = Base.Collection;

/** A quiet heading over a group. */
export function ComboboxLabel({
  className,
  ...props
}: Classed<ComponentProps<typeof Base.GroupLabel>>) {
  return (
    <Base.GroupLabel {...props} className={clsx(DROPDOWN_LABEL, className)} />
  );
}

/** A hairline between groups. */
export function ComboboxSeparator({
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
