/**
 * Raw Messages' `topicPath`, as Foxglove writes it: a topic, and the field of its
 * messages to show, such as `/odom.pose.pose` or `/scan.ranges[3]`. Read here into the
 * topic and the steps into the message, and used to find that part of a message the
 * processor sent. Free of React and the page.
 */

import type { MessageNode, Opened } from "@/lib/live/bridge";

/** What a `topicPath` asks for. */
export interface Asked {
  topic: string;
  /** Field names and indexes into the message, in order. */
  steps: (string | number)[];
  /** What of the path is not followed yet, such as a filter or a slice; null when all is. */
  unfollowed: string | null;
}

const NAME = /^[A-Za-z_][A-Za-z0-9_]*/;

/** The topic and steps of `topicPath`. */
export function readPath(topicPath: string): Asked {
  const text = topicPath.trim();
  let topic: string;
  let rest: string;
  if (text.startsWith('"')) {
    const end = text.indexOf('"', 1);
    topic = end < 0 ? text.slice(1) : text.slice(1, end);
    rest = end < 0 ? "" : text.slice(end + 1);
  } else {
    const end = text.search(/[^A-Za-z0-9_\-/]/);
    topic = end < 0 ? text : text.slice(0, end);
    rest = end < 0 ? "" : text.slice(end);
  }
  const steps: (string | number)[] = [];
  while (rest !== "") {
    if (rest.startsWith(".")) {
      const name = NAME.exec(rest.slice(1));
      if (!name) break;
      steps.push(name[0]);
      rest = rest.slice(1 + name[0].length);
      continue;
    }
    const index = /^\[(\d+)\]/.exec(rest);
    if (index) {
      steps.push(Number(index[1]));
      rest = rest.slice(index[0].length);
      continue;
    }
    break;
  }
  return { topic, steps, unfollowed: rest === "" ? null : rest };
}

/** What the processor must open for `steps` to reach an element of an array. */
export function openedForSteps(steps: readonly (string | number)[]): Opened[] {
  const opened: Opened[] = [];
  steps.forEach((step, at) => {
    if (typeof step === "number")
      opened.push({ path: steps.slice(0, at).map(String), count: step + 1 });
  });
  return opened;
}

/** The part of `message` that `steps` reach, or null when it has no such part. */
export function partOf(
  message: MessageNode,
  steps: readonly (string | number)[],
): MessageNode | null {
  let node: MessageNode = message;
  for (const step of steps) {
    if (typeof step === "number") {
      if (node.t !== "array") return null;
      const item: MessageNode | undefined = node.items[step];
      if (!item) return null;
      node = item;
    } else {
      if (node.t !== "message") return null;
      const field = node.fields.find(([name]) => name === step);
      if (!field) return null;
      node = field[1];
    }
  }
  return node;
}

/** Whether a node is drawn as rows of its own, rather than one value. */
export function hasRows(node: MessageNode): boolean {
  return node.t === "message" || node.t === "array" || node.t === "bytes";
}

/** The label a single value is shown under: its last step. */
export function labelOf(steps: readonly (string | number)[]): string {
  const last = steps[steps.length - 1];
  return last === undefined
    ? "value"
    : typeof last === "number"
      ? `[${last}]`
      : last;
}
