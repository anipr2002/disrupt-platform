"use client";

import { clsx } from "clsx";
import { useEffect, useState } from "react";
import type { MachineStatus, MadeMachine } from "@/lib/datalink/client";
import {
  FLOOR_STATE_WORDS,
  type FloorPanel,
  type FloorState,
  floorPanels,
  warningWords,
} from "@/lib/workbench/floor";
import { failingCount, failingWords } from "@/lib/workbench/health";
import { machineRows, probeTargets } from "@/lib/workbench/home";
import type { RecentMachine } from "@/lib/workbench/recent-machines";
import { AlertTriangleIcon } from "../icons/bulk.generated";
import { FOCUS, HAIRLINE } from "../ui/styles";
import { Page } from "./page";

/** How often each machine is asked again whether it answers, as on the home screen. */
const PROBE_EVERY_MS = 5_000;

interface Props {
  status: MachineStatus | null;
  recent: readonly RecentMachine[];
  made: readonly MadeMachine[];
  /** Whether anything answers at each address, in the same order. */
  onProbe: (addresses: string[]) => Promise<boolean[]>;
  /** Opens a robot's panel: the connected one's pages, or reaches for another. */
  onOpen: (panel: FloorPanel) => void;
}

/**
 * Every robot on the floor at once, one panel each, trouble first: the machine
 * connected to, the machines remembered and made, and whether each answers. A panel
 * with a warning says what is wrong in amber; one picked opens that robot.
 */
export function FactoryFloorPage({
  status,
  recent,
  made,
  onProbe,
  onOpen,
}: Props) {
  // Which machines answer, asked again every few seconds while this page shows.
  const [answered, setAnswered] = useState<ReadonlyMap<string, boolean>>(
    new Map(),
  );
  const targets = probeTargets(
    machineRows(recent, status, 0, new Map(), made),
  ).join("\n");
  useEffect(() => {
    const addresses = targets === "" ? [] : targets.split("\n");
    if (addresses.length === 0) return;
    let current = true;
    const ask = () => {
      onProbe(addresses)
        .then((up) => {
          if (!current) return;
          setAnswered(new Map(addresses.map((a, i) => [a, up[i] ?? false])));
        })
        // Not knowing is shown as not knowing; the next round may answer.
        .catch(() => {});
    };
    ask();
    const timer = setInterval(ask, PROBE_EVERY_MS);
    return () => {
      current = false;
      clearInterval(timer);
    };
  }, [targets, onProbe]);

  const panels = floorPanels(machineRows(recent, status, 0, answered, made), {
    failing: failingWords(failingCount(status?.health ?? null)),
  });
  const warnings = warningWords(panels);

  return (
    <Page
      title="Factory floor"
      wide
      description={
        <span data-testid="floor-summary">
          {panels.length === 1 ? "1 robot" : `${panels.length} robots`}
          {warnings && (
            <>
              {" · "}
              <span className="text-amber-700">{warnings}</span>
            </>
          )}
        </span>
      }
    >
      <ul
        aria-label="Robots"
        className="mt-6 grid grid-cols-[repeat(auto-fill,minmax(15rem,1fr))] gap-3"
      >
        {panels.map((panel) => (
          <li key={panel.id} className="flex">
            <Panel panel={panel} onOpen={() => onOpen(panel)} />
          </li>
        ))}
      </ul>
    </Page>
  );
}

/** The dot beside each state: indigo for live, green for answering, grey otherwise. */
const DOT: Record<FloorState, string> = {
  connected: "bg-indigo-500",
  connecting: "bg-zinc-300",
  up: "bg-emerald-500",
  silent: "bg-zinc-300",
  down: "bg-amber-500",
  unknown: "bg-zinc-200",
};

function Panel({ panel, onOpen }: { panel: FloorPanel; onOpen: () => void }) {
  const body = (
    <>
      <span className="flex min-w-0 items-center gap-1.5">
        <span className="truncate font-medium">{panel.title}</span>
        {panel.sample && (
          <span className="shrink-0 text-xs text-zinc-400">Sample</span>
        )}
        <span
          data-testid="floor-state"
          className={clsx(
            "ml-auto flex shrink-0 items-center gap-1.5 pl-3 text-xs",
            panel.state === "connected" ? "text-indigo-600" : "text-zinc-500",
          )}
        >
          <span
            aria-hidden
            className={clsx("size-1.5 rounded-full", DOT[panel.state])}
          />
          {FLOOR_STATE_WORDS[panel.state]}
        </span>
      </span>
      <span className="truncate text-xs text-zinc-500">
        {panel.components.length > 0
          ? panel.components.join(", ")
          : "No components seen yet"}
      </span>
      {panel.warning && (
        <span
          role="alert"
          data-testid="floor-warning"
          className="mt-2 flex items-start gap-1.5 rounded-lg bg-amber-50 px-2 py-1.5 text-xs text-amber-800"
        >
          <AlertTriangleIcon className="mt-px size-3.5 shrink-0 text-amber-600" />
          <span className="text-pretty">{panel.warning}</span>
        </span>
      )}
    </>
  );
  const look = `grid w-full content-start gap-0.5 rounded-xl p-3 text-left ${HAIRLINE}`;
  // A made-up robot has nothing behind it to open.
  if (panel.sample) {
    return (
      <div data-testid="floor-panel" data-state={panel.state} className={look}>
        {body}
      </div>
    );
  }
  return (
    <button
      type="button"
      data-testid="floor-panel"
      data-state={panel.state}
      onClick={onOpen}
      // A whole panel gives less than a button does, or it would seem to jump.
      className={`${look} transition-transform duration-150 ease-out hover:bg-zinc-50 active:scale-[0.98] motion-reduce:transition-none motion-reduce:active:scale-100 ${FOCUS}`}
    >
      {body}
    </button>
  );
}
