/**
 * The dashboard a machine is offered the first time it is opened on the Dashboards
 * page, made from what it has, so the page never opens empty on a machine with
 * something to show.
 */

import type { MachineResource, SignalInfo } from "@/lib/datalink/client";
import { isCamera } from "@/lib/workbench/camera";
import { armJoints, moverKind, moversOf } from "@/lib/workbench/controls";
import type { Dashboard, Node, Panel } from "./layout";
import { MOST_SIGNALS } from "./layout";

/** What the offered dashboard is called. */
export const OFFERED_NAME = "Overview";

/** What moves, most worth a control first: an arm, then a base, then the rest. */
const MOVERS_FIRST = ["arm", "base", "gantry", "motor", "servo", "gripper"];

export interface MachineHas {
  resources: readonly MachineResource[];
  signals: readonly SignalInfo[];
  /** Whether it has a scene: parts with frames, or something drawn. */
  framed: boolean;
}

/**
 * Panels for what the machine has: its Scene, if it has one; its first camera; a plot
 * of an arm's joints, else of a motor's position, else of its first signal; and the
 * controls of what moves, an arm first, then a base. Nothing it lacks.
 */
export function offeredPanels(has: MachineHas): {
  scene: Panel | null;
  camera: Panel | null;
  plot: Panel | null;
  control: Panel | null;
} {
  const movers = moversOf(has.resources);
  const mover =
    MOVERS_FIRST.map((kind) => movers.find((m) => moverKind(m) === kind)).find(
      Boolean,
    ) ?? null;
  const camera = has.resources.find(isCamera) ?? null;
  const arm = movers.find((m) => moverKind(m) === "arm");
  const motor = movers.find((m) => moverKind(m) === "motor");
  const joints = arm ? armJoints(has.signals, arm.name) : [];
  const motorPosition = motor
    ? has.signals.find((s) => s.name === `${motor.name}/position`)
    : undefined;
  const plotted =
    joints.length > 0
      ? joints.slice(0, MOST_SIGNALS).map((s) => s.name)
      : motorPosition
        ? [motorPosition.name]
        : has.signals.slice(0, 1).map((s) => s.name);
  return {
    scene: has.framed ? { kind: "scene", id: "scene" } : null,
    camera: camera
      ? { kind: "camera", id: "camera", camera: camera.name }
      : null,
    plot:
      plotted.length > 0
        ? { kind: "plot", id: "plot", signals: plotted }
        : null,
    control: mover
      ? { kind: "control", id: "control", component: mover.name }
      : null,
  };
}

const stack = (panel: Panel): Node => ({
  kind: "tabs",
  panels: [panel],
  active: 0,
});

/** `parts` sharing their room in their shares, leaving out the missing; one alone fills it. */
function share(
  direction: "row" | "column",
  parts: [Node | null, number][],
): Node | null {
  const present = parts.filter((p): p is [Node, number] => p[0] !== null);
  if (present.length === 0) return null;
  if (present.length === 1) return present[0][0];
  const total = present.reduce((sum, [, size]) => sum + size, 0);
  return {
    kind: "split",
    direction,
    children: present.map(([node]) => node),
    sizes: present.map(([, size]) => size / total),
  };
}

/**
 * The dashboard offered to a machine: the Scene large at the left over a plot, and a
 * camera over the controls at the right. Missing panels leave no hole; a machine with
 * nothing at all gets an empty dashboard.
 */
export function offeredDashboard(id: string, has: MachineHas): Dashboard {
  const { scene, camera, plot, control } = offeredPanels(has);
  const left = share("column", [
    [scene && stack(scene), 0.62],
    [plot && stack(plot), 0.38],
  ]);
  const right = share("column", [
    [camera && stack(camera), 0.5],
    [control && stack(control), 0.5],
  ]);
  return {
    id,
    name: OFFERED_NAME,
    layout: share("row", [
      [left, 0.62],
      [right, 0.38],
    ]),
  };
}
