"use client";

import { Popover } from "@base-ui/react/popover";
import { clsx } from "clsx";
import { useEffect, useMemo, useState } from "react";
import {
  type Config,
  MOST_SIGNALS,
  type Node,
  PANEL_KINDS,
  type Panel,
  type PanelKind,
} from "@/lib/dashboard/layout";
import {
  canAdd,
  KIND_TITLES,
  KIND_WORDS,
  type Offer,
} from "@/lib/dashboard/panels";
import {
  CELL_PANELS,
  type CellOffer,
  canAddCell,
  cellConfig,
  cellTitle,
  INDICATORS,
  LIDAR,
  namesSetting,
  RADAR,
} from "@/lib/dashboard/workbench";
import type { SignalInfo } from "@/lib/datalink/client";
import { SERIES_COLORS } from "@/lib/workbench/palette";
import { searchSignals } from "@/lib/workbench/search";
import { FLOATING, FOCUS, PRESS } from "../ui/styles";

/** A panel as chosen, before it has an id. */
export type Chosen =
  | { kind: "scene" }
  | { kind: "log" }
  | { kind: "plot"; signals: string[] }
  | { kind: "readings"; signals: string[] }
  | { kind: "camera"; camera: string }
  | { kind: "control"; component: string }
  | { kind: "panel"; type: string; config: Config };

/** What the picker is open for: a new panel, or changing what one shows. */
export type Picking = { kind: "add" } | { kind: "edit"; panel: Panel };

const POPUP = `w-80 origin-(--transform-origin) rounded-[20px] bg-white p-2 text-[13px] tracking-tight text-zinc-900 outline-none transition-[opacity,scale] duration-150 ease-out data-ending-style:scale-95 data-ending-style:opacity-0 data-starting-style:scale-95 data-starting-style:opacity-0 data-instant:transition-none motion-reduce:transition-none ${FLOATING}`;

const ROW = `flex w-full items-start gap-3 rounded-xl px-2.5 py-2 text-left hover:bg-zinc-50 disabled:pointer-events-none ${FOCUS}`;

const PRIMARY = `h-8 rounded-full bg-zinc-900 px-3.5 text-[13px] font-medium text-white hover:bg-zinc-700 disabled:opacity-30 ${PRESS} ${FOCUS}`;

/**
 * Chooses a panel to add, or what a panel shows: first its kind, each one the machine
 * cannot have now greyed with why, then which signals, camera or component. A Scene or
 * the log is added at once. Anchored to what opened it: the Add panel button, a
 * panel's pencil, or the page when the palette asked.
 */
export function PanelPicker({
  picking,
  anchor,
  onClose,
  onChosen,
  offer,
  cell,
  layout,
  catalog,
  instant,
}: {
  picking: Picking | null;
  anchor: Element | null;
  onClose: () => void;
  onChosen: (chosen: Chosen) => void;
  offer: Offer;
  /** What the machine offers a radar, a lidar's scan and indicators. */
  cell: CellOffer;
  layout: Node | null;
  catalog: readonly SignalInfo[];
  /** Opened from the keyboard: shown at once, not grown. */
  instant: boolean;
}) {
  const [kind, setKind] = useState<PanelKind | null>(null);
  /** One of the cell panels' types, when one is being chosen. */
  const [cellType, setCellType] = useState<string | null>(null);
  const [chosenSignals, setChosenSignals] = useState<string[]>([]);
  const [query, setQuery] = useState("");

  // Each opening starts where it is opened for.
  useEffect(() => {
    if (!picking) return;
    setQuery("");
    if (picking.kind === "edit") {
      const panel = picking.panel;
      if (panel.kind === "panel") {
        setKind(null);
        setCellType(panel.type);
        setChosenSignals(namesSetting(panel.config, "signals"));
      } else {
        setKind(panel.kind);
        setCellType(null);
        setChosenSignals(
          panel.kind === "plot" || panel.kind === "readings"
            ? panel.signals
            : [],
        );
      }
    } else {
      setKind(null);
      setCellType(null);
      setChosenSignals([]);
    }
  }, [picking]);

  const names = useMemo(() => catalog.map((s) => s.name), [catalog]);
  const found = useMemo(
    () => searchSignals(names, query).map((i) => catalog[i]),
    [names, query, catalog],
  );

  const pick = (chosen: Chosen) => {
    onChosen(chosen);
    onClose();
  };
  const choose = (next: PanelKind) => {
    if (next === "scene" || next === "log") pick({ kind: next });
    else setKind(next);
  };
  const chooseCell = (type: string) => {
    setCellType(type);
    // Indicators start with every signal that reads as one.
    if (type === INDICATORS && picking?.kind !== "edit")
      setChosenSignals(cell.indicators.slice(0, MOST_SIGNALS));
  };
  const pickCell = (choice: {
    sensor?: string;
    camera?: string;
    signals?: string[];
  }) => {
    if (!cellType) return;
    pick({
      kind: "panel",
      type: cellType,
      config: cellConfig(cellType, choice),
    });
  };
  const choosingSignals =
    kind === "plot" || kind === "readings" || cellType === INDICATORS;
  const stepTitle = cellType
    ? (cellTitle(cellType) ?? "panel")
    : kind
      ? KIND_TITLES[kind]
      : null;

  const title =
    picking?.kind === "edit"
      ? `Change ${(picking.panel.kind === "panel" ? (cellTitle(picking.panel.type) ?? "panel") : KIND_TITLES[picking.panel.kind]).toLowerCase()}`
      : stepTitle
        ? `Add ${stepTitle.toLowerCase()}`
        : "Add panel";

  return (
    <Popover.Root
      open={picking !== null}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
    >
      <Popover.Portal>
        <Popover.Positioner
          anchor={anchor}
          side="bottom"
          align="start"
          sideOffset={6}
          collisionPadding={12}
          className="z-50"
        >
          <Popover.Popup
            data-testid="panel-picker"
            data-instant={instant || undefined}
            className={POPUP}
          >
            <Popover.Title className="px-2.5 pt-1 pb-2 font-semibold tracking-tighter">
              {title}
            </Popover.Title>

            {kind === null && cellType === null && (
              <ul className="flex flex-col">
                {PANEL_KINDS.map((each) => {
                  const able = canAdd(each, offer, layout);
                  return (
                    <li key={each}>
                      <button
                        type="button"
                        data-testid="picker-kind"
                        data-kind={each}
                        disabled={!able.ok}
                        onClick={() => choose(each)}
                        className={ROW}
                      >
                        <span className="flex min-w-0 flex-col">
                          <span
                            className={
                              able.ok ? "text-zinc-900" : "text-zinc-400"
                            }
                          >
                            {KIND_TITLES[each]}
                          </span>
                          <span className="text-zinc-400">
                            {able.ok ? KIND_WORDS[each] : able.why}
                          </span>
                        </span>
                      </button>
                    </li>
                  );
                })}
                {CELL_PANELS.map((each) => {
                  const able = canAddCell(each.type, cell, offer.signals);
                  return (
                    <li key={each.type}>
                      <button
                        type="button"
                        data-testid="picker-kind"
                        data-kind={each.type}
                        disabled={!able.ok}
                        onClick={() => chooseCell(each.type)}
                        className={ROW}
                      >
                        <span className="flex min-w-0 flex-col">
                          <span
                            className={
                              able.ok ? "text-zinc-900" : "text-zinc-400"
                            }
                          >
                            {each.title}
                          </span>
                          <span className="text-zinc-400">
                            {able.ok ? each.words : able.why}
                          </span>
                        </span>
                      </button>
                    </li>
                  );
                })}
              </ul>
            )}

            {(cellType === RADAR || cellType === LIDAR) && (
              <ul className="flex max-h-72 flex-col overflow-y-auto">
                {(cellType === RADAR ? cell.radars : cell.clouds).map(
                  (name) => (
                    <li key={name}>
                      <button
                        type="button"
                        data-testid="picker-choice"
                        onClick={() =>
                          pickCell(
                            cellType === RADAR
                              ? { sensor: name }
                              : { camera: name },
                          )
                        }
                        className={ROW}
                      >
                        {name}
                      </button>
                    </li>
                  ),
                )}
              </ul>
            )}

            {(kind === "camera" || kind === "control") && (
              <ul className="flex max-h-72 flex-col overflow-y-auto">
                {(kind === "camera" ? offer.cameras : offer.drivable).map(
                  (name) => (
                    <li key={name}>
                      <button
                        type="button"
                        data-testid="picker-choice"
                        onClick={() =>
                          pick(
                            kind === "camera"
                              ? { kind, camera: name }
                              : { kind, component: name },
                          )
                        }
                        className={ROW}
                      >
                        {name}
                      </button>
                    </li>
                  ),
                )}
              </ul>
            )}

            {choosingSignals && (
              <form
                className="flex flex-col gap-2"
                onSubmit={(event) => {
                  event.preventDefault();
                  if (chosenSignals.length === 0) return;
                  if (cellType === INDICATORS)
                    pickCell({ signals: chosenSignals });
                  else if (kind === "plot" || kind === "readings")
                    pick({ kind, signals: chosenSignals });
                }}
              >
                <input
                  aria-label="Find signals"
                  placeholder="Find signals"
                  value={query}
                  onChange={(event) => setQuery(event.target.value)}
                  autoComplete="off"
                  spellCheck={false}
                  className={`mx-1 h-8 rounded-lg bg-zinc-100 px-2.5 text-zinc-900 placeholder:text-zinc-400 ${FOCUS}`}
                />
                <fieldset className="flex max-h-64 flex-col overflow-y-auto">
                  <legend className="sr-only">Signals</legend>
                  {found.map((signal) => {
                    const at = chosenSignals.indexOf(signal.name);
                    const on = at >= 0;
                    const full = !on && chosenSignals.length >= MOST_SIGNALS;
                    return (
                      <label
                        key={signal.id}
                        data-testid="picker-signal"
                        className={clsx(
                          "flex items-center gap-2.5 rounded-xl px-2.5 py-1.5 has-focus-visible:ring-2 has-focus-visible:ring-indigo-300",
                          full ? "text-zinc-400" : "hover:bg-zinc-50",
                        )}
                      >
                        <input
                          type="checkbox"
                          checked={on}
                          disabled={full}
                          onChange={() =>
                            setChosenSignals((now) =>
                              on
                                ? now.filter((n) => n !== signal.name)
                                : [...now, signal.name],
                            )
                          }
                          className="sr-only"
                        />
                        <span
                          aria-hidden
                          className={clsx(
                            "size-2 shrink-0 rounded-full",
                            !on && "bg-zinc-200",
                          )}
                          style={
                            on
                              ? {
                                  backgroundColor:
                                    SERIES_COLORS[at % SERIES_COLORS.length],
                                }
                              : undefined
                          }
                        />
                        <span className="min-w-0 flex-1 truncate">
                          {signal.name}
                        </span>
                        <span className="text-zinc-400">{signal.unit}</span>
                      </label>
                    );
                  })}
                  {found.length === 0 && (
                    <p className="px-2.5 py-1.5 text-zinc-500">
                      No signal matches.
                    </p>
                  )}
                </fieldset>
                <div className="flex items-center justify-between gap-2 px-1 pb-1">
                  <span className="text-zinc-400">
                    {chosenSignals.length} of at most {MOST_SIGNALS}
                  </span>
                  <button
                    type="submit"
                    disabled={chosenSignals.length === 0}
                    className={PRIMARY}
                  >
                    {picking?.kind === "edit"
                      ? "Show these"
                      : `Add ${(stepTitle ?? "panel").toLowerCase()}`}
                  </button>
                </div>
              </form>
            )}
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}
