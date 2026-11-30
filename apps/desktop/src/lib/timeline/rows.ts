/**
 * Which tracks the timeline shows and in what order: pinned ones first, in the order
 * they were pinned, then the rest in the source's order, less the hidden. Kept per
 * source, in this browser's storage, so a recording opened again looks as it was left.
 * And which row the keyboard moves the selection to.
 */

/** What a person did to a source's rows. */
export interface Arrangement {
  pinned: string[];
  hidden: string[];
  /** The value each track shows as an envelope, chosen from its menu, by topic. */
  values: Record<string, string>;
}

export const NO_ARRANGEMENT: Arrangement = {
  pinned: [],
  hidden: [],
  values: {},
};

/** `tracks` as shown: pinned first, then the rest, without the hidden. */
export function arrange<T extends { topic: string }>(
  tracks: readonly T[],
  arrangement: Arrangement,
): T[] {
  const hidden = new Set(arrangement.hidden);
  const byTopic = new Map(tracks.map((t) => [t.topic, t]));
  const pinned = arrangement.pinned
    .filter((topic) => !hidden.has(topic))
    .map((topic) => byTopic.get(topic))
    .filter((t): t is T => t !== undefined);
  const first = new Set(pinned.map((t) => t.topic));
  return [
    ...pinned,
    ...tracks.filter((t) => !first.has(t.topic) && !hidden.has(t.topic)),
  ];
}

/** How many of `tracks` are hidden. */
export function hiddenCount(
  tracks: readonly { topic: string }[],
  arrangement: Arrangement,
): number {
  const hidden = new Set(arrangement.hidden);
  return tracks.filter((t) => hidden.has(t.topic)).length;
}

/** `topic` pinned last among the pinned, or unpinned when it was pinned. */
export function togglePin(
  arrangement: Arrangement,
  topic: string,
): Arrangement {
  const pinned = arrangement.pinned.includes(topic)
    ? arrangement.pinned.filter((t) => t !== topic)
    : [...arrangement.pinned, topic];
  return { ...arrangement, pinned };
}

/** `topic` hidden. */
export function hide(arrangement: Arrangement, topic: string): Arrangement {
  if (arrangement.hidden.includes(topic)) return arrangement;
  return { ...arrangement, hidden: [...arrangement.hidden, topic] };
}

/** `topic`'s track showing `path`'s envelope, or none chosen when `path` is null. */
export function setValue(
  arrangement: Arrangement,
  topic: string,
  path: string | null,
): Arrangement {
  const values = { ...arrangement.values };
  if (path) values[topic] = path;
  else delete values[topic];
  return { ...arrangement, values };
}

/** Every hidden row shown again. */
export function showAll(arrangement: Arrangement): Arrangement {
  return { ...arrangement, hidden: [] };
}

/** The row a key moves the selection to among `topics`, or null for a key that does not. */
export function moveSelection(
  topics: readonly string[],
  selected: string | null,
  key: string,
): string | null {
  if (topics.length === 0) return null;
  const at = selected === null ? -1 : topics.indexOf(selected);
  switch (key) {
    case "ArrowDown":
      return topics[Math.min(topics.length - 1, at + 1)];
    case "ArrowUp":
      return topics[at < 0 ? 0 : Math.max(0, at - 1)];
    case "Home":
      return topics[0];
    case "End":
      return topics[topics.length - 1];
    default:
      return null;
  }
}

/** Where each source's arrangement is kept in this browser. */
export const ROWS_KEY = "disrupt.timeline.rows.v1";
/** The most sources whose arrangements are kept; the least recently changed go first. */
export const MOST_KEPT = 50;

const strings = (value: unknown): string[] =>
  Array.isArray(value) ? value.filter((v) => typeof v === "string") : [];

/** A source's arrangement in what was kept, or none if it is not there or not readable. */
export function readArrangement(
  kept: string | null,
  source: string,
): Arrangement {
  if (!kept) return NO_ARRANGEMENT;
  try {
    const all = JSON.parse(kept) as Record<string, unknown>;
    const mine = all?.[source] as Record<string, unknown> | undefined;
    if (!mine || typeof mine !== "object") return NO_ARRANGEMENT;
    const values: Record<string, string> = {};
    const chosen = mine.values;
    if (chosen && typeof chosen === "object" && !Array.isArray(chosen))
      for (const [topic, path] of Object.entries(chosen))
        if (typeof path === "string") values[topic] = path;
    return {
      pinned: strings(mine.pinned),
      hidden: strings(mine.hidden),
      values,
    };
  } catch {
    return NO_ARRANGEMENT;
  }
}

/** What to keep, with `source`'s arrangement changed and put last. */
export function writeArrangement(
  kept: string | null,
  source: string,
  arrangement: Arrangement,
): string {
  let all: Record<string, unknown> = {};
  try {
    const read = kept ? JSON.parse(kept) : {};
    if (read && typeof read === "object" && !Array.isArray(read)) all = read;
  } catch {
    all = {};
  }
  delete all[source];
  const empty =
    arrangement.pinned.length === 0 &&
    arrangement.hidden.length === 0 &&
    Object.keys(arrangement.values).length === 0;
  if (!empty) all[source] = arrangement;
  const names = Object.keys(all);
  for (const name of names.slice(0, Math.max(0, names.length - MOST_KEPT)))
    delete all[name];
  return JSON.stringify(all);
}
