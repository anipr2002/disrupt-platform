/**
 * The path each rover drove: a line behind every base placed by a movement sensor or
 * SLAM service (`lib/scene/rover.ts`), over the minute before the moment shown, at
 * most `TRAIL_POINTS` points however fast it was read. Live, it is asked for four
 * times a second and the base's place now finishes it, so the line never lags the
 * rover; at a moment past, or in a recording played back, it is asked for whenever
 * the moment changes, one request at a time, so scrubbing shows where it had been by
 * then.
 *
 * The engine thins the path (`path`), so the page never receives more points than it
 * draws. A gap in what the source said breaks the line.
 *
 * It is data, so it is drawn in a signal colour, quietly: a thin line, seen through,
 * just off the floor so the grid does not hide it.
 */

import * as THREE from "three";
import type { PathPoint } from "@/lib/datalink/client";
import type { PlacedFrame, PlacedScene } from "@/lib/scene/frame-system";
import type { Vector } from "@/lib/scene/pose";
import {
  poseSignals,
  TRAIL_POINTS,
  TRAIL_SECONDS,
  trailOf,
} from "@/lib/scene/rover";
import { SERIES_COLORS } from "@/lib/workbench/palette";
import type { SceneLayer } from "../layer";

/** How often the path is asked for again while the scene follows the machine live. */
const ASK_EVERY_MS = 250;
/** How often the engine's list of signals is read again, while a source's is missing. */
const CATALOG_EVERY_MS = 1000;
/** Lifted off the floor by this much, in millimetres, so the grid does not hide it. */
const LIFT = 2;
const TRAIL_COLOUR = SERIES_COLORS[2];

export const drivenPaths: SceneLayer = {
  id: "driven-paths",
  title: "Paths driven",
  attach({ group, link, playback, redraw, list, note }) {
    const material = new THREE.LineBasicMaterial({
      color: TRAIL_COLOUR,
      transparent: true,
      opacity: 0.75,
    });
    /** One group per base, holding its lines, so the World tree hides them together. */
    const holders = new Map<string, Drawn>();
    const ids = new Map<string, number>();
    let catalogAt = 0;
    let busy = false;
    let closed = false;
    let askedAt = 0;
    let askedFor = "";
    let scene: PlacedScene | null = null;
    let listed = "";

    const driven = (placed: PlacedScene) =>
      placed.frames.filter((f) => f.driven);

    const drawnOf = (base: string): Drawn => {
      let drawn = holders.get(base);
      if (!drawn) {
        const holder = new THREE.Group();
        holder.name = `path:${base}`;
        const tail = new THREE.Line(
          new THREE.BufferGeometry().setAttribute(
            "position",
            new THREE.BufferAttribute(new Float32Array(6), 3),
          ),
          material,
        );
        tail.visible = false;
        tail.frustumCulled = false;
        holder.add(tail);
        group.add(holder);
        drawn = { holder, tail, lines: [], end: null };
        holders.set(base, drawn);
      }
      return drawn;
    };

    const relist = (bases: PlacedFrame[]) => {
      const key = bases.map((b) => b.name).join("|");
      if (key === listed) return;
      listed = key;
      for (const [base, drawn] of holders) {
        if (bases.some((b) => b.name === base)) continue;
        clearLines(drawn);
        drawn.tail.geometry.dispose();
        group.remove(drawn.holder);
        holders.delete(base);
      }
      list(
        bases.map((b) => ({
          id: b.name,
          name: b.name,
          kind: "path",
          object: drawnOf(b.name).holder,
          world: () =>
            scene?.frames.find((f) => f.name === b.name)?.world ?? null,
        })),
      );
    };

    /** Draws a base's path again, from what the engine gave. */
    const build = (base: PlacedFrame, path: readonly PathPoint[]) => {
      const drawn = drawnOf(base.name);
      clearLines(drawn);
      const info = base.driven;
      if (!info) return;
      const lines = trailOf(path, info.origin, info.mount);
      for (const points of lines) {
        const geometry = new THREE.BufferGeometry().setFromPoints(
          points.map(([x, y, z]) => new THREE.Vector3(x, y, z + LIFT)),
        );
        const line = new THREE.Line(geometry, material);
        drawn.holder.add(line);
        drawn.lines.push(line);
      }
      drawn.end = lines.at(-1)?.at(-1) ?? null;
    };

    /** Joins each path's last point read to where its base is shown now. */
    const finish = (bases: PlacedFrame[]) => {
      for (const base of bases) {
        const drawn = drawnOf(base.name);
        const end = drawn.end;
        drawn.tail.visible = end !== null && !base.unknown;
        if (!end || base.unknown) continue;
        const position = drawn.tail.geometry.getAttribute(
          "position",
        ) as THREE.BufferAttribute;
        position.setXYZ(0, end[0], end[1], end[2] + LIFT);
        position.setXYZ(1, base.world.x, base.world.y, base.world.z + LIFT);
        position.needsUpdate = true;
      }
    };

    const signalsOf = (source: string): number[] | null => {
      const names = poseSignals(source);
      const x = ids.get(names.x);
      const y = ids.get(names.y);
      if (x === undefined || y === undefined) return null;
      // A heading the source does not give is left out, and taken as no turn.
      const theta = ids.get(names.theta);
      return theta === undefined ? [x, y] : [x, y, theta];
    };

    const refreshCatalog = async () => {
      if (Date.now() - catalogAt < CATALOG_EVERY_MS) return;
      catalogAt = Date.now();
      const catalog = await link.catalog();
      for (const signal of catalog.signals) ids.set(signal.name, signal.id);
    };

    const ask = async (tNs: bigint, bases: PlacedFrame[]) => {
      if (bases.some((b) => b.driven && !signalsOf(b.driven.source)))
        await refreshCatalog();
      const t0Ns = tNs - BigInt(TRAIL_SECONDS) * 1_000_000_000n;
      for (const base of bases) {
        const signals = base.driven ? signalsOf(base.driven.source) : null;
        const path = signals
          ? await link.path(signals, t0Ns, tNs, TRAIL_POINTS)
          : [];
        if (closed) return;
        build(base, path);
      }
      finish(bases);
      // How many points the paths drawn hold, for tests to read; nothing is shown.
      note.dataset.pathPoints = String(
        [...holders.values()].reduce(
          (sum, drawn) =>
            sum +
            drawn.lines.reduce(
              (n, line) => n + line.geometry.getAttribute("position").count,
              0,
            ),
          0,
        ),
      );
      redraw();
    };

    return {
      show(moment, placed) {
        scene = placed;
        const bases = driven(placed);
        relist(bases);
        if (bases.length === 0 || moment.tNs === null) {
          for (const drawn of holders.values()) {
            clearLines(drawn);
            drawn.end = null;
            drawn.tail.visible = false;
          }
          return;
        }
        finish(bases);
        const key = `${moment.live}|${moment.tNs}|${bases.map((b) => b.driven?.source).join("|")}`;
        const due =
          moment.live && !playback
            ? Date.now() - askedAt >= ASK_EVERY_MS
            : key !== askedFor;
        if (busy || !due) return;
        busy = true;
        askedAt = Date.now();
        askedFor = key;
        ask(moment.tNs, bases)
          .catch(() => {
            // Asked again at the next moment; a link that has gone is said elsewhere.
            askedFor = "";
          })
          .finally(() => {
            busy = false;
          });
      },
      dispose() {
        closed = true;
        for (const drawn of holders.values()) {
          clearLines(drawn);
          drawn.tail.geometry.dispose();
        }
        material.dispose();
      },
    };
  },
};

/** What is drawn for one base. */
interface Drawn {
  holder: THREE.Group;
  /** From the last point read to where the base is shown, moved every moment. */
  tail: THREE.Line;
  lines: THREE.Line[];
  /** The last point read, where the tail starts. */
  end: Vector | null;
}

function clearLines(drawn: Drawn) {
  for (const line of drawn.lines.splice(0)) {
    drawn.holder.remove(line);
    line.geometry.dispose();
  }
}
