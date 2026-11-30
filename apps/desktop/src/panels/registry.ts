/**
 * The panels this app draws, by the type Foxglove gives each, and the rules for finding
 * them. Every dashboard draws its panels from here, and its "Add panel" menu lists them.
 *
 * # Adding a panel
 *
 * A panel takes one folder and one line in `list.ts`; nothing else in the app changes.
 *
 * 1. Make `src/panels/<type>/`, named after Foxglove's type in kebab case
 *    (`state-transitions/` for `StateTransitions`).
 * 2. In its `index.ts`, export by default `definePanel({...})` with:
 *    - `type`: Foxglove's type, exactly as its layouts write it (`"StateTransitions"`),
 *      so a layout made in Foxglove opens with this panel in its tile;
 *    - `title` and `words`: its name and one line of what it shows, for the menu;
 *    - `sources`: the kinds of source it works on (`context.ts`);
 *    - `defaultConfig`: Foxglove's defaults for its settings, under Foxglove's names;
 *    - `settings(config, topics?)`: its settings tree, declared (`settings.ts`), never
 *      drawn; given the source's topics where there are any, for a tree that lists
 *      them as Foxglove's Map does;
 *    - `load`: `() => import("./<type>-panel")`, its component, fetched with
 *      `next/dynamic` the first time a dashboard shows one;
 *    - `describe(config)`, optional: the topic or path it shows, for its title
 *      (`Raw Messages · /odom`);
 *    - `acceptDrop(config, dropped)`, optional: its settings with a topic or path dragged
 *      onto it, or null when it cannot use it (`describe.ts` has the helpers).
 * 3. Its component takes `{ context }` (`PanelProps`, `context.ts`): its settings and
 *    `setConfig`, the source's topics, the moment shown, and `data`, through which it
 *    says which topics it wants and asks its own Rust processor for what it draws, sized
 *    to what it shows. It draws outside React's render loop and keeps live data out of
 *    React state (`AGENTS.md`).
 * 4. Put the logic in plain files beside it with Vitest tests (`*.test.ts`), as
 *    `markdown/markdown.ts` does, and test the definition with `checkDefinition` from
 *    `registry.test.ts`'s pattern: a valid tree, defaults the tree can read.
 * 5. Add it to `PANELS` in `list.ts`: one import, one entry.
 *
 * A layout's panel of a type with no entry here keeps its tile and settings and says it
 * is not available yet; once its entry is added, the same layout shows it.
 */

import uFuzzy from "@leeoniya/ufuzzy";
import type { ComponentType } from "react";
import type { PanelProps, SourceKind, Topic } from "./context";
import type { Dropped } from "./describe";
import { foxgloveName } from "./names";
import type { SettingsTree } from "./settings";

/** One panel the app draws. */
export interface PanelDefinition<
  Config extends object = Record<string, unknown>,
> {
  /** Foxglove's type for it, as its layouts write it, such as `"Image"`. */
  type: string;
  /** Its name, as Foxglove's menu shows it. */
  title: string;
  /** One line of what it shows, for the menu. */
  words: string;
  /** The kinds of source it works on. */
  sources: readonly SourceKind[];
  /** Foxglove's defaults for its settings. */
  defaultConfig: Config;
  /** Its settings tree for these settings and the source's topics. */
  settings: (config: Config, topics?: readonly Topic[]) => SettingsTree;
  /** Its component, fetched the first time a dashboard shows one. */
  load: () => Promise<{ default: ComponentType<PanelProps<Config>> }>;
  /**
   * What it shows, in a few words for its title beside its name, such as the topic or
   * path it reads (`/odom`, `/odom.twist.twist.linear.x +2`); null when it shows nothing
   * chosen yet, or nothing one topic names.
   */
  describe?: (config: Config) => string | null;
  /**
   * Its settings with a topic or message path dropped on it (`describe.ts`): Plot adds a
   * series, a panel of one topic takes it; null when it cannot use what was dropped.
   */
  acceptDrop?: (config: Config, dropped: Dropped) => Config | null;
}

/** A definition of any panel, as the list holds them. */
// biome-ignore lint/suspicious/noExplicitAny: the list holds panels of every config
export type AnyPanel = PanelDefinition<any>;

/** Declares a panel, checking its settings' shape against its defaults' at compile time. */
export function definePanel<Config extends object>(
  definition: PanelDefinition<Config>,
): PanelDefinition<Config> {
  return definition;
}

/** Every source a panel can work on, for one that works on all. */
export const ANY_SOURCE: readonly SourceKind[] = [
  "bridge",
  "rosbridge",
  "file",
  "machine",
];

/** The panel of `type` in `panels`, if the app draws it. */
export function findDefinition(
  panels: readonly AnyPanel[],
  type: string,
): AnyPanel | undefined {
  return panels.find((panel) => panel.type === type);
}

/** What a panel of `type` is called: its title here, else Foxglove's name for it. */
export function titleOf(panels: readonly AnyPanel[], type: string): string {
  return findDefinition(panels, type)?.title ?? foxgloveName(type);
}

/** The panels in `panels` that work on a source of `kind`, in the list's order. */
export function panelsFor(
  panels: readonly AnyPanel[],
  kind: SourceKind,
): AnyPanel[] {
  return panels.filter((panel) => panel.sources.includes(kind));
}

const fuzzy = new uFuzzy({ intraIns: 2, intraChars: "[a-z\\d' -]" });

/**
 * The panels matching `query` by title, then by their words, best first; with nothing
 * typed, all of them in the order given.
 */
export function searchPanels(
  panels: readonly AnyPanel[],
  query: string,
): AnyPanel[] {
  if (query.trim() === "") return [...panels];
  const titles = panels.map((p) => p.title);
  const byTitle = rank(titles, query);
  const byWords = rank(
    panels.map((p) => `${p.title} ${p.type} ${p.words}`),
    query,
  ).filter((i) => !byTitle.includes(i));
  return [...byTitle, ...byWords].map((i) => panels[i]);
}

function rank(haystack: string[], query: string): number[] {
  const [matches, info, order] = fuzzy.search(haystack, query, 1);
  if (!matches) return [];
  return info && order ? order.map((at) => info.idx[at]) : matches;
}

/** Settings as the panel sees them: its defaults, with what the dashboard keeps over them. */
export function configOf<Config extends object>(
  definition: PanelDefinition<Config>,
  kept: Record<string, unknown>,
): Config {
  return { ...structuredClone(definition.defaultConfig), ...kept } as Config;
}

/**
 * What a panel is called on its tab: a title Foxglove's layout gave it
 * (`foxglovePanelTitle`), else its name, and what it shows (`describe`), if anything.
 */
export function headingOf(
  panels: readonly AnyPanel[],
  type: string,
  kept: Record<string, unknown>,
): { name: string; shows: string | null } {
  const own = kept.foxglovePanelTitle;
  if (typeof own === "string" && own.trim() !== "")
    return { name: own.trim(), shows: null };
  const definition = findDefinition(panels, type);
  const name = definition?.title ?? foxgloveName(type);
  if (!definition?.describe) return { name, shows: null };
  try {
    return { name, shows: definition.describe(configOf(definition, kept)) };
  } catch {
    // A layout's settings of a shape the panel does not expect name nothing.
    return { name, shows: null };
  }
}

/** The settings of a panel of `type` with `dropped` on it, or null when it cannot use it. */
export function dropOnto(
  panels: readonly AnyPanel[],
  type: string,
  kept: Record<string, unknown>,
  dropped: Dropped,
): Record<string, unknown> | null {
  const definition = findDefinition(panels, type);
  if (!definition?.acceptDrop) return null;
  return definition.acceptDrop(configOf(definition, kept), dropped);
}
