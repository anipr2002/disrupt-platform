/**
 * The Map panel's settings, under Foxglove's names (`center`, `customTileUrl`,
 * `disabledTopics`, `followTopic`, `layer`, `topicColors`, `zoomLevel`,
 * `maxNativeZoom`), so a layout made in Foxglove opens with the same map. One is this
 * app's own: `historyHidden`, the topics drawn as their latest fix alone.
 */

import { type ComparedRecording, paler, slotOfTopic } from "@/lib/live/compare";
import { SERIES_COLORS } from "@/lib/workbench/palette";
import type { Topic } from "../context";
import type { Setting, SettingsTree } from "../settings";

export interface MapConfig {
  /** Where the map was centred, as Foxglove keeps it. */
  center?: { lat: number; lon: number };
  /** A custom layer's URL, with `{z}`, `{x}` and `{y}`. */
  customTileUrl: string;
  /** Topics not drawn. */
  disabledTopics: string[];
  /** The topic whose latest fix the map keeps in view; empty for none. */
  followTopic: string;
  /** `map` (OpenStreetMap), `satellite` or `custom`. */
  layer: string;
  /** A colour chosen for a topic; others take the palette's, in order. */
  topicColors: Record<string, string>;
  zoomLevel?: number;
  /** The deepest level a custom layer has tiles for; the map enlarges past it. */
  maxNativeZoom?: number;
  /** Topics drawn as their latest fix, without their history. */
  historyHidden?: Record<string, boolean>;
}

/** Foxglove's defaults. */
export const DEFAULT_MAP: MapConfig = {
  customTileUrl: "",
  disabledTopics: [],
  followTopic: "",
  layer: "map",
  topicColors: {},
  maxNativeZoom: 18,
};

/** The deepest level satellite tiles are fetched at, as Foxglove asks for them. */
export const BUILT_IN_DEEPEST = 18;
/** The deepest level OpenStreetMap's standard tiles exist at. */
const OPENSTREETMAP_DEEPEST = 19;

/** What a topic holds for the map, by its schema's name as each encoding writes it. */
export function mapKind(schemaName: string): "fix" | "geojson" | null {
  const bare = schemaName.split(/[/.:]/).pop() ?? "";
  if (
    bare === "NavSatFix" ||
    bare === "LocationFix" ||
    bare === "LocationFixes"
  )
    return "fix";
  if (bare === "GeoJSON") return "geojson";
  return null;
}

/**
 * The source's topics the map can draw, sorted by name, as Foxglove lists them; with
 * recordings compared, each compared recording's topic under the first's of the same
 * name.
 */
export function mapTopics(
  topics: readonly Topic[],
  compared: readonly ComparedRecording[] = [],
): Topic[] {
  return topics
    .filter((topic) => mapKind(topic.schemaName) !== null)
    .map((topic) => ({ topic, at: slotOfTopic(topic.name, compared) }))
    .sort(
      (a, b) =>
        a.at.topic.localeCompare(b.at.topic) ||
        a.at.slot.localeCompare(b.at.slot),
    )
    .map(({ topic }) => topic);
}

/**
 * Each map topic's colour: the one chosen for it, else the palette's in order; a
 * compared recording's topic takes a paler one of the first's of the same name, as
 * Plot draws it.
 */
export function topicColours(
  config: MapConfig,
  topics: readonly Topic[],
  compared: readonly ComparedRecording[] = [],
): Map<string, string> {
  const colours = new Map<string, string>();
  const chosenFor = (name: string) => {
    const chosen = config.topicColors?.[name];
    return typeof chosen === "string" && /^#[0-9a-f]{6}/i.test(chosen)
      ? chosen
      : null;
  };
  let next = 0;
  for (const topic of mapTopics(topics, compared)) {
    const at = slotOfTopic(topic.name, compared);
    const first = at.slot === "A" ? undefined : colours.get(at.topic);
    colours.set(
      topic.name,
      chosenFor(topic.name) ??
        (first
          ? paler(first, 0.45)
          : SERIES_COLORS[next++ % SERIES_COLORS.length]),
    );
  }
  return colours;
}

/** The layer's attribution, which stays on the map, as each provider asks. */
export function attributionOf(layer: string): string {
  if (layer === "satellite")
    return "Tiles © Esri — Source: Esri, i-cubed, USDA, USGS, AEX, GeoEye, Getmapping, Aerogrid, IGN, IGP, UPR-EGP, and the GIS User Community";
  if (layer === "custom") return "";
  return "© OpenStreetMap contributors";
}

/**
 * Why a custom URL cannot be used, as Foxglove checks one, and as the processor will
 * refuse it: only `{x}`, `{y}` and `{z}`, over HTTP or HTTPS.
 */
export function tileUrlProblem(url: string): string | null {
  const trimmed = url.trim();
  if (trimmed === "")
    return "Give the layer a URL, such as https://…/{z}/{x}/{y}.png";
  if (!/^https?:\/\//.test(trimmed))
    return "A tile URL starts with https:// or http://";
  for (const placeholder of trimmed.match(/\{[^}]*\}?/g) ?? []) {
    if (!["{x}", "{y}", "{z}"].includes(placeholder))
      return `The URL may hold only {x}, {y} and {z}, not ${placeholder}`;
  }
  for (const needed of ["{x}", "{y}", "{z}"]) {
    if (!trimmed.includes(needed)) return `The URL needs ${needed}`;
  }
  return null;
}

/** The deepest level the layer the settings choose has tiles for. */
export function deepestTiles(config: MapConfig): number {
  if (config.layer === "satellite") return BUILT_IN_DEEPEST;
  if (config.layer !== "custom") return OPENSTREETMAP_DEEPEST;
  const deepest = config.maxNativeZoom ?? BUILT_IN_DEEPEST;
  return Math.max(0, Math.min(24, Math.round(deepest)));
}

/** The Map panel's settings tree, listing the source's map topics, as Foxglove's does. */
export function settingsTree(
  config: MapConfig,
  topics: readonly Topic[] = [],
): SettingsTree {
  const shown = mapTopics(topics);
  const disabled = new Set(config.disabledTopics ?? []);
  const colours = topicColours(config, topics);
  const general: Setting[] = [
    {
      input: "select",
      key: "layer",
      label: "Tile layer",
      options: [
        { value: "map", label: "OpenStreetMap" },
        { value: "satellite", label: "Satellite" },
        { value: "custom", label: "Custom" },
      ],
    },
  ];
  if (config.layer === "custom") {
    general.push(
      {
        input: "text",
        key: "customTileUrl",
        label: "Tile URL",
        placeholder: "https://…/{z}/{x}/{y}.png",
        help:
          tileUrlProblem(config.customTileUrl ?? "") ??
          "Tiles are fetched by this app and kept on this computer.",
      },
      {
        input: "select",
        key: "maxNativeZoom",
        label: "Deepest tiles",
        options: [18, 19, 20, 21, 22, 23, 24].map((level) => ({
          value: level,
          label: `Level ${level}`,
        })),
        help: "The deepest level the server has tiles for. Past it, tiles are enlarged.",
      },
    );
  }
  general.push(
    {
      input: "select",
      key: "followTopic",
      label: "Follow",
      options: [
        { value: "", label: "Off" },
        ...shown
          .filter(
            (topic) =>
              mapKind(topic.schemaName) === "fix" && !disabled.has(topic.name),
          )
          .map((topic) => ({ value: topic.name, label: topic.name })),
      ],
    },
    {
      input: "number",
      key: "zoomLevel",
      label: "Zoom",
      min: 1,
      max: 24,
      step: 1,
      placeholder: "Fits what is drawn",
    },
  );
  const tree: Setting[] = [...general];
  if (shown.length > 0) {
    tree.push({
      input: "group",
      label: "Topics",
      children: shown.map(
        (topic): Setting => ({
          input: "group",
          label: topic.name,
          children: [
            {
              input: "colour",
              key: ["topicColors", topic.name],
              label: "Colour",
              help:
                [
                  config.topicColors?.[topic.name]
                    ? ""
                    : `Left empty: ${colours.get(topic.name)}, the palette's.`,
                  disabled.has(topic.name)
                    ? "Hidden: show it from the list on the map."
                    : "",
                ]
                  .filter(Boolean)
                  .join(" ") || undefined,
            },
            ...(mapKind(topic.schemaName) === "fix"
              ? [
                  {
                    input: "toggle",
                    key: ["historyHidden", topic.name],
                    label: "Hide history",
                  } as Setting,
                ]
              : []),
          ],
        }),
      ),
    });
  }
  return tree;
}
