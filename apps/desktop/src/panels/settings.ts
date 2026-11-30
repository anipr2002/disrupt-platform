/**
 * A panel's settings, declared as Foxglove declares them: a tree of fields read from
 * the panel's settings and written back into them, under Foxglove's names, so a layout
 * made in Foxglove shows the same settings here and saves back unchanged.
 *
 * A panel only declares the tree (`settings` in its registry entry); the settings panel
 * (`src/panels/settings/`) draws every kind of field once, for every panel. The rules for
 * reading and writing settings are here, free of React, so they can be tested.
 *
 * A field's `key` is where its value is in the settings: a name, or a path of names and
 * indexes such as `["imageMode", "imageTopic"]`. A group's `key`, if it has one, is where
 * its fields' keys start; a list's is the array its rows are, each row's fields' keys
 * starting at its item.
 */

/** One step into a panel's settings: a name in an object or an index in an array. */
export type Key = string | number;

/** Where a value is in a panel's settings. */
export type KeyPath = readonly Key[];

interface Base {
  /** Where its value is, from the group or row it is in. */
  key: Key | KeyPath;
  /** What it is called, in sentence case. */
  label: string;
  /** A line of words under it, when its label is not enough. */
  help?: string;
}

/** A line of text, or several. */
export interface TextField extends Base {
  input: "text";
  placeholder?: string;
  /** Several lines, as Markdown's text is. */
  multiline?: boolean;
}

/** A number, kept within its bounds. Left empty, the key is taken out of the settings. */
export interface NumberField extends Base {
  input: "number";
  min?: number;
  max?: number;
  step?: number;
  /** Shown after it, such as `px` or `Hz`. */
  unit?: string;
  placeholder?: string;
}

export interface ToggleField extends Base {
  input: "toggle";
}

/** One value of a few, by its label. */
export interface SelectField extends Base {
  input: "select";
  options: readonly { value: string | number | boolean; label: string }[];
  /** The value the panel uses while none is chosen, shown as the default. */
  fallback?: string | number | boolean;
}

/** A colour, as Foxglove writes one: `#rrggbb`, or `#rrggbbaa` with `alpha`. */
export interface ColourField extends Base {
  input: "colour";
  alpha?: boolean;
  /** The colour used while none is chosen, by the row of a list it is in. */
  automatic?: (row: number) => string;
}

/** Two colours, the ends of a gradient, as `["#rrggbb", "#rrggbb"]`. */
export interface GradientField extends Base {
  input: "gradient";
}

/** A topic of the source, by name. */
export interface TopicField extends Base {
  input: "topic";
  /** Only topics of these schemas are offered; any when left out. */
  schemas?: readonly string[];
  /** A topic the source does not offer may be named, as one this app will publish. */
  fresh?: boolean;
  placeholder?: string;
}

/** A message path such as `/odom.pose.pose.position.x`, checked by Rust as it is typed. */
export interface PathField extends Base {
  input: "path";
  /** Whether it must reach one number, as a plot's does. */
  numeric?: boolean;
  /** Whether it must reach one value of any kind rather than a message, as an indicator's. */
  leaf?: boolean;
  placeholder?: string;
}

/**
 * A coordinate frame, by name, offered from the transforms heard on the source's
 * transform topics while some panel wants them; any name may be typed.
 */
export interface FrameField extends Base {
  input: "frame";
  placeholder?: string;
}

export type Field =
  | TextField
  | NumberField
  | ToggleField
  | SelectField
  | ColourField
  | GradientField
  | TopicField
  | PathField
  | FrameField;

/** Fields shown together under a label, which a person may fold away. */
export interface Group {
  input: "group";
  label: string;
  /** Where its fields' keys start; the group's own place when left out. */
  key?: Key | KeyPath;
  children: readonly Setting[];
  /** Folded when first shown. */
  collapsed?: boolean;
}

/** Rows of the same fields, one per item of an array, as Plot's series are. */
export interface List {
  input: "list";
  /** The array. */
  key: Key | KeyPath;
  label: string;
  /** What each row is called, from its item. */
  title: (item: unknown, index: number) => string;
  /** Each row's fields, their keys starting at its item. */
  children: readonly Setting[];
  /** A new row's item. */
  make: () => unknown;
  /** The words on the button that adds a row, such as `Add series`. */
  addLabel: string;
  /** The most rows it may have. */
  most?: number;
}

export type Setting = Field | Group | List;

/** A panel's settings, as its registry entry declares them. */
export type SettingsTree = readonly Setting[];

// ── Reading and writing settings ────────────────────────────────────────────────────

/** `key` as a path. */
export const keyPath = (key: Key | KeyPath): KeyPath =>
  Array.isArray(key) ? key : [key as Key];

const isObject = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);

/** The value at `path` in `value`, or undefined. */
export function getAt(value: unknown, path: KeyPath): unknown {
  let here = value;
  for (const key of path) {
    if (typeof key === "number") {
      if (!Array.isArray(here)) return undefined;
      here = here[key];
    } else {
      if (!isObject(here)) return undefined;
      here = here[key];
    }
  }
  return here;
}

/**
 * `value` with `next` at `path`, every object and array on the way copied, not changed,
 * and made where missing. `undefined` takes the key out of its object.
 */
export function setAt(value: unknown, path: KeyPath, next: unknown): unknown {
  if (path.length === 0) return next;
  const [key, ...rest] = path;
  if (typeof key === "number") {
    const array = Array.isArray(value) ? [...value] : [];
    array[key] = setAt(array[key], rest, next);
    return array;
  }
  const object = isObject(value) ? { ...value } : {};
  const changed = setAt(object[key], rest, next);
  if (changed === undefined) delete object[key];
  else object[key] = changed;
  return object;
}

/** The items of the list at `path`: none when it is missing or not an array. */
export function rowsAt(value: unknown, path: KeyPath): unknown[] {
  const rows = getAt(value, path);
  return Array.isArray(rows) ? rows : [];
}

/** `value` with `item` after the rows at `path`; unchanged once there are `most`. */
export function addRow(
  value: unknown,
  path: KeyPath,
  item: unknown,
  most = Number.POSITIVE_INFINITY,
): unknown {
  const rows = rowsAt(value, path);
  if (rows.length >= most) return value;
  return setAt(value, path, [...rows, item]);
}

/** `value` without row `index` of the list at `path`. */
export function removeRow(
  value: unknown,
  path: KeyPath,
  index: number,
): unknown {
  const rows = rowsAt(value, path);
  if (index < 0 || index >= rows.length) return value;
  return setAt(
    value,
    path,
    rows.filter((_, i) => i !== index),
  );
}

/** `value` with row `from` of the list at `path` moved to stand at `to`. */
export function moveRow(
  value: unknown,
  path: KeyPath,
  from: number,
  to: number,
): unknown {
  const rows = [...rowsAt(value, path)];
  if (from === to || !(from in rows) || to < 0 || to >= rows.length)
    return value;
  const [moving] = rows.splice(from, 1);
  rows.splice(to, 0, moving);
  return setAt(value, path, rows);
}

/** What a person typed or chose, as the value a field keeps, or why it cannot be. */
export type Taken =
  | { ok: true; value: unknown }
  | { ok: false; problem: string };

const HEX = /^#(?:[0-9a-f]{3}|[0-9a-f]{6}|[0-9a-f]{8})$/i;

/** What `field` keeps for `input`, as typed or chosen. */
export function take(field: Field, input: string | boolean): Taken {
  switch (field.input) {
    case "toggle":
      return { ok: true, value: input === true || input === "true" };
    case "number": {
      const text = String(input).trim();
      if (text === "") return { ok: true, value: undefined };
      const number = Number(text);
      if (!Number.isFinite(number))
        return { ok: false, problem: `${text} is not a number` };
      if (field.min !== undefined && number < field.min)
        return { ok: false, problem: `At least ${field.min}` };
      if (field.max !== undefined && number > field.max)
        return { ok: false, problem: `At most ${field.max}` };
      return { ok: true, value: number };
    }
    case "select": {
      const found = field.options.find(
        (o) => String(o.value) === String(input),
      );
      return found
        ? { ok: true, value: found.value }
        : { ok: false, problem: `${String(input)} is not one of the choices` };
    }
    case "colour": {
      const text = String(input).trim();
      if (!HEX.test(text))
        return { ok: false, problem: "A colour is written #rrggbb" };
      return { ok: true, value: text.toLowerCase() };
    }
    case "gradient":
      return { ok: false, problem: "A gradient takes two colours" };
    case "text":
    case "topic":
    case "path":
    case "frame":
      return { ok: true, value: String(input) };
  }
}

/** What a field shows for the value it keeps: a gradient's ends, a colour, the rest as is. */
export function shownValue(field: Field, value: unknown): unknown {
  switch (field.input) {
    case "gradient": {
      const [a, b] = Array.isArray(value) ? value : [];
      return [
        typeof a === "string" && HEX.test(a) ? a : "#000000",
        typeof b === "string" && HEX.test(b) ? b : "#ffffff",
      ];
    }
    case "colour":
      return typeof value === "string" && HEX.test(value) ? value : "";
    case "toggle":
      return value === true;
    case "number":
      return typeof value === "number" && Number.isFinite(value) ? value : null;
    default:
      return typeof value === "string" ||
        typeof value === "number" ||
        typeof value === "boolean"
        ? value
        : "";
  }
}

/** One field of a tree, with where its value is in the settings and what it holds. */
export interface Placed {
  field: Field;
  path: KeyPath;
  value: unknown;
}

/**
 * Every field the tree shows for `config`, in order: a list's fields once per row. For
 * tests, and for the keyboard to reach the first field.
 */
export function fieldsOf(
  tree: SettingsTree,
  config: unknown,
  base: KeyPath = [],
): Placed[] {
  return tree.flatMap((setting): Placed[] => {
    if (setting.input === "group") {
      const at =
        setting.key === undefined ? base : [...base, ...keyPath(setting.key)];
      return fieldsOf(setting.children, config, at);
    }
    if (setting.input === "list") {
      const at = [...base, ...keyPath(setting.key)];
      return rowsAt(config, at).flatMap((_, index) =>
        fieldsOf(setting.children, config, [...at, index]),
      );
    }
    const path = [...base, ...keyPath(setting.key)];
    return [{ field: setting, path, value: getAt(config, path) }];
  });
}

/**
 * Why a tree a panel declares is wrong, for its own tests: two settings of one group
 * at one key, a list with no rows' fields, a select with no choices.
 */
export function treeProblems(tree: SettingsTree, where = ""): string[] {
  const problems: string[] = [];
  const seen = new Set<string>();
  for (const setting of tree) {
    const at = `${where}${setting.label}`;
    if (setting.input !== "group" || setting.key !== undefined) {
      const key = JSON.stringify(keyPath(setting.key ?? []));
      if (seen.has(key)) problems.push(`${at}: another setting has its key`);
      seen.add(key);
    }
    if (setting.label.trim() === "") problems.push(`${at}: no label`);
    if (setting.input === "group")
      problems.push(...treeProblems(setting.children, `${at} › `));
    if (setting.input === "list") {
      if (setting.children.length === 0)
        problems.push(`${at}: rows hold nothing`);
      problems.push(...treeProblems(setting.children, `${at} › `));
    }
    if (setting.input === "select" && setting.options.length === 0)
      problems.push(`${at}: no choices`);
  }
  return problems;
}
