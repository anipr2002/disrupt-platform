/**
 * How Table lays a value out, free of React: an array of messages as rows with a column
 * per field, an array of numbers or text as rows of index and value, one message as one
 * row, anything else as itself.
 */

import { isCut } from "../gauge/values";

/** Foxglove's settings for its Table panel. */
export interface TableConfig {
  /** The message path whose value is shown, such as `/diagnostics.status`. */
  topicPath: string;
}

export interface Shape {
  columns: string[];
  rows: Record<string, unknown>[];
  /** For a list cut short: how long it was. */
  length: number | null;
}

const isObject = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" &&
  value !== null &&
  !Array.isArray(value) &&
  !isCut(value);

/** `value` laid out as rows and columns, or null for a single value. */
export function shapeOf(value: unknown): Shape | null {
  let items: unknown[] | null = null;
  let length: number | null = null;
  if (Array.isArray(value)) items = value;
  else if (isCut(value)) {
    items = value.items;
    length = value.length;
  }
  if (items) {
    if (items.length > 0 && items.every(isObject)) {
      const columns: string[] = [];
      const seen = new Set<string>();
      for (const item of items as Record<string, unknown>[]) {
        for (const key of Object.keys(item)) {
          if (!seen.has(key)) {
            seen.add(key);
            columns.push(key);
          }
        }
      }
      return { columns, rows: items as Record<string, unknown>[], length };
    }
    return {
      columns: ["index", "value"],
      rows: items.map((item, index) => ({ index, value: item })),
      length,
    };
  }
  if (isObject(value)) {
    return { columns: Object.keys(value), rows: [value], length: null };
  }
  return null;
}

/** Whether a cell's value opens into a table of its own. */
export function opens(value: unknown): boolean {
  return Array.isArray(value) || isCut(value) || isObject(value);
}

/** What a cell that opens says while closed: how many fields or items. */
export function closedWords(value: unknown): string {
  if (isCut(value)) return `${value.length} items`;
  if (Array.isArray(value))
    return `${value.length} ${value.length === 1 ? "item" : "items"}`;
  if (isObject(value)) {
    const n = Object.keys(value).length;
    return `${n} ${n === 1 ? "field" : "fields"}`;
  }
  return "";
}

/** Rows ordered by `column`, numbers by size and the rest as text. */
export function sorted(
  rows: Record<string, unknown>[],
  column: string | null,
  descending: boolean,
): Record<string, unknown>[] {
  if (column === null) return rows;
  const key = (value: unknown): [number, number | string] =>
    typeof value === "number"
      ? [0, value]
      : typeof value === "boolean"
        ? [0, value ? 1 : 0]
        : typeof value === "string"
          ? [1, value]
          : [2, ""];
  const ordered = [...rows].sort((a, b) => {
    const [ka, va] = key(a[column]);
    const [kb, vb] = key(b[column]);
    if (ka !== kb) return ka - kb;
    if (va < vb) return -1;
    if (va > vb) return 1;
    return 0;
  });
  return descending ? ordered.reverse() : ordered;
}
