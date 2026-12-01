"use client";

/**
 * shadcn's Select, on Base UI (no Radix), made this app's: one value chosen from a
 * short list, in place of a native `<select>`.
 *
 * ```tsx
 * <Select value={speed} onValueChange={setSpeed} items={SPEEDS}>
 *   <SelectTrigger aria-label="Speed" variant="ghost"><SelectValue /></SelectTrigger>
 *   <SelectContent>{SPEEDS.map((s) => <SelectItem key={s.value} value={s.value}>{s.label}</SelectItem>)}</SelectContent>
 * </Select>
 * ```
 *
 * `items` ({ value, label }[]) lets the trigger show a value's label. The arrows,
 * Home and End, typing a label's first letters, Enter and Escape all work as in a
 * native select. Opened from the keyboard it appears at once.
 */

import { Select as Base } from "@base-ui/react/select";
import { clsx } from "clsx";
import {
  type ComponentProps,
  createContext,
  type ReactNode,
  useContext,
  useRef,
} from "react";
import { ArrowDown2Icon } from "../icons/bulk/arrow-down-2";
import { CheckIcon } from "../icons/bulk/check";
import {
  DROPDOWN_ITEM,
  DROPDOWN_LABEL,
  DROPDOWN_POPUP,
  DROPDOWN_SEPARATOR,
  FOCUS,
  PRESS,
} from "./styles";

/** Whether the select was last opened from the keyboard, so it can appear at once. */
const Opened = createContext<{ current: boolean } | null>(null);

/** The whole select: holds the value. Give it `items` so the trigger shows labels. */
export function Select<Value, Multiple extends boolean | undefined = false>(
  props: Base.Root.Props<Value, Multiple>,
) {
  const byKeyboard = useRef(false);
  return (
    <Opened.Provider value={byKeyboard}>
      <Base.Root<Value, Multiple> {...props} />
    </Opened.Provider>
  );
}

/**
 * How a trigger looks where it sits:
 * - `field`: a form's field, full width, as a text input looks.
 * - `pill`: a toolbar's filter, a grey pill.
 * - `inline`: a word in a sentence that can be changed.
 * - `ghost`: a quiet button that shades under the pointer, as the playback speed.
 * - `compact`: a small field in a dense inspector, as the Scene's.
 */
export type SelectVariant = "field" | "pill" | "inline" | "ghost" | "compact";

const TRIGGER: Record<SelectVariant, string> = {
  field:
    "h-8 w-full min-w-0 rounded-lg bg-zinc-100 pr-2 pl-2.5 text-[13px] text-zinc-900 hover:bg-zinc-200/60",
  pill: "h-7 min-w-0 rounded-full bg-zinc-100 pr-2 pl-2.5 text-[13px] text-zinc-700 hover:bg-zinc-200/60",
  inline:
    "min-w-0 rounded-md bg-zinc-100 py-0.5 pr-1 pl-1.5 text-[13px] text-zinc-900 hover:bg-zinc-200/60",
  ghost:
    "relative h-7 rounded-full px-2 text-[13px] text-zinc-700 after:absolute after:inset-x-0 after:-inset-y-1.5 hover:bg-zinc-100 data-popup-open:bg-zinc-100",
  compact:
    "h-6 min-w-0 rounded-md bg-zinc-50 pr-1 pl-1.5 text-[12px] text-zinc-900 hover:bg-zinc-100",
};

/** The button that shows the value and opens the list. */
export function SelectTrigger({
  variant = "field",
  className,
  children,
  onKeyDown,
  onPointerDown,
  ...props
}: Omit<ComponentProps<typeof Base.Trigger>, "className"> & {
  variant?: SelectVariant;
  className?: string;
}) {
  const byKeyboard = useContext(Opened);
  return (
    <Base.Trigger
      {...props}
      onKeyDown={(event) => {
        if (byKeyboard) byKeyboard.current = true;
        onKeyDown?.(event);
      }}
      onPointerDown={(event) => {
        if (byKeyboard) byKeyboard.current = false;
        onPointerDown?.(event);
      }}
      className={clsx(
        "flex shrink-0 cursor-default items-center justify-between gap-1 text-left tracking-tight whitespace-nowrap select-none data-disabled:pointer-events-none data-disabled:opacity-40",
        TRIGGER[variant],
        PRESS,
        FOCUS,
        className,
      )}
    >
      {children}
      <Base.Icon className="flex shrink-0 text-zinc-400">
        <ArrowDown2Icon className="size-3.5" />
      </Base.Icon>
    </Base.Trigger>
  );
}

/** The value chosen, as its label; `placeholder` while there is none. */
export function SelectValue({
  className,
  ...props
}: Omit<ComponentProps<typeof Base.Value>, "className"> & {
  className?: string;
}) {
  return (
    <Base.Value
      {...props}
      className={clsx(
        "min-w-0 flex-1 truncate data-placeholder:text-zinc-400",
        className,
      )}
    />
  );
}

/**
 * The list, under its trigger. `alignItemWithTrigger` (on by default, as a native
 * select on macOS) lays the chosen row over the trigger; off, the list drops below.
 */
export function SelectContent({
  children,
  className,
  side = "bottom",
  align = "start",
  sideOffset = 4,
  alignItemWithTrigger = true,
  ...props
}: Omit<ComponentProps<typeof Base.Popup>, "className"> & {
  className?: string;
} & Pick<
    ComponentProps<typeof Base.Positioner>,
    "side" | "align" | "sideOffset" | "alignItemWithTrigger"
  >) {
  const byKeyboard = useContext(Opened);
  return (
    <Base.Portal>
      <Base.Positioner
        side={side}
        align={align}
        sideOffset={sideOffset}
        alignItemWithTrigger={alignItemWithTrigger}
        collisionPadding={8}
        className="isolate z-50 outline-none"
      >
        <Base.Popup
          {...props}
          // Read when the list opens, after the key or press that opened it.
          className={() =>
            clsx(
              DROPDOWN_POPUP,
              "scroll-py-1",
              byKeyboard?.current && "transition-none!",
              className,
            )
          }
        >
          <Base.ScrollUpArrow className="sticky top-0 z-10 flex h-5 w-full cursor-default items-center justify-center bg-white text-zinc-400">
            <ArrowDown2Icon className="size-3 rotate-180" />
          </Base.ScrollUpArrow>
          <Base.List>{children}</Base.List>
          <Base.ScrollDownArrow className="sticky bottom-0 z-10 flex h-5 w-full cursor-default items-center justify-center bg-white text-zinc-400">
            <ArrowDown2Icon className="size-3" />
          </Base.ScrollDownArrow>
        </Base.Popup>
      </Base.Positioner>
    </Base.Portal>
  );
}

/** One choice: its label, and a tick when it is the value. */
export function SelectItem({
  children,
  className,
  ...props
}: Omit<ComponentProps<typeof Base.Item>, "className" | "children"> & {
  className?: string;
  children?: ReactNode;
}) {
  return (
    <Base.Item {...props} className={clsx(DROPDOWN_ITEM, "pr-7", className)}>
      <Base.ItemText className="min-w-0 flex-1 truncate">
        {children}
      </Base.ItemText>
      <Base.ItemIndicator className="absolute right-2 flex text-indigo-500">
        <CheckIcon className="size-3.5" />
      </Base.ItemIndicator>
    </Base.Item>
  );
}

/** Choices kept together under a `SelectLabel`. */
export function SelectGroup(props: ComponentProps<typeof Base.Group>) {
  return <Base.Group {...props} />;
}

/** A quiet heading over a group. */
export function SelectLabel({
  className,
  ...props
}: Omit<ComponentProps<typeof Base.GroupLabel>, "className"> & {
  className?: string;
}) {
  return (
    <Base.GroupLabel {...props} className={clsx(DROPDOWN_LABEL, className)} />
  );
}

/** A hairline between groups. */
export function SelectSeparator({
  className,
  ...props
}: Omit<ComponentProps<typeof Base.Separator>, "className"> & {
  className?: string;
}) {
  return (
    <Base.Separator
      {...props}
      className={clsx(DROPDOWN_SEPARATOR, className)}
    />
  );
}
