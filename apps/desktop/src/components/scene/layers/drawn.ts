/**
 * What programs drew with Viam's visualizer client (`disrupt_draw`), in the scene.
 *
 * Asked for twenty times a second while the scene follows the machine live, with the
 * revision last seen, so an unchanged answer is a few bytes; each thing is built once
 * and only built again when its program changes it, and only moved otherwise. Like
 * reported obstacles, drawings are of now: they are hidden while the scene shows a
 * moment past. A recording played back keeps them: there they are asked for as they
 * stood at the moment shown, whenever it changes, one request at a time, and the
 * operator's Clear is said with its time; nothing there can be cleared.
 *
 * Colours and opacity are the caller's, since they are the caller's data; a thing
 * drawn without one is the scene's quiet grey. A cloud's points are fetched on their
 * own, thinned for the view like a camera's. Lines are a pixel wide whatever width the
 * caller asked for; WebGL draws no wider. Meshes, NURBS curves and 3D models are named
 * in the list and not drawn.
 *
 * The rules (where things go, what is said) are in `lib/scene/drawn.ts`; this file
 * only draws and writes.
 */

import * as THREE from "three";
import type { PointCloud } from "@/lib/datalink/cloud";
import { cloudBudget, linearColours } from "@/lib/scene/clouds";
import {
  clearedLine,
  coloursEach,
  type DrawnEntity,
  drawnKind,
  drawnList,
  firstColour,
  isDrawn,
  listeningLine,
  type PlacedDrawn,
  placeDrawn,
  solidShape,
} from "@/lib/scene/drawn";
import type { PlacedScene } from "@/lib/scene/frame-system";
import { PILL_BUTTON } from "../../ui/styles";
import {
  type LayerContext,
  placementMatrix,
  type SceneLayer,
  type SceneMoment,
  sceneTime,
} from "../layer";
import { AXIS_COLOURS, FOV, shapeGeometry } from "../renderer";

/** How often what is drawn is asked for while live. */
const ASK_EVERY_MS = 50;
/** A thing drawn with no colour: the scene's quiet grey, zinc-400. */
const NO_COLOUR = new THREE.Color(0xa1a1aa);
/** How large a cloud's points are, in pixels, when the caller gave no size. */
const CLOUD_POINT_PX = 2;
/** How long an arrow is drawn, and its head, in millimetres. */
const ARROW_MM = 100;
const HEAD_MM = 24;
/** How long a drawn frame's axes are, in millimetres. */
const AXES_MM = 100;
/** Millimetres in a metre: drawn points come in metres, the scene is in millimetres. */
const MILLIMETRES = 1000;
/**
 * Turns a size in millimetres into what `PointsMaterial` takes for points that shrink
 * with distance as solid things do: three.js divides by depth and multiplies by half
 * the view's height, so the size is divided by the tangent of half the field of view.
 */
const PER_MM = 1 / Math.tan(((FOV / 2) * Math.PI) / 180);

/** A caller's sRGB colour as three.js keeps colours, in linear light. */
function colourOf(rgb: readonly [number, number, number] | null): THREE.Color {
  return rgb
    ? new THREE.Color().setRGB(
        rgb[0] / 255,
        rgb[1] / 255,
        rgb[2] / 255,
        THREE.SRGBColorSpace,
      )
    : NO_COLOUR.clone();
}

/** Opacity as three.js takes it, from the caller's 0 to 255. */
function seeThrough(material: THREE.Material, opacity: number): void {
  material.opacity = opacity / 255;
  material.transparent = opacity < 255;
  material.depthWrite = opacity === 255;
}

/** One drawn thing in the scene, built for one revision of it. */
interface Built {
  revision: number;
  /** Placed by its shape's placement, matrix set directly. */
  solid: THREE.Object3D | null;
  /** Placed by its own frame: points, lines, arrows, axes. */
  framed: THREE.Object3D | null;
  points: DrawnPoints | null;
  dispose(): void;
}

/** A drawn thing's points, fetched thinned for the view and filled in place. */
class DrawnPoints {
  readonly geometry = new THREE.BufferGeometry();
  readonly material: THREE.PointsMaterial;
  readonly object: THREE.Points;
  /** The revision and budget asked for last, not to ask twice. */
  asked: { revision: number; budget: number } | null = null;
  asking = false;

  constructor(entity: DrawnEntity, size: number | null) {
    const colour = firstColour(entity);
    this.material = new THREE.PointsMaterial({
      size: size === null ? CLOUD_POINT_PX : size * PER_MM,
      sizeAttenuation: size !== null,
      color: colourOf(colour),
    });
    seeThrough(this.material, entity.opacity);
    this.object = new THREE.Points(this.geometry, this.material);
    // Moved by its frame and filled as points arrive; its bounds are never worth
    // working out to cull it.
    this.object.frustumCulled = false;
    this.object.matrixAutoUpdate = false;
    this.object.visible = false;
  }

  /** Puts `cloud` in, coloured by its own colours unless the caller gave one for all. */
  fill(cloud: PointCloud, entity: DrawnEntity): void {
    this.geometry.dispose();
    this.geometry.setAttribute(
      "position",
      new THREE.BufferAttribute(cloud.positions.slice(0, cloud.count * 3), 3),
    );
    const own = cloud.colours && firstColour(entity) === null;
    if (own && cloud.colours) {
      const colours = new Uint16Array(cloud.count * 3);
      linearColours(cloud.colours, cloud.count, colours);
      this.geometry.setAttribute(
        "color",
        new THREE.BufferAttribute(colours, 3, true),
      );
    } else {
      this.geometry.deleteAttribute("color");
    }
    if (own && !this.material.vertexColors) {
      // Vertex colours are multiplied by the material's, so it becomes white.
      this.material.vertexColors = true;
      this.material.color.set(0xffffff);
      this.material.needsUpdate = true;
    }
    this.object.visible = true;
  }

  dispose(): void {
    this.geometry.dispose();
    this.material.dispose();
  }
}

/** Builds what the scene shows of `entity`. */
function build(entity: DrawnEntity): Built {
  const disposables: { dispose(): void }[] = [];
  const keep = <T extends { dispose(): void }>(thing: T): T => {
    disposables.push(thing);
    return thing;
  };
  const colour = colourOf(firstColour(entity));
  let solid: THREE.Object3D | null = null;
  let framed: THREE.Object3D | null = null;
  let points: DrawnPoints | null = null;
  const shape = entity.shape;

  const solidOf = solidShape(shape);
  if (solidOf) {
    const geometry = shapeGeometry(solidOf);
    if (geometry) {
      keep(geometry);
      const material = keep(
        new THREE.MeshStandardMaterial({ color: colour, roughness: 0.8 }),
      );
      seeThrough(material, entity.opacity);
      const group = new THREE.Group();
      group.add(new THREE.Mesh(geometry, material));
      const edges = keep(new THREE.EdgesGeometry(geometry, 30));
      const edgeMaterial = keep(
        new THREE.LineBasicMaterial({
          color: colour.clone().multiplyScalar(0.6),
        }),
      );
      group.add(new THREE.LineSegments(edges, edgeMaterial));
      solid = group;
    }
  } else if (shape.kind === "points") {
    points = keep(new DrawnPoints(entity, shape.size));
    framed = points.object;
  } else if (shape.kind === "line") {
    const count = shape.positions.length / 3;
    const geometry = keep(new THREE.BufferGeometry());
    geometry.setAttribute(
      "position",
      new THREE.Float32BufferAttribute(shape.positions, 3),
    );
    const each = coloursEach(entity, count);
    if (each) {
      geometry.setAttribute(
        "color",
        new THREE.Float32BufferAttribute(linearFloats(entity.colours), 3),
      );
    }
    const lineMaterial = keep(
      new THREE.LineBasicMaterial({
        color: each ? 0xffffff : colour,
        vertexColors: each,
      }),
    );
    seeThrough(lineMaterial, entity.opacity);
    const dotMaterial = keep(
      new THREE.PointsMaterial({
        color: each ? 0xffffff : colour,
        vertexColors: each,
        size: shape.dot_size * PER_MM,
      }),
    );
    seeThrough(dotMaterial, entity.opacity);
    const group = new THREE.Group();
    group.add(
      new THREE.Line(geometry, lineMaterial),
      new THREE.Points(geometry, dotMaterial),
    );
    framed = group;
  } else if (shape.kind === "arrows") {
    framed = arrows(entity, shape.poses, colour, keep);
  } else if (shape.kind === "frame" && entity.axes) {
    framed = axes(keep);
  }

  for (const object of [solid, framed]) {
    if (!object) continue;
    object.matrixAutoUpdate = false;
    object.name = entity.name;
    // Moved every moment, and a cloud or line is rarely worth culling.
    object.traverse((child) => {
      child.frustumCulled = false;
    });
  }
  return {
    revision: entity.revision,
    solid,
    framed,
    points,
    dispose() {
      for (const thing of disposables) thing.dispose();
    },
  };
}

/** Byte colours as the floats three.js takes, in linear light. */
function linearFloats(bytes: readonly number[]): number[] {
  const colour = new THREE.Color();
  const out: number[] = [];
  for (let i = 0; i + 2 < bytes.length; i += 3) {
    colour.setRGB(
      bytes[i] / 255,
      bytes[i + 1] / 255,
      bytes[i + 2] / 255,
      THREE.SRGBColorSpace,
    );
    out.push(colour.r, colour.g, colour.b);
  }
  return out;
}

/** Each arrow a shaft from its point along its direction, with a cone at the end. */
function arrows(
  entity: DrawnEntity,
  poses: readonly number[],
  colour: THREE.Color,
  keep: <T extends { dispose(): void }>(thing: T) => T,
): THREE.Object3D {
  const count = Math.floor(poses.length / 6);
  const each = coloursEach(entity, count);
  const shafts = new Float32Array(count * 6);
  const head = keep(new THREE.ConeGeometry(HEAD_MM / 3, HEAD_MM, 12));
  // Three's cone points along y; it is turned to each arrow's direction below.
  head.translate(0, -HEAD_MM / 2, 0);
  const headMaterial = keep(new THREE.MeshBasicMaterial({ color: colour }));
  const heads = new THREE.InstancedMesh(head, headMaterial, count);
  const up = new THREE.Vector3(0, 1, 0);
  const direction = new THREE.Vector3();
  const tip = new THREE.Vector3();
  const turn = new THREE.Quaternion();
  const matrix = new THREE.Matrix4();
  const one = new THREE.Vector3(1, 1, 1);
  const tints = each ? linearFloats(entity.colours) : [];
  for (let i = 0; i < count; i++) {
    const [x, y, z, dx, dy, dz] = poses.slice(i * 6, i * 6 + 6);
    direction.set(dx, dy, dz);
    if (direction.lengthSq() === 0) direction.set(0, 0, 1);
    direction.normalize();
    tip.set(x, y, z).addScaledVector(direction, ARROW_MM);
    shafts.set([x, y, z, tip.x, tip.y, tip.z], i * 6);
    turn.setFromUnitVectors(up, direction);
    heads.setMatrixAt(i, matrix.compose(tip, turn, one));
    if (each) {
      heads.setColorAt(
        i,
        new THREE.Color(tints[i * 3], tints[i * 3 + 1], tints[i * 3 + 2]),
      );
    }
  }
  const shaftGeometry = keep(new THREE.BufferGeometry());
  shaftGeometry.setAttribute("position", new THREE.BufferAttribute(shafts, 3));
  if (each) {
    const ends = new Float32Array(count * 6);
    for (let i = 0; i < count; i++) {
      for (const end of [0, 1]) {
        ends.set(tints.slice(i * 3, i * 3 + 3), i * 6 + end * 3);
      }
    }
    shaftGeometry.setAttribute("color", new THREE.BufferAttribute(ends, 3));
  }
  const shaftMaterial = keep(
    new THREE.LineBasicMaterial({
      color: each ? 0xffffff : colour,
      vertexColors: each,
    }),
  );
  seeThrough(shaftMaterial, entity.opacity);
  seeThrough(headMaterial, entity.opacity);
  const group = new THREE.Group();
  group.add(new THREE.LineSegments(shaftGeometry, shaftMaterial), heads);
  return group;
}

/** A drawn frame with no shape: its axes, in the colours the scene's frames have. */
function axes(
  keep: <T extends { dispose(): void }>(thing: T) => T,
): THREE.Object3D {
  const geometry = keep(new THREE.BufferGeometry());
  const ends = [
    [AXES_MM, 0, 0],
    [0, AXES_MM, 0],
    [0, 0, AXES_MM],
  ];
  const positions: number[] = [];
  const colours: number[] = [];
  ends.forEach((end, axis) => {
    const colour = new THREE.Color(AXIS_COLOURS[axis]);
    positions.push(0, 0, 0, ...end);
    colours.push(colour.r, colour.g, colour.b, colour.r, colour.g, colour.b);
  });
  geometry.setAttribute(
    "position",
    new THREE.Float32BufferAttribute(positions, 3),
  );
  geometry.setAttribute("color", new THREE.Float32BufferAttribute(colours, 3));
  return new THREE.LineSegments(
    geometry,
    keep(new THREE.LineBasicMaterial({ vertexColors: true })),
  );
}

function span(words: string, className = ""): HTMLSpanElement {
  const element = document.createElement("span");
  element.textContent = words;
  if (className) element.className = className;
  return element;
}

const SCALE_TO_MM = new THREE.Vector3(MILLIMETRES, MILLIMETRES, MILLIMETRES);

export const drawn: SceneLayer = {
  id: "drawn",
  title: "Drawn by programs",
  attach(context: LayerContext) {
    const {
      group,
      link,
      playback,
      redraw,
      say,
      note,
      list: listEntries,
    } = context;
    let entities: DrawnEntity[] = [];
    let revision: number | undefined;
    let scene: PlacedScene | null = null;
    let live = false;
    /** The moment shown, and the one last asked about, for a recording. */
    let momentNs: bigint | null = null;
    let askedNs: bigint | null | undefined;
    let clearedNs: bigint | null = null;
    let asking = false;
    let askedAt = Number.NEGATIVE_INFINITY;
    let closed = false;
    let placed = new Map<string, PlacedDrawn>();
    const built = new Map<string, Built>();
    /** Each thing built, held in one group so the World tree can hide it whole. */
    const holders = new Map<string, THREE.Group>();
    let listedThings = "";
    /** How many of each cloud's points are shown now. */
    const shown = new Map<string, number>();

    // The list of what is drawn, written straight into the page beside the clouds'.
    const list = document.createElement("div");
    list.dataset.testid = "scene-drawn";
    list.className = "flex flex-col items-end gap-0.5";
    note.append(list);
    let listedKey = "";

    const forget = (uuid: string) => {
      const was = built.get(uuid);
      if (!was) return;
      const holder = holders.get(uuid);
      if (holder) group.remove(holder);
      holders.delete(uuid);
      was.dispose();
      built.delete(uuid);
      shown.delete(uuid);
    };

    /** Builds each thing new or changed, and lets go of those taken away. */
    const sync = () => {
      const now = new Set<string>();
      for (const entity of entities) {
        now.add(entity.uuid);
        if (!isDrawn(entity)) {
          forget(entity.uuid);
          continue;
        }
        if (built.get(entity.uuid)?.revision === entity.revision) continue;
        forget(entity.uuid);
        const made = build(entity);
        const holder = new THREE.Group();
        for (const object of [made.solid, made.framed]) {
          if (object) holder.add(object);
        }
        group.add(holder);
        holders.set(entity.uuid, holder);
        built.set(entity.uuid, made);
      }
      for (const uuid of [...built.keys()]) if (!now.has(uuid)) forget(uuid);
      listBuilt();
    };

    /** Puts each thing drawn in the World tree, when what is drawn changed. */
    const listBuilt = () => {
      const entries = entities.flatMap((entity) => {
        const holder = holders.get(entity.uuid);
        if (!holder) return [];
        const uuid = entity.uuid;
        return [
          {
            id: uuid,
            name: entity.name || "unnamed",
            kind: drawnKind(entity),
            object: holder,
            parent: entity.parent,
            shape: solidShape(entity.shape),
            world: () =>
              live || playback ? (placed.get(uuid)?.shape ?? null) : null,
          },
        ];
      });
      // A thing built again under the same id is drawn by a new object.
      const key = entries
        .map((e) => `${e.id}=${e.name}=${e.kind}=${built.get(e.id)?.revision}`)
        .join("\n");
      if (key === listedThings) return;
      listedThings = key;
      listEntries(entries);
    };

    /** Moves each thing to where it is in the scene shown, and fetches points. */
    const place = () => {
      const shown = live || playback;
      group.visible = shown;
      placed = placeDrawn(entities, scene);
      if (!shown) return;
      const clouds = entities.filter((e) => built.get(e.uuid)?.points).length;
      const budget = cloudBudget(context.pixels(), clouds);
      for (const entity of entities) {
        const made = built.get(entity.uuid);
        const where = placed.get(entity.uuid);
        if (!made || !where) continue;
        if (made.solid) {
          placementMatrix(where.shape, made.solid.matrix);
          made.solid.matrixWorldNeedsUpdate = true;
        }
        if (made.framed) {
          placementMatrix(where.frame, made.framed.matrix);
          // Points come in metres.
          if (made.points) made.framed.matrix.scale(SCALE_TO_MM);
          made.framed.matrixWorldNeedsUpdate = true;
        }
        if (made.points) fetchPoints(entity, made.points, budget);
      }
    };

    const fetchPoints = (
      entity: DrawnEntity,
      points: DrawnPoints,
      budget: number,
    ) => {
      const asked = points.asked;
      if (
        points.asking ||
        (asked && asked.revision === entity.revision && asked.budget >= budget)
      ) {
        return;
      }
      points.asking = true;
      points.asked = { revision: entity.revision, budget };
      link
        .drawnPoints(
          entity.uuid,
          budget,
          playback ? (momentNs ?? undefined) : undefined,
        )
        .then((cloud) => {
          if (closed || built.get(entity.uuid)?.points !== points) return;
          points.fill(cloud, entity);
          shown.set(entity.uuid, cloud.count);
          writeShown(entity.uuid);
          redraw();
        })
        .catch(() => {
          // Taken away meanwhile, or the link went: asked again at its next revision.
        })
        .finally(() => {
          points.asking = false;
        });
    };

    /** Writes the list of what is drawn, when what it says changed. */
    const writeList = () => {
      const listed = drawnList(entities, placed);
      const cleared = playback
        ? clearedLine(clearedNs, entities.length, sceneTime)
        : null;
      const key = JSON.stringify([listed, live, cleared]);
      if (key === listedKey) return;
      listedKey = key;
      if (!listed) {
        list.replaceChildren(...(cleared ? [span(cleared)] : []));
        return;
      }
      const heading = document.createElement("p");
      heading.className = "flex items-baseline gap-2";
      const clear = document.createElement("button");
      clear.type = "button";
      clear.textContent = "Clear";
      clear.dataset.testid = "scene-drawn-clear";
      clear.title = "Take away everything programs drew";
      clear.className = `pointer-events-auto px-2.5 text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900 ${PILL_BUTTON}`;
      clear.addEventListener("click", () => {
        link
          .clearDrawings()
          .then(() => {
            if (!closed) ask(true);
          })
          .catch(() => {
            // A recording played back keeps nothing to clear.
          });
      });
      // Nothing in a recording played back can be cleared.
      heading.append(span(listed.heading), ...(playback ? [] : [clear]));
      const rows = listed.rows.map((row) => {
        const line = document.createElement("p");
        line.className = "flex items-baseline gap-1.5";
        line.dataset.uuid = row.uuid;
        line.dataset.name = row.name;
        line.append(span(row.name, "text-zinc-900"), " ", span(row.kind));
        if (row.where) line.append(" ", span(row.where));
        return line;
      });
      const more = listed.more
        ? [span(`and ${listed.more.toLocaleString("en-US")} more`)]
        : [];
      const past = live || playback ? [] : [span("Shown only while live.")];
      list.replaceChildren(heading, ...rows, ...more, ...past);
      for (const row of listed.rows) writeShown(row.uuid);
    };

    /** Where each listed thing's shape is, for reading back in tests. */
    const writeWhere = () => {
      for (const row of list.querySelectorAll<HTMLElement>("[data-uuid]")) {
        const where = placed.get(row.dataset.uuid ?? "");
        const at = where
          ? [where.shape.x, where.shape.y, where.shape.z]
              .map((n) => n.toFixed(1))
              .join(" ")
          : "";
        if (row.dataset.world !== at) row.dataset.world = at;
      }
    };

    /** How many of a cloud's points are shown, for reading back in tests. */
    const writeShown = (uuid: string) => {
      const row = list.querySelector<HTMLElement>(`[data-uuid="${uuid}"]`);
      const count = shown.get(uuid);
      if (row && count !== undefined) row.dataset.shown = String(count);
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
        .drawings(revision, playback ? (at ?? undefined) : undefined)
        .then((reply) => {
          if (closed) return;
          if (!playback) say(listeningLine(reply.listening));
          revision = reply.revision;
          clearedNs = reply.clearedNs;
          if (reply.entities === null) {
            writeList();
            return;
          }
          entities = reply.entities;
          sync();
          place();
          writeList();
          writeWhere();
          redraw();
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

    // Asked once at once, so a scene shown paused still says what is drawn; a
    // recording is asked once the scene says which moment it shows.
    if (!playback) ask(true);

    return {
      show(moment: SceneMoment, placedScene: PlacedScene) {
        scene = placedScene;
        live = moment.live && !playback;
        momentNs = moment.tNs;
        if (live || playback) ask();
        place();
        writeList();
        writeWhere();
      },
      dispose() {
        closed = true;
        for (const uuid of [...built.keys()]) forget(uuid);
        list.remove();
        say(null);
        listEntries([]);
      },
    };
  },
};
