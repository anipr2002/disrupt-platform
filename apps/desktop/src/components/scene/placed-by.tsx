"use client";

import type { BaseChoice, BasePlacing } from "@/lib/datalink/client";
import { FOCUS } from "../ui/styles";

const SELECT = `h-6 min-w-0 flex-1 rounded-md bg-zinc-50 px-1 text-[12px] text-zinc-900 hover:bg-zinc-100 disabled:opacity-40 ${FOCUS}`;

/** Why a base is placed by what it is, in words. */
const WHY: Record<BasePlacing["how"], string> = {
  chosen: "Chosen here, for this machine.",
  configuration: "The configuration says so.",
  mounted: "Mounted on it.",
  only: "The machine's only base and only source.",
  none: "Nothing says where it has driven, so it stays where it started.",
};

/** The option that hands the choice back to the app. */
const AUTOMATIC = "\u0000automatic";
/** The option for nothing. */
const NOTHING = "\u0000nothing";

/**
 * What places a base in the Scene, in the inspector: a movement sensor or SLAM service
 * that says where it has driven, chosen from those the machine has, with why it is
 * that one. A recording played back says what placed it, and cannot change it.
 */
export function PlacedBy({
  placing,
  sources,
  recorded,
  onChoose,
}: {
  /** What the engine says places it, live; null in a recording played back. */
  placing: BasePlacing | null;
  sources: readonly string[];
  /** What placed it in the recording played back. */
  recorded: string | null;
  onChoose: (choice: BaseChoice) => void;
}) {
  if (!placing) {
    return recorded ? (
      <p data-testid="scene-placed-by" className="text-zinc-500">
        placed by <span className="text-zinc-900">{recorded}</span>
      </p>
    ) : null;
  }
  const offered = [
    ...new Set([...sources, ...(placing.source ? [placing.source] : [])]),
  ];
  return (
    <div data-testid="scene-placed-by" className="flex flex-col gap-1 pt-1">
      <label className="flex items-center gap-2">
        <span className="text-zinc-500">placed by</span>
        <select
          aria-label="Placed by"
          value={placing.source ?? NOTHING}
          onChange={(event) => {
            const value = event.target.value;
            onChoose(
              value === AUTOMATIC
                ? "automatic"
                : { source: value === NOTHING ? null : value },
            );
          }}
          className={SELECT}
        >
          {offered.map((source) => (
            <option key={source} value={source}>
              {source}
            </option>
          ))}
          <option value={NOTHING}>nothing</option>
          {placing.how === "chosen" && (
            <option value={AUTOMATIC}>let the app choose</option>
          )}
        </select>
      </label>
      <p
        data-testid="scene-placed-why"
        className="text-xs text-pretty text-zinc-500"
      >
        {WHY[placing.how]}
      </p>
    </div>
  );
}
