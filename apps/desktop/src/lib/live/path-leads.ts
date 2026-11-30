/**
 * The rules of the one field every panel asks for a message path or a topic in
 * (`components/live/path-field.tsx`): what each suggestion is (a topic, a message to go
 * into, a number, some text, an array), whether the panel can use it and why not, what
 * Enter and Tab make of it, and which paths to offer as a first step. The checking and
 * the suggestions come from Rust (Plot's processor, `{"check": …}`); kept free of React.
 */

import type { PathCheck, Suggestion } from "./bridge";

/**
 * What a field must end up holding:
 * - `number`: one number, as a plot's or a gauge's path;
 * - `value`: one value of any kind, as an indicator's;
 * - `any`: a topic or anything in its messages, as Raw Messages' path;
 * - `topic`: a topic, chosen from the source's (or another `choice`).
 */
export type Wants = "number" | "value" | "any" | "topic";

/** One thing the field may hold, by name, where it is not a path: a topic, a frame. */
export interface Choice {
  text: string;
  detail: string;
}

/** What a suggestion reaches. */
export type Reach =
  /** A topic: its whole messages. */
  | "topic"
  /** A message, or a time: has fields after a `.`. */
  | "message"
  /** One number (or a boolean). */
  | "number"
  /** Text. */
  | "text"
  /** Several values, picked from with `[i]`. */
  | "array"
  /** A function after `.@`, or anything else. */
  | "other";

const NUMERIC =
  /^(bool|u?int(8|16|32|64)|float(32|64)|byte|char|number|u?int)$/;
const TEXT = /^w?string$/;
const ARRAY = /\[\d*\]$/;

/** What a field of type `detail` reaches. */
export function reachOf(detail: string): Reach {
  if (ARRAY.test(detail)) return "array";
  if (NUMERIC.test(detail)) return "number";
  if (TEXT.test(detail)) return "text";
  return "message";
}

/** Whether `text` is still only a topic's name: what Rust suggests topics for. */
export const typingTopic = (text: string): boolean =>
  /^\s*[A-Za-z0-9_\-/]*$/.test(text);

/** One row of the field's suggestions. */
export interface Row {
  /** As listed. */
  label: string;
  /** Grey, on the right: a type or schema, or why it cannot be used. */
  detail: string;
  /** The field's whole text once taken. */
  next: string;
  reach: Reach;
  /** False when the panel cannot use it; the row is greyed and passed over. */
  usable: boolean;
}

/** Why a field of `detail` cannot be used where `wants` is asked, or null. */
export function unusable(reach: Reach, detail: string, wants: Wants) {
  if (wants !== "number") return null;
  if (reach === "text") return `${detail}: needs a number`;
  if (reach === "array" && TEXT.test(detail.replace(ARRAY, "")))
    return `${detail}: needs a number`;
  return null;
}

/**
 * The rows for what Rust suggested for `text`. `leads` gives, for a topic, the one
 * field it holds when it holds just one (as `/demo/sine` holds `data`): that topic is
 * offered as the whole path `/demo/sine.data` where a value is wanted, since that is
 * what anyone typing its name is after.
 */
export function rowsOf(
  text: string,
  check: PathCheck,
  wants: Wants,
  leads: ReadonlyMap<string, Choice | null> = new Map(),
): Row[] {
  const topics = typingTopic(text);
  const start = Math.max(0, Math.min(check.replace[0], text.length));
  const end = Math.max(start, Math.min(check.replace[1], text.length));
  const functions = text.slice(0, start).endsWith(".@");
  const rows = check.suggestions.map((s: Suggestion): Row => {
    const next = text.slice(0, start) + s.text + text.slice(end);
    if (topics) {
      const lead = wants === "any" ? undefined : leads.get(s.text);
      if (lead) {
        const reach = reachOf(lead.detail);
        const why = unusable(reach, lead.detail, wants);
        if (reach === "number" || reach === "text") {
          return {
            label: `${s.text}.${lead.text}`,
            detail: why ?? lead.detail,
            next: `${s.text}.${lead.text}`,
            reach,
            usable: why === null,
          };
        }
      }
      return {
        label: s.text,
        detail: s.detail,
        next,
        reach: "topic",
        usable: true,
      };
    }
    if (functions)
      return {
        label: s.text,
        detail: s.detail,
        next,
        reach: "other",
        usable: true,
      };
    const reach = reachOf(s.detail);
    const why = unusable(reach, s.detail, wants);
    return {
      label: s.text,
      detail: why ?? s.detail,
      next,
      reach,
      usable: why === null,
    };
  });
  // What cannot be used goes last, so the first row is one that can.
  return [...rows.filter((r) => r.usable), ...rows.filter((r) => !r.usable)];
}

/** Rows for a field that holds a choice: those containing the text, starting first. */
export function choiceRows(choices: readonly Choice[], text: string): Row[] {
  const typed = text.trim().toLowerCase();
  const bare = typed.replace(/^\//, "");
  const starts = (c: Choice) => {
    const t = c.text.toLowerCase();
    return t.startsWith(typed) || t.replace(/^\//, "").startsWith(bare);
  };
  // A leading slash is optional either way, as ROS 1 writes frames with one and ROS 2
  // without.
  const kept = choices.filter((c) => {
    const t = c.text.toLowerCase();
    return t.includes(typed) || t.replace(/^\//, "").includes(bare);
  });
  return [...kept.filter(starts), ...kept.filter((c) => !starts(c))]
    .slice(0, 100)
    .map((c) => ({
      label: c.text,
      detail: c.detail,
      next: c.text,
      reach: "other",
      usable: true,
    }));
}

/** What taking a row does: the text it leaves, and whether that is the field's value. */
export interface Taken {
  text: string;
  /** True when the field holds what it wants now and keeps it. */
  done: boolean;
}

/**
 * What taking `row` leaves, by Enter (`commit`) or by Tab. Enter keeps what the panel
 * can use and goes on into what it cannot yet: a topic or a message gets its `.` and
 * its fields are listed; an array gets `[0]`. Tab only completes, and goes on the same
 * way, so a person can always type further.
 */
export function taking(row: Row, wants: Wants, commit: boolean): Taken {
  const into = (text: string): Taken => ({ text, done: false });
  switch (row.reach) {
    case "topic":
      if (wants === "topic") return { text: row.next, done: commit };
      if (commit && wants === "any") return { text: row.next, done: true };
      return into(`${row.next}.`);
    case "message":
      if (commit && wants === "any") return { text: row.next, done: true };
      return into(`${row.next}.`);
    case "array":
      if (commit && wants === "any") return { text: row.next, done: true };
      return into(`${row.next}[0]`);
    case "number":
      return { text: row.next, done: commit };
    case "text":
      return { text: row.next, done: commit && wants !== "number" };
    case "other":
      return { text: row.next, done: commit && wants === "topic" };
  }
}

/**
 * The row highlighted for `text`: the one the arrows moved to while that text was typed,
 * if it can still be used, or else the first that can; -1 when none can.
 */
export function highlightedRow(
  rows: readonly Row[],
  chosen: { text: string; at: number } | null,
  text: string,
): number {
  if (chosen && chosen.text === text && rows[chosen.at]?.usable)
    return chosen.at;
  return rows.findIndex((row) => row.usable);
}

/** The row after `from` that can be used, `step` at a time, round at either end. */
export function nextUsable(rows: readonly Row[], from: number, step: 1 | -1) {
  if (rows.length === 0) return -1;
  for (let i = 1; i <= rows.length; i++) {
    const at = (((from + step * i) % rows.length) + rows.length) % rows.length;
    if (rows[at]?.usable) return at;
  }
  return -1;
}

/**
 * Whether what was checked can be kept where `wants` is asked: a plot needs one number;
 * the rest need only a path that fits the definition, which Rust says by naming the
 * type it reaches (its problem then is only Plot's own).
 */
export function fits(check: PathCheck | null, wants: Wants): boolean {
  if (!check) return false;
  if (wants === "number") return check.problem === null;
  if (wants === "value")
    return check.typeName !== null && reachOf(check.typeName) !== "message";
  return check.typeName !== null;
}

/** The problem to show under the field, for what it wants. */
export function problemFor(check: PathCheck | null, wants: Wants) {
  if (!check?.problem) return null;
  if (wants !== "number" && check.typeName !== null) {
    if (wants === "value" && reachOf(check.typeName) === "message")
      return {
        ...check.problem,
        message: `This reaches a whole \`${check.typeName}\`; pick one of its fields`,
      };
    return null;
  }
  return check.problem;
}

// ── Fields of a topic, and the first steps offered in an empty panel ─────────────────

/** Asks Plot's processor to check a path; answers in the wire's shape. */
export type PathAsk = (text: string) => Promise<PathCheck>;

/** Fields already asked for, by path and the schema of its topic. */
const fieldsAsked = new Map<string, Promise<Choice[]>>();

/** The fields after `path` (`/odom` or `/odom.pose`), from the topic's definition. */
export function fieldsOf(
  ask: PathAsk,
  path: string,
  schema: string,
): Promise<Choice[]> {
  const key = `${schema}\u0000${path}`;
  let found = fieldsAsked.get(key);
  if (!found) {
    found = ask(`${path}.`)
      .then((check) => {
        // None yet (the topic not offered yet, say): asked again next time.
        if (check.suggestions.length === 0) fieldsAsked.delete(key);
        return check.suggestions.map((s) => ({
          text: s.text,
          detail: s.detail,
        }));
      })
      .catch(() => {
        fieldsAsked.delete(key);
        return [];
      });
    fieldsAsked.set(key, found);
  }
  return found;
}

/** The field a topic holds when it holds just one, as `std_msgs/Float64` holds `data`. */
export async function leadOf(
  ask: PathAsk,
  topic: string,
  schema: string,
): Promise<Choice | null> {
  const fields = await fieldsOf(ask, topic, schema);
  return fields.length === 1 ? (fields[0] ?? null) : null;
}

/** Fields that say when or where a message was made, not what it measured. */
const BOOKKEEPING = new Set([
  "header",
  "stamp",
  "seq",
  "frame_id",
  "timestamp",
]);

/**
 * Up to `most` paths a panel could show, as one-click first steps: for a number, the
 * first number in each topic (topics holding just one number first, as `/demo/sine`);
 * for a value, the first value; topics themselves where anything will do. Looks no
 * further than a few levels into each message and a few dozen questions in all.
 */
export async function firstSteps(
  ask: PathAsk | null,
  topics: readonly { name: string; schemaName: string }[],
  wants: Wants,
  most = 5,
): Promise<string[]> {
  if (wants === "any" || wants === "topic" || !ask)
    return topics.slice(0, most).map((t) => t.name);
  // A measurement is what is wanted first; a count or a size only where a topic holds
  // nothing else, as `std_msgs/Int32`.
  const FLOAT = /^(float(32|64)|number)$/;
  let single = false;
  const usable = (detail: string) => {
    const reach = reachOf(detail);
    if (reach === "number") return single || FLOAT.test(detail);
    return wants === "value" && reach === "text" && single;
  };
  let budget = 60;
  const first = async (
    path: string,
    schema: string,
    depth: number,
  ): Promise<string | null> => {
    if (budget-- <= 0) return null;
    const fields = await fieldsOf(ask, path, schema);
    for (const field of fields)
      if (!BOOKKEEPING.has(field.text) && usable(field.detail))
        return `${path}.${field.text}`;
    if (depth >= 3) return null;
    for (const field of fields) {
      if (BOOKKEEPING.has(field.text) || reachOf(field.detail) !== "message")
        continue;
      const found = await first(`${path}.${field.text}`, schema, depth + 1);
      if (found) return found;
    }
    return null;
  };
  const listed = topics.slice(0, 40);
  const counts = await Promise.all(
    listed.map((t) =>
      fieldsOf(ask, t.name, t.schemaName).then((f) => f.length),
    ),
  );
  // One-field topics first: their one field is what they are for.
  const order = listed
    .map((topic, i) => ({ topic, one: counts[i] === 1 }))
    .filter((_, i) => (counts[i] ?? 0) > 0)
    .sort((a, b) => Number(b.one) - Number(a.one));
  const found: string[] = [];
  for (const { topic, one } of order) {
    if (found.length >= most || budget <= 0) break;
    single = one;
    const path = await first(topic.name, topic.schemaName, 0);
    if (path) found.push(path);
  }
  return found;
}
