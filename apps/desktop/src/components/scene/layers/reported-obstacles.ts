/**
 * What a machine's world state stores hold: the shapes modules publish, drawn where
 * they are. The engine follows each store's changes as they are made (or asks a store
 * that cannot stream twice a second), so while the scene follows the machine live
 * they are asked for twenty times a second with the revision last seen, and an
 * unchanged answer is a few bytes. Each thing is built once, built again only when
 * its shape or look changes, and only moved otherwise. They are hidden while the
 * scene shows a moment past live, since what a store holds now says nothing of then.
 * A recording played back keeps them: there they are asked for as they stood at the
 * moment shown, whenever it changes, one request at a time.
 *
 * Colour and opacity are the store's, since they are its data; a thing given none is
 * the scene's quiet grey, seen through. Meshes and clouds of points are named in the
 * list and not drawn. A store that does not answer, or that viam-server says has
 * failed, is named in red with the reason and since when; what it last held is still
 * drawn, and the line says so.
 *
 * The rules (where things go, what is said) are in `lib/scene/obstacles.ts`; this
 * file only draws and writes.
 */

import * as THREE from "three";
import type { PlacedScene } from "@/lib/scene/frame-system";
import {
  builtKey,
  isDrawnShape,
  keyOf,
  lookOf,
  type Obstacle,
  obstaclesNote,
  placeObstacle,
  type StoreState,
  storeGroups,
  troubleLines,
} from "@/lib/scene/obstacles";
import type { Placement } from "@/lib/scene/pose";
import type { SceneLayer, SceneMoment } from "../layer";
import { placementMatrix, sceneTime } from "../layer";
import { shapeGeometry } from "../renderer";

/** How often the engine is asked what the stores hold while the scene is live. */
const ASK_EVERY_MS = 50;

/** Lighter than the machine's own parts, and seen through, so they read as apart from it. */
const OBSTACLE = 0xe4e4e7; // zinc-200
const OBSTACLE_EDGE = 0xa1a1aa; // zinc-400

/** One thing in the scene, built for one shape and look. */
interface Built {
  key: string;
  /** Its mesh and edges together, so the World tree can hide the pair. */
  holder: THREE.Group;
  mesh: THREE.Mesh;
  edges: THREE.LineSegments;
  /** Its own materials, when the store gave it a colour; the shared ones otherwise. */
  own: THREE.Material[];
}

function span(words: string, className = ""): HTMLSpanElement {
  const element = document.createElement("span");
  element.textContent = words;
  if (className) element.className = className;
  return element;
}

function line(className = ""): HTMLParagraphElement {
  const element = document.createElement("p");
  element.className = `flex items-baseline gap-1.5 ${className}`;
  return element;
}

export const reportedObstacles: SceneLayer = {
  id: "reported-obstacles",
  title: "Reported obstacles",
  attach({ group, link, playback, redraw, say, note, list: listEntries }) {
    const quiet = new THREE.MeshStandardMaterial({
      color: OBSTACLE,
      transparent: true,
      opacity: 0.6,
      depthWrite: false,
      roughness: 0.9,
    });
    const quietEdge = new THREE.LineBasicMaterial({ color: OBSTACLE_EDGE });
    let obstacles: Obstacle[] = [];
    let stores: StoreState[] = [];
    let revision: number | undefined;
    let scene: PlacedScene | null = null;
    let live = false;
    /** The moment shown, and the one last asked about, for a recording. */
    let momentNs: bigint | null = null;
    let askedNs: bigint | null | undefined;
    let asking = false;
    let askedAt = Number.NEGATIVE_INFINITY;
    let closed = false;
    let said: string | null = null;
    const built = new Map<string, Built>();
    /** Where each thing's shape is in the world at the moment shown. */
    let placed = new Map<string, Placement | null>();

    const list = document.createElement("div");
    list.dataset.testid = "scene-obstacles";
    list.className = "flex flex-col items-end gap-0.5";
    note.append(list);
    let listedKey = "";
    let listedThings = "";

    const forget = (key: string) => {
      const made = built.get(key);
      if (!made) return;
      group.remove(made.holder);
      made.mesh.geometry.dispose();
      made.edges.geometry.dispose();
      for (const material of made.own) material.dispose();
      built.delete(key);
    };

    const build = (obstacle: Obstacle): Built | null => {
      if (!isDrawnShape(obstacle) || !obstacle.geometry) return null;
      const shape = shapeGeometry(obstacle.geometry.shape);
      if (!shape) return null;
      const look = lookOf(obstacle);
      let surface: THREE.Material = quiet;
      let edge: THREE.Material = quietEdge;
      const own: THREE.Material[] = [];
      if (look.colour) {
        const [r, g, b] = look.colour;
        const colour = new THREE.Color().setRGB(
          r / 255,
          g / 255,
          b / 255,
          THREE.SRGBColorSpace,
        );
        surface = new THREE.MeshStandardMaterial({
          color: colour,
          transparent: look.opacity < 1,
          opacity: look.opacity,
          depthWrite: look.opacity === 1,
          roughness: 0.9,
        });
        edge = new THREE.LineBasicMaterial({ color: colour });
        own.push(surface, edge);
      } else if (obstacle.opacity !== null) {
        surface = new THREE.MeshStandardMaterial({
          color: OBSTACLE,
          transparent: look.opacity < 1,
          opacity: look.opacity,
          depthWrite: look.opacity === 1,
          roughness: 0.9,
        });
        own.push(surface);
      }
      const mesh = new THREE.Mesh(shape, surface);
      mesh.matrixAutoUpdate = false;
      const edges = new THREE.LineSegments(
        new THREE.EdgesGeometry(shape, 30),
        edge,
      );
      edges.matrixAutoUpdate = false;
      const holder = new THREE.Group();
      holder.add(mesh, edges);
      group.add(holder);
      return { key: builtKey(obstacle), holder, mesh, edges, own };
    };

    /** Builds each thing new or changed in shape or look, and lets go of those gone. */
    const sync = () => {
      const held = new Set<string>();
      for (const obstacle of obstacles) {
        const key = keyOf(obstacle);
        held.add(key);
        if (built.get(key)?.key === builtKey(obstacle)) continue;
        forget(key);
        const made = build(obstacle);
        if (made) built.set(key, made);
      }
      for (const key of [...built.keys()]) if (!held.has(key)) forget(key);
      listBuilt();
    };

    /**
     * Puts each thing drawn in the World tree under the store that holds it, when what
     * is drawn changed: one built again for a new shape or look is a new object.
     */
    const listBuilt = () => {
      const entries = obstacles.flatMap((obstacle) => {
        const key = keyOf(obstacle);
        const made = built.get(key);
        if (!made) return [];
        return [
          {
            id: key,
            name: obstacle.name,
            kind: obstacle.geometry?.shape.kind ?? "frame",
            group: obstacle.service,
            object: made.holder,
            parent: obstacle.parent,
            shape: obstacle.geometry?.shape ?? null,
            world: () => (live || playback ? (placed.get(key) ?? null) : null),
          },
        ];
      });
      const key = entries
        .map((e) => `${e.id}=${e.name}=${e.kind}=${built.get(e.id)?.key}`)
        .join("\n");
      if (key === listedThings) return;
      listedThings = key;
      listEntries(entries);
    };

    /** Moves each thing to where it is in the scene shown. */
    const place = () => {
      const shown = live || playback;
      group.visible = shown;
      if (!shown || !scene) return;
      const at = scene;
      placed = new Map(
        obstacles.map((o) => [keyOf(o), placeObstacle(o, at)] as const),
      );
      for (const obstacle of obstacles) {
        const made = built.get(keyOf(obstacle));
        if (!made) continue;
        const world = placed.get(keyOf(obstacle)) ?? null;
        made.mesh.visible = world !== null;
        made.edges.visible = world !== null;
        if (!world) continue;
        placementMatrix(world, made.mesh.matrix);
        made.edges.matrix.copy(made.mesh.matrix);
        made.mesh.matrixWorldNeedsUpdate = true;
        made.edges.matrixWorldNeedsUpdate = true;
      }
    };

    /** Writes the list of what the stores hold, when what it says changed. */
    const writeList = () => {
      const shown = live || playback;
      const groups = shown
        ? storeGroups(
            obstacles,
            stores,
            (o) => scene !== null && placed.get(keyOf(o)) === null,
          )
        : [];
      const troubles = shown ? troubleLines(stores, obstacles, sceneTime) : [];
      const key = JSON.stringify([groups, troubles]);
      if (key === listedKey) return;
      listedKey = key;
      const lines: HTMLElement[] = [];
      for (const trouble of troubles) {
        const red = line("text-red-600");
        red.dataset.testid = "scene-obstacles-trouble";
        red.append(span(trouble));
        lines.push(red);
      }
      for (const store of groups) {
        const heading = line();
        heading.dataset.store = store.store;
        heading.append(span(store.heading));
        lines.push(heading);
        if (store.polled) {
          const polled = line();
          polled.dataset.testid = "scene-obstacles-polled";
          polled.title = store.polled.why;
          polled.append(span(store.polled.line));
          lines.push(polled);
        }
        for (const row of store.rows) {
          const item = line();
          item.dataset.key = row.key;
          item.dataset.name = row.name;
          item.append(span(row.name, "text-zinc-900"), " ", span(row.kind));
          if (row.where) item.append(" ", span(row.where));
          lines.push(item);
        }
        if (store.more) {
          lines.push(span(`and ${store.more.toLocaleString("en-US")} more`));
        }
      }
      list.replaceChildren(...lines);
    };

    /** Where each listed thing's shape is, in the world, for reading back in tests. */
    const writeWhere = () => {
      for (const row of list.querySelectorAll<HTMLElement>("[data-key]")) {
        const where = placed.get(row.dataset.key ?? "");
        const at = where
          ? [where.x, where.y, where.z].map((n) => n.toFixed(1)).join(" ")
          : "";
        if (row.dataset.world !== at) row.dataset.world = at;
      }
    };

    const sayCount = () => {
      const line = live || playback ? obstaclesNote(obstacles) : null;
      if (line === said) return;
      said = line;
      say(line);
    };

    const ask = (now = false) => {
      if (closed || asking) return;
      if (playback) {
        // A recording is asked again only when the moment shown has changed.
        if (askedNs === momentNs) return;
      } else if (!now && performance.now() - askedAt < ASK_EVERY_MS) return;
      asking = true;
      askedAt = performance.now();
      const at = momentNs;
      askedNs = at;
      link
        .obstacles(revision, playback ? (at ?? undefined) : undefined)
        .then((reply) => {
          if (closed) return;
          revision = reply.revision;
          stores = reply.stores;
          if (reply.obstacles !== null) {
            obstacles = reply.obstacles;
            sync();
            place();
            redraw();
          }
          sayCount();
          writeList();
          writeWhere();
        })
        .catch(() => {
          // Asked again at the next moment; a link that has gone is said elsewhere.
          askedNs = undefined;
        })
        .finally(() => {
          asking = false;
          // The moment moved on while asking: catch up with where it is now.
          if (playback && !closed && askedNs !== momentNs) ask();
        });
    };

    return {
      show(moment: SceneMoment, placedScene: PlacedScene) {
        // The scene draws again after showing a moment, so only placing is needed.
        scene = placedScene;
        live = moment.live && !playback;
        momentNs = moment.tNs;
        if (live || playback) ask();
        place();
        sayCount();
        writeList();
        writeWhere();
      },
      dispose() {
        closed = true;
        for (const key of [...built.keys()]) forget(key);
        quiet.dispose();
        quietEdge.dispose();
        list.remove();
        say(null);
        listEntries([]);
      },
    };
  },
};
