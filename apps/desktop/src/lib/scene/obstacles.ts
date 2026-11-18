/**
 * Obstacles a machine reports while it runs, through a world state store
 * (`disrupt_machine::Obstacle`), and where each is in the world at a moment: placed in
 * a frame of the machine, so one on a moving part moves with it.
 */

import type { Geometry, PlacedScene } from "./frame-system";
import { WORLD } from "./frame-system";
import { compose, ORIGIN, type Placement } from "./pose";

export interface Obstacle {
  /** The world state store that reports it. */
  service: string;
  name: string;
  /** The frame it is placed in. */
  parent: string;
  placement: Placement;
  geometry: Geometry | null;
}

/**
 * Where `obstacle`'s shape is in the world, with every frame where `scene` says; null
 * for one with no shape, or placed in a frame the scene does not have.
 */
export function placeObstacle(
  obstacle: Obstacle,
  scene: PlacedScene,
): Placement | null {
  if (!obstacle.geometry) return null;
  const parent =
    obstacle.parent === WORLD
      ? ORIGIN
      : scene.frames.find((frame) => frame.name === obstacle.parent)?.world;
  if (!parent) return null;
  return compose(compose(parent, obstacle.placement), obstacle.geometry.center);
}

/** What the scene says of the obstacles reported, by the stores that report them. */
export function obstaclesNote(obstacles: readonly Obstacle[]): string | null {
  if (obstacles.length === 0) return null;
  const byStore = new Map<string, number>();
  for (const obstacle of obstacles) {
    byStore.set(obstacle.service, (byStore.get(obstacle.service) ?? 0) + 1);
  }
  return [...byStore]
    .map(
      ([store, count]) =>
        `${count} ${count === 1 ? "obstacle" : "obstacles"} reported by ${store}`,
    )
    .join(", ");
}
