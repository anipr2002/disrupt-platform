/**
 * Each camera's point cloud, where the camera is in the scene, at the moment shown.
 *
 * The engine thins every cloud to the points the view has pixels for before it crosses
 * the link (see `disrupt_engine::cloud`), so the layer draws what arrives as it is. Each
 * camera's points are one `THREE.Points` whose buffers are made once, for as many
 * points as the view is worth, and filled in place as each cloud arrives; only a view
 * grown larger makes them again. A cloud is in metres in the camera's own frame, as
 * viam-server sends it, so it is placed by the camera's frame at the moment shown and
 * scaled to the scene's millimetres. It is coloured by its own colours, or else by
 * height.
 *
 * The rules (how many points, when to ask, what the line says) are in
 * `lib/scene/clouds.ts`; this file only draws and writes.
 */

import * as THREE from "three";
import type { PointCloud } from "@/lib/datalink/cloud";
import {
  CloudAsking,
  cloudBudget,
  cloudLine,
  colourByHeight,
  linearColours,
} from "@/lib/scene/clouds";
import type { PlacedScene } from "@/lib/scene/frame-system";
import { rgb, SERIES_COLORS, towardsWhite } from "@/lib/workbench/palette";
import { NUMBER } from "../../ui/styles";
import {
  frameAt,
  type LayerContext,
  placementMatrix,
  type SceneLayer,
  type SceneMoment,
} from "../layer";

/** Millimetres in a metre: clouds come in metres, the scene is in millimetres. */
const MILLIMETRES = 1000;
/** How large a point is drawn, in pixels of the page, however far away. */
const POINT_SIZE = 2;
/** How long to wait before asking a camera again after it failed to answer, while live. */
const RETRY_MS = 1000;

/** Height runs from a pale blue at the lowest point to the full blue at the highest. */
const HIGH = SERIES_COLORS[2];
const bytes = (hex: string) =>
  rgb(hex).map((c) => Math.round(c * 255)) as [number, number, number];
const HIGH_BYTES = bytes(HIGH);
const LOW_BYTES = bytes(towardsWhite(HIGH, 0.7));

/** One camera's cloud in the scene, and the line under the scene that says so. */
class CameraCloud {
  readonly asking = new CloudAsking();
  readonly line = document.createElement("span");
  private readonly geometry = new THREE.BufferGeometry();
  private readonly material = new THREE.PointsMaterial({
    size: POINT_SIZE,
    sizeAttenuation: false,
    vertexColors: true,
  });
  readonly points = new THREE.Points(this.geometry, this.material);
  private capacity = 0;
  private positions = new THREE.BufferAttribute(new Float32Array(0), 3);
  private colours = new THREE.BufferAttribute(new Uint16Array(0), 3, true);
  /** sRGB bytes of colour by height, before they become linear. */
  private heights = new Uint8Array(0);
  private retry: ReturnType<typeof setTimeout> | null = null;
  private pacing: ReturnType<typeof setTimeout> | null = null;

  constructor(readonly camera: string) {
    // A cloud moves with its camera and changes with every arrival; its bounds are
    // never worth working out to cull it.
    this.points.frustumCulled = false;
    this.points.matrixAutoUpdate = false;
    this.points.name = camera;
    this.line.dataset.camera = camera;
    this.line.className = "flex items-baseline gap-1.5";
  }

  /** Places the points by the camera's frame, or hides them when it has none. */
  place(scene: PlacedScene): boolean {
    const frame = frameAt(scene, this.camera);
    if (!frame) {
      this.points.visible = false;
      return false;
    }
    placementMatrix(frame.world, this.points.matrix).scale(
      new THREE.Vector3(MILLIMETRES, MILLIMETRES, MILLIMETRES),
    );
    this.points.matrixWorldNeedsUpdate = true;
    return true;
  }

  /** Puts `cloud` in the buffers in place, making them again only when it outgrows them. */
  fill(cloud: PointCloud, budget: number): void {
    const count = cloud.count;
    if (count > this.capacity) this.grow(Math.max(count, budget));
    (this.positions.array as Float32Array).set(cloud.positions);
    const colours = this.colours.array as Uint16Array;
    if (cloud.colours) {
      linearColours(cloud.colours, count, colours);
    } else {
      this.points.updateMatrixWorld();
      colourByHeight(
        cloud.positions,
        count,
        this.points.matrixWorld.elements,
        this.heights,
        LOW_BYTES,
        HIGH_BYTES,
      );
      linearColours(this.heights, count, colours);
    }
    for (const attribute of [this.positions, this.colours]) {
      attribute.clearUpdateRanges();
      attribute.addUpdateRange(0, count * 3);
      attribute.needsUpdate = true;
    }
    this.geometry.setDrawRange(0, count);
    this.points.visible = true;
  }

  private grow(capacity: number): void {
    this.capacity = capacity;
    this.positions = new THREE.BufferAttribute(
      new Float32Array(capacity * 3),
      3,
    );
    this.positions.setUsage(THREE.DynamicDrawUsage);
    this.colours = new THREE.BufferAttribute(
      new Uint16Array(capacity * 3),
      3,
      true,
    );
    this.colours.setUsage(THREE.DynamicDrawUsage);
    this.heights = new Uint8Array(capacity * 3);
    // Buffers of a new size are new GPU buffers: the old ones are let go of first.
    this.geometry.dispose();
    this.geometry.setAttribute("position", this.positions);
    this.geometry.setAttribute("color", this.colours);
  }

  /** Writes what is shown: points, of how many, and when the cloud was taken. */
  say(cloud: PointCloud, moment: SceneMoment): void {
    const said = cloudLine(cloud, moment);
    delete this.line.dataset.problem;
    this.line.dataset.shown = String(cloud.count);
    this.line.dataset.of = String(cloud.of);
    this.line.dataset.tNs = String(cloud.tNs);
    const words = [
      text(this.camera, "text-zinc-900"),
      // Wide enough for every count up to the whole cloud, so the line keeps still.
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
    this.line.replaceChildren(
      ...words.flatMap((word, i) => (i ? [" ", word] : [word])),
    );
  }

  /** Writes why there is no cloud to show, and hides the one before. */
  problem(message: string): void {
    this.points.visible = false;
    if (this.line.dataset.problem === message) return;
    this.line.dataset.problem = message;
    delete this.line.dataset.shown;
    delete this.line.dataset.tNs;
    // Each message starts with a camera's name, which keeps its own case.
    this.line.replaceChildren(text(`${message}.`));
  }

  /** Asks again after `ms`, once; a wait already set stands. */
  soon(ms: number, again: () => void): void {
    if (this.pacing !== null) return;
    this.pacing = setTimeout(() => {
      this.pacing = null;
      again();
    }, ms);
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
    this.geometry.dispose();
    this.material.dispose();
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

export const pointClouds: SceneLayer = {
  id: "point-clouds",
  title: "Point clouds",
  attach(context: LayerContext) {
    let disposed = false;
    let cameras: CameraCloud[] = [];
    let shown: { moment: SceneMoment; scene: PlacedScene } | null = null;

    const budget = () => cloudBudget(context.pixels(), cameras.length);

    const ask = (cloud: CameraCloud, moment: SceneMoment) => {
      const asked = cloud.asking.next(moment, performance.now());
      if (!asked) {
        // Too soon for another cloud: asked again once it is time, for the moment
        // shown then.
        const wait = cloud.asking.waitMs(moment, performance.now());
        if (wait > 0)
          cloud.soon(wait, () => {
            if (shown && !disposed) ask(cloud, shown.moment);
          });
        return;
      }
      const points = budget();
      context.link
        .cloud(cloud.camera, points, asked.atNs ?? undefined)
        .then((arrived) => {
          if (disposed) return;
          cloud.asking.arrived();
          if (shown && cloud.place(shown.scene)) {
            cloud.fill(arrived, points);
            cloud.say(arrived, shown.moment);
            context.redraw();
          }
          // While live, or playing, this asks for the next cloud, paced.
          const next = cloud.asking.wanted ?? shown?.moment;
          if (next) ask(cloud, next);
        })
        .catch((error: unknown) => {
          if (disposed) return;
          cloud.asking.failed();
          cloud.problem(
            `${cloud.camera}: ${error instanceof Error ? error.message : String(error)}`,
          );
          context.redraw();
          if (shown?.moment.live) {
            cloud.later(() => {
              if (shown) ask(cloud, shown.moment);
            });
          }
        });
    };

    const showAll = () => {
      if (!shown) return;
      for (const cloud of cameras) {
        if (cloud.place(shown.scene)) {
          ask(cloud, shown.moment);
        } else {
          cloud.problem(
            `${cloud.camera} has no frame, so its points cannot be placed`,
          );
        }
      }
      context.redraw();
    };

    context.link
      .clouds()
      .then((names) => {
        if (disposed) return;
        cameras = names.map((name) => new CameraCloud(name));
        for (const cloud of cameras) {
          context.group.add(cloud.points);
          context.note.append(cloud.line);
        }
        context.list(
          cameras.map((cloud) => ({
            id: cloud.camera,
            name: cloud.camera,
            kind: "cloud",
            object: cloud.points,
            parent: cloud.camera,
            world: () =>
              shown
                ? (frameAt(shown.scene, cloud.camera)?.world ?? null)
                : null,
          })),
        );
        showAll();
      })
      .catch(() => {
        // An engine too old to have clouds, or a link gone: nothing to draw.
      });

    return {
      show(moment, scene) {
        shown = { moment, scene };
        showAll();
      },
      dispose() {
        disposed = true;
        for (const cloud of cameras) {
          context.group.remove(cloud.points);
          cloud.dispose();
        }
        cameras = [];
        context.list([]);
      },
    };
  },
};
