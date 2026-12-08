/**
 * The 3D panel with recordings compared, as Foxglove's comparison mode draws them: the
 * first recording's topics are the panel's own, listed in its settings; each topic it
 * draws is drawn from every compared recording too (`/scan` and `//B/scan`), with the
 * first's settings, placed by that recording's own transforms in the same fixed frame
 * (the `three_d` processor keeps them apart). The robot is the first's. No React, no
 * three.js.
 */

import { type ComparedRecording, slotOfTopic } from "@/lib/live/compare";
import { kindOf } from "./config";

/** How opaque a compared recording's drawing is, so the first's reads through it. */
export const TWIN_OPACITY = 0.5;

/** The first recording's topics: those the panel's settings list. */
export function ownTopics<T extends { name: string }>(
  topics: readonly T[],
  compared: readonly ComparedRecording[],
): T[] {
  if (compared.length === 0) return [...topics];
  return topics.filter((t) => slotOfTopic(t.name, compared).slot === "A");
}

/**
 * The name whose settings a section is drawn with: a compared recording's topic
 * (`//B/scan`) by the first's (`/scan`). No ROS name starts with `//`.
 */
export function settingsName(topic: string): string {
  if (!topic.startsWith("//")) return topic;
  const at = topic.indexOf("/", 2);
  return at < 0 ? topic : topic.slice(at);
}

/** Whether a section is a compared recording's. */
export function isTwin(topic: string): boolean {
  return settingsName(topic) !== topic;
}

/**
 * The question's topics with each compared recording's twin of each one it offers,
 * asked as the first's is; a picture's twin is placed by its own recording's
 * calibration.
 */
export function withTwins<Q extends object>(
  asked: Readonly<Record<string, Q>>,
  offered: ReadonlySet<string>,
  compared: readonly ComparedRecording[],
): Record<string, Q> {
  const out: Record<string, Q> = { ...asked };
  for (const other of compared)
    for (const [name, question] of Object.entries(asked)) {
      const twin = `${other.prefix}${name}`;
      if (!offered.has(twin)) continue;
      const info = (question as { cameraInfoTopic?: unknown }).cameraInfoTopic;
      out[twin] =
        typeof info === "string" && info
          ? { ...question, cameraInfoTopic: `${other.prefix}${info}` }
          : { ...question };
    }
  return out;
}

/**
 * The topics wanted, with each compared recording's twin of each it offers: its
 * transforms and what it draws, but not its robot's description or joints, since the
 * robot drawn is the first's.
 */
export function wantedWithTwins(
  wanted: readonly string[],
  topics: readonly { name: string; schemaName: string }[],
  compared: readonly ComparedRecording[],
): string[] {
  const schemas = new Map(topics.map((t) => [t.name, t.schemaName]));
  const out = [...wanted];
  for (const other of compared)
    for (const name of wanted) {
      const twin = `${other.prefix}${name}`;
      const schema = schemas.get(twin);
      if (schema === undefined) continue;
      const kind = kindOf(schema);
      if (kind === "description" || kind === "joints") continue;
      out.push(twin);
    }
  return out;
}
