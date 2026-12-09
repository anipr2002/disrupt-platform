/**
 * The pieces the cards draw the app with, on the app's dark surface (`.stage` turns
 * its greys over, so `bg-white` is a panel a step above the ground and `text-zinc-900`
 * the lightest text): panels with a hairline edge, grey labels with light values,
 * pills, level badges in the log's colours and numbers in the mono face. Sizes are in the card's
 * own pixels: it is drawn at 560 × 560 and scaled to the width it is shown at.
 */

import { clsx } from "clsx";
import type { CSSProperties, ReactNode } from "react";
import { rollTo } from "~/lib/sources";
import { Icon, type IconName } from "../brand/icons";

/** Signal colours, in the app's order (`lib/workbench/palette.ts`). */
export const SERIES = [
  "#6d74f2",
  "#e2701f",
  "#2390d8",
  "#bf8300",
  "#9b59d0",
  "#1fa565",
  "#dc54bb",
  "#e5484d",
] as const;

/** The level of a log entry, looked as the app looks it (`log-look.ts`). */
export const LEVEL = {
  error: {
    badge: "bg-red-50 text-red-700 ring-red-600/15",
    message: "text-red-700",
    row: "bg-red-50/60",
    tick: "#ef4444",
  },
  warn: {
    badge: "bg-amber-50 text-amber-800 ring-amber-600/20",
    message: "text-amber-900",
    row: "",
    tick: "#fbbf24",
  },
  info: {
    badge: "bg-sky-50/70 text-sky-600 ring-sky-500/10",
    message: "text-zinc-900",
    row: "",
    tick: "#7dd3fc",
  },
  debug: {
    badge: "bg-zinc-100 text-zinc-500 ring-zinc-500/10",
    message: "text-zinc-500",
    row: "",
    tick: "#52525b",
  },
} as const;

export type Level = keyof typeof LEVEL;

/** An edge drawn as a shadow: a hairline with a little depth (the app's `HAIRLINE`). */
export const HAIRLINE =
  "shadow-[0_0_0_1px_rgb(255_255_255/0.07),0_1px_2px_rgb(0_0_0/0.3)]";

/**
 * A surface that floats above the page, such as a panel or a popover (the app's
 * `FLOATING`): on the dark ground, a hairline of light round it, a lighter top edge
 * and a deep shadow under it.
 */
export const FLOATING =
  "shadow-[0_0_0_1px_rgb(255_255_255/0.07),inset_0_1px_0_rgb(255_255_255/0.04),0_4px_12px_rgb(0_0_0/0.3),0_16px_40px_rgb(0_0_0/0.35)]";

/**
 * A panel of the dashboard: its kind in grey and what it shows in the bar, as the app
 * titles a panel ("Plot  /wheels/speed"), and the panel's body below.
 */
export function Panel({
  kind,
  title,
  aside,
  className,
  bodyClassName,
  style,
  children,
}: {
  kind?: ReactNode;
  title?: ReactNode;
  aside?: ReactNode;
  className?: string;
  bodyClassName?: string;
  style?: CSSProperties;
  children: ReactNode;
}) {
  return (
    <div
      className={clsx(
        "flex flex-col overflow-hidden rounded-[14px] bg-white",
        FLOATING,
        className,
      )}
      style={style}
    >
      {(kind || title || aside) && (
        <div className="flex h-9 shrink-0 items-center gap-2 px-3.5 text-[12.5px]">
          {kind && <span className="shrink-0 text-zinc-400">{kind}</span>}
          {title && (
            <span className="min-w-0 truncate text-zinc-800">{title}</span>
          )}
          {aside && (
            <span className="ml-auto flex shrink-0 items-center gap-2 text-zinc-400">
              {aside}
            </span>
          )}
        </div>
      )}
      <div className={clsx("relative min-h-0 flex-1", bodyClassName)}>
        {children}
      </div>
    </div>
  );
}

/** A number someone reads off the screen: the mono face, fixed-width digits. */
export function Num({
  className,
  style,
  children,
}: {
  className?: string;
  style?: CSSProperties;
  children: ReactNode;
}) {
  return (
    <span
      className={clsx("font-mono tabular-nums tracking-normal", className)}
      style={style}
    >
      {children}
    </span>
  );
}

/** A small rounded label, grey on grey. */
export function Pill({
  className,
  children,
}: {
  className?: string;
  children: ReactNode;
}) {
  return (
    <span
      className={clsx(
        "inline-flex h-6 items-center gap-1.5 rounded-full bg-zinc-100 px-2.5 text-[11.5px] whitespace-nowrap text-zinc-600",
        className,
      )}
    >
      {children}
    </span>
  );
}

/** A log level as a badge in its own colour, always with its name. */
export function LevelBadge({ level }: { level: Level }) {
  const name = { error: "Error", warn: "Warn", info: "Info", debug: "Debug" };
  return (
    <span
      className={clsx(
        "inline-flex h-[18px] w-[46px] shrink-0 items-center justify-center rounded-full text-[10.5px] font-medium ring-1 ring-inset",
        LEVEL[level].badge,
      )}
    >
      {name[level]}
    </span>
  );
}

/** What is live: a dot in indigo, breathing while it is. */
export function LiveDot({ className }: { className?: string }) {
  return (
    <span
      aria-hidden="true"
      className={clsx(
        "breathe inline-block size-[7px] shrink-0 rounded-full bg-indigo-500",
        className,
      )}
    />
  );
}

/** A button as the app draws one: dark for the one that acts, grey for the rest. */
export function Button({
  primary = false,
  pressed = false,
  icon,
  className,
  children,
}: {
  primary?: boolean;
  pressed?: boolean;
  icon?: IconName;
  className?: string;
  children: ReactNode;
}) {
  return (
    <span
      className={clsx(
        "inline-flex h-8 shrink-0 items-center justify-center gap-1.5 rounded-full px-3.5 text-[12.5px] font-medium whitespace-nowrap transition-[scale,background-color] duration-150 ease-out",
        primary ? "bg-zinc-900 text-white" : "bg-zinc-100 text-zinc-700",
        pressed && "scale-[0.96]",
        className,
      )}
    >
      {icon && <Icon name={icon} className="size-3.5" />}
      {children}
    </span>
  );
}

/** A topic or path in the mono face. */
export function Topic({
  className,
  children,
}: {
  className?: string;
  children: ReactNode;
}) {
  return (
    <span
      className={clsx(
        "font-mono text-[12px] tracking-normal text-zinc-800",
        className,
      )}
    >
      {children}
    </span>
  );
}

/** A field as the app draws one: a grey pill holding what was typed. */
export function Field({
  className,
  focused = false,
  children,
}: {
  className?: string;
  focused?: boolean;
  children: ReactNode;
}) {
  return (
    <span
      className={clsx(
        "flex h-9 min-w-0 items-center rounded-full px-3.5 text-[12.5px] text-zinc-800",
        focused ? "bg-white ring-1 ring-indigo-500/45" : "bg-zinc-100",
        className,
      )}
    >
      {children}
    </span>
  );
}

/** A segmented control: the chosen option a lighter pill on a grey track. */
export function Segmented({
  options,
  chosen,
  className,
}: {
  options: readonly ReactNode[];
  chosen: number;
  className?: string;
}) {
  return (
    <span
      className={clsx(
        "inline-flex h-8 items-center rounded-full bg-zinc-100 p-[3px] text-[12px]",
        className,
      )}
    >
      {options.map((option, i) => (
        <span
          // biome-ignore lint/suspicious/noArrayIndexKey: a control's options keep their order
          key={i}
          className={clsx(
            "flex h-full items-center rounded-full px-3 whitespace-nowrap transition-[background-color,color,box-shadow] duration-200",
            i === chosen
              ? "bg-zinc-200 font-medium text-zinc-900 shadow-[0_1px_2px_rgb(0_0_0/0.3)]"
              : "text-zinc-500",
          )}
        >
          {option}
        </span>
      ))}
    </span>
  );
}

/** A surface floating over the card, such as a menu or a popover: a step above a panel. */
export function Floating({
  className,
  style,
  children,
}: {
  className?: string;
  style?: CSSProperties;
  children: ReactNode;
}) {
  return (
    <div
      className={clsx("rounded-[14px] bg-[var(--raised)]", FLOATING, className)}
      style={style}
    >
      {children}
    </div>
  );
}

/** A key of the keyboard, as the "?" sheet draws one. */
export function Kbd({ children }: { children: ReactNode }) {
  return (
    <kbd className="inline-flex h-5 min-w-5 items-center justify-center rounded-[6px] bg-zinc-200 px-1.5 font-sans text-[11px] text-zinc-500 shadow-[inset_0_-1px_0_rgb(0_0_0/0.35)]">
      {children}
    </kbd>
  );
}

/**
 * A measurement set large, for the cards that are about a number: the figure in
 * Inter's tabular figures (at this size the mono face's full-width point opens a gap
 * in "1.57"), its unit beside it, and what it measures under it.
 */
export function Stat({
  value,
  unit,
  label,
  size = 64,
  tone = "strong",
  className,
}: {
  value: ReactNode;
  unit?: ReactNode;
  label?: ReactNode;
  size?: number;
  tone?: "strong" | "quiet";
  className?: string;
}) {
  return (
    <div className={className}>
      <div
        className={clsx(
          "flex items-baseline leading-none font-medium",
          tone === "strong" ? "text-zinc-900" : "text-zinc-400",
        )}
        style={{ fontSize: size }}
      >
        <span className="tabular-nums tracking-[-0.05em]">{value}</span>
        {unit && (
          <span
            className="ml-[0.12em] tracking-[-0.02em] text-zinc-400"
            style={{ fontSize: size * 0.42 }}
          >
            {unit}
          </span>
        )}
      </div>
      {label && (
        <span className="mt-2.5 block text-[13px] leading-snug text-zinc-500">
          {label}
        </span>
      )}
    </div>
  );
}

/** A line under a stat card saying where a number was measured. */
export function Measured({ children }: { children: ReactNode }) {
  return (
    <span className="flex items-center gap-1.5 text-[11.5px] text-zinc-400">
      <span className="size-1 rounded-full bg-zinc-300" />
      {children}
    </span>
  );
}

/**
 * A row of smaller measurements under a stat card's large one, each on a tile:
 * its figure, unit and what it measures, and what it was before when that matters.
 */
export function Tiles({
  items,
}: {
  items: readonly {
    value: string;
    unit?: string;
    label: string;
    before?: ReactNode;
  }[];
}) {
  return (
    <dl className="grid grid-cols-3 gap-3">
      {items.map(({ value, unit, label, before }) => (
        <div
          key={label}
          className={clsx("rounded-[12px] bg-white px-3.5 py-3", HAIRLINE)}
        >
          <dd className="text-[22px] leading-none font-medium text-zinc-900">
            <Num className="tracking-[-0.03em]">{value}</Num>
            {unit && (
              <span className="ml-1 text-[13px] text-zinc-400">{unit}</span>
            )}
          </dd>
          <dt className="mt-1.5 text-[11.5px] text-zinc-500">{label}</dt>
          {before && (
            <span className="mt-0.5 block text-[11px] text-zinc-400">
              {before}
            </span>
          )}
        </div>
      ))}
    </dl>
  );
}

/**
 * A number that rolls into place, each digit turning through a column of 0 to 9 the
 * way a counter does, one after the next. Before `shown` every digit rests at 0.
 */
export function Rolling({
  value,
  shown,
  className,
}: {
  value: string;
  shown: boolean;
  className?: string;
}) {
  const places = rollTo(value, shown);
  return (
    <span className={clsx("inline-flex tabular-nums", className)}>
      <span className="sr-only">{value}</span>
      {places.map(({ char, digit }, i) =>
        digit === null ? (
          <span
            // biome-ignore lint/suspicious/noArrayIndexKey: a number's places keep their order
            key={i}
            aria-hidden="true"
          >
            {char}
          </span>
        ) : (
          <span
            // biome-ignore lint/suspicious/noArrayIndexKey: a number's places keep their order
            key={i}
            aria-hidden="true"
            className="roll"
            style={{ "--i": i } as CSSProperties}
          >
            <span style={{ translate: `0 ${-digit}em` }}>
              {DIGITS.map((d) => (
                <span key={d} className="block h-[1em]">
                  {d}
                </span>
              ))}
            </span>
          </span>
        ),
      )}
    </span>
  );
}

const DIGITS = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"] as const;
