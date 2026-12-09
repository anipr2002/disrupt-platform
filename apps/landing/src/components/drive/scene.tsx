"use client";

import { clsx } from "clsx";
import { useEffect, useRef } from "react";
import {
  type Camera,
  chase,
  corners,
  GROUND,
  indexAt,
  type Pose,
  poseAt,
  project,
  turbo,
} from "~/lib/drive";
import { useFrame, useInView } from "~/lib/motion";
import { useClock } from "./clock";
import { type Drive, useDrive } from "./data";

/** How the scene looks on the app's light 3D panel and on the cards' dark surface. */
const THEMES = {
  light: {
    background: "#ffffff",
    grid: "rgba(0,0,0,0.055)",
    lane: "rgba(51,160,44,0.4)",
    car: ["#3f3f46", "#27272a", "#52525b"],
    // Turbo from a little above its darkest, which reads on white.
    from: 0.06,
  },
  dark: {
    background: "#18181b",
    grid: "rgba(255,255,255,0.05)",
    lane: "rgba(80,190,70,0.32)",
    car: ["#d4d4d8", "#a1a1aa", "#f4f4f5"],
    // Turbo from its blues, which read on the dark surface.
    from: 0.16,
  },
} as const;

/** The colour the recording gives every annotation: orange, at 60 %. */
const BOX = { stroke: "rgba(255,166,0,0.95)", fill: "rgba(255,166,0,0.16)" };

const BUCKETS = 28;
/** Sweeps kept on screen: a second of them, at 5 Hz. */
const DECAY = 5;
/** Heights coloured from the road to this far above it, in metres. */
const TALL = 9;

function palette(from: number): string[] {
  return Array.from({ length: BUCKETS }, (_, i) => {
    const [r, g, b] = turbo(from + (1 - from) * (i / (BUCKETS - 1)));
    return `rgb(${Math.round(r * 255)},${Math.round(g * 255)},${Math.round(b * 255)})`;
  });
}

export interface SceneView {
  back?: number;
  rise?: number;
  ahead?: number;
  swing?: number;
  fov?: number;
}

/**
 * The 3D panel following the car through the drive: the lidar placed in the map,
 * coloured by height with Turbo, the sweep before it fading behind; the annotated boxes
 * in the recording's own orange; the semantic map's lanes; the grid; and the car.
 * Drawn on a canvas at the pixels it is shown at, from the clock of the panels around it.
 */
export function DriveScene({
  theme = "light",
  view,
  className,
}: {
  theme?: keyof typeof THEMES;
  view?: SceneView;
  className?: string;
}) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const near = useInView(canvas, { margin: "600px" });
  const drive = useDrive(near);
  const clock = useClock();
  const colours = useRef(palette(THEMES[theme].from));
  const size = useRef({ width: 0, height: 0, scale: 1 });

  useEffect(() => {
    const element = canvas.current;
    if (!element) return;
    const measure = () => {
      const width = element.offsetWidth;
      const height = element.offsetHeight;
      const shown = element.getBoundingClientRect().width;
      const scale =
        (width ? shown / width : 1) * (window.devicePixelRatio || 1);
      size.current = { width, height, scale };
      element.width = Math.max(1, Math.round(width * scale));
      element.height = Math.max(1, Math.round(height * scale));
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    window.addEventListener("resize", measure);
    return () => {
      observer.disconnect();
      window.removeEventListener("resize", measure);
    };
  }, []);

  useFrame(canvas, () => {
    const element = canvas.current;
    const context = element?.getContext("2d");
    if (!element || !context) return;
    draw(
      context,
      size.current,
      THEMES[theme],
      colours.current,
      drive,
      clock.now(),
      view,
    );
  });

  return (
    <canvas
      ref={canvas}
      aria-hidden="true"
      tabIndex={-1}
      className={clsx("block size-full", className)}
    />
  );
}

function draw(
  context: CanvasRenderingContext2D,
  { width, height, scale }: { width: number; height: number; scale: number },
  theme: (typeof THEMES)[keyof typeof THEMES],
  colours: string[],
  drive: Drive | null,
  t: number,
  view: SceneView | undefined,
): void {
  context.setTransform(scale, 0, 0, scale, 0, 0);
  context.fillStyle = theme.background;
  context.fillRect(0, 0, width, height);
  if (!drive || !width || !height) return;

  const pose = poseAt(drive.info.ego, t);
  const camera = chase(pose, width, height, view);

  grid(context, camera, pose, theme.grid);
  lanes(context, camera, drive, theme.lane);

  // The 3D panel's decay time: the sweeps of the last second stay, fading, so what
  // stands still builds up into walls and kerbs while what moves leaves a trail.
  const at = indexAt(drive.sweepTimes, t);
  for (let k = DECAY - 1; k >= 0; k--) {
    const sweep = drive.sweeps[at - k];
    if (sweep) points(context, camera, sweep, colours, 1 - (k / DECAY) * 0.75);
  }

  const frame = drive.boxes[indexAt(drive.boxTimes, t)];
  if (frame) {
    context.lineWidth = 1.1;
    for (const box of frame.boxes) cuboid(context, camera, corners(box), BOX);
  }
  car(context, camera, pose, theme.car);
}

function grid(
  context: CanvasRenderingContext2D,
  camera: Camera,
  pose: Pose,
  colour: string,
): void {
  const step = 10;
  const reach = 90;
  const ox = Math.round(pose.x / step) * step;
  const oy = Math.round(pose.y / step) * step;
  context.strokeStyle = colour;
  context.lineWidth = 1;
  context.beginPath();
  for (let i = -reach; i <= reach; i += step) {
    segment(context, camera, [ox + i, oy - reach], [ox + i, oy + reach]);
    segment(context, camera, [ox - reach, oy + i], [ox + reach, oy + i]);
  }
  context.stroke();
}

/** A line on the road, cut into pieces so the part behind the camera is left out. */
function segment(
  context: CanvasRenderingContext2D,
  camera: Camera,
  [ax, ay]: [number, number],
  [bx, by]: [number, number],
): void {
  const pieces = 12;
  let drawing = false;
  for (let k = 0; k <= pieces; k++) {
    const f = k / pieces;
    const p = project(camera, ax + (bx - ax) * f, ay + (by - ay) * f, GROUND);
    if (!p) {
      drawing = false;
      continue;
    }
    if (drawing) context.lineTo(p[0], p[1]);
    else context.moveTo(p[0], p[1]);
    drawing = true;
  }
}

function lanes(
  context: CanvasRenderingContext2D,
  camera: Camera,
  drive: Drive,
  colour: string,
): void {
  context.strokeStyle = colour;
  context.lineWidth = 1;
  context.lineJoin = "round";
  context.beginPath();
  for (const line of drive.info.lanes) {
    let drawing = false;
    for (const [x, y] of line) {
      const p = project(camera, x, y, GROUND + 0.02);
      if (!p) {
        drawing = false;
        continue;
      }
      if (drawing) context.lineTo(p[0], p[1]);
      else context.moveTo(p[0], p[1]);
      drawing = true;
    }
  }
  context.stroke();
}

function points(
  context: CanvasRenderingContext2D,
  camera: Camera,
  sweep: Drive["sweeps"][number],
  colours: string[],
  alpha: number,
): void {
  const paths = colours.map(() => new Path2D());
  const { x, y, z } = sweep;
  for (let i = 0; i < x.length; i++) {
    const zi = z[i] ?? 0;
    const p = project(camera, x[i] ?? 0, y[i] ?? 0, zi);
    if (!p) continue;
    const s = Math.min(3, Math.max(1.1, 60 / p[2]));
    const level = Math.min(
      BUCKETS - 1,
      Math.max(0, Math.round(((zi - GROUND) / TALL) * (BUCKETS - 1))),
    );
    paths[level]?.rect(p[0] - s / 2, p[1] - s / 2, s, s);
  }
  context.globalAlpha = alpha;
  paths.forEach((path, i) => {
    context.fillStyle = colours[i] ?? "#000";
    context.fill(path);
  });
  context.globalAlpha = 1;
}

/** A box's faces: base, then sides, then top, each drawn if in front of the camera. */
const FACES = [
  [0, 1, 2, 3],
  [0, 1, 5, 4],
  [1, 2, 6, 5],
  [2, 3, 7, 6],
  [3, 0, 4, 7],
  [4, 5, 6, 7],
];

function cuboid(
  context: CanvasRenderingContext2D,
  camera: Camera,
  points: [number, number, number][],
  look: { stroke: string; fill: string },
): void {
  const shown = points.map(([x, y, z]) => project(camera, x, y, z));
  if (shown.some((p) => !p)) return;
  const at = shown as [number, number, number][];
  const top = new Path2D();
  const edges = new Path2D();
  for (const [i, face] of FACES.entries()) {
    const path = i === FACES.length - 1 ? top : edges;
    face.forEach((corner, k) => {
      const p = at[corner];
      if (!p) return;
      if (k === 0) path.moveTo(p[0], p[1]);
      else path.lineTo(p[0], p[1]);
    });
    path.closePath();
  }
  context.fillStyle = look.fill;
  context.fill(top);
  context.strokeStyle = look.stroke;
  context.stroke(edges);
  context.stroke(top);
}

/** The car: a solid box over its axles, shaded by side. */
function car(
  context: CanvasRenderingContext2D,
  camera: Camera,
  pose: Pose,
  [side, front, top]: readonly [string, string, string],
): void {
  const c = Math.cos(pose.yaw);
  const s = Math.sin(pose.yaw);
  const box = corners({
    x: pose.x + c * 1.35,
    y: pose.y + s * 1.35,
    z: GROUND + 0.85,
    yaw: pose.yaw,
    length: 4.9,
    width: 2,
    height: 1.7,
    category: 0,
  });
  const at = box.map(([x, y, z]) => project(camera, x, y, z));
  if (at.some((p) => !p)) return;
  const shown = at as [number, number, number][];
  // Far faces first, so the near ones cover them.
  const faces = FACES.slice(1, 5)
    .map((face) => ({
      face,
      depth: face.reduce((sum, i) => sum + (shown[i]?.[2] ?? 0), 0),
    }))
    .sort((a, b) => b.depth - a.depth);
  for (const [n, { face }] of faces.entries()) {
    fillFace(context, shown, face, n % 2 ? front : side);
  }
  fillFace(context, shown, [4, 5, 6, 7], top);
}

function fillFace(
  context: CanvasRenderingContext2D,
  shown: [number, number, number][],
  face: number[],
  colour: string,
): void {
  context.beginPath();
  face.forEach((corner, k) => {
    const p = shown[corner];
    if (!p) return;
    if (k === 0) context.moveTo(p[0], p[1]);
    else context.lineTo(p[0], p[1]);
  });
  context.closePath();
  context.fillStyle = colour;
  context.fill();
}
