/**
 * What a machine's world state stores hold (`disrupt_machine::Obstacle`): the shapes
 * modules publish for Viam's 3D view and to be planned around, followed by the engine
 * as they change, and how each store is followed (`disrupt_machine::StoreState`).
 * Also where each is in the world at a moment: placed in a frame of the machine, so
 * one on a moving part moves with it; and the rules for showing them. Kept free of
 * three.js and the page so they can be tested; `components/scene/layers/
 * reported-obstacles.ts` only draws.
 */

import type { Geometry, PlacedScene } from "./frame-system";
import { WORLD } from "./frame-system";
import { compose, ORIGIN, type Placement } from "./pose";

export interface Obstacle {
  /** The world state store that reports it. */
  service: string;
  /** The store's id for it, in hexadecimal. */
  uuid: string;
  name: string;
  /** The frame it is placed in. */
  parent: string;
  placement: Placement;
  geometry: Geometry | null;
  /** Red, green and blue bytes, when the store gave a colour. */
  colour: [number, number, number] | null;
  /** 0 to 1, when the store said. */
  opacity: number | null;
  /** The store asked for it to be hidden while still held. */
  invisible: boolean;
}

/** How the engine follows one store, and since when. */
export type StoreState = { store: string; since_ns: string } & (
  | { state: "streaming" }
  /** It cannot stream its changes, so it is asked twice a second. */
  | { state: "polling"; why: string }
  /** It did not answer; what it last held is kept. */
  | { state: "silent"; reason: string }
  /** viam-server says it has failed; what it last held is kept. */
  | { state: "failed"; reason: string }
);

/** What the data link's `obstacles` request answers. */
export interface ReportedObstacles {
  /** The number of the last change: the same number is the same everything. */
  revision: number;
  /** Null when nothing changed since the revision asked about. */
  obstacles: Obstacle[] | null;
  stores: StoreState[];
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

/** How opaque a thing is when its store gives no colour: the scene's quiet grey. */
export const QUIET_OPACITY = 0.6;

/** How a thing looks: its store's colour, or null for the scene's quiet grey. */
export interface ObstacleLook {
  colour: [number, number, number] | null;
  /** 0 to 1. */
  opacity: number;
}

/**
 * How `obstacle` is drawn: in its store's colour and opacity when it gave them, since
 * they are the store's data; a colour with no opacity is solid; with no colour, the
 * scene's quiet grey, seen through unless the store said how opaque.
 */
export function lookOf(obstacle: Obstacle): ObstacleLook {
  const opacity = obstacle.opacity ?? (obstacle.colour ? 1 : QUIET_OPACITY);
  return {
    colour: obstacle.colour,
    opacity: Math.min(Math.max(opacity, 0), 1),
  };
}

/** A key that changes whenever what must be built for `obstacle` does. */
export function builtKey(obstacle: Obstacle): string {
  return JSON.stringify([
    obstacle.geometry?.shape ?? null,
    lookOf(obstacle),
    obstacle.invisible,
  ]);
}

/** Whether `obstacle` is drawn at all: it has a shape the scene can draw, not hidden. */
export function isDrawnShape(obstacle: Obstacle): boolean {
  const kind = obstacle.geometry?.shape.kind;
  return (
    !obstacle.invisible &&
    (kind === "box" || kind === "sphere" || kind === "capsule")
  );
}

const mm = (n: number) =>
  n.toLocaleString("en-US", { maximumFractionDigits: 1 });

/** What a thing is and how large, in a few words, for the list. */
export function obstacleKind(obstacle: Obstacle): string {
  const shape = obstacle.geometry?.shape;
  let kind: string;
  switch (shape?.kind) {
    case undefined:
      kind = "frame, no shape";
      break;
    case "box":
      kind = `box ${mm(shape.x)} × ${mm(shape.y)} × ${mm(shape.z)} mm`;
      break;
    case "sphere":
      kind = `ball ${mm(2 * shape.radius)} mm across`;
      break;
    case "capsule":
      kind = `capsule ${mm(shape.length)} mm long, ${mm(2 * shape.radius)} across`;
      break;
    case "mesh":
      kind = "mesh, not drawn";
      break;
    case "points":
      kind = "points, not drawn";
      break;
  }
  return obstacle.invisible ? `${kind}, hidden by its store` : kind;
}

/** How many things the list names before it counts the rest. */
export const MOST_LISTED = 8;

/** One row of the list of what the stores hold. */
export interface ObstacleRow {
  /** The store and the thing's id: unique. */
  key: string;
  name: string;
  kind: string;
  /** Said when it is not drawn where its store placed it. */
  where: string | null;
}

/** One store in the list: its name, how many things it holds, and those things. */
export interface StoreGroup {
  store: string;
  heading: string;
  rows: ObstacleRow[];
  more: number;
  /**
   * Said in quiet grey when the store is asked twice a second, with why it cannot
   * stream, which is shown only when asked for.
   */
  polled: { line: string; why: string } | null;
}

/** The key a thing is known by in the scene. */
export function keyOf(obstacle: Obstacle): string {
  return `${obstacle.service}|${obstacle.uuid}`;
}

/**
 * The list of what each store holds, store by store, the things in each named, with
 * `placed` saying which are in a frame the scene does not have. A store holding
 * nothing is left out unless it is in trouble, which `troubleLines` says.
 */
export function storeGroups(
  obstacles: readonly Obstacle[],
  stores: readonly StoreState[],
  lost: (obstacle: Obstacle) => boolean,
): StoreGroup[] {
  const byStore = new Map<string, Obstacle[]>();
  for (const obstacle of obstacles) {
    const list = byStore.get(obstacle.service) ?? [];
    list.push(obstacle);
    byStore.set(obstacle.service, list);
  }
  return [...byStore].map(([store, held]) => {
    const state = stores.find((s) => s.store === store);
    return {
      store,
      heading: `${store} holds ${held.length.toLocaleString("en-US")} ${held.length === 1 ? "thing" : "things"}`,
      rows: held.slice(0, MOST_LISTED).map((obstacle) => ({
        key: keyOf(obstacle),
        name: obstacle.name || "unnamed",
        kind: obstacleKind(obstacle),
        where:
          obstacle.geometry && lost(obstacle)
            ? `not drawn: no frame ${obstacle.parent}`
            : null,
      })),
      more: Math.max(held.length - MOST_LISTED, 0),
      polled:
        state?.state === "polling"
          ? { line: "Asked twice a second: it cannot stream", why: state.why }
          : null,
    };
  });
}

/**
 * What the scene says in red of each store that did not answer or that viam-server
 * says has failed, with `time` writing the moment it began.
 */
export function troubleLines(
  stores: readonly StoreState[],
  held: readonly Obstacle[],
  time: (tNs: bigint) => string,
): string[] {
  const lines: string[] = [];
  for (const store of stores) {
    if (store.state !== "silent" && store.state !== "failed") continue;
    const count = held.filter((o) => o.service === store.store).length;
    const kept =
      count > 0
        ? ` Showing the ${count.toLocaleString("en-US")} ${count === 1 ? "thing" : "things"} it last held.`
        : "";
    const since = time(BigInt(store.since_ns));
    const reason = store.reason.replace(/\.$/, "");
    lines.push(
      store.state === "silent"
        ? `${store.store} has not answered since ${since}: ${reason}.${kept}`
        : `${store.store} has failed since ${since}: ${reason}.${kept}`,
    );
  }
  return lines;
}
