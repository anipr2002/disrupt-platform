/**
 * The 3D panel's settings, under Foxglove's names (`followTf`, `followMode`, `scene`,
 * `cameraState`, `transforms`, `topics`, `layers`), so a layout made in Foxglove opens
 * with the same view and saves back unchanged; what this panel reads of them; and its
 * settings tree. Free of React and three.js.
 */

import type { Orbit } from "@/lib/scene/view";
import type { Setting, SettingsTree } from "../settings";
import { DEFAULT_PUBLISH, type PublishConfig } from "./click";

/** Where Foxglove's camera is: metres and degrees, around a target in the view frame. */
export interface CameraState {
  distance: number;
  perspective: boolean;
  /** Degrees from straight down onto the ground (0) to level (90). */
  phi: number;
  target: [number, number, number];
  targetOffset: [number, number, number];
  targetOrientation: [number, number, number, number];
  /** Degrees about the up axis. */
  thetaOffset: number;
  fovy: number;
  near: number;
  far: number;
}

export type FollowMode =
  | "follow-pose"
  | "follow-heading"
  | "follow-position"
  | "follow-none";

/** One topic's settings, as Foxglove keeps them; only the keys read here are named. */
export interface TopicConfig {
  visible?: boolean;
  /** Pixels across each point of a cloud or scan. */
  pointSize?: number;
  colorMode?: "flat" | "colormap" | "gradient" | "rgb" | "rgba" | "rgba-fields";
  colorField?: string;
  flatColor?: string;
  colorMap?: "turbo" | "rainbow";
  gradient?: [string, string];
  /** Seconds a scan or cloud stays drawn after a newer one; 0 for only the latest. */
  decayTime?: number;
  /** A camera's pictures: the topic of the calibration that places them. */
  cameraInfoTopic?: string;
  /** Metres from the camera a picture or frustum is drawn at. */
  distance?: number;
  /** 0 puts a picture on a sphere round the camera, 1 on a plane, between blends. */
  planarProjectionFactor?: number;
  /** A frustum's lines, in metres. */
  width?: number;
  /** A picture's tint or a frustum's colour. */
  color?: string;
  [key: string]: unknown;
}

/** A layer, as Foxglove keeps it: a grid or a robot's URDF. */
export interface LayerConfig {
  layerId?: string;
  visible?: boolean;
  label?: string;
  // foxglove.Grid
  size?: number;
  divisions?: number;
  // foxglove.Urdf
  sourceType?: "topic" | "url" | "filePath" | "param";
  url?: string;
  filePath?: string;
  parameter?: string;
  topic?: string;
  displayMode?: "auto" | "visual" | "collision";
  [key: string]: unknown;
}

export interface ThreeDConfig {
  cameraState: CameraState;
  followMode: FollowMode;
  /** The display frame; Foxglove's choice when left out. */
  followTf?: string;
  scene: {
    transforms?: {
      visible?: boolean;
      axisScale?: number;
      showLabel?: boolean;
      [key: string]: unknown;
    };
    [key: string]: unknown;
  };
  /** Each frame's own settings, by `frame:<name>`. */
  transforms: Record<string, { visible?: boolean; [key: string]: unknown }>;
  topics: Record<string, TopicConfig>;
  layers: Record<string, LayerConfig>;
  /** What a click publishes, and where: Foxglove's `publish` (`click.ts`). */
  publish?: Partial<PublishConfig>;
  [key: string]: unknown;
}

/**
 * Foxglove's camera for a new 3D panel, but nearer: from Foxglove's 20 m a robot on a
 * bench is a speck.
 */
export const DEFAULT_CAMERA: CameraState = {
  distance: 4,
  perspective: true,
  phi: 60,
  target: [0, 0, 0],
  targetOffset: [0, 0, 0],
  targetOrientation: [0, 0, 0, 1],
  thetaOffset: 45,
  fovy: 45,
  near: 0.5,
  far: 5000,
};

/** The URDF layer a new panel has, reading `/robot_description`. */
export const DEFAULT_URDF: LayerConfig = {
  layerId: "foxglove.Urdf",
  label: "URDF",
  visible: true,
  sourceType: "topic",
  topic: "/robot_description",
  url: "",
  filePath: "",
  parameter: "",
  displayMode: "auto",
};

export const DEFAULT_CONFIG: ThreeDConfig = {
  cameraState: DEFAULT_CAMERA,
  followMode: "follow-pose",
  scene: { transforms: { visible: true } },
  transforms: {},
  topics: {},
  layers: {
    grid: {
      layerId: "foxglove.Grid",
      label: "Grid",
      visible: true,
      size: 10,
      divisions: 10,
    },
    urdf: DEFAULT_URDF,
  },
};

/** A point's size in pixels when the settings give none, as Foxglove's. */
export const DEFAULT_POINT_SIZE = 2;

// ── What is drawn ───────────────────────────────────────────────────────────────────

/** What a topic carries, by its schema's name, as `disrupt_scene_data::Kind::of` reads it. */
export type DrawnKind =
  | "laser_scan"
  | "point_cloud"
  | "marker"
  | "scene_update"
  | "grid"
  | "pose"
  | "transforms"
  | "joints"
  | "description"
  | "image"
  | "camera_info";

/** What `schema` carries for this panel, or null for what it does not draw. */
export function kindOf(schema: string): DrawnKind | null {
  const name = schema.replaceAll("::", "/").replace("/msg/", "/");
  const foxglove = ["foxglove.", "foxglove/", "foxglove_msgs/"]
    .map((prefix) => (name.startsWith(prefix) ? name.slice(prefix.length) : ""))
    .find((rest) => rest !== "");
  switch (foxglove) {
    case "LaserScan":
      return "laser_scan";
    case "PointCloud":
    case "CompressedPointCloud":
      return "point_cloud";
    case "SceneUpdate":
      return "scene_update";
    case "Grid":
      return "grid";
    case "PoseInFrame":
    case "PosesInFrame":
      return "pose";
    case "FrameTransform":
    case "FrameTransforms":
      return "transforms";
    case "RawImage":
    case "CompressedImage":
      return "image";
    case "CameraCalibration":
      return "camera_info";
  }
  switch (name) {
    case "sensor_msgs/LaserScan":
      return "laser_scan";
    case "sensor_msgs/PointCloud2":
      return "point_cloud";
    case "visualization_msgs/Marker":
    case "visualization_msgs/MarkerArray":
      return "marker";
    case "nav_msgs/OccupancyGrid":
      return "grid";
    case "nav_msgs/Path":
    case "geometry_msgs/PoseStamped":
    case "geometry_msgs/PoseArray":
      return "pose";
    case "tf2_msgs/TFMessage":
    case "tf/tfMessage":
    case "geometry_msgs/TransformStamped":
      return "transforms";
    case "sensor_msgs/JointState":
      return "joints";
    case "std_msgs/String":
      return "description";
    case "sensor_msgs/Image":
    case "sensor_msgs/CompressedImage":
      return "image";
    case "sensor_msgs/CameraInfo":
      return "camera_info";
  }
  return null;
}

/** Whether topics of this kind are drawn, and listed with a visibility of their own. */
export const isDrawn = (kind: DrawnKind | null): boolean =>
  kind === "laser_scan" ||
  kind === "point_cloud" ||
  kind === "marker" ||
  kind === "scene_update" ||
  kind === "grid" ||
  kind === "pose" ||
  kind === "image" ||
  kind === "camera_info";

/**
 * Whether a topic is hidden until someone shows it: a camera's pictures and calibration,
 * as Foxglove's panel starts them. A picture costs its decoding in every 3D panel.
 */
export const startsHidden = (kind: DrawnKind | null): boolean =>
  kind === "image" || kind === "camera_info";

/** Foxglove's defaults for a camera's pictures and its calibration's frustum. */
export const IMAGE_DEFAULTS = {
  distance: 1,
  planarProjectionFactor: 0,
  color: "#ffffff",
} as const;
export const CAMERA_INFO_DEFAULTS = {
  distance: 1,
  planarProjectionFactor: 0,
  width: 0.01,
  color: "rgba(124, 107, 255, 1)",
} as const;

/**
 * The part of a topic's name a related topic shares, as Foxglove matches a camera's
 * pictures to its calibration: up to its last `/`, when something comes before it.
 */
export function topicPrefix(topic: string): string | null {
  return /^.+\/(?=.)/.exec(topic)?.[0] ?? null;
}

/**
 * The calibration a picture topic is placed by: the one its settings name, or else the
 * first calibration topic, by name, that shares its prefix, as Foxglove chooses one.
 */
export function cameraInfoFor(
  imageTopic: string,
  settings: TopicConfig | undefined,
  topics: readonly { name: string; schemaName: string }[],
): string | null {
  if (settings?.cameraInfoTopic) return settings.cameraInfoTopic;
  const prefix = topicPrefix(imageTopic);
  if (prefix === null) return null;
  const found = topics
    .filter(
      (t) =>
        kindOf(t.schemaName) === "camera_info" && t.name.startsWith(prefix),
    )
    .map((t) => t.name)
    .sort();
  return found[0] ?? null;
}

/** Whether a topic's points are sized and coloured by the panel. */
export const hasPoints = (kind: DrawnKind | null): boolean =>
  kind === "laser_scan" || kind === "point_cloud";

/** The panel's URDF layer: its id and settings, the first `foxglove.Urdf` one. */
export function urdfLayer(
  config: ThreeDConfig,
): { id: string; layer: LayerConfig } | null {
  for (const [id, layer] of Object.entries(config.layers ?? {})) {
    if (layer?.layerId === "foxglove.Urdf") return { id, layer };
  }
  return null;
}

/** The panel's grid layer, the first `foxglove.Grid` one. */
export function gridLayer(
  config: ThreeDConfig,
): { id: string; layer: LayerConfig } | null {
  for (const [id, layer] of Object.entries(config.layers ?? {})) {
    if (layer?.layerId === "foxglove.Grid") return { id, layer };
  }
  return null;
}

/** Whether a topic not yet in the settings is drawn: yes, so data shows at once. */
export const topicVisible = (topic: TopicConfig | undefined): boolean =>
  topic?.visible !== false;

/**
 * Whether a topic of `kind` is drawn: as its settings say, else shown unless it is a
 * camera's, which Foxglove starts hidden.
 */
export const topicShown = (
  kind: DrawnKind | null,
  topic: TopicConfig | undefined,
): boolean => topic?.visible ?? !startsHidden(kind);

/** Whether frames' axes are drawn. */
export const axesVisible = (config: ThreeDConfig): boolean =>
  config.scene?.transforms?.visible !== false;

/** Whether one frame's axes are drawn. */
export const frameVisible = (config: ThreeDConfig, frame: string): boolean =>
  config.transforms?.[`frame:${frame}`]?.visible !== false;

// ── The camera ──────────────────────────────────────────────────────────────────────

const finite = (v: unknown, fallback: number): number =>
  typeof v === "number" && Number.isFinite(v) ? v : fallback;

/**
 * Foxglove's camera as an orbit in millimetres (`lib/scene/view.ts`), round its target
 * in the view frame.
 */
export function orbitOf(camera: Partial<CameraState> | undefined): Orbit {
  const c = { ...DEFAULT_CAMERA, ...(camera ?? {}) };
  const offset = Array.isArray(c.targetOffset) ? c.targetOffset : [0, 0, 0];
  return {
    target: [
      finite(offset[0], 0) * 1000,
      finite(offset[1], 0) * 1000,
      finite(offset[2], 0) * 1000,
    ],
    distance: Math.max(20, finite(c.distance, 20) * 1000),
    azimuth: -90 - finite(c.thetaOffset, 45),
    elevation: 90 - finite(c.phi, 60),
  };
}

/** An orbit back as Foxglove's camera, keeping what it does not move. */
export function cameraOf(
  orbit: Orbit,
  camera: Partial<CameraState> | undefined,
): CameraState {
  let theta = -90 - orbit.azimuth;
  if (theta > 180) theta -= 360;
  if (theta <= -180) theta += 360;
  return {
    ...DEFAULT_CAMERA,
    ...(camera ?? {}),
    distance: orbit.distance / 1000,
    phi: 90 - orbit.elevation,
    thetaOffset: theta,
    targetOffset: [
      orbit.target[0] / 1000,
      orbit.target[1] / 1000,
      orbit.target[2] / 1000,
    ],
  };
}

// ── The settings tree ───────────────────────────────────────────────────────────────

const FOLLOW_OPTIONS = [
  { value: "follow-pose", label: "Position and turn" },
  { value: "follow-heading", label: "Position and heading" },
  { value: "follow-position", label: "Position only" },
  { value: "follow-none", label: "Stay still" },
] as const;

const COLOUR_MODES = [
  { value: "flat", label: "One colour" },
  { value: "colormap", label: "Colour map" },
  { value: "gradient", label: "Gradient" },
  { value: "rgb", label: "BGR packed" },
  { value: "rgba", label: "BGRA packed" },
  { value: "rgba-fields", label: "RGBA fields" },
] as const;

const CALIBRATION_SCHEMAS = [
  "sensor_msgs/CameraInfo",
  "sensor_msgs/msg/CameraInfo",
  "foxglove.CameraCalibration",
  "foxglove_msgs/msg/CameraCalibration",
];

/** Where a camera's picture or frustum is drawn: how far out, and how flat. */
const PROJECTION_FIELDS: Setting[] = [
  {
    input: "number",
    key: "distance",
    label: "Distance",
    unit: "m",
    min: 0.01,
    max: 100,
    step: 0.1,
    placeholder: "1",
  },
  {
    input: "number",
    key: "planarProjectionFactor",
    label: "Planar projection",
    min: 0,
    max: 1,
    step: 0.1,
    placeholder: "0",
    help: "0 lays the picture on a sphere round the camera, 1 on a plane.",
  },
];

function topicSettings(
  topic: string,
  entry: TopicConfig,
  kind: DrawnKind | null,
): Setting {
  const points =
    "pointSize" in entry || "colorMode" in entry || "decayTime" in entry;
  const children: Setting[] = [
    { input: "toggle", key: "visible", label: "Shown" },
  ];
  if (kind === "image") {
    children.push(
      {
        input: "topic",
        key: "cameraInfoTopic",
        label: "Calibration",
        schemas: CALIBRATION_SCHEMAS,
      },
      ...PROJECTION_FIELDS,
      { input: "colour", key: "color", label: "Tint", alpha: true },
    );
  } else if (kind === "camera_info") {
    children.push(
      ...PROJECTION_FIELDS,
      {
        input: "number",
        key: "width",
        label: "Line width",
        unit: "m",
        min: 0.001,
        max: 1,
        step: 0.005,
        placeholder: "0.01",
      },
      { input: "colour", key: "color", label: "Colour", alpha: true },
    );
  }
  if (points) {
    children.push(
      {
        input: "number",
        key: "pointSize",
        label: "Point size",
        unit: "px",
        min: 1,
        max: 50,
        step: 1,
        placeholder: String(DEFAULT_POINT_SIZE),
      },
      {
        input: "select",
        key: "colorMode",
        label: "Colour by",
        options: COLOUR_MODES,
      },
      {
        input: "text",
        key: "colorField",
        label: "Colour field",
        placeholder: "Chosen from the cloud's fields",
      },
      {
        input: "select",
        key: "colorMap",
        label: "Colour map",
        options: [
          { value: "turbo", label: "Turbo" },
          { value: "rainbow", label: "Rainbow" },
        ],
      },
      { input: "colour", key: "flatColor", label: "One colour" },
      { input: "gradient", key: "gradient", label: "Gradient" },
      {
        input: "number",
        key: "decayTime",
        label: "Keep for",
        unit: "s",
        min: 0,
        max: 3600,
        step: 0.1,
        placeholder: "0",
      },
    );
  }
  return {
    input: "group",
    label: topic,
    key: ["topics", topic],
    children,
    collapsed: true,
  };
}

/** The one field saying where a URDF is read from, for how it is read. */
function urdfSourceField(sourceType: string): Setting[] {
  switch (sourceType) {
    case "url":
      return [
        {
          input: "text",
          key: "url",
          label: "URL",
          placeholder: "https://, package:// or file://",
        },
      ];
    case "filePath":
      return [
        {
          input: "text",
          key: "filePath",
          label: "File",
          placeholder: "/path/to/robot.urdf",
        },
      ];
    case "topic":
      return [
        {
          input: "topic",
          key: "topic",
          label: "Topic",
          schemas: ["std_msgs/String", "std_msgs/msg/String"],
        },
      ];
    default:
      return [];
  }
}

const POSE_TYPES = [
  "geometry_msgs/PoseStamped",
  "geometry_msgs/msg/PoseStamped",
];

/** What a click publishes, under Foxglove's `publish` keys, with its defaults shown. */
function publishSettings(config: ThreeDConfig): Setting {
  const type = config.publish?.type ?? "point";
  const deviation = (key: string, label: string, unit: string): Setting => ({
    input: "number",
    key,
    label,
    unit,
    min: 0,
    step: 0.01,
    placeholder: String(DEFAULT_PUBLISH[key as "poseEstimateXDeviation"] ?? ""),
  });
  const children: Setting[] = [
    {
      input: "select",
      key: "type",
      label: "A click publishes",
      options: [
        { value: "point", label: "A point" },
        { value: "pose", label: "A pose" },
        { value: "pose_estimate", label: "A pose estimate" },
      ],
      fallback: "point",
    },
  ];
  if (type === "point")
    children.push({
      input: "topic",
      key: "pointTopic",
      label: "Topic",
      schemas: ["geometry_msgs/PointStamped", "geometry_msgs/msg/PointStamped"],
      fresh: true,
      placeholder: DEFAULT_PUBLISH.pointTopic,
    });
  else if (type === "pose")
    children.push({
      input: "topic",
      key: "poseTopic",
      label: "Topic",
      schemas: POSE_TYPES,
      fresh: true,
      placeholder: DEFAULT_PUBLISH.poseTopic,
    });
  else
    children.push(
      {
        input: "topic",
        key: "poseEstimateTopic",
        label: "Topic",
        schemas: [
          "geometry_msgs/PoseWithCovarianceStamped",
          "geometry_msgs/msg/PoseWithCovarianceStamped",
        ],
        fresh: true,
        placeholder: DEFAULT_PUBLISH.poseEstimateTopic,
      },
      deviation("poseEstimateXDeviation", "x deviation", "m"),
      deviation("poseEstimateYDeviation", "y deviation", "m"),
      deviation("poseEstimateThetaDeviation", "Yaw deviation", "rad"),
    );
  return {
    input: "group",
    label: "Publish",
    key: "publish",
    collapsed: true,
    children,
  };
}

/** The 3D panel's settings tree for `config`, each topic's by what `topics` say it is. */
export function settingsTree(
  config: ThreeDConfig,
  topics: readonly { name: string; schemaName: string }[] = [],
): SettingsTree {
  const schemas = new Map(topics.map((t) => [t.name, t.schemaName]));
  const tree: Setting[] = [
    {
      input: "group",
      label: "Frame",
      children: [
        {
          input: "frame",
          key: "followTf",
          label: "Display frame",
          placeholder: "Picked from those heard",
          help: "Everything is drawn where this frame's tree places it.",
        },
        {
          input: "select",
          key: "followMode",
          label: "View follows",
          options: FOLLOW_OPTIONS,
        },
        {
          input: "toggle",
          key: ["scene", "transforms", "visible"],
          label: "Frame axes",
        },
        {
          input: "number",
          key: ["scene", "transforms", "axisScale"],
          label: "Axis length",
          min: 0.1,
          max: 20,
          step: 0.1,
          placeholder: "1",
        },
      ],
    },
  ];
  const urdf = urdfLayer(config);
  if (urdf) {
    tree.push({
      input: "group",
      label: urdf.layer.label || "URDF",
      key: ["layers", urdf.id],
      children: [
        { input: "toggle", key: "visible", label: "Shown" },
        {
          input: "select",
          key: "sourceType",
          label: "Read from",
          options: [
            { value: "topic", label: "Topic" },
            { value: "url", label: "URL" },
            { value: "filePath", label: "File" },
            { value: "param", label: "Parameter" },
          ],
        },
        // Only where it is read from, as chosen above.
        ...urdfSourceField(urdf.layer.sourceType ?? "topic"),
        {
          input: "select",
          key: "displayMode",
          label: "Shapes",
          options: [
            { value: "auto", label: "Visual, else collision" },
            { value: "visual", label: "Visual" },
            { value: "collision", label: "Collision" },
          ],
        },
      ],
    });
  }
  const grid = gridLayer(config);
  if (grid) {
    tree.push({
      input: "group",
      label: grid.layer.label || "Grid",
      key: ["layers", grid.id],
      collapsed: true,
      children: [
        { input: "toggle", key: "visible", label: "Shown" },
        {
          input: "number",
          key: "size",
          label: "Size",
          unit: "m",
          min: 1,
          max: 1000,
          step: 1,
          placeholder: "10",
        },
        {
          input: "number",
          key: "divisions",
          label: "Divisions",
          min: 1,
          max: 1000,
          step: 1,
          placeholder: "10",
        },
      ],
    });
  }
  tree.push(publishSettings(config));
  const drawnTopics = Object.entries(config.topics ?? {}).sort(([a], [b]) =>
    a.localeCompare(b),
  );
  if (drawnTopics.length > 0) {
    tree.push({
      input: "group",
      label: "Topics",
      children: drawnTopics.map(([topic, entry]) => {
        const schema = schemas.get(topic);
        return topicSettings(
          topic,
          entry ?? {},
          schema ? kindOf(schema) : null,
        );
      }),
    });
  }
  return tree;
}
