/**
 * A message as the rows of Raw Messages: one row a field or element, indented by depth,
 * with what is folded and unfolded, and how many elements of each array are shown.
 *
 * Messages start unfolded, so a pose shows its numbers at once; arrays and byte arrays
 * start folded, showing only their length, since one may hold a whole picture or cloud.
 * An array unfolded shows the elements the data link sent (its first ten) and a row to
 * show more, which asks the data link for that many (see `openedFor`).
 *
 * Kept free of the page so the rules can be tested; `raw-renderer.ts` draws the rows.
 */

import type { MessageNode, Opened } from "./bridge";

/** Elements of an array the data link sends unasked (`disrupt_live::summary`). */
export const FIRST_ITEMS = 10;
/** Bytes of a byte array it sends unasked. */
export const FIRST_BYTES = 32;
/** The most elements of one array it sends. */
export const MOST_OPENED = 1000;
/** How many more elements each press of "Show more" asks for. */
export const MORE_STEP = 100;
/** Bytes per row of an unfolded byte array. */
export const BYTES_PER_ROW = 16;

export type RowKind =
  | "message"
  | "array"
  | "bytes"
  | "byte-row"
  | "number"
  | "string"
  | "bool"
  | "null"
  | "more";

export interface TreeRow {
  /** Unique among the rows, and the same for the same field from one message to the next. */
  key: string;
  /** Field names and indexes from the message down to it. */
  path: string[];
  depth: number;
  /** A field's name, or an element's index in brackets. */
  label: string;
  kind: RowKind;
  /** What is shown beside the label. */
  value: string;
  /** Whether it can be folded or unfolded. */
  foldable: boolean;
  /** Whether it is unfolded now. */
  open: boolean;
}

/** What the person folded and unfolded, and how far they opened each array. */
export interface TreeState {
  /** Rows whose fold the person changed from how their kind starts. */
  toggled: ReadonlySet<string>;
  /** How many elements each array was asked for, by key. */
  counts: ReadonlyMap<string, number>;
}

export const EMPTY_TREE: TreeState = { toggled: new Set(), counts: new Map() };

/** The key of a row, from its path. */
export function keyOf(path: readonly string[]): string {
  return path.join("\u0001");
}

const grouped = new Intl.NumberFormat("en-US");

/** A count with its thousands grouped, and the noun for one or many. */
export function counted(n: number, one: string, many: string): string {
  return `${grouped.format(n)} ${n === 1 ? one : many}`;
}

/** How a value is written: whole numbers exactly as sent, text in quotes. */
export function valueText(node: MessageNode): string {
  switch (node.t) {
    case "int":
      return node.v;
    case "float":
      return typeof node.v === "number" ? String(node.v) : node.v;
    case "bool":
      return node.v ? "true" : "false";
    case "null":
      return "null";
    case "string":
      return node.len === undefined
        ? JSON.stringify(node.v)
        : `${JSON.stringify(node.v)}… (${counted(node.len, "character", "characters")})`;
    case "array":
      return counted(node.len, "item", "items");
    case "bytes":
      return counted(node.len, "byte", "bytes");
    case "message":
      return "";
  }
}

function kindOf(node: MessageNode): RowKind {
  switch (node.t) {
    case "int":
    case "float":
      return "number";
    default:
      return node.t;
  }
}

/** Whether a row of this kind starts unfolded. */
function startsOpen(kind: RowKind): boolean {
  return kind === "message";
}

/** Whether the row at `key`, of `kind`, is unfolded. */
export function isOpen(state: TreeState, key: string, kind: RowKind): boolean {
  return startsOpen(kind) !== state.toggled.has(key);
}

/** The rows of `message`, its fields at depth 0. */
export function rowsOf(message: MessageNode, state: TreeState): TreeRow[] {
  const rows: TreeRow[] = [];
  const walk = (node: MessageNode, path: string[], depth: number) => {
    if (node.t === "message") {
      for (const [name, field] of node.fields) {
        add(field, [...path, name], name, depth);
      }
    } else if (node.t === "array") {
      node.items.forEach((item, index) => {
        add(item, [...path, String(index)], `[${index}]`, depth);
      });
      if (node.items.length < node.len)
        more(path, node.items.length, node.len, depth);
    } else if (node.t === "bytes") {
      for (let at = 0; at < node.items.length; at += BYTES_PER_ROW) {
        const chunk = node.items.slice(at, at + BYTES_PER_ROW);
        const rowPath = [...path, `bytes:${at}`];
        rows.push({
          key: keyOf(rowPath),
          path: rowPath,
          depth,
          label: `[${at}–${at + chunk.length - 1}]`,
          kind: "byte-row",
          value: chunk.join(" "),
          foldable: false,
          open: false,
        });
      }
      if (node.items.length < node.len)
        more(path, node.items.length, node.len, depth);
    }
  };
  const more = (path: string[], shown: number, len: number, depth: number) => {
    const rowPath = [...path, "more"];
    const next = Math.min(MORE_STEP, len - shown, MOST_OPENED - shown);
    rows.push({
      key: keyOf(rowPath),
      path: rowPath,
      depth,
      label: "",
      kind: "more",
      value:
        next > 0
          ? `Show ${grouped.format(next)} more of ${grouped.format(len)}`
          : `${grouped.format(shown)} of ${grouped.format(len)} shown`,
      foldable: false,
      open: false,
    });
  };
  const add = (
    node: MessageNode,
    path: string[],
    label: string,
    depth: number,
  ) => {
    const key = keyOf(path);
    const kind = kindOf(node);
    const foldable =
      (node.t === "message" && node.fields.length > 0) ||
      ((node.t === "array" || node.t === "bytes") && node.len > 0);
    const open = foldable && isOpen(state, key, kind);
    rows.push({
      key,
      path,
      depth,
      label,
      kind,
      value: valueText(node),
      foldable,
      open,
    });
    if (open) walk(node, path, depth + 1);
  };
  walk(message, [], 0);
  return rows;
}

/** `state` with the row at `key` folded if it was unfolded, and the other way round. */
export function toggle(state: TreeState, key: string): TreeState {
  const toggled = new Set(state.toggled);
  if (toggled.has(key)) toggled.delete(key);
  else toggled.add(key);
  return { ...state, toggled };
}

/**
 * `state` asking for more elements of the array whose "more" row is `moreKey`, from the
 * `shown` it has now.
 */
export function showMore(
  state: TreeState,
  arrayPath: readonly string[],
  shown: number,
): TreeState {
  const counts = new Map(state.counts);
  counts.set(keyOf(arrayPath), Math.min(shown + MORE_STEP, MOST_OPENED));
  return { ...state, counts };
}

/**
 * The arrays to ask the data link for further: every one asked for more than it sends
 * unasked. An array inside a folded one is asked for too; it is cheap, and unfolding
 * the outer one then shows it at once.
 */
export function openedFor(state: TreeState): Opened[] {
  return [...state.counts].map(([key, count]) => ({
    path: key === "" ? [] : key.split("\u0001"),
    count,
  }));
}

/** The path of the array a "more" row belongs to. */
export function arrayOfMore(row: TreeRow): string[] {
  return row.path.slice(0, -1);
}

/** How many elements the array of a "more" row shows now. */
export function shownOf(
  message: MessageNode,
  arrayPath: readonly string[],
): number {
  let node: MessageNode | undefined = message;
  for (const step of arrayPath) {
    if (!node) return 0;
    if (node.t === "message")
      node = node.fields.find(([name]) => name === step)?.[1];
    else if (node.t === "array") node = node.items[Number(step)];
    else return 0;
  }
  return node && (node.t === "array" || node.t === "bytes")
    ? node.items.length
    : 0;
}
