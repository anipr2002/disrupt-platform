/**
 * The rules of the User Scripts panel, apart from drawing: making, naming and deleting
 * scripts as Foxglove does, the key that saves one, and where a problem is in the code.
 */

import type { UserNode } from "@/lib/dashboard/layout";
import type { Diagnostic } from "@/lib/user-scripts/compile";
import type { KeyPress } from "@/lib/workbench/signal-list-toggle";

/** User scripts, by id. */
export type Scripts = Readonly<Record<string, UserNode>>;

/** A new script's code, as Foxglove's "Skeleton" template starts one. */
export function skeleton(output: string): string {
  return `// The ./types module gives the types of your input events and messages.
import { Input, Message } from "./types";

// The type of what this script publishes on its output topic.
type Output = {};

// The topics this script reads.
export const inputs = ["/input/topic"];

// The topic it publishes, which any panel can show.
export const output = "${output}";

// Called with each message of an input topic; return a message to publish it.
export default function script(event: Input<"/input/topic">): Output {
  return {};
}
`;
}

/** A new script beside `scripts`: its id, and an output topic no other script writes. */
export function newScript(
  scripts: Scripts,
  makeId: () => string,
): { id: string; script: UserNode } {
  const outputs = new Set(
    Object.values(scripts).flatMap((s) => {
      const found = /export\s+const\s+output\s*=\s*["']([^"']+)["']/.exec(
        s.sourceCode,
      );
      return found ? [found[1]] : [];
    }),
  );
  let n = 1;
  let output = "/studio_script/output_topic";
  while (outputs.has(output)) {
    n += 1;
    output = `/studio_script/output_topic_${n}`;
  }
  const names = new Set(Object.values(scripts).map((s) => s.name));
  let name = "Untitled";
  for (let i = 2; names.has(name); i += 1) name = `Untitled ${i}`;
  return { id: makeId(), script: { name, sourceCode: skeleton(output) } };
}

/** `scripts` with `id` called `name`, trimmed; unchanged for a blank name. */
export function renamed(scripts: Scripts, id: string, name: string): Scripts {
  const script = scripts[id];
  const trimmed = name.trim();
  if (!script || trimmed === "" || trimmed === script.name) return scripts;
  return { ...scripts, [id]: { ...script, name: trimmed } };
}

/** `scripts` without `id`, and the script to show after it: the next, else the last. */
export function deleted(
  scripts: Scripts,
  id: string,
): { scripts: Scripts; selected: string | undefined } {
  const ids = Object.keys(scripts);
  const at = ids.indexOf(id);
  if (at < 0) return { scripts, selected: ids[0] };
  const { [id]: _, ...rest } = scripts;
  const left = Object.keys(rest);
  return { scripts: rest, selected: left[Math.min(at, left.length - 1)] };
}

/** The script to show: the one chosen if it is still there, else the first. */
export function shownScript(
  scripts: Scripts,
  selected: string | undefined,
): string | undefined {
  if (selected !== undefined && selected in scripts) return selected;
  return Object.keys(scripts)[0];
}

/** Whether a key press saves the script and runs it: ⌘S, or Ctrl+S off a Mac. */
export function isScriptSaveKey(press: KeyPress, mac: boolean): boolean {
  const command = mac ? press.metaKey : press.ctrlKey;
  return (
    command &&
    !press.altKey &&
    !press.shiftKey &&
    press.key.toLowerCase() === "s"
  );
}

/** Where a 1-based line and column are in `text`, kept within it. */
export function offsetOf(text: string, line: number, column: number): number {
  let at = 0;
  for (let i = 1; i < line; i += 1) {
    const next = text.indexOf("\n", at);
    if (next < 0) return text.length;
    at = next + 1;
  }
  const end = text.indexOf("\n", at);
  const lineEnd = end < 0 ? text.length : end;
  return Math.min(at + Math.max(0, column - 1), lineEnd);
}

/** A diagnostic's place as the list says it, `12:5`, or null for one with none. */
export function placeOf(diagnostic: Diagnostic): string | null {
  if (diagnostic.line === undefined) return null;
  return `${diagnostic.line}:${diagnostic.column ?? 1}`;
}

/** A value a script logged, as the Logs list shows it. */
export function logText(value: unknown): string {
  if (typeof value === "string") return value;
  if (value === undefined) return "undefined";
  try {
    return JSON.stringify(value) ?? String(value);
  } catch {
    return String(value);
  }
}

/** What a script costs a message, in a unit that shows its figures: µs below 0.1 ms. */
export function costText(msPerMessage: number): string {
  return msPerMessage < 0.1
    ? `${(msPerMessage * 1000).toFixed(1)} µs/message`
    : `${msPerMessage.toFixed(2)} ms/message`;
}
