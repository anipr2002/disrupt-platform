/**
 * The obstacles a machine's world state stores report, drawn where they are now. They
 * are asked for twice a second while the scene follows the machine live, and hidden
 * while it shows another moment, since what a store holds now says nothing of then.
 * A recording keeps none.
 */

import * as THREE from "three";
import type { PlacedScene } from "@/lib/scene/frame-system";
import {
  type Obstacle,
  obstaclesNote,
  placeObstacle,
} from "@/lib/scene/obstacles";
import type { SceneLayer } from "../layer";
import { placementMatrix } from "../layer";
import { shapeGeometry } from "../renderer";

/** How often the stores are asked again while the scene is live. */
const ASK_EVERY_MS = 500;

/** Lighter than the machine's own parts, and seen through, so they read as apart from it. */
const OBSTACLE = 0xe4e4e7; // zinc-200
const OBSTACLE_EDGE = 0xa1a1aa; // zinc-400

export const reportedObstacles: SceneLayer = {
  id: "reported-obstacles",
  title: "Reported obstacles",
  attach({ group, link, playback, redraw, say }) {
    const material = new THREE.MeshStandardMaterial({
      color: OBSTACLE,
      transparent: true,
      opacity: 0.6,
      depthWrite: false,
      roughness: 0.9,
    });
    const edgeMaterial = new THREE.LineBasicMaterial({ color: OBSTACLE_EDGE });
    let obstacles: Obstacle[] = [];
    let scene: PlacedScene | null = null;
    let live = false;
    let asking = false;
    let askedAt = Number.NEGATIVE_INFINITY;
    let closed = false;
    /** One mesh and its edges per obstacle, kept while it is reported, only moved. */
    const drawn = new Map<
      string,
      { mesh: THREE.Mesh; edges: THREE.LineSegments }
    >();
    const keyOf = (o: Obstacle) =>
      `${o.service}|${o.name}|${JSON.stringify(o.geometry?.shape ?? null)}`;

    const forget = (key: string) => {
      const made = drawn.get(key);
      if (!made) return;
      group.remove(made.mesh, made.edges);
      made.mesh.geometry.dispose();
      made.edges.geometry.dispose();
      drawn.delete(key);
    };

    /** Makes a mesh for each obstacle newly reported and lets go of those gone. */
    const sync = () => {
      const reported = new Set<string>();
      for (const obstacle of obstacles) {
        const key = keyOf(obstacle);
        reported.add(key);
        if (drawn.has(key) || !obstacle.geometry) continue;
        const shape = shapeGeometry(obstacle.geometry.shape);
        if (!shape) continue;
        const mesh = new THREE.Mesh(shape, material);
        mesh.matrixAutoUpdate = false;
        const edges = new THREE.LineSegments(
          new THREE.EdgesGeometry(shape, 30),
          edgeMaterial,
        );
        edges.matrixAutoUpdate = false;
        group.add(mesh, edges);
        drawn.set(key, { mesh, edges });
      }
      for (const key of [...drawn.keys()]) if (!reported.has(key)) forget(key);
    };

    /** Moves each obstacle to where it is in the scene shown. */
    const place = () => {
      group.visible = live;
      if (!live || !scene) return;
      for (const obstacle of obstacles) {
        const made = drawn.get(keyOf(obstacle));
        if (!made) continue;
        const world = placeObstacle(obstacle, scene);
        made.mesh.visible = world !== null;
        made.edges.visible = world !== null;
        if (!world) continue;
        placementMatrix(world, made.mesh.matrix);
        made.edges.matrix.copy(made.mesh.matrix);
        made.mesh.matrixWorldNeedsUpdate = true;
        made.edges.matrixWorldNeedsUpdate = true;
      }
    };

    const ask = () => {
      if (playback || asking || closed) return;
      asking = true;
      askedAt = performance.now();
      link
        .obstacles()
        .then((found) => {
          if (closed) return;
          obstacles = found;
          say(obstaclesNote(found));
          sync();
          place();
          redraw();
        })
        .catch(() => {
          // Asked again on the next moment; the machine going away is said elsewhere.
        })
        .finally(() => {
          asking = false;
        });
    };

    return {
      show(moment, placed) {
        // The scene draws again after showing a moment, so only placing is needed.
        scene = placed;
        live = moment.live && !playback;
        if (live && performance.now() - askedAt >= ASK_EVERY_MS) ask();
        place();
      },
      dispose() {
        closed = true;
        for (const key of [...drawn.keys()]) forget(key);
        material.dispose();
        edgeMaterial.dispose();
        say(null);
      },
    };
  },
};
