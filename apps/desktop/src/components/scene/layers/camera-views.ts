/**
 * What each camera sees, drawn from where its frame is: lines from the lens to the
 * corners of its picture, and the picture's outline, 300 mm out, with the camera's
 * newest picture spread over it, traced back through the lens. The view comes from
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
import type { DataLink } from "@/lib/datalink/client";
import {
  frustum,
  NO_DISTORTION,
  pictureGrid,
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
/** How long a camera that will not answer is left before it is asked again. */
const RETRY_MS = 1000;

/** One camera's view: its lines, its newest picture, and the lens they were drawn from. */
class View {
  readonly geometry = new THREE.BufferGeometry();
  readonly lines: THREE.LineSegments;
  lens: CameraLens | null = null;
  /** The lens the lines were drawn from, as text, to draw again only when it changes. */
  drawn = "";
  /** The camera's newest picture, over its view; hangs from the lines, so hides with them. */
  private readonly pictureGeometry = new THREE.BufferGeometry();
  private readonly pictureMaterial = new THREE.MeshBasicMaterial({
    side: THREE.DoubleSide,
    toneMapped: false,
  });
  private readonly picture: THREE.Mesh;
  private texture: THREE.Texture | null = null;
  private watching = false;
  private closed = false;

  constructor(
    readonly camera: string,
    material: THREE.LineBasicMaterial,
  ) {
    this.lines = new THREE.LineSegments(this.geometry, material);
    this.lines.name = camera;
    this.lines.matrixAutoUpdate = false;
    this.lines.frustumCulled = false;
    this.lines.visible = false;
    this.picture = new THREE.Mesh(this.pictureGeometry, this.pictureMaterial);
    this.picture.frustumCulled = false;
    this.picture.visible = false;
    this.lines.add(this.picture);
  }

  /**
   * Shows the camera's pictures over its view as they are taken, until closed: once
   * it has a lens to lay them out by. Asking for each newer one is what tells the
   * engine the camera is shown.
   */
  watch(link: DataLink, redraw: () => void): void {
    if (this.watching || this.closed) return;
    this.watching = true;
    const release = link.showCamera(this.camera);
    void (async () => {
      let after: bigint | undefined;
      while (!this.closed) {
        try {
          const taken = await link.image(
            this.camera,
            undefined,
            undefined,
            undefined,
            after,
          );
          after = taken.tNs;
          const bitmap = await createImageBitmap(
            new Blob([taken.bytes as Uint8Array<ArrayBuffer>], {
              type: taken.mime,
            }),
          );
          if (this.closed) {
            bitmap.close();
            break;
          }
          this.show(bitmap);
          redraw();
        } catch {
          await new Promise((wake) => setTimeout(wake, RETRY_MS));
        }
      }
      release();
    })();
  }

  /** Puts `bitmap` over the view in place of the picture before it. */
  private show(bitmap: ImageBitmap): void {
    const old = this.texture;
    const texture = new THREE.Texture(bitmap);
    // A bitmap's rows start at its top, which is where the grid's v of zero is.
    texture.flipY = false;
    texture.colorSpace = THREE.SRGBColorSpace;
    texture.needsUpdate = true;
    this.texture = texture;
    this.pictureMaterial.map = texture;
    this.pictureMaterial.needsUpdate = old === null;
    this.picture.visible = true;
    if (old) {
      (old.image as ImageBitmap).close();
      old.dispose();
    }
  }

  /** Stops asking for pictures and lets go of what it drew. */
  close(): void {
    this.closed = true;
    this.geometry.dispose();
    this.pictureGeometry.dispose();
    this.pictureMaterial.dispose();
    if (this.texture) {
      (this.texture.image as ImageBitmap).close();
      this.texture.dispose();
      this.texture = null;
    }
  }

  /** Draws the view from `lens`; false when the lens gives no intrinsics. */
  draw(lens: CameraLens): boolean {
    this.lens = lens;
    const key = JSON.stringify(lens);
    if (key === this.drawn) return lens.intrinsics !== null;
    this.drawn = key;
    if (!lens.intrinsics) return false;
    const distortion = lens.distortion ?? NO_DISTORTION;
    this.geometry.setAttribute(
      "position",
      new THREE.BufferAttribute(frustum(lens.intrinsics, distortion), 3),
    );
    const grid = pictureGrid(lens.intrinsics, distortion);
    this.pictureGeometry.setAttribute(
      "position",
      new THREE.BufferAttribute(grid.positions, 3),
    );
    this.pictureGeometry.setAttribute(
      "uv",
      new THREE.BufferAttribute(grid.uvs, 2),
    );
    this.pictureGeometry.setIndex(new THREE.BufferAttribute(grid.indices, 1));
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
          view.close();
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
              if (closed) return;
              if (view.draw(lens)) view.watch(context.link, context.redraw);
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
          view.close();
        }
        material.dispose();
        views = [];
        context.list([]);
        context.say(null);
      },
    };
  },
};
