/**
 * Panels to start an empty dashboard with, made from the source's topics: a camera's
 * pictures, the robot in 3D, fixes on a map, its numbers plotted, its log. Foxglove's
 * "generate a layout", in miniature. Kept free of React so the rule can be tested.
 */

import { isDrawn, kindOf } from "@/panels/3d/config";
import type { SourceKind, Topic } from "@/panels/context";
import { type Dropped, numberPath, schemaIn } from "@/panels/describe";
import { DIAGNOSTIC_SCHEMAS } from "@/panels/diagnostic-summary/statuses";
import { PICTURE_SCHEMAS } from "@/panels/image/image";
import { mapKind } from "@/panels/map/config";
import { type AnyPanel, configOf, findDefinition } from "@/panels/registry";
import { LOG_SCHEMAS } from "@/panels/ros-out/rows";
import type { Config, Node, Tabs } from "./layout";

/** The most panels offered. */
export const MOST_SUGGESTED = 4;
/** The most series a suggested Plot starts with. */
const MOST_SERIES = 3;

/** One panel offered for an empty dashboard. */
export interface Suggestion {
  /** Foxglove's type, such as `"Image"`. */
  type: string;
  /** Its name, as the menu shows it. */
  title: string;
  /** The topics it starts with, for its label: `/tf, /scan +2`. */
  topics: string[];
  config: Config;
}

const dropOf = (topic: Topic): Dropped => ({
  topic: topic.name,
  schema: topic.schemaName,
});

/** Topics of the middleware itself, the least telling about the robot. */
const PLUMBING =
  /^\/(foxglove_bridge\/|parameter_events$|rosout(_agg)?$|connected_clients$|client_count$|rosapi\/)/;

/** The robot's own topics first, the middleware's after. */
const plumbingLast = (topics: readonly Topic[]): Topic[] => [
  ...topics.filter((t) => !PLUMBING.test(t.name)),
  ...topics.filter((t) => PLUMBING.test(t.name)),
];

/** A depth camera's pictures are the least telling to start with. */
const depthLast = (a: Topic, b: Topic) =>
  Number(/depth/i.test(a.name)) - Number(/depth/i.test(b.name)) ||
  a.name.localeCompare(b.name);

/**
 * Up to `MOST_SUGGESTED` panels for the source's `topics`, in this order where it has
 * them: Image of a camera, 3D of what it draws (not poses alone), Map of its fixes, Plot
 * of its single numbers, Log, Diagnostics; then Raw Messages of a topic none of those
 * took, so a source with any topic offers something.
 */
export function suggestPanels(
  panels: readonly AnyPanel[],
  kind: SourceKind,
  topics: readonly Topic[],
): Suggestion[] {
  const made: Suggestion[] = [];
  const used = new Set<string>();
  const offer = (type: string, chosen: readonly Topic[]) => {
    const definition = findDefinition(panels, type);
    if (!definition?.acceptDrop || chosen.length === 0) return;
    if (!definition.sources.includes(kind)) return;
    let config: Config = configOf(definition, {}) as Config;
    const took: string[] = [];
    for (const topic of chosen) {
      const next = definition.acceptDrop(config, dropOf(topic));
      if (!next) continue;
      config = next as Config;
      took.push(topic.name);
      used.add(topic.name);
    }
    if (took.length > 0)
      made.push({ type, title: definition.title, topics: took, config });
  };

  const pictures = topics
    .filter((t) => schemaIn(t.schemaName, PICTURE_SCHEMAS))
    .sort(depthLast);
  offer("Image", pictures.slice(0, 1));

  const drawn = topics.filter((t) => {
    const k = kindOf(t.schemaName);
    return k !== null && (isDrawn(k) || k === "transforms");
  });
  if (drawn.some((t) => kindOf(t.schemaName) !== "pose")) {
    // Transforms first in the label, as a person names a robot's 3D view.
    const sorted = [...drawn].sort(
      (a, b) =>
        Number(kindOf(b.schemaName) === "transforms") -
          Number(kindOf(a.schemaName) === "transforms") ||
        a.name.localeCompare(b.name),
    );
    offer("3D", sorted);
  }

  offer(
    "map",
    topics.filter((t) => mapKind(t.schemaName) !== null),
  );
  offer(
    "Plot",
    plumbingLast(topics.filter((t) => numberPath(dropOf(t)) !== null)).slice(
      0,
      MOST_SERIES,
    ),
  );
  offer(
    "RosOut",
    topics.filter((t) => schemaIn(t.schemaName, LOG_SCHEMAS)).slice(0, 1),
  );
  offer(
    "DiagnosticSummary",
    topics
      .filter((t) => schemaIn(t.schemaName, DIAGNOSTIC_SCHEMAS))
      .slice(0, 1),
  );
  if (made.length < MOST_SUGGESTED) {
    const rest = plumbingLast(topics).find((t) => !used.has(t.name));
    if (rest) offer("RawMessages", [rest]);
  }
  return made.slice(0, MOST_SUGGESTED);
}

/** A suggestion's label after its name: its first topics and how many more. */
export function suggestionLabel(suggestion: Suggestion): string {
  const [a, b, ...rest] = suggestion.topics;
  const shown = b ? `${a}, ${b}` : (a ?? "");
  return rest.length > 0 ? `${shown} +${rest.length}` : shown;
}

/**
 * Panels laid out together: one alone, two side by side, three as two columns with the
 * second split, four as two columns of two.
 */
export function arrange(
  panels: readonly Tabs["panels"][number][],
): Node | null {
  const stacks: Tabs[] = panels.map((panel) => ({
    kind: "tabs",
    panels: [panel],
    active: 0,
  }));
  if (stacks.length === 0) return null;
  if (stacks.length === 1) return stacks[0];
  const column = (nodes: Tabs[]): Node =>
    nodes.length === 1
      ? nodes[0]
      : {
          kind: "split",
          direction: "column",
          children: nodes,
          sizes: nodes.map(() => 1 / nodes.length),
        };
  const half = Math.ceil(stacks.length / 2);
  // Two columns, the first holding the larger half when the count is odd: the first
  // panel offered, the most telling, gets the most room.
  const left = stacks.length === 3 ? stacks.slice(0, 1) : stacks.slice(0, half);
  const right = stacks.length === 3 ? stacks.slice(1) : stacks.slice(half);
  return {
    kind: "split",
    direction: "row",
    children: [column(left), column(right)],
    sizes: [0.5, 0.5],
  };
}
