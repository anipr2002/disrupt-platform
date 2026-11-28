/**
 * The made-up cameras' pictures, drawn from the time alone: the front camera looks
 * down a warehouse aisle as the rover drives it, and the wrist camera looks down at
 * the gripper and the tote it picks. Only draws; nothing here is tested.
 *
 * In the app, filmstrip frames are decoded in Rust at the strip's height and kept per
 * recording. Here they are drawn once each and kept the same way, so scrubbing costs
 * a lookup and not a drawing.
 */

import { distanceAt, gripAt, liftAt, noise, turnAt } from "./session";

/** Draws the front camera's picture at the first run's time `t`, `w` by `h` pixels. */
export function drawFront(
  ctx: CanvasRenderingContext2D,
  w: number,
  h: number,
  t: number,
): void {
  const d = distanceAt(t);
  const horizon = h * 0.46;
  // The camera swings while the rover turns.
  const vx = w * (0.5 - 0.22 * turnAt(t));
  const f = w * 0.72;
  const eye = 0.55;
  const project = (x: number, y: number, z: number): [number, number] => [
    vx + (x / z) * f,
    horizon - ((y - eye) / z) * f,
  ];

  const ceiling = ctx.createLinearGradient(0, 0, 0, horizon);
  ceiling.addColorStop(0, "#d9dde3");
  ceiling.addColorStop(1, "#eceef1");
  ctx.fillStyle = ceiling;
  ctx.fillRect(0, 0, w, horizon);
  const floor = ctx.createLinearGradient(0, horizon, 0, h);
  floor.addColorStop(0, "#d4d0c8");
  floor.addColorStop(1, "#aaa69d");
  ctx.fillStyle = floor;
  ctx.fillRect(0, horizon, w, h - horizon);

  const quad = (points: [number, number][], colour: string) => {
    ctx.beginPath();
    ctx.moveTo(points[0][0], points[0][1]);
    for (const [x, y] of points.slice(1)) ctx.lineTo(x, y);
    ctx.closePath();
    ctx.fillStyle = colour;
    ctx.fill();
  };

  // Lights down the middle of the ceiling, every 4 m.
  for (let k = 8; k >= 0; k--) {
    const z = k * 4 - (d % 4) + 1;
    if (z < 0.6) continue;
    quad(
      [
        project(-0.25, 3.4, z),
        project(0.25, 3.4, z),
        project(0.25, 3.4, z + 1.2),
        project(-0.25, 3.4, z + 1.2),
      ],
      "#fbfbfa",
    );
  }

  // Lane lines on the floor, dashed every metre.
  ctx.strokeStyle = "#e3b23c";
  ctx.lineWidth = Math.max(1, w / 220);
  for (const side of [-1, 1]) {
    for (let z = 0.6 - (d % 1); z < 30; z += 1) {
      if (z < 0.5) continue;
      const [x0, y0] = project(side * 1.05, 0, z);
      const [x1, y1] = project(side * 1.05, 0, z + 0.5);
      ctx.beginPath();
      ctx.moveTo(x0, y0);
      ctx.lineTo(x1, y1);
      ctx.stroke();
    }
  }

  // Racks either side, a bay every 2.4 m, drawn far to near.
  const bay = 2.4;
  const boxes = ["#b48a5c", "#a37b4f", "#c9a271", "#9c8061"];
  for (let k = 12; k >= 0; k--) {
    const z = k * bay - (d % bay) + 0.3;
    if (z < 0.35) continue;
    const index = Math.floor((d + z) / bay);
    for (const side of [-1, 1]) {
      const x = side * 1.7;
      for (let level = 0; level < 3; level++) {
        const y = 0.15 + level * 0.8;
        if (noise(index * 7 + level * 3 + side * 101) < 0.3) continue;
        const z0 = z + 0.25;
        const z1 = z + 0.25 + 1.2 * (0.6 + 0.4 * noise(index + level * 11));
        const top = y + 0.35 + 0.25 * noise(index * 3 + level + side);
        quad(
          [
            project(side * 1.55, y, z0),
            project(side * 1.55, top, z0),
            project(side * 1.55, top, z1),
            project(side * 1.55, y, z1),
          ],
          boxes[Math.floor(noise(index * 5 + level + side * 7) * boxes.length)],
        );
      }
      ctx.strokeStyle = "#e2701f";
      ctx.lineWidth = Math.max(1, (0.06 / z) * f);
      for (let level = 0; level < 4; level++) {
        const [x0, y0] = project(x, 0.12 + level * 0.8, z);
        const [x1, y1] = project(x, 0.12 + level * 0.8, z + bay);
        ctx.beginPath();
        ctx.moveTo(x0, y0);
        ctx.lineTo(x1, y1);
        ctx.stroke();
      }
      ctx.strokeStyle = "#2f4f7f";
      ctx.lineWidth = Math.max(1, (0.09 / z) * f);
      const [ux, uy0] = project(x, 0, z);
      const [, uy1] = project(x, 2.6, z);
      ctx.beginPath();
      ctx.moveTo(ux, uy0);
      ctx.lineTo(ux, uy1);
      ctx.stroke();
    }
  }
}

/** Draws the wrist camera's picture at the first run's time `t`, `w` by `h` pixels. */
export function drawWrist(
  ctx: CanvasRenderingContext2D,
  w: number,
  h: number,
  t: number,
): void {
  const d = distanceAt(t);
  ctx.fillStyle = "#cdc8bf";
  ctx.fillRect(0, 0, w, h);
  // Floor tiles slide past as the rover drives.
  ctx.strokeStyle = "rgba(0,0,0,0.08)";
  ctx.lineWidth = Math.max(1, w / 160);
  const tile = w / 2.5;
  for (let x = -((d * w * 0.9) % tile); x < w; x += tile) {
    ctx.beginPath();
    ctx.moveTo(x, 0);
    ctx.lineTo(x + w * 0.2, h);
    ctx.stroke();
  }

  const lift = liftAt(t);
  const approach = t < 46_000 ? Math.max(0, (46_000 - t) / 2_000) : 0;
  const scale = 1 - 0.3 * approach;
  const toteW = w * 0.72 * scale;
  const toteH = h * 0.5 * scale;
  const cx = w / 2;
  const cy = h * (0.62 - 0.22 * lift);
  ctx.fillStyle = "#2f5a98";
  ctx.fillRect(cx - toteW / 2, cy - toteH / 2, toteW, toteH);
  ctx.fillStyle = "#3d6fb6";
  const rim = toteH * 0.16;
  ctx.fillRect(
    cx - toteW / 2 + rim,
    cy - toteH / 2 + rim,
    toteW - 2 * rim,
    toteH - 2 * rim,
  );
  const items = ["#e8e2d4", "#c9a271", "#7a8b6f"];
  for (let i = 0; i < 3; i++) {
    ctx.fillStyle = items[i];
    ctx.fillRect(
      cx - toteW / 2 + rim * 1.6 + i * toteW * 0.24,
      cy - toteH * 0.18 + (i % 2) * toteH * 0.12,
      toteW * 0.18,
      toteH * 0.3,
    );
  }

  const open = gripAt(t);
  const gap = toteW * (0.55 + 0.35 * open);
  const fingerW = w * 0.08;
  const reach = cy - toteH / 2 + rim;
  ctx.fillStyle = "#3f3f46";
  ctx.fillRect(cx - gap / 2 - fingerW, 0, fingerW, reach);
  ctx.fillRect(cx + gap / 2, 0, fingerW, reach);
  ctx.fillStyle = "#52525b";
  ctx.fillRect(cx - gap / 2 - fingerW, 0, gap + 2 * fingerW, h * 0.08);
}

/** Pictures drawn once at a size and kept, oldest dropped first. */
export class Pictures {
  private kept = new Map<string, HTMLCanvasElement>();

  constructor(private readonly limit = 800) {}

  /**
   * The picture of `camera` at the first run's time `t`, `w` by `h` device pixels,
   * kept under `key` (which must name the frame and the size).
   */
  get(
    key: string,
    camera: "front" | "wrist",
    t: number,
    w: number,
    h: number,
  ): HTMLCanvasElement | null {
    const found = this.kept.get(key);
    if (found) {
      // Kept in order of use, so the oldest is first to go.
      this.kept.delete(key);
      this.kept.set(key, found);
      return found;
    }
    const canvas = document.createElement("canvas");
    canvas.width = Math.max(1, Math.round(w));
    canvas.height = Math.max(1, Math.round(h));
    const ctx = canvas.getContext("2d");
    if (!ctx) return null;
    (camera === "front" ? drawFront : drawWrist)(
      ctx,
      canvas.width,
      canvas.height,
      t,
    );
    this.kept.set(key, canvas);
    if (this.kept.size > this.limit) {
      const oldest = this.kept.keys().next().value;
      if (oldest !== undefined) this.kept.delete(oldest);
    }
    return canvas;
  }
}
