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
import {
  cellConfig,
  INDICATORS,
  indicatorsOf,
  LIDAR,
  RADAR,
  radarsOf,
} from "./workbench";

/** What the offered dashboard is called. */
export const OFFERED_NAME = "Overview";

/** What moves, most worth a control first: an arm, then a base, then the rest. */
const MOVERS_FIRST = ["arm", "base", "gantry", "motor", "servo", "gripper"];

export interface MachineHas {
  resources: readonly MachineResource[];
  signals: readonly SignalInfo[];
  /** Whether it has a scene: parts with frames, or something drawn. */
  framed: boolean;
  /** The cameras that give point clouds, such as a lidar. */
  clouds?: readonly string[];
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
  const cell = cellDashboard(id, has);
  if (cell) return cell;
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

/** A work plot's signals: how much is done, then the forces at the hands. */
const WORK = [/\/covered_pct$/, /\/force\/[^/]+$/];

/**
 * The dashboard offered to a robot's cell, a machine with a radar, a lidar or
 * indicators of what fell: the Scene large at the left, over a plot of the work and
 * the indicators beside it; at the right, the camera that is not the lidar, over the
 * radar beside the lidar's scan, over a plot of an arm's joints. Null for a machine
 * with none of the three, which gets the usual dashboard.
 */
export function cellDashboard(id: string, has: MachineHas): Dashboard | null {
  const clouds = has.clouds ?? [];
  const radar = radarsOf(has.signals)[0];
  const lidar = clouds[0];
  const indicators = indicatorsOf(has.signals).slice(0, MOST_SIGNALS);
  if (!radar && !lidar && indicators.length === 0) return null;

  const { scene, plot: offeredPlot } = offeredPanels(has);
  // An arm that moves, not a humanoid's body, which only holds its pose.
  const mover = moversOf(has.resources).find(
    (m) => moverKind(m) === "arm" && !m.readOnly,
  );
  const moving = mover ? armJoints(has.signals, mover.name) : [];
  const joints: Panel | null =
    moving.length > 0
      ? {
          kind: "plot",
          id: "joints",
          signals: moving.slice(0, MOST_SIGNALS).map((s) => s.name),
        }
      : offeredPlot;
  const viewer =
    has.resources.find((r) => isCamera(r) && !clouds.includes(r.name)) ??
    has.resources.find(isCamera);
  const work = WORK.flatMap((pattern) =>
    has.signals.filter((s) => pattern.test(s.name)).map((s) => s.name),
  ).slice(0, MOST_SIGNALS);
  const generic = (
    panelId: string,
    type: string,
    choice: Parameters<typeof cellConfig>[1],
  ): Panel => ({
    kind: "panel",
    id: panelId,
    type,
    config: cellConfig(type, choice),
  });

  const left = share("column", [
    [scene && stack(scene), 0.62],
    [
      share("row", [
        [
          work.length > 0
            ? stack({ kind: "plot", id: "work", signals: work })
            : null,
          0.62,
        ],
        [
          indicators.length > 0
            ? stack(generic("indicators", INDICATORS, { signals: indicators }))
            : null,
          0.38,
        ],
      ]),
      0.38,
    ],
  ]);
  const right = share("column", [
    [
      viewer
        ? stack({ kind: "camera", id: "camera", camera: viewer.name })
        : null,
      0.42,
    ],
    [
      share("row", [
        [radar ? stack(generic("radar", RADAR, { sensor: radar })) : null, 0.5],
        [lidar ? stack(generic("lidar", LIDAR, { camera: lidar })) : null, 0.5],
      ]),
      0.34,
    ],
    [joints && stack(joints), 0.24],
  ]);
  return {
    id,
    name: "Workbench",
    layout: share("row", [
      [left, 0.56],
      [right, 0.44],
    ]),
  };
}
