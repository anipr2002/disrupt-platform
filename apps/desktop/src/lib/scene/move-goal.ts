/**
 * Move mode's rules: which arm a selection moves and what of it is put at the goal,
 * where the arm's base is, the goal the gizmo's drag gives in that base, and the shapes
 * that would stand at the goal. Plain numbers, no three.js or page, so they can be
 * tested; `components/scene/move-mode.ts` draws the goal and the page plans it.
 *
 * A goal is sent in the arm's own base (`frame: null`, which the engine sends as
 * `<arm>_origin`), the frame viam-server reads an arm's end in, so it means the same
 * whatever the arm is mounted on. A part mounted on the arm, such as its gripper, can
 * be what is put there instead of the arm's end (`part`); the motion service moves the
 * arm either way.
 */

import {
  type FrameSystem,
  type PlacedScene,
  type Shape,
  WORLD,
} from "./frame-system";
import { relativeTo } from "./inspect";
import {
  armsOf,
  type Goal,
  type GoalFields,
  goalFromFields,
  movingFrames,
  parentWorld,
} from "./plan";
import {
  compose,
  fromOrientationVector,
  invert,
  ORIGIN,
  orientationVector,
  type Placement,
} from "./pose";
import { parseId } from "./world-tree";

/** What move mode moves: an arm, and the part of it put at the goal. */
export interface MoveTarget {
  /** The arm that moves. */
  arm: string;
  /** A part mounted on the arm put at the goal, by its frame, or null for the arm's end. */
  part: string | null;
}

/** The frame put at the goal: the part, or the arm, whose frame is its end. */
export function movedFrame(target: MoveTarget): string {
  return target.part ?? target.arm;
}

/**
 * What move mode moves for the World tree's `id` selected, or null when it is not an
 * arm or on one: the arm itself or any of its links' shapes moves the arm's end; a
 * frame mounted on an arm, or its shape, is put at the goal by moving the nearest arm
 * it hangs from. An arm in `readOnly` moves nothing, so neither it nor what is mounted
 * on it can be moved by it (a humanoid's body, and the camera on its head); its own
 * arms, which hang from it, still can.
 */
export function moveTargetOf(
  system: FrameSystem | null,
  id: string | null,
  readOnly: readonly string[] = [],
): MoveTarget | null {
  if (!system || !id) return null;
  const named = parseId(id);
  const frame =
    named?.kind === "frame" || named?.kind === "shape" ? named.frame : null;
  if (!frame || frame === WORLD) return null;
  const arms = new Set(armsOf(system, readOnly));
  if (arms.has(frame)) return { arm: frame, part: null };
  let current = frame;
  // A frame system has no loops, but one sent wrongly must not hang the page.
  for (let i = 0; i < system.frames.length; i += 1) {
    const parent = system.frames.find((f) => f.name === current)?.parent;
    if (!parent || parent === WORLD) return null;
    if (arms.has(parent)) return { arm: parent, part: frame };
    current = parent;
  }
  return null;
}

/** Where `arm`'s base is in the world now: its parent's place, then its offset. */
export function baseWorld(
  system: FrameSystem,
  placed: PlacedScene | null,
  arm: string,
): Placement {
  const offset = system.frames.find((f) => f.name === arm)?.offset ?? ORIGIN;
  return compose(parentWorld(system, arm, placed), offset);
}

/** A placement as a goal's pose: millimetres and an orientation vector in degrees. */
export function poseOf(placement: Placement): Goal["pose"] {
  const ov = orientationVector(placement.rotation);
  return {
    x: placement.x,
    y: placement.y,
    z: placement.z,
    o_x: ov.oX,
    o_y: ov.oY,
    o_z: ov.oZ,
    theta: ov.theta,
  };
}

/** A goal's pose as a placement in the frame it is given in. */
export function placementOf(pose: Goal["pose"]): Placement {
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

/**
 * The goal for `target` to be at `world`, given in the arm's base, which is at `base`
 * in the world.
 */
export function goalFor(
  target: MoveTarget,
  world: Placement,
  base: Placement,
): Goal {
  return {
    frame: null,
    part: target.part,
    pose: poseOf(relativeTo(base, world)),
  };
}

/** Where a goal given in the arm's base, at `base` in the world, is in the world. */
export function goalWorld(goal: Goal, base: Placement): Placement {
  return compose(base, placementOf(goal.pose));
}

/** A shape where it would stand with its part at the goal. */
export interface GoalShape {
  shape: Shape;
  world: Placement;
}

/**
 * The shapes carried to the goal with `target`: the part's own and everything
 * mounted on it, or for an arm's end, everything mounted on the arm, such as its
 * gripper, but not the arm's own links, which the plan places. Each keeps where it
 * stands relative to the moved frame, as placed now.
 */
export function goalShapes(
  system: FrameSystem,
  placed: PlacedScene,
  target: MoveTarget,
  world: Placement,
): GoalShape[] {
  const moved = movedFrame(target);
  const now = placed.frames.find((f) => f.name === moved)?.world;
  if (!now) return [];
  const carried = new Set(movingFrames(system, moved).map((f) => f.name));
  const delta = compose(world, invert(now));
  return placed.geometries
    .filter(
      (g) =>
        carried.has(g.frame) && !(g.frame === target.arm && g.link !== null),
    )
    .map((g) => ({ shape: g.shape, world: compose(delta, g.world) }));
}

/**
 * Where a goal typed as `fields` is in the world: typed in the world, or in the arm's
 * base, at `base`. Or what is wrong with what was typed.
 */
export function typedGoalWorld(
  fields: GoalFields,
  inBase: boolean,
  base: Placement,
): Placement | string {
  const typed = goalFromFields(fields, inBase ? "base" : WORLD);
  if (typeof typed === "string") return typed;
  const placement = placementOf(typed.pose);
  return inBase ? compose(base, placement) : placement;
}
