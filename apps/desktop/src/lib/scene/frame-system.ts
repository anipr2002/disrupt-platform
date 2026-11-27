/**
 * A machine's frame system as the data link sends it (`disrupt_machine::FrameSystem`),
 * and where everything in it is at one moment: each frame's place in the world, and
 * each shape placed there, worked out from the joints' positions at that moment.
 *
 * Joint positions are engine signals the app already reads and records, so the same
 * rules place the scene live, at any moment the plots show, and in a recording played
 * back. Checked against viam-server's own answers in `frame-system.test.ts`.
 */

import {
  aboutAxis,
  along,
  compose,
  ORIGIN,
  type Placement,
  type Vector,
} from "./pose";
import { baseMotion, drivenAt, mountOf, poseSignals } from "./rover";

/** The frame every other frame hangs from, in the end. */
export const WORLD = "world";

export type Shape =
  | { kind: "box"; x: number; y: number; z: number }
  | { kind: "sphere"; radius: number }
  | { kind: "capsule"; radius: number; length: number }
  | { kind: "mesh"; content_type: string }
  | { kind: "points" };

export interface Geometry {
  label: string;
  center: Placement;
  shape: Shape;
}

export interface Link {
  id: string;
  /** The joint or link it hangs from, or `world` for the model's first. */
  parent: string;
  /** Where its end is relative to its start. */
  placement: Placement;
  /** Centred relative to where the link starts. */
  geometries: Geometry[];
}

export interface Joint {
  id: string;
  parent: string;
  kind: "revolute" | "prismatic" | "continuous";
  axis: [number, number, number];
  min: number | null;
  max: number | null;
}

export interface Model {
  links: Link[];
  joints: Joint[];
  /**
   * The link or joint whose end is the model's end, where the frame's children hang,
   * for a model that branches, such as a humanoid's body whose end is its torso.
   * Absent for a model whose end is its one leaf.
   */
  output?: string | null;
}

export interface Frame {
  name: string;
  parent: string;
  /** Where its origin is in its parent's frame. */
  offset: Placement;
  /** Centred relative to its origin. */
  geometry: Geometry | null;
  model: Model | null;
  /** The signals holding its joints' positions, in the order of its joints from the root. */
  inputs: string[];
  /**
   * For a base that drives, what says where it has driven: a movement sensor or a SLAM
   * service, whose pose signals move its frame (`rover.ts`). Absent or null for a frame
   * that stays where its configuration puts it.
   */
  placed_by?: string | null;
}

export interface FrameSystem {
  frames: Frame[];
}

/** One frame where it is at a moment. */
export interface PlacedFrame {
  name: string;
  parent: string;
  /** Where its origin is in the world, after its joints, if it has any. */
  world: Placement;
  /** How many frames it hangs below the world. */
  depth: number;
  /**
   * Set when a joint's position is not known at this moment, so it is drawn at zero, or
   * for a base that drives, when where it was is not known, so it is drawn where it
   * started.
   */
  unknown: boolean;
  /** For a base that drives, what moves it and from where. */
  driven?: Driven | null;
}

/** What moves a base that drives, as placed at a moment. */
export interface Driven {
  /** The movement sensor or SLAM service that says where it is. */
  source: string;
  /** Where it started: its configured frame, in the world. */
  origin: Placement;
  /** Where the source sits on it, taken off what the source says. */
  mount: Placement;
}

/** One shape where it is at a moment. */
export interface PlacedGeometry {
  /** The frame it belongs to. */
  frame: string;
  /** The link of the frame's model it belongs to, or null for the frame's own shape. */
  link: string | null;
  label: string;
  shape: Shape;
  world: Placement;
  /**
   * What it is centred from, in the world: its link's start, or its frame's origin for
   * a frame's own shape. A mesh of the part, drawn in the link's own frame as a
   * robot's description gives it, is drawn from here.
   */
  start: Placement;
}

export interface PlacedScene {
  /** In order from the world outwards, then by name. */
  frames: PlacedFrame[];
  geometries: PlacedGeometry[];
  /** Frames whose parent is not in the frame system, which cannot be placed. */
  unplaced: string[];
}

/** Where a joint's position is read from: a signal's value at the moment, or null. */
export type InputValue = (signal: string) => number | null;

/** Where each part of a model is, relative to the model's base, for its joints' positions. */
export interface ModelPose {
  /** Each link's start, by id. Its geometry is centred relative to it. */
  starts: Map<string, Placement>;
  /**
   * Where the model ends, from which the frame's children hang: the end of the part
   * its `output` names, or else of its last leaf.
   */
  end: Placement;
}

/** A model's parts by what they hang from, links before joints, in the order listed. */
function partsByParent(model: Model): Map<string, Array<Link | Joint>> {
  const children = new Map<string, Array<Link | Joint>>();
  const ids = new Set([...model.links, ...model.joints].map((part) => part.id));
  for (const part of [...model.links, ...model.joints]) {
    // A link that hangs from nothing in the model hangs from its base.
    const parent = ids.has(part.parent) ? part.parent : WORLD;
    const list = children.get(parent) ?? [];
    list.push(part);
    children.set(parent, list);
  }
  return children;
}

/**
 * A model's joints in the order viam-server gives their positions: breadth first from
 * the root, each part's children by id (`bfsFrameNames` in its `referenceframe`). For a
 * chain that is from the root outwards; for a tree, such as a humanoid's body, a level
 * at a time across every branch. Kept the same as `joint_order` in the engine's
 * `kinematics.rs`.
 */
export function jointOrder(model: Model): Joint[] {
  const children = partsByParent(model);
  const order: Joint[] = [];
  const queue = [WORLD];
  const seen = new Set<string>();
  for (let next = queue.shift(); next !== undefined; next = queue.shift()) {
    if (seen.has(next)) continue;
    seen.add(next);
    const parts = [...(children.get(next) ?? [])].sort((a, b) =>
      a.id < b.id ? -1 : a.id > b.id ? 1 : 0,
    );
    for (const part of parts) {
      if (!("placement" in part)) order.push(part);
      queue.push(part.id);
    }
  }
  return order;
}

/**
 * Places a model's links for the joint positions `values`, in the order viam-server
 * gives them (`jointOrder`): degrees for a joint that turns, millimetres for one that
 * slides. A joint with no value is placed at zero.
 */
export function poseModel(model: Model, values: readonly number[]): ModelPose {
  const children = partsByParent(model);
  const index = new Map(jointOrder(model).map((joint, i) => [joint.id, i]));

  const starts = new Map<string, Placement>();
  const ends = new Map<string, Placement>();
  let end = ORIGIN;
  const visit = (parent: string, at: Placement) => {
    const parts = children.get(parent) ?? [];
    if (parts.length === 0) end = at;
    for (const part of parts) {
      let after: Placement;
      if ("placement" in part) {
        starts.set(part.id, at);
        after = compose(at, part.placement);
      } else {
        const value = values[index.get(part.id) ?? -1] ?? 0;
        after = compose(at, jointMove(part, value));
      }
      ends.set(part.id, after);
      visit(part.id, after);
    }
  };
  visit(WORLD, ORIGIN);
  const output = model.output ? ends.get(model.output) : undefined;
  return { starts, end: output ?? end };
}

function jointMove(joint: Joint, value: number): Placement {
  const axis: Vector = joint.axis;
  if (joint.kind === "prismatic") return along(axis, value);
  return { ...ORIGIN, rotation: aboutAxis(axis, value) };
}

/** Whether a model has any shape to draw, in place of its frame's own. */
function hasShapes(model: Model | null): model is Model {
  return model?.links.some((link) => link.geometries.length > 0) ?? false;
}

/**
 * Where every frame and shape of `system` is, with each joint's position read by
 * `input`. A frame hangs from its parent's end; a part with a model hangs its model
 * from its own origin, and its children from the model's end.
 */
export function placeScene(
  system: FrameSystem,
  input: InputValue,
): PlacedScene {
  const byName = new Map(system.frames.map((frame) => [frame.name, frame]));
  const placed = new Map<string, PlacedFrame>();
  const geometries: PlacedGeometry[] = [];
  const unplaced: string[] = [];
  // A frame's origin, before its joints; its world placement is after them.
  const visiting = new Set<string>();

  const place = (name: string): PlacedFrame | null => {
    const known = placed.get(name);
    if (known) return known;
    const frame = byName.get(name);
    if (!frame || visiting.has(name)) return null;
    visiting.add(name);
    const parent =
      frame.parent === WORLD
        ? { world: ORIGIN, depth: 0 }
        : place(frame.parent);
    visiting.delete(name);
    if (!parent) {
      unplaced.push(name);
      return null;
    }

    const start = compose(parent.world, frame.offset);
    let origin = start;
    let driven: Driven | null = null;
    let lost = false;
    if (frame.placed_by) {
      const mount = mountOf(system, name, frame.placed_by);
      driven = { source: frame.placed_by, origin: start, mount };
      const at = drivenAt(input, frame.placed_by);
      if (at) origin = compose(start, baseMotion(at, mount));
      else lost = true;
    }
    const values = frame.inputs.map(input);
    const unknown = lost || values.some((value) => value === null);
    const pose = frame.model
      ? poseModel(
          frame.model,
          values.map((value) => value ?? 0),
        )
      : null;
    const world = pose ? compose(origin, pose.end) : origin;
    const result: PlacedFrame = {
      name,
      parent: frame.parent,
      world,
      depth: parent.depth + 1,
      unknown,
      driven,
    };
    placed.set(name, result);

    if (pose && hasShapes(frame.model)) {
      for (const link of frame.model.links) {
        const start = compose(origin, pose.starts.get(link.id) ?? ORIGIN);
        for (const geometry of link.geometries) {
          geometries.push({
            frame: name,
            link: link.id,
            label: geometry.label,
            shape: geometry.shape,
            world: compose(start, geometry.center),
            start,
          });
        }
      }
    } else if (frame.geometry) {
      geometries.push({
        frame: name,
        link: null,
        label: frame.geometry.label,
        shape: frame.geometry.shape,
        world: compose(world, frame.geometry.center),
        start: world,
      });
    }
    return result;
  };

  for (const frame of system.frames) place(frame.name);
  const frames = [...placed.values()].sort(
    (a, b) => a.depth - b.depth || a.name.localeCompare(b.name),
  );
  return { frames, geometries, unplaced };
}

/** Every signal that moves a part of `system`, once each: joints, and where bases drove. */
export function inputSignals(system: FrameSystem): string[] {
  return [
    ...new Set(
      system.frames.flatMap((frame) => {
        if (!frame.placed_by) return frame.inputs;
        const pose = poseSignals(frame.placed_by);
        return [...frame.inputs, pose.x, pose.y, pose.theta];
      }),
    ),
  ];
}
