/**
 * A machine's or source's mark on its tile, as `lib/workbench/marks.ts` chooses it:
 * the app's own drawings on the brand's indigo, makers' marks in their colours.
 */

import type { MarkKind } from "@/lib/workbench/marks";
import { ChipsetCircuitIcon } from "../icons/bulk/chipset-circuit";
import { FolderIcon } from "../icons/bulk/folder";
import { BrandMark } from "./brand-mark";
import { IconTile, type TileTone } from "./icon-tile";
import { MakerMark } from "./maker-marks";

const TONE: Record<MarkKind, TileTone> = {
  viam: "indigo",
  demo: "indigo",
  recording: "indigo",
  ros: "ros",
  docker: "docker",
  apple: "neutral",
  linux: "neutral",
};

/** The mark of `kind` on its tile, 32 px square unless given another size. */
export function SourceMark({
  kind,
  size = 32,
  className,
}: {
  kind: MarkKind;
  size?: number;
  className?: string;
}) {
  // Neaticons leave a margin inside their 24 px box and makers' marks fill theirs,
  // so the makers' are drawn smaller to look the same size.
  const glyph = Math.round(size * 0.52);
  const box = { width: glyph, height: glyph };
  const maker = Math.round(size * 0.44);
  return (
    <IconTile
      tone={TONE[kind]}
      size={size}
      className={className}
      data-mark={kind}
    >
      {kind === "viam" ? (
        <ChipsetCircuitIcon style={box} />
      ) : kind === "recording" ? (
        <FolderIcon style={box} />
      ) : kind === "demo" ? (
        // A height in pixels: a percentage of the tile does not resolve in WebKit,
        // which then draws the mark at its default size, off the tile's centre.
        <span className="flex" style={{ height: Math.round(size * 0.62) }}>
          <BrandMark className="h-full" />
        </span>
      ) : (
        <MakerMark
          mark={kind}
          style={{ width: maker, height: maker }}
          // Apple's mark sits low in its box; lift it to look centred.
          className={kind === "apple" ? "-translate-y-[0.5px]" : undefined}
        />
      )}
    </IconTile>
  );
}
