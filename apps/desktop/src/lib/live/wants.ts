/**
 * What a window shows of a bridge, worked out from its dashboard: the topics of its Raw
 * Messages panels, the paths its plots draw, and whether its topic list is open (which
 * shows every topic's rate, and so takes every topic). The bridge subscribes to a topic
 * only while some window wants it. Kept free of React so the rule can be tested.
 */

import { type Node, panelsOf } from "@/lib/dashboard/layout";
/** What a window shows: its Raw Messages panels' topics, the paths it plots, and whether the topic list is open. */
export interface Wants {
  topics: string[];
  paths: string[];
  all: boolean;
}

/** Everything the dashboard `layout` shows, with the topic list open or not. */
export function wantsOf(layout: Node | null, listOpen: boolean): Wants {
  const topics = new Set<string>();
  const paths = new Set<string>();
  for (const panel of panelsOf(layout)) {
    if (panel.kind === "raw_messages") topics.add(panel.topic);
    if (panel.kind === "plot")
      for (const path of panel.signals) paths.add(path);
  }
  return {
    topics: [...topics].sort(),
    paths: [...paths].sort(),
    all: listOpen,
  };
}

/** The same for the same wants, so a window says them again only when they change. */
export function wantsKey(wants: Wants): string {
  return JSON.stringify(wants);
}
