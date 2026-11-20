/**
 * The Scene's build mode: frames and obstacles placed and shaped by hand, and saved to
 * the machine's configuration.
 *
 * What a frame says is read from the configuration itself, not from the frame system
 * viam-server reports, so a frame keeps the form its turn was written in and every
 * field build mode does not change. Changes stay here, unsaved, until saved as one
 * change of the configuration (`changesOf`), which the engine makes against the text
 * they were made on (`Build.base`) and refuses if that text has changed since.
 *
 * An obstacle added here is a component of viam-server's own `obstacle` model
 * (`rdk:component:generic`, `rdk:builtin:obstacle`), as Viam's own 3D scene adds one:
 * its frame places it, its `geometries` attribute shapes it, viam-server's motion
 * planner avoids it with no help from this app, and it has nothing to move.
 *
 * Everything here is plain data, with no three.js or React, so the rules can be tested.
 */

import type { ConfigChange } from "../datalink/client";
import type {
  Frame,
  FrameSystem,
  Geometry,
  Model,
  Shape,
} from "./frame-system";
import { WORLD } from "./frame-system";
import { relativeTo } from "./inspect";
import {
  isOrientationType,
  type Orientation,
  type OrientationType,
  orientationAs,
  rotationOf,
  tidy,
  turnBetween,
} from "./orientation";
import { NO_TURN, type Placement, type Rotation } from "./pose";

/** viam-server's own obstacle: a component with a frame and shapes, and nothing to move. */
export const OBSTACLE_API = "rdk:component:generic";
export const OBSTACLE_MODEL = "rdk:builtin:obstacle";

/** Millimetres along x, y and z. */
export interface Vec3 {
  x: number;
  y: number;
  z: number;
}

/** A shape as the configuration writes it: sizes in millimetres. */
export type ShapeConfig =
  | { type: "box"; x: number; y: number; z: number }
  | { type: "sphere"; r: number }
  | { type: "capsule"; r: number; l: number };

export type ShapeType = ShapeConfig["type"];

/** The shapes build mode makes, in the order offered. */
export const SHAPE_TYPES: readonly ShapeType[] = ["box", "sphere", "capsule"];

/** A frame's shape: what it is, and where its centre sits from the frame's origin. */
export interface GeometryConfig {
  shape: ShapeConfig;
  offset: Vec3;
}

/** One part's frame as the configuration has it, or as build mode would have it. */
export interface PartFrame {
  /** The component's name, which is its frame's name. */
  component: string;
  /** viam-server's obstacle model, whose shape is its `geometries` attribute. */
  obstacle: boolean;
  /** Whether the part moves its own children (an arm, a gantry): no shape is set for it. */
  jointed: boolean;
  parent: string;
  translation: Vec3;
  /** The turn as written; null when the configuration writes none. */
  orientation: Orientation | null;
  geometry: GeometryConfig | null;
  /** The frame as written, so fields build mode does not change are kept. */
  frameJson: Record<string, unknown>;
  /** An obstacle's shapes as written, the first of which build mode changes. */
  geometriesJson: unknown[];
}

/** The configuration build mode reads, and what it would change. */
export interface Build {
  /** The configuration's text when it was read: what changes are made against. */
  base: string;
  /** Each part with a frame, or an obstacle, as configured, by name. */
  configured: ReadonlyMap<string, PartFrame>;
  /** Each part changed or added, as it would be. */
  edited: ReadonlyMap<string, PartFrame>;
  /** Obstacles added and not yet saved, in the order added. */
  added: readonly string[];
  /** Obstacles to take out. */
  removed: ReadonlySet<string>;
  /** Every name a component or service has, which a new obstacle may not take. */
  names: ReadonlySet<string>;
}

type Json = Record<string, unknown>;

const isObject = (value: unknown): value is Json =>
  typeof value === "object" && value !== null && !Array.isArray(value);

const number = (value: unknown): number =>
  typeof value === "number" && Number.isFinite(value) ? value : 0;

function vec(value: unknown): Vec3 {
  const v = isObject(value) ? value : {};
  return { x: number(v.x), y: number(v.y), z: number(v.z) };
}

function shapeConfig(geometry: Json): ShapeConfig | null {
  switch (geometry.type) {
    case "box":
      return {
        type: "box",
        x: number(geometry.x),
        y: number(geometry.y),
        z: number(geometry.z),
      };
    case "sphere":
      return { type: "sphere", r: number(geometry.r) };
    case "capsule":
      return { type: "capsule", r: number(geometry.r), l: number(geometry.l) };
    default:
      return null;
  }
}

function geometryConfig(value: unknown): GeometryConfig | null {
  if (!isObject(value)) return null;
  const shape = shapeConfig(value);
  return shape ? { shape, offset: vec(value.translation) } : null;
}

/** Arms, gantries and the like, whose frame carries a model of moving links. */
const JOINTED = /^rdk:component:(arm|gantry)$/;

/** What `text` says of each part's frame, or why it is not a configuration. */
export function readBuild(text: string): Build | { problem: string } {
  let config: unknown;
  try {
    config = JSON.parse(text);
  } catch (error) {
    return {
      problem: `The configuration is not JSON: ${error instanceof Error ? error.message : String(error)}`,
    };
  }
  if (!isObject(config))
    return { problem: "The configuration is not a JSON object." };
  const configured = new Map<string, PartFrame>();
  const names = new Set<string>();
  const list = (key: string) =>
    Array.isArray(config[key]) ? (config[key] as unknown[]) : [];
  for (const entry of list("services")) {
    if (isObject(entry) && typeof entry.name === "string")
      names.add(entry.name);
  }
  for (const entry of list("components")) {
    if (!isObject(entry) || typeof entry.name !== "string") continue;
    names.add(entry.name);
    const obstacle = entry.model === OBSTACLE_MODEL;
    if (!isObject(entry.frame) && !obstacle) continue;
    const frame = isObject(entry.frame) ? entry.frame : {};
    const geometries =
      obstacle &&
      isObject(entry.attributes) &&
      Array.isArray(entry.attributes.geometries)
        ? entry.attributes.geometries
        : [];
    const orientation =
      isObject(frame.orientation) && isOrientationType(frame.orientation.type)
        ? {
            type: frame.orientation.type,
            value: numbers(frame.orientation.value),
          }
        : null;
    configured.set(entry.name, {
      component: entry.name,
      obstacle,
      jointed: typeof entry.api === "string" && JOINTED.test(entry.api),
      parent: typeof frame.parent === "string" ? frame.parent : WORLD,
      translation: vec(frame.translation),
      orientation,
      geometry: geometryConfig(obstacle ? geometries[0] : frame.geometry),
      frameJson: frame,
      geometriesJson: geometries,
    });
  }
  return {
    base: text,
    configured,
    edited: new Map(),
    added: [],
    removed: new Set(),
    names,
  };
}

function numbers(value: unknown): Record<string, number> {
  const out: Record<string, number> = {};
  if (isObject(value)) {
    for (const [key, v] of Object.entries(value)) out[key] = number(v);
  }
  return out;
}

/** The part as build mode would have it now, or null when it is not one it can change. */
export function partOf(build: Build, name: string): PartFrame | null {
  if (build.removed.has(name)) return null;
  return build.edited.get(name) ?? build.configured.get(name) ?? null;
}

/** Where a part's frame sits in its parent, as a placement. */
export function placementOf(part: PartFrame): Placement {
  return { ...part.translation, rotation: rotationOf(part.orientation) };
}

/** `build` with `part` as it would be. */
function withPart(build: Build, part: PartFrame): Build {
  const edited = new Map(build.edited);
  edited.set(part.component, part);
  return { ...build, edited };
}

/** Places of millimetres kept: a tenth of a micrometre. */
const MM_PLACES = 4;

function tidyVec(v: Vec3): Vec3 {
  return {
    x: tidy(v.x, MM_PLACES),
    y: tidy(v.y, MM_PLACES),
    z: tidy(v.z, MM_PLACES),
  };
}

/**
 * The part placed at `inParent` in its parent's frame, its turn written in the form
 * it was written in. A part with no turn written gets one only once it is turned, and
 * then as an orientation vector in degrees, the form Viam's own pages write.
 */
export function placed(build: Build, name: string, inParent: Placement): Build {
  const part = partOf(build, name);
  if (!part) return build;
  return withPart(build, {
    ...part,
    translation: tidyVec(inParent),
    orientation: turned(part.orientation, inParent.rotation),
  });
}

function turned(
  orientation: Orientation | null,
  rotation: Rotation,
): Orientation | null {
  if (!orientation && turnBetween(rotation, NO_TURN) < 1e-9) return null;
  return orientationAs(
    orientation?.type ?? "ov_degrees",
    rotation,
    orientation,
  );
}

/** The part moved to `value` millimetres along one axis of its parent. */
export function withTranslation(
  build: Build,
  name: string,
  axis: keyof Vec3,
  value: number,
): Build {
  const part = partOf(build, name);
  if (!part || !Number.isFinite(value)) return build;
  return withPart(build, {
    ...part,
    translation: { ...part.translation, [axis]: tidy(value, MM_PLACES) },
  });
}

/**
 * The part with one number of its turn typed as `value`, in the form it is written
 * in; a part with none written gets an orientation vector in degrees.
 */
export function withOrientationValue(
  build: Build,
  name: string,
  key: string,
  value: number,
): Build {
  const part = partOf(build, name);
  if (!part || !Number.isFinite(value)) return build;
  const now = part.orientation ?? orientationAs("ov_degrees", NO_TURN);
  return withPart(build, {
    ...part,
    orientation: { ...now, value: { ...now.value, [key]: value } },
  });
}

/** The part's turn written in another form, turning it not at all. */
export function withOrientationType(
  build: Build,
  name: string,
  type: OrientationType,
): Build {
  const part = partOf(build, name);
  if (!part || part.orientation?.type === type) return build;
  return withPart(build, {
    ...part,
    orientation: orientationAs(type, rotationOf(part.orientation)),
  });
}

/**
 * Every frame `name` could hang from: the world and every other frame, but none that
 * hangs from it, which would make a loop.
 */
export function parentsFor(system: FrameSystem, name: string): string[] {
  const parentOf = new Map(system.frames.map((f) => [f.name, f.parent]));
  const below = (frame: string): boolean => {
    let at: string | undefined = frame;
    for (let i = 0; at !== undefined && i <= parentOf.size; i++) {
      if (at === name) return true;
      at = parentOf.get(at);
    }
    return false;
  };
  return [
    WORLD,
    ...system.frames
      .map((f) => f.name)
      .filter((frame) => !below(frame))
      .sort((a, b) => a.localeCompare(b)),
  ];
}

/**
 * The part hung from `parent` instead, staying where it is in the world: `origin` is
 * where its frame's origin is in the world now, and `parentWorld` where the new parent
 * is, both at the moment shown.
 */
export function reparented(
  build: Build,
  name: string,
  parent: string,
  origin: Placement,
  parentWorld: Placement,
): Build {
  const part = partOf(build, name);
  if (!part || parent === name) return build;
  const inParent = relativeTo(parentWorld, origin);
  return placed(withPart(build, { ...part, parent }), name, inParent);
}

/** The part with `geometry` as its shape, or none with null. */
export function withGeometry(
  build: Build,
  name: string,
  geometry: GeometryConfig | null,
): Build {
  const part = partOf(build, name);
  if (!part || part.jointed || (part.obstacle && !geometry)) return build;
  return withPart(build, {
    ...part,
    geometry: geometry && {
      shape: tidyShape(geometry.shape),
      offset: tidyVec(geometry.offset),
    },
  });
}

function tidyShape(shape: ShapeConfig): ShapeConfig {
  const size = (n: number) => Math.max(0, tidy(n, MM_PLACES));
  switch (shape.type) {
    case "box":
      return {
        type: "box",
        x: size(shape.x),
        y: size(shape.y),
        z: size(shape.z),
      };
    case "sphere":
      return { type: "sphere", r: size(shape.r) };
    case "capsule":
      return { type: "capsule", r: size(shape.r), l: size(shape.l) };
  }
}

/** A shape of `type`, sized like `from` where the two have a size in common. */
export function reshaped(
  from: ShapeConfig | null,
  type: ShapeType,
): ShapeConfig {
  const across =
    from === null
      ? 100
      : from.type === "box"
        ? Math.min(from.x, from.y, from.z)
        : from.r * 2;
  const along =
    from === null
      ? 100
      : from.type === "box"
        ? Math.max(from.x, from.y, from.z)
        : from.type === "capsule"
          ? from.l
          : from.r * 2;
  switch (type) {
    case "box":
      return from?.type === "box"
        ? from
        : { type, x: across, y: across, z: along };
    case "sphere":
      return { type, r: across / 2 };
    case "capsule":
      // A capsule's length takes in both its round ends, so it is at least as long as wide.
      return { type, r: across / 2, l: Math.max(along, across) };
  }
}

/** The first name `obstacle-1`, `obstacle-2`, … that nothing on the machine has. */
export function freeName(build: Build, taken: Iterable<string> = []): string {
  const used = new Set([...build.names, ...build.added, ...taken, WORLD]);
  for (let n = 1; ; n++) {
    const name = `obstacle-${n}`;
    if (!used.has(name)) return name;
  }
}

/** A box 100 mm a side, the shape an obstacle starts with. */
export const NEW_OBSTACLE: ShapeConfig = {
  type: "box",
  x: 100,
  y: 100,
  z: 100,
};

/** `build` with an obstacle called `name` hung from `parent` at `inParent`. */
export function withObstacle(
  build: Build,
  name: string,
  parent: string,
  inParent: Placement,
  shape: ShapeConfig = NEW_OBSTACLE,
): Build {
  if (build.names.has(name) || build.added.includes(name) || name === WORLD)
    return build;
  const part: PartFrame = {
    component: name,
    obstacle: true,
    jointed: false,
    parent,
    translation: tidyVec(inParent),
    orientation: turned(null, inParent.rotation),
    geometry: { shape, offset: { x: 0, y: 0, z: 0 } },
    frameJson: {},
    geometriesJson: [],
  };
  return { ...withPart(build, part), added: [...build.added, name] };
}

/**
 * Whether `name` can be taken out here: an obstacle, added here or configured, that
 * nothing hangs from.
 */
export function removable(build: Build, name: string): boolean {
  const part = partOf(build, name);
  if (!part?.obstacle) return false;
  const all = new Set([...build.configured.keys(), ...build.edited.keys()]);
  return ![...all].some(
    (other) => other !== name && partOf(build, other)?.parent === name,
  );
}

/** `build` with the obstacle `name` taken out: an added one forgotten, a configured one removed. */
export function withoutObstacle(build: Build, name: string): Build {
  if (!removable(build, name)) return build;
  const edited = new Map(build.edited);
  edited.delete(name);
  if (build.added.includes(name)) {
    return { ...build, edited, added: build.added.filter((a) => a !== name) };
  }
  const removed = new Set(build.removed);
  removed.add(name);
  return { ...build, edited, removed };
}

/** Whether `part` says anything other than `configured` does. */
function differs(part: PartFrame, configured: PartFrame | undefined): boolean {
  if (!configured) return true;
  return (
    JSON.stringify(frameJson(part)) !== JSON.stringify(frameJson(configured)) ||
    (part.obstacle &&
      JSON.stringify(geometriesJson(part)) !==
        JSON.stringify(geometriesJson(configured)))
  );
}

/** What is not saved, by name: frames changed, obstacles added, obstacles taken out. */
export interface Unsaved {
  changed: string[];
  added: string[];
  removed: string[];
}

export function unsaved(build: Build): Unsaved {
  return {
    changed: [...build.edited.values()]
      .filter(
        (part) =>
          !build.added.includes(part.component) &&
          differs(part, build.configured.get(part.component)),
      )
      .map((part) => part.component)
      .sort((a, b) => a.localeCompare(b)),
    added: [...build.added],
    removed: [...build.removed].sort((a, b) => a.localeCompare(b)),
  };
}

/** How many things are not saved. */
export function unsavedCount(build: Build): number {
  const u = unsaved(build);
  return u.changed.length + u.added.length + u.removed.length;
}

/** Every name build mode marks as not saved. */
export function unsavedNames(build: Build): Set<string> {
  const u = unsaved(build);
  return new Set([...u.changed, ...u.added, ...u.removed]);
}

/** The same build with nothing changed: what Discard leaves. */
export function discarded(build: Build): Build {
  return { ...build, edited: new Map(), added: [], removed: new Set() };
}

function translationJson(previous: unknown, v: Vec3): Json {
  return { ...(isObject(previous) ? previous : {}), x: v.x, y: v.y, z: v.z };
}

function orientationJson(previous: unknown, o: Orientation): Json {
  const before = isObject(previous) ? previous : {};
  const keepValue = before.type === o.type && isObject(before.value);
  return {
    ...before,
    type: o.type,
    value: keepValue ? { ...(before.value as Json), ...o.value } : o.value,
  };
}

const SIZE_KEYS = ["x", "y", "z", "r", "l"] as const;

function geometryJson(previous: unknown, g: GeometryConfig): Json {
  const out: Json = { ...(isObject(previous) ? previous : {}) };
  const sizes: Json = { ...g.shape };
  for (const key of SIZE_KEYS) if (!(key in sizes)) delete out[key];
  Object.assign(out, sizes);
  const still =
    g.offset.x === 0 &&
    g.offset.y === 0 &&
    g.offset.z === 0 &&
    !out.translation;
  if (!still) out.translation = translationJson(out.translation, g.offset);
  return out;
}

/** The part's frame as the configuration would write it, keeping fields not changed. */
export function frameJson(part: PartFrame): Json {
  const out: Json = { ...part.frameJson, parent: part.parent };
  out.translation = translationJson(
    part.frameJson.translation,
    part.translation,
  );
  if (part.orientation)
    out.orientation = orientationJson(
      part.frameJson.orientation,
      part.orientation,
    );
  else delete out.orientation;
  if (!part.obstacle) {
    if (part.geometry)
      out.geometry = geometryJson(part.frameJson.geometry, part.geometry);
    else delete out.geometry;
  }
  return out;
}

/** An obstacle's `geometries` as the configuration would write them. */
export function geometriesJson(part: PartFrame): unknown[] {
  if (!part.geometry) return part.geometriesJson;
  const [first, ...rest] = part.geometriesJson;
  return [geometryJson(first, part.geometry), ...rest];
}

/** The changes to save, as one change of the configuration. */
export function changesOf(build: Build): ConfigChange[] {
  const u = unsaved(build);
  const changes: ConfigChange[] = [];
  for (const name of u.changed) {
    const part = build.edited.get(name);
    if (!part) continue;
    changes.push({ kind: "frame", component: name, frame: frameJson(part) });
    if (part.obstacle)
      changes.push({
        kind: "attributes",
        component: name,
        set: { geometries: geometriesJson(part) },
      });
  }
  for (const name of u.added) {
    const part = build.edited.get(name);
    if (!part) continue;
    changes.push({
      kind: "add",
      component: {
        name,
        api: OBSTACLE_API,
        model: OBSTACLE_MODEL,
        attributes: { geometries: geometriesJson(part) },
        frame: frameJson(part),
      },
    });
  }
  for (const name of u.removed)
    changes.push({ kind: "remove", component: name });
  return changes;
}

/** A configured shape as the scene draws one. */
export function shapeOf(shape: ShapeConfig): Shape {
  switch (shape.type) {
    case "box":
      return { kind: "box", x: shape.x, y: shape.y, z: shape.z };
    case "sphere":
      return { kind: "sphere", radius: shape.r };
    case "capsule":
      return { kind: "capsule", radius: shape.r, length: shape.l };
  }
}

function sceneGeometry(label: string, g: GeometryConfig): Geometry {
  return {
    label,
    center: { ...g.offset, rotation: NO_TURN },
    shape: shapeOf(g.shape),
  };
}

/** An obstacle as viam-server's frame system gives one: a model of one still link. */
function obstacleModel(part: PartFrame, before: Model | null): Model {
  const link = before?.links[0];
  const label = link?.geometries[0]?.label ?? "geometry_0";
  return {
    links: part.geometry
      ? [
          {
            id: link?.id ?? label,
            parent: WORLD,
            placement: { x: 0, y: 0, z: 0, rotation: NO_TURN },
            geometries: [
              sceneGeometry(label, part.geometry),
              ...(link?.geometries.slice(1) ?? []),
            ],
          },
          ...(before?.links.slice(1) ?? []),
        ]
      : (before?.links ?? []),
    joints: [],
  };
}

/**
 * The frame system as it would be with `build` saved: frames moved, reshaped and
 * hung from other parents, obstacles added and taken out. Frames build mode has not
 * touched are the very same objects.
 */
export function builtSystem(system: FrameSystem, build: Build): FrameSystem {
  if (
    build.edited.size === 0 &&
    build.removed.size === 0 &&
    build.added.length === 0
  )
    return system;
  const frames: Frame[] = [];
  for (const frame of system.frames) {
    if (build.removed.has(frame.name)) continue;
    const part = build.edited.get(frame.name);
    if (!part) {
      frames.push(frame);
      continue;
    }
    frames.push({
      ...frame,
      parent: part.parent,
      offset: placementOf(part),
      geometry: part.obstacle
        ? frame.geometry
        : part.geometry
          ? sceneGeometry(frame.geometry?.label ?? frame.name, part.geometry)
          : null,
      model: part.obstacle ? obstacleModel(part, frame.model) : frame.model,
    });
  }
  const known = new Set(system.frames.map((f) => f.name));
  for (const name of build.added) {
    const part = build.edited.get(name);
    if (!part || known.has(name)) continue;
    frames.push({
      name,
      parent: part.parent,
      offset: placementOf(part),
      geometry: null,
      model: obstacleModel(part, null),
      inputs: [],
    });
  }
  return { frames };
}
