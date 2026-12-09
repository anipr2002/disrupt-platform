/**
 * The tile a mark sits on, drawn as the app's own icon is
 * (`src-tauri/icons/icon.svg`): a white tile with a hairline edge holding a second
 * tile, inset all round, lit by a radial gradient that pales toward its foot, with a
 * hairline edge of its own and a sheen along its top: the double border. Its tone is
 * the brand's indigo for the app's own marks, or the maker's colours under a maker's
 * mark, the only place those colours appear.
 */

import { clsx } from "clsx";
import type { CSSProperties, ReactNode } from "react";

/** Whose colours the inner tile is lit in. */
export type TileTone = "indigo" | "claude" | "neutral" | "ros" | "docker";

const TONES: Record<
  TileTone,
  { light: string; mid: string; deep: string; edge: string; glyph: string }
> = {
  indigo: {
    light: "#f5f7ff",
    mid: "#e3e8ff",
    deep: "#c3ccfb",
    edge: "rgb(67 56 202 / 0.16)",
    glyph: "#4f46e5",
  },
  claude: {
    light: "#fdf7f4",
    mid: "#f8e6dd",
    deep: "#efc8b6",
    edge: "rgb(217 119 87 / 0.22)",
    glyph: "#d97757",
  },
  neutral: {
    light: "#fbfbfb",
    mid: "#ededef",
    deep: "#d4d4d8",
    edge: "rgb(0 0 0 / 0.1)",
    glyph: "#18181b",
  },
  ros: {
    light: "#f7f9fc",
    mid: "#e5eaf3",
    deep: "#c4cee0",
    edge: "rgb(34 49 78 / 0.16)",
    glyph: "#22314e",
  },
  docker: {
    light: "#f4faff",
    mid: "#ddeefd",
    deep: "#b3d8f8",
    edge: "rgb(29 99 237 / 0.18)",
    glyph: "#1d7fd6",
  },
};

/** A mark on its tile, 32 px square unless given another size. */
export function IconTile({
  tone = "indigo",
  size = 32,
  className,
  children,
  ...rest
}: {
  tone?: TileTone;
  /** Its side in pixels. */
  size?: number;
  className?: string;
  /** The mark, drawn in `currentColor` at the size it is given. */
  children: ReactNode;
} & Record<`data-${string}`, string>) {
  const t = TONES[tone];
  // The white ring reads as a border at every size: about a sixteenth of the side,
  // never under 1.5 px. The inner radius is the outer less that ring, so the two
  // corners stay concentric.
  const ring = Math.max(1.5, Math.round(size * 0.065 * 2) / 2);
  const radius = Math.round(size * 0.3);
  const outer: CSSProperties = {
    width: size,
    height: size,
    borderRadius: radius,
    background: "linear-gradient(#ffffff, #f4f4f6)",
    boxShadow: "0 0 0 1px rgb(0 0 0 / 0.07), 0 1px 2px rgb(0 0 0 / 0.1)",
  };
  const inner: CSSProperties = {
    inset: ring,
    borderRadius: radius - ring,
    background: `radial-gradient(130% 115% at 50% 100%, ${t.light} 0%, ${t.mid} 45%, ${t.deep} 100%)`,
    boxShadow: `inset 0 0 0 1px ${t.edge}, inset 0 1.5px 0 rgb(255 255 255 / 0.85)`,
    color: t.glyph,
  };
  return (
    <span
      aria-hidden
      data-tile={tone}
      {...rest}
      className={clsx("relative inline-block shrink-0", className)}
      style={outer}
    >
      <span className="absolute grid place-items-center" style={inner}>
        {children}
      </span>
    </span>
  );
}
