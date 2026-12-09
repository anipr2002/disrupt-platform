"use client";

import { clsx } from "clsx";
import { SlidingThumb } from "@/components/ui/sliding-thumb";
import type { DataLink, MachineSampling } from "@/lib/datalink/client";
import { FOCUS } from "../ui/styles";
import { Tuning } from "./tuning";

/** The panel's element id. */
export const TUNING_PANEL_ID = "tuning-panel";

interface Props {
  link: DataLink;
  /** What Disrupt's sampler on the machine reads, if one runs there. */
  sampling: MachineSampling | null;
  /** Why the configuration cannot be changed here, or null when it can. */
  editProblem: string | null;
  /** The motors on the machine, by name. */
  motors: string[];
  /** The motor being tuned; the first, when null or gone. */
  selected: string | null;
  onSelect: (motor: string) => void;
  /** Counts presses of Stop. */
  stops: number;
}

/**
 * Tuning the control loop of a motor on a machine this app runs, beside the plots, so
 * a step shows in its own chart and in the motor's traces at once. viam-server runs
 * the loop; this reads and writes its gains in the configuration file.
 */
export function TuningPanel({
  link,
  sampling,
  editProblem,
  motors,
  selected,
  onSelect,
  stops,
}: Props) {
  const motor = motors.find((name) => name === selected) ?? motors[0] ?? null;
  return (
    <aside
      id={TUNING_PANEL_ID}
      aria-label="Tuning"
      className="flex h-full w-80 flex-col gap-4 overflow-y-auto border-l border-zinc-100 px-4 pt-3 pb-5 text-[13px]"
    >
      <h2 className="text-[15px] font-semibold tracking-tighter text-zinc-900">
        Tuning
      </h2>
      {motors.length > 1 && (
        <ul
          aria-label="Motors"
          className="relative isolate -mx-1 -mt-2 flex flex-wrap gap-1"
        >
          <SlidingThumb on={motor} look="tint" />
          {motors.map((name) => (
            <li key={name}>
              <button
                type="button"
                aria-pressed={name === motor}
                onClick={() => onSelect(name)}
                className={clsx(
                  "h-7 rounded-full px-3",
                  name === motor
                    ? "font-medium text-indigo-600"
                    : "text-zinc-600 hover:bg-zinc-100 hover:text-zinc-900",
                  FOCUS,
                )}
              >
                {name}
              </button>
            </li>
          ))}
        </ul>
      )}
      {motor && (
        <Tuning
          key={motor}
          link={link}
          motor={motor}
          sampling={sampling}
          editProblem={editProblem}
          stops={stops}
          empty={
            <p data-testid="tuning-none" className="text-pretty text-zinc-500">
              {motor} has no control loop: viam-server runs one only for a motor
              with an encoder and <code>control_parameters</code> in its
              configuration.
            </p>
          }
        />
      )}
    </aside>
  );
}
