/**
 * What programs drew with Viam's visualizer client (`disrupt_draw::Entity`), and the
 * rules for showing it in the scene: where each thing is, in what colour, and what the
 * scene says about them. Kept free of three.js and the page so they can be tested;
 * `components/scene/layers/drawn.ts` only draws.
 *
 * A drawn thing is placed in its parent: one of the machine's frames, at the moment
 * shown, when the machine has a frame by that name; else another drawn thing of that
 * name, as Viam's `DrawFrameSystem` hangs frames from each other; else the world, and
 * the scene says so. Its pose is relative to its parent, and its shape is centred
 * within it by `center`, which places boxes, balls and capsules but not points, lines
 * or arrows, as on Viam's own page.
 */

import type { Shape as FrameShape, PlacedScene } from "./frame-system";
import { WORLD } from "./frame-system";
import { compose, fromOrientationVector, ORIGIN, type Placement } from "./pose";

/** A pose as Viam writes it: millimetres, and an orientation vector in degrees. */
export interface ViamPose {
  x: number;
  y: number;
  z: number;
  o_x: number;
  o_y: number;
  o_z: number;
  theta: number;
}

export type DrawnShape =
  | { kind: "box"; x: number; y: number; z: number }
  | { kind: "sphere"; radius: number }
  | { kind: "capsule"; radius: number; length: number }
  /** Points, fetched on their own; `total` is more than `count` while chunks arrive. */
  | { kind: "points"; count: number; total: number; size: number | null }
  /** x, y and z of each point in turn, millimetres. */
  | { kind: "line"; positions: number[]; width: number; dot_size: number }
  /** x, y, z, then the direction's x, y and z, for each arrow. */
  | { kind: "arrows"; poses: number[] }
  | { kind: "mesh"; content_type: string }
  | { kind: "nurbs" }
  | { kind: "model" }
  | { kind: "frame" };

export interface DrawnEntity {
  /** Viam's id, 32 hexadecimal digits. */
  uuid: string;
  name: string;
  /** A frame of the machine, another drawn thing's name, or `world`. */
  parent: string;
  pose: ViamPose;
  center: ViamPose;
  shape: DrawnShape;
  /** Red, green and blue bytes: one colour, one per point of a line or arrow, or none. */
  colours: number[];
  /** 0 to 255. */
  opacity: number;
  invisible: boolean;
  axes: boolean;
  /** Changes whenever the thing does. */
  revision: number;
  /** When it last changed, nanoseconds since 1970. */
  t_ns: string;
}

/** Whether programs can draw here. */
export type Listening =
  | { state: "off" }
  | { state: "on"; port: number }
  | { state: "failed"; port: number; problem: string };

/** What the data link's `drawings` request answers. */
export interface Drawings {
  revision: number;
  listening: Listening;
  count: number;
  /** Null when nothing changed since the revision asked about. */
  entities: DrawnEntity[] | null;
  /** For a recording, when the operator last cleared everything by the moment asked. */
  clearedNs: bigint | null;
}

/** A Viam pose as a placement. */
export function placementOf(pose: ViamPose): Placement {
  return {
    x: pose.x,
    y: pose.y,
    z: pose.z,
    rotation: fromOrientationVector({
      oX: pose.o_x,
      oY: pose.o_y,
      oZ: pose.o_z,
      theta: pose.theta,
    }),
  };
}

/** Where one drawn thing is at the moment shown. */
export interface PlacedDrawn {
  /** Its own frame, from which its points, line or arrows are drawn. */
  frame: Placement;
  /** Its shape, centred within its frame. */
  shape: Placement;
  /** Set when its parent is not a frame here, so it was placed in the world. */
  lost: boolean;
}

/**
 * Where each of `entities` is, by id, with the machine's frames where `scene` says.
 * A parent that is neither a frame of the machine nor another drawn thing, or a ring
 * of drawn things hanging from each other, puts the thing in the world.
 */
export function placeDrawn(
  entities: readonly DrawnEntity[],
  scene: PlacedScene | null,
): Map<string, PlacedDrawn> {
  const byName = new Map<string, DrawnEntity>();
  // The first drawn by a name is the one others hang from.
  for (const entity of entities) {
    if (!byName.has(entity.name)) byName.set(entity.name, entity);
  }
  const frames = new Map(
    (scene?.frames ?? []).map((frame) => [frame.name, frame.world]),
  );
  const frameOf = new Map<string, { world: Placement; lost: boolean }>();
  const visiting = new Set<string>();

  const place = (entity: DrawnEntity): { world: Placement; lost: boolean } => {
    const known = frameOf.get(entity.uuid);
    if (known) return known;
    let parent: { world: Placement; lost: boolean };
    const machineFrame = frames.get(entity.parent);
    const drawnParent = byName.get(entity.parent);
    if (entity.parent === WORLD) {
      parent = { world: ORIGIN, lost: false };
    } else if (machineFrame) {
      parent = { world: machineFrame, lost: false };
    } else if (
      drawnParent &&
      drawnParent.uuid !== entity.uuid &&
      !visiting.has(drawnParent.uuid)
    ) {
      visiting.add(entity.uuid);
      parent = { world: place(drawnParent).world, lost: false };
      visiting.delete(entity.uuid);
    } else {
      parent = { world: ORIGIN, lost: true };
    }
    const result = {
      world: compose(parent.world, placementOf(entity.pose)),
      lost: parent.lost,
    };
    frameOf.set(entity.uuid, result);
    return result;
  };

  const placed = new Map<string, PlacedDrawn>();
  for (const entity of entities) {
    const { world, lost } = place(entity);
    placed.set(entity.uuid, {
      frame: world,
      shape: compose(world, placementOf(entity.center)),
      lost,
    });
  }
  return placed;
}

/** The shape to build a mesh of, as the frame system's shapes are built. */
export function solidShape(shape: DrawnShape): FrameShape | null {
  switch (shape.kind) {
    case "box":
    case "sphere":
    case "capsule":
      return shape;
    default:
      return null;
  }
}

/** Whether the scene draws it at all. */
export function isDrawn(entity: DrawnEntity): boolean {
  return (
    !entity.invisible &&
    entity.shape.kind !== "mesh" &&
    entity.shape.kind !== "nurbs" &&
    entity.shape.kind !== "model"
  );
}

/** One colour for the whole thing: the caller's first, or null for the scene's own. */
export function firstColour(
  entity: DrawnEntity,
): [number, number, number] | null {
  const [r, g, b] = entity.colours;
  return r === undefined || g === undefined || b === undefined
    ? null
    : [r, g, b];
}

/** Whether the caller gave a colour for each point of a line or each arrow. */
export function coloursEach(entity: DrawnEntity, count: number): boolean {
  return count > 1 && entity.colours.length === count * 3;
}

/** What a thing is, in a few words, for the list of what is drawn. */
export function drawnKind(entity: DrawnEntity): string {
  const shape = entity.shape;
  switch (shape.kind) {
    case "box":
      return "box";
    case "sphere":
      return "ball";
    case "capsule":
      return "capsule";
    case "points": {
      const of =
        shape.total > shape.count
          ? ` of ${shape.total.toLocaleString("en-US")}`
          : "";
      return `${shape.count.toLocaleString("en-US")}${of} ${shape.count === 1 ? "point" : "points"}`;
    }
    case "line":
      return "line";
    case "arrows":
      return shape.poses.length / 6 === 1 ? "arrow" : "arrows";
    case "frame":
      return "frame";
    case "mesh":
      return "mesh, not drawn";
    case "nurbs":
      return "NURBS curve, not drawn";
    case "model":
      return "3D model, not drawn";
  }
}

/** How many of what is drawn the list names before it counts the rest. */
export const MOST_LISTED = 8;

/** One row of the list of what is drawn. */
export interface DrawnRow {
  uuid: string;
  name: string;
  /** What it is, and why it is not shown when it is not. */
  kind: string;
  /** Said when it is not where its program meant it to be. */
  where: string | null;
}

/** What the scene lists of what programs drew. */
export interface DrawnList {
  /** The heading: how many things programs drew. */
  heading: string;
  rows: DrawnRow[];
  /** How many more there are than the rows name, or 0. */
  more: number;
}

/** The list of what programs drew, with where each is when that is not as meant. */
export function drawnList(
  entities: readonly DrawnEntity[],
  placed: ReadonlyMap<string, PlacedDrawn>,
): DrawnList | null {
  if (entities.length === 0) return null;
  const rows = entities.slice(0, MOST_LISTED).map((entity) => ({
    uuid: entity.uuid,
    name: entity.name || "unnamed",
    kind: entity.invisible
      ? `${drawnKind(entity)}, hidden by its program`
      : drawnKind(entity),
    where: placed.get(entity.uuid)?.lost
      ? `in the world: no frame ${entity.parent}`
      : null,
  }));
  const count = entities.length;
  return {
    heading: `${count.toLocaleString("en-US")} drawn by ${count === 1 ? "a program" : "programs"}`,
    rows,
    more: Math.max(count - MOST_LISTED, 0),
  };
}

/**
 * What a recording played back says when the operator had cleared everything drawn
 * by `clearedNs` and nothing has been drawn since, with `time` writing the moment.
 */
export function clearedLine(
  clearedNs: bigint | null,
  count: number,
  time: (tNs: bigint) => string,
): string | null {
  return clearedNs !== null && count === 0
    ? `Drawings cleared at ${time(clearedNs)}.`
    : null;
}

/** What the scene says under its frames about drawing here, or null for nothing. */
export function listeningLine(listening: Listening): string | null {
  return listening.state === "failed"
    ? `Programs cannot draw here: ${listening.problem}.`
    : null;
}
