/**
 * Which rows the timeline shows, how tall each is and where it sits. A row is a
 * track (a topic, the log, the events, the connection) or a header: a recording's,
 * when two are compared, or a namespace group's, which folds its tracks away.
 */

/** What a track draws. */
export type TrackKind =
  | "connection"
  | "camera"
  | "numeric"
  | "log"
  | "events"
  | "density";

export type RowKind = "recording" | "group" | TrackKind;

/** Height of each kind of row, in CSS pixels. */
export const ROW_HEIGHT: Record<RowKind, number> = {
  recording: 28,
  group: 24,
  connection: 20,
  camera: 40,
  numeric: 32,
  log: 20,
  events: 24,
  density: 20,
};

export interface RowSpec {
  id: string;
  kind: RowKind;
  /** The recording the row belongs to: the one played back, or the one compared with it. */
  recording: "a" | "b";
  /** The id of the group header that folds this row away. */
  group?: string;
}

export interface PlacedRow<T extends RowSpec> {
  spec: T;
  /** Distance from the top of the list of rows. */
  top: number;
  height: number;
}

/**
 * The rows shown, top to bottom. Without comparison the second recording's rows and
 * both recordings' headers are left out, since one recording needs no heading; a
 * folded group keeps its header and loses its tracks.
 */
export function placeRows<T extends RowSpec>(
  specs: T[],
  options: { compare: boolean; folded: ReadonlySet<string> },
): { rows: PlacedRow<T>[]; height: number } {
  const rows: PlacedRow<T>[] = [];
  let top = 0;
  for (const spec of specs) {
    if (
      !options.compare &&
      (spec.recording === "b" || spec.kind === "recording")
    )
      continue;
    if (spec.group && options.folded.has(spec.group)) continue;
    const height = ROW_HEIGHT[spec.kind];
    rows.push({ spec, top, height });
    top += height;
  }
  return { rows, height: top };
}

/** The row at `y` pixels down the list, or null below the last. */
export function rowAt<T extends RowSpec>(
  rows: PlacedRow<T>[],
  y: number,
): PlacedRow<T> | null {
  return rows.find((row) => y >= row.top && y < row.top + row.height) ?? null;
}

/**
 * The rows any part of which shows when the list is scrolled `scrollTop` down in a
 * window `height` tall. Only these are drawn: a track scrolled out of view asks for
 * nothing.
 */
export function rowsInView<T extends RowSpec>(
  rows: PlacedRow<T>[],
  scrollTop: number,
  height: number,
): PlacedRow<T>[] {
  return rows.filter(
    (row) => row.top < scrollTop + height && row.top + row.height > scrollTop,
  );
}
