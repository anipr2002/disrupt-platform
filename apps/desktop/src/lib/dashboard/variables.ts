/**
 * A dashboard's variables, as Foxglove's: named JSON values (numbers, text, booleans,
 * arrays, objects) kept with the dashboard under `globalVariables`, set by hand in the
 * dashboard's Variables or by a Variable Slider, and read by message paths that name
 * them as `$name`.
 *
 * Paths read them where FoxQL allows a variable: an index or a slice's bounds
 * (`/topic.items[$i]`, `[$start:$end]`), a filter's value (`{id==$robot}`), and a
 * function's number (`.@mul($k)`). A panel resolves its paths here before it asks Rust,
 * writing each variable's value in its place, so a processor sees an ordinary path and a
 * change to a variable is a change to the path, read again at once. A variable that is
 * not set, or whose value cannot stand where it is named (text as an index), is left as
 * `$name`, which Rust reads as no value, as Foxglove does.
 *
 * Kept free of React; `src/panels/variables.ts` gives panels hooks over it.
 */

/** A dashboard's variables, by name. */
export type Variables = Readonly<Record<string, unknown>>;

const isObject = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);

/** `value` as a dashboard's variables, or none when it is not an object. */
export function readVariables(value: unknown): Record<string, unknown> {
  if (!isObject(value)) return {};
  const out: Record<string, unknown> = {};
  for (const [name, held] of Object.entries(value))
    if (name !== "") out[name] = held;
  return out;
}

const isIdentStart = (c: string) => /[A-Za-z_]/.test(c);
const isIdent = (c: string) => /[A-Za-z0-9_]/.test(c);

/** How `value` is written where a path takes an index, if it can be one. */
function asIndex(value: unknown): string | null {
  if (typeof value === "number" && Number.isSafeInteger(value))
    return String(value);
  if (typeof value === "string" && /^-?\d+$/.test(value.trim()))
    return value.trim();
  return null;
}

/** How `value` is written where a filter compares with it, if it can be. */
function asFilterValue(value: unknown): string | null {
  if (typeof value === "number" && Number.isFinite(value)) return String(value);
  if (typeof value === "boolean") return String(value);
  if (typeof value === "string") {
    // FoxQL's text has no escapes: quoted with whichever quote it does not hold.
    if (!value.includes('"')) return `"${value}"`;
    if (!value.includes("'")) return `'${value}'`;
  }
  return null;
}

/** How `value` is written as a function's number, if it is one. */
function asNumber(value: unknown): string | null {
  return typeof value === "number" && Number.isFinite(value)
    ? String(value)
    : null;
}

/** The variables `text` names, each once, in order. */
export function variablesIn(text: string): string[] {
  const names: string[] = [];
  scan(text, (name) => {
    if (!names.includes(name)) names.push(name);
    return null;
  });
  return names;
}

/**
 * `text` with each variable it names written as its value, where the value can stand
 * there; the rest left as written.
 */
export function resolvePath(text: string, variables: Variables): string {
  if (!text.includes("$")) return text;
  return scan(text, (name, inside) => {
    if (!Object.hasOwn(variables, name)) return null;
    const value = variables[name];
    switch (inside) {
      case "[":
        return asIndex(value);
      case "{":
        return asFilterValue(value);
      case "(":
        return asNumber(value);
      default:
        return null;
    }
  });
}

/**
 * Walks `text`, calling `replace` with each `$name` outside quotes and the bracket it
 * is inside; writes what it gives in its place, or the name as written for null.
 */
function scan(
  text: string,
  replace: (name: string, inside: string | null) => string | null,
): string {
  let out = "";
  let quote: string | null = null;
  const open: string[] = [];
  let i = 0;
  while (i < text.length) {
    const c = text[i];
    if (quote) {
      if (c === quote) quote = null;
      out += c;
      i++;
      continue;
    }
    // Text in a filter, or a field name in double quotes, is never a variable.
    if (c === '"' || (c === "'" && open.at(-1) === "{")) {
      quote = c;
    } else if (c === "[" || c === "{" || c === "(") {
      open.push(c);
    } else if (c === "]" || c === "}" || c === ")") {
      open.pop();
    } else if (c === "$" && isIdentStart(text[i + 1] ?? "")) {
      let end = i + 1;
      while (end < text.length && isIdent(text[end])) end++;
      const name = text.slice(i + 1, end);
      out += replace(name, open.at(-1) ?? null) ?? text.slice(i, end);
      i = end;
      continue;
    }
    out += c;
    i++;
  }
  return out;
}

/** Whether two sets of variables hold the same, by value. */
export function sameVariables(a: Variables, b: Variables): boolean {
  const keys = Object.keys(a);
  if (keys.length !== Object.keys(b).length) return false;
  return keys.every(
    (key) =>
      Object.hasOwn(b, key) &&
      JSON.stringify(a[key]) === JSON.stringify(b[key]),
  );
}

/**
 * The variables of the dashboard shown, as panels read them: the latest at once, told
 * to whoever listens on each change, and each change made here handed to `onChange` to
 * keep with the dashboard.
 */
export class VariableStore {
  private variables: Variables = {};
  private readonly listeners = new Set<() => void>();
  /** Keeps a change made here with the dashboard. */
  onChange: (next: Variables) => void = () => {};

  get = (): Variables => this.variables;

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  /** Sets those named in `patch`, keeping the rest; `undefined` takes one away. */
  set = (patch: Readonly<Record<string, unknown>>): void => {
    const next: Record<string, unknown> = { ...this.variables };
    for (const [name, value] of Object.entries(patch)) {
      if (name === "") continue;
      if (value === undefined) delete next[name];
      else next[name] = value;
    }
    if (sameVariables(next, this.variables)) return;
    this.variables = next;
    this.tell();
    this.onChange(next);
  };

  /** What the dashboard holds now, as when it is read again or another is shown. */
  replace(variables: Variables): void {
    if (sameVariables(variables, this.variables)) return;
    this.variables = variables;
    this.tell();
  }

  private tell() {
    for (const listener of this.listeners) listener();
  }
}

/** What a variable's value is, in words, as the Variables list says it. */
export function kindOf(value: unknown): string {
  if (typeof value === "number") return "number";
  if (typeof value === "boolean") return "boolean";
  if (typeof value === "string") return "text";
  if (Array.isArray(value)) return "list";
  if (value === null) return "null";
  return "object";
}

/** A value as it is written to be edited: JSON, but text bare where it reads as text. */
export function textOfValue(value: unknown): string {
  if (typeof value === "string") {
    const read = valueOfText(value);
    return typeof read === "string" && read === value
      ? value
      : JSON.stringify(value);
  }
  return JSON.stringify(value) ?? "";
}

/**
 * What a person typed as a value: JSON where it is JSON (`2`, `true`, `"a"`, `[1, 2]`,
 * `{"x": 1}`), else the text as typed, so `robot1` needs no quotes.
 */
export function valueOfText(text: string): unknown {
  const trimmed = text.trim();
  if (trimmed === "") return "";
  try {
    return JSON.parse(trimmed) as unknown;
  } catch {
    return text;
  }
}

/** Whether `name` can be named in a message path, as `$name`. */
export const isVariableName = (name: string): boolean =>
  /^[A-Za-z_][A-Za-z0-9_]*$/.test(name);
