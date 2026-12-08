/**
 * Events: stretches of a recording's time with properties, as Foxglove's are. A
 * recording carries some in MCAP metadata records, the machine an app's recording was
 * of has its episodes, and the rest are made here with Command-E, over the range when
 * there is one and at the playhead when not, and kept beside the recording by the
 * engine (`disrupt_live::events`).
 *
 * They are drawn on a row of their own above the tracks and on the playback bar, in a
 * colour for each `type` they say they are of (grey for none). Selecting one jumps to
 * it: the playhead to its start and the range to its stretch, so it plays, zooms and
 * copies as a range does. No canvas and no events of the page here.
 */

import { SERIES_COLORS } from "../workbench/palette";
import { type EventType, typeColor } from "./event-types";
import type { RangeNs } from "./range";
import type { View } from "./view";
import { xAt } from "./view";

/** Where an event came from, which says whether it can be changed here. */
export type EventFrom = "recording" | "kept" | "episode";

/** An event of the recording open. */
export interface TimelineEvent {
  id: string;
  startNs: bigint;
  endNs: bigint;
  metadata: Readonly<Record<string, string>>;
  from: EventFrom;
  /** The slot of the recording compared it belongs to (`B`); null for the first's. */
  slot: string | null;
}

/** An event as it travels. */
export interface WireEvent {
  id: string;
  start_ns: string;
  end_ns: string;
  metadata: Record<string, string>;
  from: EventFrom;
  /** Absent from an engine older than comparing recordings. */
  slot?: string | null;
}

/** The colour of an event with no `type`. */
export const NO_TYPE = "#a1a1aa";

/** An event as the engine said it. */
export function readEvent(wire: WireEvent): TimelineEvent {
  return {
    id: wire.id,
    startNs: BigInt(wire.start_ns),
    endNs: BigInt(wire.end_ns),
    metadata: wire.metadata ?? {},
    from: wire.from,
    slot: wire.slot ?? null,
  };
}

/**
 * What an event is called: its `name`, or else its type, as Foxglove names an event by
 * its type, or else its first property, or "Event".
 */
export function eventLabel(event: TimelineEvent): string {
  const name = event.metadata.name?.trim();
  if (name) return name;
  const type = event.metadata.type?.trim();
  if (type) return type;
  const first = Object.entries(event.metadata).find(([, v]) => v.trim());
  return first ? `${first[0]}: ${first[1]}` : "Event";
}

/**
 * Each type's colour: a defined type's own (`event-types.ts`), and for a `type` no
 * type defines, the palette's in the order such types first appear by time, so the
 * same recording looks the same each time; an event of no type is grey.
 */
export function eventColors(
  events: readonly TimelineEvent[],
  defined: readonly EventType[] = [],
): (event: TimelineEvent) => string {
  const types = new Map<string, string>(
    defined.map((t) => [t.name, typeColor(t)]),
  );
  let next = 0;
  for (const event of events) {
    const type = event.metadata.type?.trim();
    if (type && !types.has(type))
      types.set(type, SERIES_COLORS[next++ % SERIES_COLORS.length]);
  }
  return (event) => types.get(event.metadata.type?.trim() ?? "") ?? NO_TYPE;
}

/** How wide a moment is to the pointer, in pixels. */
const MOMENT_REACH_PX = 4;

/**
 * The event under the pointer `x` pixels across the events row, the shortest first
 * where they overlap, so a short one inside a long one can still be had.
 */
export function eventAt(
  events: readonly TimelineEvent[],
  origin: bigint,
  view: View,
  width: number,
  x: number,
): TimelineEvent | null {
  let found: TimelineEvent | null = null;
  for (const event of events) {
    const x0 = xAt(view, width, Number(event.startNs - origin) / 1e6);
    const x1 = xAt(view, width, Number(event.endNs - origin) / 1e6);
    const reach = x1 - x0 < MOMENT_REACH_PX * 2 ? MOMENT_REACH_PX : 0;
    if (x < x0 - reach || x > x1 + reach) continue;
    if (!found || event.endNs - event.startNs < found.endNs - found.startNs)
      found = event;
  }
  return found;
}

/** How near an event's end, in pixels, a press on the events row takes hold of it. */
export const GRIP_PX = 5;

/** Whether an event can be changed here: one made here, of the recording open alone. */
export function editable(event: TimelineEvent): boolean {
  return event.from === "kept" && event.slot === null;
}

/**
 * What a press `x` pixels across the events row takes hold of on `event`: its start or
 * end when near one, else the whole of it. A moment is held by the end on the side
 * pressed, so dragging it out makes a stretch.
 */
export function gripAt(
  event: TimelineEvent,
  origin: bigint,
  view: View,
  width: number,
  x: number,
): "start" | "end" | "move" {
  const x0 = xAt(view, width, Number(event.startNs - origin) / 1e6);
  const x1 = xAt(view, width, Number(event.endNs - origin) / 1e6);
  if (x1 - x0 < 1) return x < x0 - 1 ? "start" : x > x1 + 1 ? "end" : "move";
  // A narrow event keeps its middle third to move it by.
  const reach = Math.min(GRIP_PX, (x1 - x0) / 3);
  const toStart = Math.abs(x - x0);
  const toEnd = Math.abs(x - x1);
  if (toStart <= reach && toStart <= toEnd) return "start";
  if (toEnd <= reach) return "end";
  return "move";
}

/** Where an event made with Command-E goes: over the range, or a moment at the playhead. */
export function stretchForNew(
  range: RangeNs | null,
  playheadNs: bigint,
): { startNs: bigint; endNs: bigint } {
  return range
    ? { startNs: range.fromNs, endNs: range.toNs }
    : { startNs: playheadNs, endNs: playheadNs };
}

/** The range an event selected becomes: its stretch, or none for a moment. */
export function rangeOfEvent(event: TimelineEvent): RangeNs | null {
  return event.endNs > event.startNs
    ? { fromNs: event.startNs, toNs: event.endNs }
    : null;
}

/** One property as the editor shows it. */
export interface PropertyRow {
  key: string;
  value: string;
}

/** An event's properties as rows to edit, `name` first, then by name; one to type a name in when it has none. */
export function rowsOf(
  metadata: Readonly<Record<string, string>>,
): PropertyRow[] {
  const rows = Object.entries(metadata)
    .map(([key, value]) => ({ key, value }))
    .sort((a, b) =>
      a.key === "name" ? -1 : b.key === "name" ? 1 : a.key.localeCompare(b.key),
    );
  return rows.length > 0 ? rows : [{ key: "name", value: "" }];
}

/**
 * The properties rows say, rows with no value left out, or why they cannot be kept: a
 * value with no name, or a name given twice.
 */
export function propertiesOf(
  rows: readonly PropertyRow[],
): { metadata: Record<string, string> } | { problem: string } {
  const metadata: Record<string, string> = {};
  for (const row of rows) {
    const key = row.key.trim();
    if (!row.value.trim()) continue;
    if (!key) return { problem: `"${row.value.trim()}" needs a name` };
    if (Object.hasOwn(metadata, key))
      return { problem: `${key} is given twice` };
    metadata[key] = row.value;
  }
  return { metadata };
}

/** Whether two sets of properties say the same. */
export function sameProperties(
  a: Readonly<Record<string, string>>,
  b: Readonly<Record<string, string>>,
): boolean {
  const keys = Object.keys(a);
  return (
    keys.length === Object.keys(b).length &&
    keys.every((key) => Object.hasOwn(b, key) && a[key] === b[key])
  );
}

/** What an event's card says of where it came from, when it cannot be changed here. */
export function fixedBecause(event: TimelineEvent): string | null {
  if (event.slot)
    return `Of the recording compared in slot ${event.slot}; open it alone to change it.`;
  switch (event.from) {
    case "recording":
      return "Carried by the recording, which is not written to.";
    case "episode":
      return `An episode marked on ${event.metadata.machine ?? "the machine"}; it is changed where episodes are.`;
    default:
      return null;
  }
}

/** Events by when they start, then by when they end, as the engine lists them. */
export function inOrder(events: readonly TimelineEvent[]): TimelineEvent[] {
  return [...events].sort((a, b) =>
    a.startNs !== b.startNs
      ? a.startNs < b.startNs
        ? -1
        : 1
      : a.endNs === b.endNs
        ? 0
        : a.endNs < b.endNs
          ? -1
          : 1,
  );
}
