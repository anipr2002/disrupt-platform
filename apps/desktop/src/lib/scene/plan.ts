/**
 * A planned move of an arm, as the data link sends it (`disrupt_machine::Plan`), and
 * the rules for showing it before it runs: where the arm is at any point along it,
 * the path its end takes, how the keyboard steps along it, and what it says in words.
 *
 * A plan is the arm's joints at each step, in the arm's own units; the arm goes
 * straight between steps in joint space, which is not straight in space. So a point
 * between two steps is placed from joints interpolated between them, never from
 * positions, and the end's path is sampled along that.
 */

import {
  type Frame,
  type FrameSystem,
  type PlacedScene,
  placeScene,
  WORLD,
} from "./frame-system";
import {
  compose,
  ORIGIN,
  orientationVector,
  type Placement,
  type Vector,
} from "./pose";
import { fixed } from "./pose-text";

/** Where an arm's end was asked to go: a pose in a frame, or in the arm's own base. */
export interface Goal {
  /** `world`, another part's frame, or null for the arm's own base. */
  frame: string | null;
  /**
   * A part mounted on the arm, such as its gripper, put at the pose instead of the
   * arm's end; null or absent for the end. Absent from older engines' plans.
   */
  part?: string | null;
  pose: {
    x: number;
    y: number;
    z: number;
    o_x: number;
    o_y: number;
    o_z: number;
    theta: number;
  };
}

/** Something the arm already touches where the plan starts. */
export interface Touch {
  /** A part's frame name, or `part link` for one link of a part with links. */
  obstacle: string;
  /** The arm's links, or parts mounted on it, that touch it. */
  parts: string[];
}

/** A plan as the data link sends it. */
export interface WirePlan {
  plan: number;
  component: string;
  goal: Goal;
  steps: number[][];
  units: string[];
  travel: number[];
  path_mm: number;
  touching: Touch[];
  unchecked: string[];
  planned_ms: number;
  t_ns: string;
  /** Who asked for it: `operator`, or an agent's name. Absent from older engines. */
  by?: string;
  /** Set when the engine worked the joints out itself. Absent from older engines. */
  solved?: boolean;
}

/** A planned move of one arm, kept by the engine, to look at and then run exactly. */
export interface Plan {
  /** Its number, which `run_plan` takes. */
  plan: number;
  /** The arm it moves. */
  component: string;
  goal: Goal;
  /** The arm's joints at each step, from its base outwards; the first is where it stood. */
  steps: number[][];
  /** Each joint's unit: `deg` or `mm`. */
  units: string[];
  /** How far each joint goes over the whole move. */
  travel: number[];
  /** How far the arm's end goes, in millimetres. */
  pathMm: number;
  /** What the arm already touches where it starts, which the planner ignores. */
  touching: Touch[];
  /** Shapes that could not be checked for touching. */
  unchecked: string[];
  /** How long the motion service took to plan it. */
  plannedMs: number;
  /** When it was made, nanoseconds since 1970. */
  tNs: bigint;
  /** Who asked for it: `operator`, or the name an agent gave itself; empty if unknown. */
  by: string;
  /**
   * Whether the engine worked out the joints itself, for an arm viam-server's planner
   * cannot plan for (a humanoid's, hanging from its body): then the move is straight in
   * joint space, checked against what it would touch on the way, not searched around
   * it. Absent means the motion service planned it.
   */
  solved?: boolean;
}

export function planFromWire(wire: WirePlan): Plan {
  return {
    plan: wire.plan,
    component: wire.component,
    goal: wire.goal,
    steps: wire.steps,
    units: wire.units,
    travel: wire.travel,
    pathMm: wire.path_mm,
    touching: wire.touching,
    unchecked: wire.unchecked,
    plannedMs: wire.planned_ms,
    tNs: BigInt(wire.t_ns),
    by: wire.by ?? "",
    ...(wire.solved ? { solved: true } : {}),
  };
}

/** The last position along a plan: its last step. */
export function lastPosition(plan: Plan): number {
  return Math.max(plan.steps.length - 1, 0);
}

/**
 * The arm's joints at `position` along the plan: a whole number is a step, and a
 * fraction is that far between two steps, joints interpolated as the arm moves them.
 */
export function jointsAt(plan: Plan, position: number): number[] {
  const last = lastPosition(plan);
  const at = Math.min(Math.max(position, 0), last);
  const step = Math.min(Math.floor(at), Math.max(last - 1, 0));
  const from = plan.steps[step] ?? [];
  const to = plan.steps[step + 1] ?? from;
  const f = at - step;
  return from.map((value, joint) => value + ((to[joint] ?? value) - value) * f);
}

/** How finely Shift and an arrow move along a plan: a twentieth of a step. */
export const FINE = 1 / 20;

/** What a key does to the position shown along a plan, or null for a key it ignores. */
export function scrubKey(
  key: { key: string; shiftKey: boolean },
  position: number,
  plan: Plan,
): number | null {
  const last = lastPosition(plan);
  const clamp = (n: number) => Math.min(Math.max(n, 0), last);
  // Fractions are kept to whole twentieths, so stepping back lands where it started.
  const round = (n: number) => Math.round(n / FINE) * FINE;
  switch (key.key) {
    case "ArrowRight":
    case "ArrowUp":
      return clamp(
        key.shiftKey ? round(position + FINE) : Math.floor(position + 1e-9) + 1,
      );
    case "ArrowLeft":
    case "ArrowDown":
      return clamp(
        key.shiftKey ? round(position - FINE) : Math.ceil(position - 1e-9) - 1,
      );
    case "Home":
      return 0;
    case "End":
      return last;
    default:
      return null;
  }
}

/** The frames of `system` that move with `component`: it and every frame below it. */
export function movingFrames(system: FrameSystem, component: string): Frame[] {
  const below = new Set([component]);
  let grew = true;
  while (grew) {
    grew = false;
    for (const frame of system.frames) {
      if (!below.has(frame.name) && below.has(frame.parent)) {
        below.add(frame.name);
        grew = true;
      }
    }
  }
  return system.frames.filter((frame) => below.has(frame.name));
}

/**
 * The arm and what hangs from it, as a frame system of their own, with the arm hung
 * from the world where its parent is now (`parentWorld`). Placing this with the plan's
 * joints gives the arm where the plan would have it, whatever it is mounted on.
 */
export function ghostSystem(
  system: FrameSystem,
  component: string,
  parentWorld: Placement,
): FrameSystem {
  return {
    frames: movingFrames(system, component).map((frame) =>
      frame.name === component
        ? {
            ...frame,
            parent: WORLD,
            offset: compose(parentWorld, frame.offset),
          }
        : frame,
    ),
  };
}

/** Where `component`'s parent is in `placed`, the scene as it stands now. */
export function parentWorld(
  system: FrameSystem,
  component: string,
  placed: PlacedScene | null,
): Placement {
  const parent = system.frames.find((f) => f.name === component)?.parent;
  if (!parent || parent === WORLD) return ORIGIN;
  return placed?.frames.find((f) => f.name === parent)?.world ?? ORIGIN;
}

/** The ghost arm's joints, as the input every frame's placing asks for. */
export function ghostInput(
  system: FrameSystem,
  component: string,
  joints: readonly number[],
): (signal: string) => number | null {
  const inputs = system.frames.find((f) => f.name === component)?.inputs ?? [];
  return (signal) => {
    const joint = inputs.indexOf(signal);
    return joint >= 0 ? (joints[joint] ?? null) : null;
  };
}

/** How many points of the end's path are drawn between each pair of steps. */
export const PATH_SAMPLES = 20;

/**
 * The path the arm's end takes along the plan, in the world, sampled between steps as
 * the arm moves; and where the end is at each step. For a plan that puts a part
 * mounted on the arm at its goal, the path is that part's.
 */
export function toolPath(
  ghost: FrameSystem,
  component: string,
  plan: Plan,
): { path: Vector[]; steps: Vector[] } {
  const traced = plan.goal.part ?? component;
  const endAt = (position: number): Vector | null => {
    const placed = placeScene(
      ghost,
      ghostInput(ghost, component, jointsAt(plan, position)),
    );
    const end = placed.frames.find((f) => f.name === traced)?.world;
    return end ? [end.x, end.y, end.z] : null;
  };
  const path: Vector[] = [];
  const last = lastPosition(plan);
  for (let k = 0; k <= last * PATH_SAMPLES; k += 1) {
    const at = endAt(k / PATH_SAMPLES);
    if (at) path.push(at);
  }
  const steps = plan.steps
    .map((_, step) => endAt(step))
    .filter((at): at is Vector => at !== null);
  return { path, steps };
}

/** A joint's value as people read it: to a hundredth, with its unit. */
export function jointText(value: number, unit: string): string {
  return `${fixed(value, 2)}${unit === "deg" ? "°" : " mm"}`;
}

/** How far a joint goes, as people read it, with its unit. */
export function travelText(value: number, unit: string): string {
  return jointText(value, unit);
}

/** The widest a joint's value gets, in characters, so a column keeps its width. */
export const JOINT_WIDTH = "−000.00°".length;

/** The plan in a line: how many steps, how far the end goes, how long it took to plan. */
export function planLine(plan: Plan): string {
  const steps = plan.steps.length;
  return `${steps} ${steps === 1 ? "step" : "steps"} · end moves ${fixed(plan.pathMm, 1)} mm · ${plannedHow(plan)} ${Math.round(plan.plannedMs)} ms`;
}

/** Who made the plan, as the words before how long it took. */
export function plannedHow(plan: Plan): string {
  return plan.solved ? "joints worked out here in" : "planned in";
}

/** Where the plan is going, as numbers: `412.40, −20.10, 150.00 mm in world`. */
export function goalLine(plan: Plan): string {
  const { x, y, z } = plan.goal.pose;
  const frame = plan.goal.frame ?? `${plan.component}'s base`;
  return `${fixed(x, 2)}, ${fixed(y, 2)}, ${fixed(z, 2)} mm in ${frame}`;
}

/**
 * What the arm already touches where it starts, in a sentence, or null: the planner
 * does not keep it away from those, so the arm may pass through them.
 */
export function touchingLine(plan: Plan): string | null {
  if (plan.touching.length === 0) return null;
  const each = plan.touching.map(
    (touch) => `${touch.obstacle} (${touch.parts.join(", ")})`,
  );
  return `Already touches ${each.join(" and ")} where it starts. The planner does not keep it away from ${plan.touching.length === 1 ? "it" : "them"}.`;
}

/** Shapes that were not checked for touching, in a sentence, or null. */
export function uncheckedLine(plan: Plan): string | null {
  if (plan.unchecked.length === 0) return null;
  return `Not checked for touching: ${plan.unchecked.join(", ")}, whose shape or place this app does not know.`;
}

/** Whether `name` names the shape `frame`'s `link` (or the frame's own shape). */
export function namesShape(
  name: string,
  frame: string,
  link: string | null,
): boolean {
  return link === null ? name === frame : name === `${frame} ${link}`;
}

/**
 * The parts of `system` a plan can move: those whose joints are an arm's, except the
 * arms in `readOnly`, whose drivers refuse every move (a humanoid's body).
 */
export function armsOf(
  system: FrameSystem,
  readOnly: readonly string[] = [],
): string[] {
  return system.frames
    .filter(
      (frame) =>
        frame.model !== null &&
        frame.inputs.length > 0 &&
        frame.inputs.every((input) => /\/joint\d+$/.test(input)) &&
        !readOnly.includes(frame.name),
    )
    .map((frame) => frame.name);
}

/** The numbers a goal is typed as, in the order they are shown. */
export const GOAL_FIELDS = [
  { name: "x", unit: "mm" },
  { name: "y", unit: "mm" },
  { name: "z", unit: "mm" },
  { name: "o_x", unit: "" },
  { name: "o_y", unit: "" },
  { name: "o_z", unit: "" },
  { name: "theta", unit: "°" },
] as const;

export type GoalFieldName = (typeof GOAL_FIELDS)[number]["name"];
export type GoalFields = Record<GoalFieldName, string>;

/** A placement as the goal's fields, to start from where a part is now. */
export function goalFields(placement: Placement): GoalFields {
  const ov = orientationVector(placement.rotation);
  const text = (n: number, places: number) => {
    const shown = n.toFixed(places);
    return Number(shown) === 0 ? (0).toFixed(places) : shown;
  };
  return {
    x: text(placement.x, 2),
    y: text(placement.y, 2),
    z: text(placement.z, 2),
    o_x: text(ov.oX, 4),
    o_y: text(ov.oY, 4),
    o_z: text(ov.oZ, 4),
    theta: text(ov.theta, 2),
  };
}

/** The goal typed, in `frame`, or what is wrong with it. */
export function goalFromFields(
  fields: GoalFields,
  frame: string,
): Goal | string {
  const pose: Partial<Goal["pose"]> = {};
  for (const { name } of GOAL_FIELDS) {
    const text = fields[name].trim().replace("−", "-");
    const value = text === "" ? Number.NaN : Number(text);
    if (!Number.isFinite(value)) return `${name} needs a number`;
    pose[name] = value;
  }
  const full = pose as Goal["pose"];
  if (full.o_x === 0 && full.o_y === 0 && full.o_z === 0) {
    return "The direction the end points cannot be all zeros";
  }
  return { frame, pose: full };
}

/** Where along the plan the arm is shown, in words: `step 3 of 6`, or between two. */
export function stepWords(position: number, plan: Plan): string {
  const count = plan.steps.length;
  const whole = Math.round(position);
  if (Math.abs(position - whole) < 1e-9) return `step ${whole + 1} of ${count}`;
  const before = Math.floor(position);
  return `between steps ${before + 1} and ${before + 2} of ${count}`;
}
