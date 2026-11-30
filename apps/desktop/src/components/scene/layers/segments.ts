/**
 * What a vision service found in 3D in each camera's view, where the camera is in the
 * scene, at the moment shown: each object's points, the box around them, and its label
 * above it.
 *
 * A camera is segmented by one of the services that name it as theirs, the first
 * unless the operator chooses another, or none, with the control on the camera's line
 * under the scene. While live, a new answer is asked for as each arrives; the engine
 * asks the service at most ten times a second a camera. Paused, or played back, the
 * answer kept or recorded by the moment shown is asked for, no more than ten times a
 * second while that moment moves, as clouds are (`CloudAsking`). Each object is drawn in one
 * colour from the signal palette (`segmentColour`), its points and box alike, so its
 * points stand out from the camera's own cloud, which they are part of. Labels are
 * text, so near-black on white, whatever the object's colour.
 *
 * Objects come in metres and boxes in millimetres, both in the frame the service named,
 * the camera's; they are placed by that frame at the moment shown, or the camera's when
 * the scene has no frame of that name. Everything is built again with each answer, which
 * holds a few objects at most ten times a second.
 *
 * The rules are in `lib/scene/segments.ts`; this file only draws and writes.
 */

import * as THREE from "three";
import type { Segmenter } from "@/lib/datalink/client";
import type { SegmentObject, Segments } from "@/lib/datalink/segments";
import { CloudAsking, cloudBudget } from "@/lib/scene/clouds";
import type { PlacedScene } from "@/lib/scene/frame-system";
import { compose, type Placement } from "@/lib/scene/pose";
import {
  chosenSegmenter,
  labelAbove,
  SEGMENTS_OFF,
  segmentColour,
  segmentLabels,
  segmentsLine,
  shapeCorners,
} from "@/lib/scene/segments";
import { FOCUS, NUMBER } from "../../ui/styles";
import {
  frameAt,
  type LayerContext,
  type LayerEntry,
  placementMatrix,
  type SceneLayer,
  type SceneMoment,
} from "../layer";
import { shapeGeometry } from "../renderer";

/** Millimetres in a metre: points come in metres, the scene is in millimetres. */
const MILLIMETRES = 1000;
const SCALE_TO_MM = new THREE.Vector3(MILLIMETRES, MILLIMETRES, MILLIMETRES);
/** How large an object's point is drawn, in pixels of the page, however far away. */
const POINT_SIZE = 3;
/** How long to wait before asking a camera again after it failed to answer, while live. */
const RETRY_MS = 1000;
/** A label's text, in CSS pixels, as the frames' names are written. */
const LABEL_FONT = '500 12px "Inter", system-ui, sans-serif';
const LABEL_HEIGHT_PX = 18;
const LABEL_PAD_PX = 4;

/**
 * The service each camera is segmented by, as the operator chose it, kept while the app
 * runs so the Scene opened again segments as it did.
 */
const chosen = new Map<string, string>();

/** Reused while placing, which runs at every moment shown. */
const AT = new THREE.Vector3();
const WORLD_MATRIX = new THREE.Matrix4();
const SIZE = new THREE.Vector2();

/** A label drawn on a canvas, made once for each text and shared. */
interface LabelPicture {
  texture: THREE.CanvasTexture;
  /** Its size in CSS pixels. */
  width: number;
  height: number;
}

function labelPicture(text: string): LabelPicture {
  const ratio = Math.max(1, Math.ceil(window.devicePixelRatio || 1));
  const canvas = document.createElement("canvas");
  const pen = canvas.getContext("2d");
  if (!pen) throw new Error("this window cannot draw text into the scene");
  pen.font = LABEL_FONT;
  const width = Math.ceil(pen.measureText(text).width) + LABEL_PAD_PX * 2;
  canvas.width = width * ratio;
  canvas.height = LABEL_HEIGHT_PX * ratio;
  pen.scale(ratio, ratio);
  // Grey on white like every other label in the app: white at 85 %, zinc-900 text.
  pen.fillStyle = "rgba(255, 255, 255, 0.85)";
  pen.beginPath();
  pen.roundRect(0, 0, width, LABEL_HEIGHT_PX, 4);
  pen.fill();
  pen.font = LABEL_FONT;
  pen.fillStyle = "#18181b";
  pen.textBaseline = "middle";
  pen.fillText(text, LABEL_PAD_PX, LABEL_HEIGHT_PX / 2 + 0.5);
  const texture = new THREE.CanvasTexture(canvas);
  texture.colorSpace = THREE.SRGBColorSpace;
  return { texture, width, height: LABEL_HEIGHT_PX };
}

/**
 * A label that keeps its size in pixels however far away it is: three.js sizes a sprite
 * that does not shrink with distance in the view's units at a depth of one, so its
 * scale is set from the canvas's height and the camera's field of view as it is drawn.
 */
function labelSprite(picture: LabelPicture): THREE.Sprite {
  const material = new THREE.SpriteMaterial({
    map: picture.texture,
    sizeAttenuation: false,
    depthTest: false,
    transparent: true,
  });
  const sprite = new THREE.Sprite(material);
  // Its bottom middle on the point it labels.
  sprite.center.set(0.5, 0);
  sprite.renderOrder = 10;
  sprite.frustumCulled = false;
  sprite.onBeforeRender = (renderer, _scene, camera) => {
    if (!(camera instanceof THREE.PerspectiveCamera)) return;
    renderer.getDrawingBufferSize(SIZE);
    const perPixel =
      (2 * Math.tan((camera.fov * Math.PI) / 360) * renderer.getPixelRatio()) /
      Math.max(SIZE.y, 1);
    sprite.scale.set(picture.width * perPixel, picture.height * perPixel, 1);
    sprite.updateMatrixWorld();
  };
  return sprite;
}

/** One object in the scene: its points, its shapes' edges, and its label. */
interface Drawn {
  object: SegmentObject;
  points: THREE.Points;
  /** Each shape's edges, with where its centre is in the object's frame. */
  shapes: { lines: THREE.LineSegments; corners: [number, number, number][] }[];
  label: THREE.Sprite | null;
  dispose(): void;
}

function build(
  object: SegmentObject,
  index: number,
  labels: (text: string) => LabelPicture,
): Drawn {
  const colour = new THREE.Color(segmentColour(object.label, index));
  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute(
    "position",
    new THREE.BufferAttribute(object.positions, 3),
  );
  const pointMaterial = new THREE.PointsMaterial({
    size: POINT_SIZE,
    sizeAttenuation: false,
    color: colour,
  });
  const points = new THREE.Points(geometry, pointMaterial);
  points.matrixAutoUpdate = false;
  points.frustumCulled = false;
  points.name = object.label;
  const disposables: { dispose(): void }[] = [geometry, pointMaterial];
  const shapes = object.geometries.flatMap((g) => {
    const solid = shapeGeometry(g.shape);
    if (!solid) return [];
    const edges = new THREE.EdgesGeometry(solid, 30);
    solid.dispose();
    const material = new THREE.LineBasicMaterial({ color: colour });
    disposables.push(edges, material);
    const lines = new THREE.LineSegments(edges, material);
    lines.matrixAutoUpdate = false;
    lines.frustumCulled = false;
    lines.userData.center = g.center;
    return [
      {
        lines,
        corners: shapeCorners(g.shape).map(
          (c) => [c[0], c[1], c[2]] as [number, number, number],
        ),
      },
    ];
  });
  const label = object.label ? labelSprite(labels(object.label)) : null;
  if (label) disposables.push(label.material);
  return {
    object,
    points,
    shapes,
    label,
    dispose() {
      for (const thing of disposables) thing.dispose();
    },
  };
}

/**
 * Each object's place among a camera's answers: its label and how many before it in
 * the same answer had that label, so the same object keeps its place, and its group in
 * the scene and its row in the World tree, from one answer to the next.
 */
function slotsOf(objects: readonly SegmentObject[]): string[] {
  const seen = new Map<string, number>();
  return objects.map((object) => {
    const name = object.label || "object";
    const n = (seen.get(name) ?? 0) + 1;
    seen.set(name, n);
    return `${name}#${n}`;
  });
}

/** What the World tree calls the object in `slot`: its label, numbered after the first. */
function slotName(slot: string): string {
  const hash = slot.lastIndexOf("#");
  const n = slot.slice(hash + 1);
  return n === "1" ? slot.slice(0, hash) : `${slot.slice(0, hash)} ${n}`;
}

/** One camera's objects in the scene, and the line under the scene that says so. */
class CameraSegments {
  readonly asking = new CloudAsking();
  readonly line = document.createElement("span");
  readonly group = new THREE.Group();
  services: string[];
  private drawn: Drawn[] = [];
  /** Each object's points, edges and label together, by its slot, kept between answers. */
  private readonly holders = new Map<string, THREE.Group>();
  /** Where each object is in the world at the moment shown, by its slot. */
  private readonly worlds = new Map<string, Placement>();
  private slots: string[] = [];
  private retry: ReturnType<typeof setTimeout> | null = null;
  private pacing: ReturnType<typeof setTimeout> | null = null;
  private readonly words = document.createElement("span");
  private readonly picker: HTMLSelectElement | null;

  constructor(
    readonly camera: string,
    services: string[],
    private readonly labels: (text: string) => LabelPicture,
    onChoose: () => void,
  ) {
    this.services = services;
    this.group.name = `segments of ${camera}`;
    this.line.dataset.camera = camera;
    this.line.className = "flex items-baseline gap-1.5";
    // A recording names its own service; there is nothing to choose.
    this.picker = services.length > 0 ? document.createElement("select") : null;
    if (this.picker) {
      const picker = this.picker;
      picker.dataset.testid = "scene-segmenter";
      picker.title = `Find objects in ${camera} with`;
      picker.setAttribute("aria-label", `Find objects in ${camera} with`);
      // As the Scene's other choices look (the plan panel's arm).
      picker.className = `pointer-events-auto rounded-md bg-zinc-100 px-1.5 py-0.5 text-zinc-900 ${FOCUS}`;
      picker.addEventListener("change", () => {
        chosen.set(camera, picker.value);
        this.clear();
        onChoose();
      });
      this.fillPicker();
    }
    this.line.append(text(camera, "text-zinc-900"), " ");
    if (this.picker) this.line.append(this.picker, " ");
    this.line.append(this.words);
  }

  /** The service to ask live, or null when none is chosen. */
  get service(): string | null {
    return chosenSegmenter(this.services, chosen.get(this.camera));
  }

  setServices(services: string[]): void {
    if (services.join("\n") === this.services.join("\n")) return;
    this.services = services;
    this.fillPicker();
  }

  private fillPicker(): void {
    const picker = this.picker;
    if (!picker) return;
    const options = [
      ...this.services.map((name) => [name, name]),
      [SEGMENTS_OFF, "Off"],
    ];
    picker.replaceChildren(
      ...options.map(([value, label]) => {
        const option = document.createElement("option");
        option.value = value;
        option.textContent = label;
        return option;
      }),
    );
    picker.value = this.service ?? SEGMENTS_OFF;
  }

  /** Builds what `found` holds, letting go of what was shown before. */
  fill(found: Segments, moment: SceneMoment): void {
    for (const d of this.drawn) d.dispose();
    this.drawn = found.objects.map((object, i) =>
      build(object, i, this.labels),
    );
    this.slots = slotsOf(found.objects);
    const kept = new Set(this.slots);
    for (const [slot, holder] of this.holders) {
      if (kept.has(slot)) continue;
      this.group.remove(holder);
      this.holders.delete(slot);
      this.worlds.delete(slot);
    }
    this.drawn.forEach((d, i) => {
      const slot = this.slots[i];
      let holder = this.holders.get(slot);
      if (!holder) {
        holder = new THREE.Group();
        this.holders.set(slot, holder);
        this.group.add(holder);
      }
      holder.clear();
      holder.add(d.points, ...d.shapes.map((s) => s.lines));
      if (d.label) holder.add(d.label);
    });
    this.say(found, moment);
  }

  /** The objects shown now, for the World tree, under this camera. */
  entries(): LayerEntry[] {
    return this.drawn.flatMap((d, i) => {
      const slot = this.slots[i];
      const holder = this.holders.get(slot);
      if (!holder) return [];
      return [
        {
          id: `${this.camera}/${slot}`,
          name: slotName(slot),
          kind: "object",
          group: this.camera,
          object: holder,
          parent: d.object.frame || this.camera,
          shape: d.object.geometries[0]?.shape ?? null,
          world: () => this.worlds.get(slot) ?? null,
        },
      ];
    });
  }

  /** Asks again after `ms`, once; a wait already set stands. */
  soon(ms: number, again: () => void): void {
    if (this.pacing !== null) return;
    this.pacing = setTimeout(() => {
      this.pacing = null;
      again();
    }, ms);
  }

  /**
   * Places every object by the frame its service named, or the camera's, at the
   * moment shown; hides them when the scene has neither.
   */
  place(scene: PlacedScene): boolean {
    const own = frameAt(scene, this.camera);
    let placed = true;
    this.drawn.forEach((d, i) => {
      const frame = frameAt(scene, d.object.frame) ?? own;
      if (!frame) {
        placed = false;
        return;
      }
      const first = d.object.geometries[0];
      this.worlds.set(
        this.slots[i],
        first ? compose(frame.world, first.center) : frame.world,
      );
      const world = placementMatrix(frame.world, WORLD_MATRIX);
      d.points.matrix.copy(world).scale(SCALE_TO_MM);
      d.points.matrixWorldNeedsUpdate = true;
      let highest: [number, number, number][] = [];
      for (const shape of d.shapes) {
        placementMatrix(shape.lines.userData.center, shape.lines.matrix);
        shape.lines.matrix.premultiply(world);
        shape.lines.matrixWorldNeedsUpdate = true;
        highest = highest.concat(
          shape.corners.map((c) => {
            AT.set(c[0], c[1], c[2]).applyMatrix4(shape.lines.matrix);
            return [AT.x, AT.y, AT.z] as [number, number, number];
          }),
        );
      }
      const at = labelAbove(highest);
      if (d.label) {
        d.label.visible = at !== null;
        if (at) d.label.position.set(at[0], at[1], at[2]);
      }
    });
    this.group.visible = own !== null || this.drawn.length > 0;
    return placed && (own !== null || this.drawn.length > 0);
  }

  /** Writes what is shown: how many objects, points, and when they were found. */
  private say(found: Segments, moment: SceneMoment): void {
    const said = segmentsLine(found, moment);
    delete this.line.dataset.problem;
    this.line.dataset.objects = String(found.objects.length);
    this.line.dataset.labels = segmentLabels(found.objects).join(",");
    this.line.dataset.service = found.service;
    this.line.dataset.tNs = String(found.tNs);
    this.line.dataset.shown = String(
      found.objects.reduce((sum, o) => sum + o.count, 0),
    );
    const words = [
      text(said.objects, "text-zinc-900"),
      text(
        said.shown,
        `${NUMBER} text-right text-zinc-900`,
        (said.of ?? said.shown).length,
      ),
      ...(said.of
        ? [text("of"), text(said.of, `${NUMBER} text-zinc-900`)]
        : []),
      text("points"),
      text(said.time, `${NUMBER} text-zinc-900`),
      ...(said.lag ? [text(said.lag)] : []),
    ];
    // Spaced in the text as well as by the layout, so the line reads as words when
    // copied or read aloud.
    this.words.className = "flex items-baseline gap-1.5";
    this.words.replaceChildren(
      ...words.flatMap((word, i) => (i ? [" ", word] : [word])),
    );
  }

  /** Shows nothing, as the operator chose: the control already says off. */
  off(): void {
    this.clear();
    this.forget();
    delete this.line.dataset.problem;
    this.words.replaceChildren();
  }

  /** Writes why there is nothing to show, and hides what was shown. */
  problem(message: string): void {
    this.clear();
    if (this.line.dataset.problem === message) return;
    this.line.dataset.problem = message;
    this.forget();
    this.words.replaceChildren(text(`${message}.`));
  }

  /** Takes away what the line said of the last answer. */
  private forget(): void {
    for (const key of ["objects", "labels", "service", "tNs", "shown"]) {
      delete this.line.dataset[key];
    }
  }

  /** Lets go of every object shown. */
  clear(): void {
    for (const d of this.drawn) d.dispose();
    this.drawn = [];
    this.slots = [];
    this.holders.clear();
    this.worlds.clear();
    this.group.clear();
  }

  later(again: () => void): void {
    if (this.retry === null) {
      this.retry = setTimeout(() => {
        this.retry = null;
        again();
      }, RETRY_MS);
    }
  }

  dispose(): void {
    if (this.retry !== null) clearTimeout(this.retry);
    if (this.pacing !== null) clearTimeout(this.pacing);
    this.clear();
    this.line.remove();
  }
}

function text(words: string, className = "", width?: number): HTMLSpanElement {
  const span = document.createElement("span");
  span.textContent = words;
  if (className) span.className = className;
  if (width !== undefined) span.style.minWidth = `${width}ch`;
  return span;
}

/** How often the services are asked again while live: one may be built late. */
const LIST_EVERY_MS = 5000;

export const segments: SceneLayer = {
  id: "segments",
  title: "Objects found in 3D",
  attach(context: LayerContext) {
    let disposed = false;
    let cameras: CameraSegments[] = [];
    let shown: { moment: SceneMoment; scene: PlacedScene } | null = null;
    const pictures = new Map<string, LabelPicture>();
    const labels = (words: string) => {
      let picture = pictures.get(words);
      if (!picture) {
        picture = labelPicture(words);
        pictures.set(words, picture);
      }
      return picture;
    };

    const budget = () => cloudBudget(context.pixels(), cameras.length);

    /** Puts every camera's objects in the World tree, when which objects changed. */
    let listedKey = "";
    const relist = () => {
      const entries = cameras.flatMap((camera) => camera.entries());
      const key = entries.map((e) => `${e.id}\u0000${e.name}`).join("\n");
      if (key === listedKey) return;
      listedKey = key;
      context.list(entries);
    };

    const ask = (camera: CameraSegments, moment: SceneMoment) => {
      const service = camera.service;
      if (!context.playback && service === null) {
        camera.off();
        relist();
        context.redraw();
        return;
      }
      const asked = camera.asking.next(moment, performance.now());
      if (!asked) {
        // Too soon for another answer: asked again once it is time, for the moment
        // shown then.
        const wait = camera.asking.waitMs(moment, performance.now());
        if (wait > 0)
          camera.soon(wait, () => {
            if (shown && !disposed) ask(camera, shown.moment);
          });
        return;
      }
      const points = budget();
      context.link
        .segments(
          camera.camera,
          context.playback ? null : service,
          points,
          asked.atNs ?? undefined,
        )
        .then((found) => {
          if (disposed) return;
          camera.asking.arrived();
          if (shown) {
            camera.fill(found, shown.moment);
            if (!camera.place(shown.scene)) {
              camera.problem(
                `${camera.camera} has no frame, so its objects cannot be placed`,
              );
            }
            relist();
            context.redraw();
          }
          // While live this asks for the next answer at once; the engine paces it.
          const next = camera.asking.wanted ?? shown?.moment;
          if (next) ask(camera, next);
        })
        .catch((error: unknown) => {
          if (disposed) return;
          camera.asking.failed();
          camera.problem(
            `${camera.camera}: ${error instanceof Error ? error.message : String(error)}`,
          );
          relist();
          context.redraw();
          if (shown?.moment.live) {
            camera.later(() => {
              if (shown) ask(camera, shown.moment);
            });
          }
        });
    };

    const showAll = () => {
      if (!shown) return;
      for (const camera of cameras) {
        camera.place(shown.scene);
        ask(camera, shown.moment);
      }
      context.redraw();
    };

    const list = () => {
      context.link
        .segmenters()
        .then((found: Segmenter[]) => {
          if (disposed) return;
          const known = new Map(cameras.map((c) => [c.camera, c]));
          const next = found.map(({ camera, services }) => {
            const had = known.get(camera);
            if (had) {
              had.setServices(services);
              known.delete(camera);
              return had;
            }
            const made = new CameraSegments(camera, services, labels, () => {
              if (shown) ask(made, shown.moment);
              context.redraw();
            });
            context.group.add(made.group);
            context.note.append(made.line);
            return made;
          });
          for (const gone of known.values()) {
            context.group.remove(gone.group);
            gone.dispose();
          }
          relist();
          const added = next.length !== cameras.length;
          cameras = next;
          if (added) showAll();
        })
        .catch(() => {
          // An engine too old to segment, or a link gone: nothing to draw.
        });
    };
    list();
    // A service may be built a few seconds after its camera, or added to the machine.
    const listing = context.playback
      ? null
      : window.setInterval(list, LIST_EVERY_MS);

    return {
      show(moment, scene) {
        shown = { moment, scene };
        showAll();
      },
      dispose() {
        disposed = true;
        if (listing !== null) window.clearInterval(listing);
        for (const camera of cameras) {
          context.group.remove(camera.group);
          camera.dispose();
        }
        cameras = [];
        context.list([]);
        for (const picture of pictures.values()) picture.texture.dispose();
        pictures.clear();
      },
    };
  },
};
