/**
 * How other parts of the app draw into the scene: point clouds from cameras, a vision
 * service's 3D segments, a planned motion shown before it runs.
 *
 * A layer is a file in `layers/` that exports a `SceneLayer`, listed once in
 * `layers/index.ts`. The scene attaches each layer when it opens, giving it a group of
 * its own in the scene and the link to the engine, then tells it every moment it
 * shows, with where every frame is at that moment, and disposes of it when it closes.
 * A layer draws only into its own group and asks the engine for its own data; it never
 * touches the rest of the scene.
 *
 * The group is in the world's frame: millimetres, with z up, as viam measures. To draw
 * something seen from a part, such as the points a camera saw, place it with that
 * frame's world placement at the moment shown:
 * `placementMatrix(frameAt(scene, "cam1").world, points.matrix)`, with the object's
 * `matrixAutoUpdate` off. `shapeGeometry` in `renderer.ts` makes a box, sphere or
 * capsule laid out as viam lays them out.
 *
 * Live data stays out of React here as everywhere: a layer keeps what it shows in its
 * group and calls `redraw` when that changed, and the scene draws again on its next
 * frame. `say` puts one line under the World tree, for what the person should know,
 * such as how many things the layer shows; it is React state, so call it only when
 * the line changes.
 *
 * `list` puts each thing the layer shows in the World tree, under the layer's title,
 * so it can be hidden, selected (in the tree or by clicking it in the view), inspected
 * and measured to. It is optional: a layer that never calls it is drawn all the same,
 * and listed only by its title once it has something listed. The scene hides a thing
 * or a whole layer only for the draw itself, so a layer goes on setting `visible` on
 * its own objects as it likes.
 *
 * `layers/reported-obstacles.ts` is a layer to copy: it asks the machine for
 * obstacles twice a second while live, keeps one mesh per obstacle and only moves it,
 * and hides itself while the scene shows a moment past, as its data is only of now.
 */

import * as THREE from "three";
import type { DataLink } from "@/lib/datalink/client";
import type { PlacedFrame, PlacedScene, Shape } from "@/lib/scene/frame-system";
import type { Placement } from "@/lib/scene/pose";
import { clockTime } from "../trace-panel/axis";

/** The moment the scene shows. */
export interface SceneMoment {
  /**
   * In nanoseconds since 1970, by the clock the engine times samples with: the moment
   * under the plots' pointer, the right-hand edge of what they show, or the newest
   * sample while they follow live data. Null before the plots have shown anything.
   */
  tNs: bigint | null;
  /** True while the scene follows the machine live rather than a moment past. */
  live: boolean;
}

/** What the scene gives a layer when it attaches it. */
export interface LayerContext {
  /** The layer's own group in the scene, in the world's frame. */
  group: THREE.Group;
  /** The engine, live or a recording played back, to ask for the layer's data. */
  link: DataLink;
  /** Whether `link` plays back a recording, whose machine cannot be asked now. */
  playback: boolean;
  /** Asks the scene to draw again, once the layer has changed what is in its group. */
  redraw: () => void;
  /**
   * Puts a line under the World tree, such as how many obstacles are reported, or
   * takes it away with null. For what changes now and then, not every frame.
   */
  say: (line: string | null) => void;
  /**
   * A place at the bottom right of the view that is the layer's own, for what changes
   * as often as the layer draws, such as how many of a cloud's points are shown and
   * when it was taken. The layer writes into it directly, as the scene writes its
   * moment, never through React; empty, it takes no room. `say` is for what changes
   * now and then.
   */
  note: HTMLElement;
  /** How many pixels the view covers: no layer is worth more points than that. */
  pixels: () => number;
  /**
   * Lists the things the layer shows now in the World tree, replacing what it listed
   * before. Call it when things come, go or are renamed, not every frame; the same
   * list again changes nothing.
   */
  list: (entries: readonly LayerEntry[]) => void;
}

/** One thing a layer shows, as the World tree lists it and the inspector reads it. */
export interface LayerEntry {
  /** Unique within the layer, and the same for as long as the thing is shown. */
  id: string;
  /** What the tree calls it. */
  name: string;
  /** A word for what it is, shown after its name: "obstacle", "cloud", "box". */
  kind: string;
  /**
   * A heading to list it under within the layer's section, such as the store that
   * holds it or the camera that saw it; hiding the heading hides all under it. Left
   * out, it is listed straight under the layer's title.
   */
  group?: string | null;
  /**
   * What draws it, in the layer's group: hidden from the draw when the person hides
   * it, picked when it is clicked (its meshes; points and lines are picked in the
   * tree only), and boxed in indigo while selected.
   */
  object: THREE.Object3D;
  /** The frame it is placed in, for its pose in its parent; null or left out for the world. */
  parent?: string | null;
  /** Its shape, for the inspector to give its size. */
  shape?: Shape | null;
  /**
   * Where it is in the world at the moment shown, read when the inspector or a
   * measurement needs it; null while it is not placed.
   */
  world: () => Placement | null;
}

/** A layer attached to one scene. */
export interface LayerView {
  /**
   * The scene now shows `moment`, with every frame where `scene` says. Called often
   * while live, so a layer that fetches should keep one request in flight at a time
   * and skip moments it cannot keep up with, as the camera beside the plots does.
   */
  show(moment: SceneMoment, scene: PlacedScene): void;
  /** The scene is closing: let go of anything the layer made. */
  dispose(): void;
}

export interface SceneLayer {
  /** Unique among layers. */
  id: string;
  /** What the scene calls it, for switching it off and on. */
  title: string;
  attach(context: LayerContext): LayerView;
}

/** Where `frame` is at the moment shown, or null when the scene has no such frame. */
export function frameAt(scene: PlacedScene, frame: string): PlacedFrame | null {
  return scene.frames.find((f) => f.name === frame) ?? null;
}

/** Reused by every call, since placing runs for every shape at every moment shown. */
const AT = new THREE.Vector3();
const TURN = new THREE.Quaternion();
const UNIT = new THREE.Vector3(1, 1, 1);

/** A placement as a matrix, to set an object's `matrix` from. */
export function placementMatrix(
  placement: Placement,
  target = new THREE.Matrix4(),
): THREE.Matrix4 {
  const r = placement.rotation;
  return target.compose(
    AT.set(placement.x, placement.y, placement.z),
    TURN.set(r.x, r.y, r.z, r.w),
    UNIT,
  );
}

/**
 * A moment as the scene writes the one it shows: the time of day where the viewer
 * is, to the millisecond.
 */
export function sceneTime(tNs: bigint): string {
  return clockTime(tNs, 1e6, -new Date().getTimezoneOffset() * 60e9);
}
