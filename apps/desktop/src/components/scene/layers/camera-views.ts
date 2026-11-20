/**
 * What each camera sees, drawn from where its frame is: lines from the lens to the
 * corners of its picture, and the picture's outline, 300 mm out. The view comes from
 * the intrinsics and distortion the camera reports (viam-server's `GetProperties`,
 * which gives what its configuration holds), so a camera whose frame or lens is
 * wrong points somewhere it does not, beside its own point cloud, and calibrating it
 * moves its view as soon as the configuration is saved.
 *
 * Each camera's lens is asked for when the Scene opens and every two seconds after,
 * live only: a recording keeps no lens. The rules (the frustum's shape) are in
 * `lib/scene/camera-lens.ts`; this file only draws.
 */

import * as THREE from "three";
import type { CameraLens } from "@/lib/datalink/calibration";
import {
  frustum,
  NO_DISTORTION,
  sameNames,
  unseenLine,
} from "@/lib/scene/camera-lens";
import type { PlacedScene } from "@/lib/scene/frame-system";
import {
  frameAt,
  type LayerContext,
  placementMatrix,
  type SceneLayer,
} from "../layer";

/** How often a camera's lens is asked for again, so a saved calibration shows. */
const EVERY_MS = 2000;
/** Quiet grey, as every line in the Scene that is not data; selected, it is boxed in indigo. */
const LINE = 0xa1a1aa;

/** One camera's view: its lines, and the lens they were drawn from. */
class View {
  readonly geometry = new THREE.BufferGeometry();
  readonly lines: THREE.LineSegments;
  lens: CameraLens | null = null;
  /** The lens the lines were drawn from, as text, to draw again only when it changes. */
  drawn = "";

  constructor(
    readonly camera: string,
    material: THREE.LineBasicMaterial,
  ) {
    this.lines = new THREE.LineSegments(this.geometry, material);
    this.lines.name = camera;
    this.lines.matrixAutoUpdate = false;
    this.lines.frustumCulled = false;
    this.lines.visible = false;
  }

  /** Draws the view from `lens`; false when the lens gives no intrinsics. */
  draw(lens: CameraLens): boolean {
    this.lens = lens;
    const key = JSON.stringify(lens);
    if (key === this.drawn) return lens.intrinsics !== null;
    this.drawn = key;
    if (!lens.intrinsics) return false;
    this.geometry.setAttribute(
      "position",
      new THREE.BufferAttribute(
        frustum(lens.intrinsics, lens.distortion ?? NO_DISTORTION),
        3,
      ),
    );
    return true;
  }

  /** Places the lines by the camera's frame; hides them when it has none or no lens. */
  place(scene: PlacedScene): void {
    const frame = frameAt(scene, this.camera);
    this.lines.visible = frame !== null && this.lens?.intrinsics != null;
    if (frame) {
      placementMatrix(frame.world, this.lines.matrix);
      this.lines.matrixWorldNeedsUpdate = true;
    }
  }
}

export const cameraViews: SceneLayer = {
  id: "camera-views",
  title: "Camera views",
  attach(context: LayerContext) {
    const material = new THREE.LineBasicMaterial({ color: LINE });
    let views: View[] = [];
    let scene: PlacedScene | null = null;
    let closed = false;
    let timer: ReturnType<typeof setTimeout> | null = null;
    let said: string | null = null;

    const say = () => {
      const unseen = views
        .filter(
          (v) =>
            v.lens !== null &&
            v.lens.intrinsics === null &&
            scene !== null &&
            frameAt(scene, v.camera) !== null,
        )
        .map((v) => v.camera);
      const line = unseenLine(unseen);
      if (line !== said) {
        said = line;
        context.say(line);
      }
    };

    const list = () =>
      context.list(
        views.map((view) => ({
          id: view.camera,
          name: view.camera,
          kind: "view",
          object: view.lines,
          parent: view.camera,
          world: () =>
            scene ? (frameAt(scene, view.camera)?.world ?? null) : null,
        })),
      );

    /**
     * The machine's cameras now: asked every round, since a camera a module is still
     * building when the Scene opens is listed only once it is ready.
     */
    const refresh = async () => {
      const names = await context.link.cameras().catch(() => null);
      if (closed || names === null) return;
      if (
        sameNames(
          names,
          views.map((v) => v.camera),
        )
      )
        return;
      const kept = new Map(views.map((v) => [v.camera, v]));
      for (const view of views) {
        if (!names.includes(view.camera)) {
          context.group.remove(view.lines);
          view.geometry.dispose();
        }
      }
      views = names.map((name) => {
        const known = kept.get(name);
        if (known) return known;
        const view = new View(name, material);
        context.group.add(view.lines);
        return view;
      });
      list();
    };

    const ask = async () => {
      timer = null;
      await refresh();
      if (closed) return;
      await Promise.all(
        views.map((view) =>
          context.link
            .cameraLens(view.camera)
            .then((lens) => {
              if (!closed) view.draw(lens);
            })
            .catch(() => {
              // A camera that does not answer keeps the view it had.
            }),
        ),
      );
      if (closed) return;
      if (scene) for (const view of views) view.place(scene);
      say();
      context.redraw();
      timer = setTimeout(() => void ask(), EVERY_MS);
    };

    if (!context.playback) void ask();

    return {
      show(_moment, placed) {
        scene = placed;
        for (const view of views) view.place(placed);
        context.redraw();
      },
      dispose() {
        closed = true;
        if (timer !== null) clearTimeout(timer);
        for (const view of views) {
          context.group.remove(view.lines);
          view.geometry.dispose();
        }
        material.dispose();
        views = [];
        context.list([]);
        context.say(null);
      },
    };
  },
};
