/**
 * Each panel's `describe` and `acceptDrop` (`registry.ts`): what it shows, for its
 * title, and what it does with a topic or message path dropped on it. Kept together so
 * the rules read as one table and each panel's `index.ts` takes them in one line.
 */

import type { ThreeDConfig } from "./3d/config";
import { isDrawn, kindOf } from "./3d/config";
import { AUDIO_SCHEMAS, type AudioConfig } from "./audio/audio";
import type { CallServiceConfig } from "./call-service";
import {
  type Dropped,
  firstAndMore,
  numberPath,
  pathOrTopic,
  schemaIn,
  setsTopic,
  text,
} from "./describe";
import type { DiagnosticStatusConfig } from "./diagnostic-status-panel";
import type { DiagnosticSummaryConfig } from "./diagnostic-summary";
import { DIAGNOSTIC_SCHEMAS } from "./diagnostic-summary/statuses";
import type { GaugeConfig } from "./gauge/dial";
import type { SliderConfig } from "./global-variable-slider/slider";
import { type ImageConfig, PICTURE_SCHEMAS, topicOf } from "./image/image";
import type { IndicatorConfig } from "./indicator/rules";
import { type MapConfig, mapKind } from "./map/config";
import { NEW_PATH, type PlotConfig } from "./plot/config";
import type { PublishConfig } from "./publish";
import type { RawMessagesConfig } from "./raw-messages";
import type { PanelDefinition } from "./registry";
import { LOG_SCHEMAS, type RosOutConfig } from "./ros-out/rows";
import type { StateTransitionsConfig } from "./state-transitions/runs";
import type { TableConfig } from "./table/shape";
import type { TeleopConfig } from "./teleop/twist";
import {
  pathOf as plot2dPathOf,
  type TwoDimensionalPlotConfig,
} from "./two-dimensional-plot/plot2d";

type Hooks<Config extends object> = Pick<
  PanelDefinition<Config>,
  "describe" | "acceptDrop"
>;

const TWIST = ["geometry_msgs/msg/Twist", "geometry_msgs/Twist"];

/** Series' paths as Foxglove keeps them, enabled ones only, trimmed. */
function seriesOf(paths: unknown): string[] {
  if (!Array.isArray(paths)) return [];
  return paths.flatMap((row) => {
    const r = (row ?? {}) as {
      value?: unknown;
      label?: unknown;
      enabled?: unknown;
    };
    if (r.enabled === false) return [];
    const shown = text(r.label) ?? text(r.value);
    return shown ? [shown] : [];
  });
}

/** A path for one more series, unless the panel has it already. */
function withSeries<Row extends { value: string }>(
  rows: readonly Row[] | undefined,
  value: string | null,
  make: (value: string) => Row,
): Row[] | null {
  if (!value) return null;
  const now = Array.isArray(rows) ? rows : [];
  if (now.some((row) => text(row.value) === value)) return null;
  return [...now, make(value)];
}

export const plotHooks: Hooks<PlotConfig> = {
  describe: (config) =>
    text(config.title) ?? firstAndMore(seriesOf(config.paths)),
  acceptDrop: (config, dropped) => {
    const paths = withSeries(config.paths, numberPath(dropped), (value) => ({
      ...NEW_PATH,
      value,
    }));
    return paths ? { ...config, paths } : null;
  },
};

export const stateTransitionsHooks: Hooks<StateTransitionsConfig> = {
  describe: (config) => firstAndMore(seriesOf(config.paths)),
  acceptDrop: (config, dropped) => {
    const value =
      numberPath(dropped) ??
      (schemaIn(dropped.schema, ["std_msgs/msg/String"]) && !dropped.path
        ? `${dropped.topic}.data`
        : (dropped.path ?? null));
    const paths = withSeries(config.paths, value, (v) => ({
      value: v,
      enabled: true,
      timestampMethod: "receiveTime" as const,
    }));
    return paths ? { ...config, paths } : null;
  },
};

/** A panel reading one number at `path`. */
const onePath = <Config extends { path: string }>(): Hooks<Config> => ({
  describe: (config) => text(config.path),
  acceptDrop: (config, dropped) => {
    const path = numberPath(dropped);
    return path ? { ...config, path } : null;
  },
});
export const gaugeHooks = onePath<GaugeConfig>();

/** 2D Plot reads a whole message, kept as Foxglove keeps it, under `path.value`. */
export const twoDimensionalPlotHooks: Hooks<TwoDimensionalPlotConfig> = {
  describe: (config) => text(plot2dPathOf(config)),
  acceptDrop: (config, dropped) =>
    dropped.numeric
      ? null
      : { ...config, path: { value: pathOrTopic(dropped) } },
};
export const indicatorHooks = onePath<IndicatorConfig>();

/** A panel showing a topic or a path into it, as a tree or rows. */
const topicPath = <Config extends { topicPath: string }>(): Hooks<Config> => ({
  describe: (config) => text(config.topicPath),
  acceptDrop: (config, dropped) => ({
    ...config,
    topicPath: pathOrTopic(dropped),
  }),
});
export const rawMessagesHooks = topicPath<RawMessagesConfig>();
export const tableHooks = topicPath<TableConfig>();

export const audioHooks: Hooks<AudioConfig> = {
  describe: (config) => text(config.topic) ?? null,
  acceptDrop: (config, dropped) =>
    dropped.path || !schemaIn(dropped.schema, AUDIO_SCHEMAS)
      ? null
      : { ...config, topic: dropped.topic },
};

export const imageHooks: Hooks<ImageConfig> = {
  describe: (config) => topicOf(config) || null,
  acceptDrop: (config, dropped) =>
    dropped.path || !schemaIn(dropped.schema, PICTURE_SCHEMAS)
      ? null
      : {
          ...config,
          cameraTopic: undefined,
          imageMode: { ...config.imageMode, imageTopic: dropped.topic },
        },
};

export const threeDHooks: Hooks<ThreeDConfig> = {
  describe: (config) =>
    firstAndMore(
      Object.entries(config.topics ?? {})
        .filter(([, entry]) => entry?.visible !== false)
        .map(([topic]) => topic)
        .sort(),
    ),
  acceptDrop: (config, dropped) => {
    const kind = kindOf(dropped.schema);
    if (dropped.path || !kind) return null;
    // Transforms, joints and the robot's description are read by the panel by
    // themselves; only what it draws as a layer of its own is listed.
    if (!isDrawn(kind)) return config;
    return {
      ...config,
      topics: {
        ...config.topics,
        [dropped.topic]: { ...config.topics?.[dropped.topic], visible: true },
      },
    };
  },
};

export const mapHooks: Hooks<MapConfig> = {
  describe: (config) => text(config.followTopic),
  acceptDrop: (config, dropped) =>
    dropped.path || !mapKind(dropped.schema)
      ? null
      : {
          ...config,
          disabledTopics: (config.disabledTopics ?? []).filter(
            (t) => t !== dropped.topic,
          ),
          followTopic: config.followTopic || dropped.topic,
        },
};

export const rosOutHooks: Hooks<RosOutConfig> = {
  describe: (config) => text(config.topicToRender),
  acceptDrop: setsTopic<RosOutConfig>("topicToRender", LOG_SCHEMAS),
};

export const diagnosticSummaryHooks: Hooks<DiagnosticSummaryConfig> = {
  describe: (config) => text(config.topicToRender),
  acceptDrop: setsTopic<DiagnosticSummaryConfig>(
    "topicToRender",
    DIAGNOSTIC_SCHEMAS,
  ),
};

export const diagnosticStatusHooks: Hooks<DiagnosticStatusConfig> = {
  describe: (config) =>
    text((config as { selectedHardwareId?: unknown }).selectedHardwareId) ??
    text(config.topicToRender),
  acceptDrop: setsTopic<DiagnosticStatusConfig>(
    "topicToRender",
    DIAGNOSTIC_SCHEMAS,
  ),
};

export const teleopHooks: Hooks<TeleopConfig> = {
  describe: (config) => text(config.topic),
  acceptDrop: setsTopic<TeleopConfig>("topic", TWIST),
};

export const publishHooks: Hooks<PublishConfig> = {
  describe: (config) => text(config.topicName),
  acceptDrop: (config, dropped) =>
    dropped.path
      ? null
      : { ...config, topicName: dropped.topic, datatype: dropped.schema },
};

export const callServiceHooks: Hooks<CallServiceConfig> = {
  describe: (config) => text(config.serviceName),
};

export const sliderHooks: Hooks<SliderConfig> = {
  describe: (config) => {
    const name = text(config.globalVariableName);
    return name ? `$${name}` : null;
  },
};

/**
 * The panel a topic or path dropped on empty space opens as, by Foxglove's type: Image
 * for pictures, 3D for what it draws and for transforms, Map for fixes and GeoJSON, Log
 * for log messages, Diagnostics for diagnostics, Teleop for velocities, Plot for one
 * number, and Raw Messages for anything else.
 */
export function panelTypeFor(dropped: Dropped): string {
  if (!dropped.path) {
    if (schemaIn(dropped.schema, PICTURE_SCHEMAS)) return "Image";
    const kind = kindOf(dropped.schema);
    if (kind && (isDrawn(kind) || kind === "transforms") && kind !== "pose")
      return "3D";
    if (mapKind(dropped.schema)) return "map";
    if (schemaIn(dropped.schema, LOG_SCHEMAS)) return "RosOut";
    if (schemaIn(dropped.schema, DIAGNOSTIC_SCHEMAS))
      return "DiagnosticSummary";
  }
  if (numberPath(dropped)) return "Plot";
  return "RawMessages";
}
