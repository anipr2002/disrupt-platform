/**
 * Draws the 3D processor's answer with three.js: a light grid, every frame's axes, and
 * each section of the drawing (a topic's groups, or the robot's links) where the
 * processor placed it in the fixed frame: points, instanced cubes, spheres, cylinders and
 * cones, lines, triangles, text, meshes and grids. The camera orbits a target in the view
 * frame, which the follow mode moves.
 *
 * Each section keeps its objects and their buffers between answers, as Foxglove keeps a
 * topic's. Its geometry is built again only when the answer carries it (the topic had
 * something new) or its look changed in the settings, and a cloud's points then refill
 * the buffers they already have; every other answer only moves objects by their
 * matrices. Rendering is the caller's, at the display's rate, whatever the answers do.
 *
 * It only draws. Where things are comes from Rust; how they look from the panel's
 * settings; where the eye is from `lib/scene/view.ts`'s orbit, in millimetres. The look
 * is the Scene's (`components/scene/renderer.ts`): white, a zinc grid, muted red, green
 * and blue axes, soft light from above.
 */

import * as THREE from "three";
import { AXIS_COLOURS } from "@/components/scene/renderer";
import { eyeOf, type Orbit } from "@/lib/scene/view";
import type {
  Grid,
  Group,
  Instances,
  Lines,
  Model,
  Picture,
  Points,
  Text,
  Triangles,
} from "@/lib/scene-data/drawing";
import { INSTANCE_FLOATS } from "@/lib/scene-data/drawing";
import { SERIES_COLORS } from "@/lib/workbench/palette";
import type { FrameEntry, ThreeDAnswer } from "./answer";
import { groundPoint, type Pose7, type Vec3 } from "./click";
import { colourValues, parseHex, type Rgba, table } from "./colours";
import { isTwin, settingsName, TWIN_OPACITY } from "./compare";
import {
  axesVisible,
  DEFAULT_POINT_SIZE,
  frameVisible,
  gridLayer,
  type ThreeDConfig,
  type TopicConfig,
} from "./config";
import { MESH_GREY, MeshCache } from "./meshes";
import { pictureMesh } from "./picture";

const GRID = 0xe4e4e7; // zinc-200
const GRID_CENTRE = 0xd4d4d8; // zinc-300
/** A frame's axes at Foxglove's scale of one. */
const AXIS_LENGTH = 0.154;
/** Points with no colour of their own, and no flat colour set: the first signal colour. */
const FLAT_DEFAULT = parseHex(SERIES_COLORS[0], [109, 116, 242, 255]);
/** Room a refilled buffer is given beyond what it holds, so a cloud that grows a little
 * refills it rather than making another. */
const ROOM = 1.25;

const ONE = new THREE.Vector3(1, 1, 1);
const POSITION = new THREE.Vector3();
const QUATERNION = new THREE.Quaternion();
const SCALE = new THREE.Vector3();
const MATRIX = new THREE.Matrix4();
const COLOUR = new THREE.Color();
const UP = new THREE.Vector3();
const TIP = new THREE.Vector3();
const TARGET = new THREE.Vector3();
const RAY = new THREE.Raycaster();
const NDC = new THREE.Vector2();
/** Marks of the click tools: indigo, as what is chosen is. */
const MARK = 0x4f46e5;

/** What the click tools have placed, in the display frame. */
export interface Marks {
  /** The points placed, and the one under the pointer last. */
  points: Vec3[];
  /** Spheres at the points and a line between them, or an arrow from the first. */
  kind: "measure" | "point" | "pose";
}

/** What a section's geometry made, to free when it is built again. */
interface Built {
  geometries: THREE.BufferGeometry[];
  materials: THREE.Material[];
  textures: THREE.Texture[];
  instanced: THREE.InstancedMesh[];
  /** Camera pictures' textures and materials, kept for the section's next picture. */
  pictures: PictureLook[];
}

/** A camera picture's texture and the material showing it. */
interface PictureLook {
  texture: THREE.DataTexture;
  material: THREE.MeshBasicMaterial;
}

const emptyBuilt = (): Built => ({
  geometries: [],
  materials: [],
  textures: [],
  instanced: [],
  pictures: [],
});

/** One section as drawn: what it was built from, its objects and what they hold. */
interface Held {
  version: string;
  /** Its groups, views onto the answer that carried them, to build again from. */
  groups: Group[];
  /** One object for each group, moved by its matrix. */
  objects: THREE.Group[];
  built: Built;
  /** Its look in the settings when built. */
  look: string;
  /** Its groups' places as last given, seven floats each. */
  poses: Float32Array;
  /** Its points, kept to be refilled when its geometry comes again. */
  pool: THREE.Points[];
}

/** What in a topic's settings changes how its geometry looks, but not what Rust sends. */
function lookOf(settings: TopicConfig | undefined): string {
  if (!settings) return "";
  return JSON.stringify([
    settings.pointSize,
    settings.flatColor,
    settings.colorMap,
    settings.gradient,
    settings.colorMode,
    settings.minValue,
    settings.maxValue,
  ]);
}

export class ThreeDRenderer {
  private readonly renderer: THREE.WebGLRenderer;
  private readonly scene = new THREE.Scene();
  private readonly camera = new THREE.PerspectiveCamera(45, 1, 0.01, 5000);
  /** Everything in the fixed frame. */
  private readonly content = new THREE.Group();
  private readonly axes: THREE.LineSegments;
  /** How many frames the axes' buffers have room for. */
  private axesRoom = 0;
  private grid: THREE.GridHelper | null = null;
  private gridKey = "";
  private readonly sections = new Map<string, Held>();
  /** The section being built: where its resources go, and its points to refill. */
  private built: Built = emptyBuilt();
  private pool: THREE.Points[] = [];
  private poolUsed = 0;
  /** The section's pictures' textures as last built, to fill with its next pictures. */
  private spare: PictureLook[] = [];
  private frames: FrameEntry[] = [];
  private framesKey: string | null = null;
  private framePoses: Float32Array<ArrayBufferLike> = new Float32Array(0);
  private readonly meshes: MeshCache;
  /** Unit shapes, shared by every instance. */
  private readonly cube = new THREE.BoxGeometry(1, 1, 1);
  private readonly sphere = new THREE.SphereGeometry(0.5, 20, 14);
  private readonly cones = new Map<string, THREE.BufferGeometry>();
  private readonly tints = new Map<string, THREE.Material>();
  /** Where the view frame is in the fixed frame; kept when the view stops following. */
  private viewMatrix = new THREE.Matrix4();
  private orbit: Orbit = {
    target: [0, 0, 0],
    distance: 5000,
    azimuth: -135,
    elevation: 30,
  };
  private config: ThreeDConfig | null = null;
  private displayName: string | null = null;
  /** The click tools' marks, placed by the display frame each frame. */
  private readonly marks = new THREE.Group();
  private readonly markMaterial = new THREE.MeshBasicMaterial({
    color: MARK,
    depthTest: false,
  });
  private readonly markLine = new THREE.LineBasicMaterial({
    color: MARK,
    depthTest: false,
  });
  private markGeometries: THREE.BufferGeometry[] = [];
  private shownMarks: Marks | null = null;

  constructor(
    private readonly canvas: HTMLCanvasElement,
    fetchAsset: (url: string) => Promise<ArrayBuffer>,
    /** Called when something arrives that should be drawn: a mesh loaded. */
    private readonly onChange: () => void,
  ) {
    const ratio = Math.min(window.devicePixelRatio, 2);
    this.renderer = new THREE.WebGLRenderer({
      canvas,
      antialias: ratio < 2,
      powerPreference: "high-performance",
    });
    this.renderer.setPixelRatio(ratio);
    this.renderer.setClearColor(0xffffff, 1);
    this.camera.up.set(0, 0, 1);
    this.content.matrixAutoUpdate = false;

    this.axes = new THREE.LineSegments(
      new THREE.BufferGeometry(),
      new THREE.LineBasicMaterial({ vertexColors: true }),
    );
    this.axes.frustumCulled = false;
    this.axes.visible = false;

    this.marks.matrixAutoUpdate = false;
    this.marks.renderOrder = 10;
    this.scene.add(this.content, this.axes, this.marks);
    this.scene.add(new THREE.HemisphereLight(0xffffff, 0xe4e4e7, 2.2));
    const sun = new THREE.DirectionalLight(0xffffff, 1.2);
    sun.position.set(-0.4, -0.6, 1);
    this.scene.add(sun);

    this.meshes = new MeshCache(fetchAsset, () => {
      // A mesh came: the sections that name meshes are built again to hold it.
      for (const [topic, held] of this.sections) {
        if (held.groups.some((g) => g.models.length > 0))
          this.build(topic, held.version, held.groups);
      }
      this.onChange();
    });
  }

  /** Matches the drawing buffer to the canvas's size. Says whether it changed. */
  resize(): boolean {
    const width = this.canvas.clientWidth;
    const height = this.canvas.clientHeight;
    if (width === 0 || height === 0) return false;
    const ratio = this.renderer.getPixelRatio();
    if (
      this.canvas.width === Math.round(width * ratio) &&
      this.canvas.height === Math.round(height * ratio)
    ) {
      return false;
    }
    this.renderer.setSize(width, height, false);
    this.camera.aspect = width / height;
    this.camera.updateProjectionMatrix();
    return true;
  }

  /** Device pixels the view covers: no more points than this are worth sending. */
  get pixels(): number {
    return this.canvas.width * this.canvas.height;
  }

  setOrbit(orbit: Orbit): void {
    this.orbit = orbit;
  }

  /** The version of each section held, by topic, for the next question. */
  known(): Record<string, string> {
    const out: Record<string, string> = {};
    for (const [topic, held] of this.sections) out[topic] = held.version;
    return out;
  }

  /** The key of the frame list held, for the next question. */
  framesKnown(): string | null {
    return this.framesKey;
  }

  /** The frames, as the processor last listed them. */
  frameList(): readonly FrameEntry[] {
    return this.frames;
  }

  /** Forgets every section, so the next answer carries all of them again. */
  forgetAll(): void {
    for (const topic of [...this.sections.keys()]) this.drop(topic);
    this.frames = [];
    this.framesKey = null;
  }

  /**
   * Takes an answer: builds the sections whose geometry it carries, and moves every
   * section's objects to where it places them.
   */
  apply(answer: ThreeDAnswer, config: ThreeDConfig): void {
    this.config = config;
    const { head, groupPoses, drawing } = answer;
    if (head.frames) {
      this.frames = head.frames;
      this.framesKey = head.framesKey;
    }
    this.framePoses = answer.framePoses;
    this.displayName = head.displayFrame;
    if (head.view) {
      const v = head.view;
      this.viewMatrix.compose(
        POSITION.set(v[0], v[1], v[2]),
        QUATERNION.set(v[3], v[4], v[5], v[6]),
        ONE,
      );
    }
    const seen = new Set<string>();
    let pose = 0;
    let sent = 0;
    for (const section of head.sections) {
      seen.add(section.topic);
      if (section.sent) {
        const groups = drawing.groups.slice(sent, sent + section.groups);
        sent += section.groups;
        if (groups.length === 0) this.drop(section.topic);
        else this.build(section.topic, section.version, groups);
        if (groups.length === 0) {
          // Held as empty, so the processor knows the panel has it.
          this.sections.set(section.topic, {
            version: section.version,
            groups: [],
            objects: [],
            built: emptyBuilt(),
            look: lookOf(config.topics?.[settingsName(section.topic)]),
            poses: new Float32Array(0),
            pool: [],
          });
        }
      }
      const held = this.sections.get(section.topic);
      if (held) {
        held.poses = groupPoses.slice(pose * 7, (pose + section.groups) * 7);
        this.place(held);
      }
      pose += section.groups;
    }
    for (const topic of [...this.sections.keys()]) {
      if (!seen.has(topic)) this.drop(topic);
    }
    this.placeGrid(config);
    this.placeAxes(config);
  }

  /**
   * Takes new settings: builds again only the sections whose look changed, and the grid
   * and axes. A camera moved or a panel resized changes nothing here.
   */
  setConfig(config: ThreeDConfig): void {
    this.config = config;
    for (const [topic, held] of this.sections) {
      if (held.look !== lookOf(config.topics?.[settingsName(topic)])) {
        this.build(topic, held.version, held.groups);
      }
    }
    this.placeGrid(config);
    this.placeAxes(config);
  }

  /** Meshes that could not be loaded, and why. */
  meshFailures(): { url: string; why: string }[] {
    return this.meshes.failures();
  }

  /** Forgets every loaded mesh, as for another source. */
  forgetMeshes(): void {
    this.meshes.clear();
  }

  render(): void {
    const view = this.viewMatrix;
    const eye = eyeOf(this.orbit);
    POSITION.set(eye[0] / 1000, eye[1] / 1000, eye[2] / 1000).applyMatrix4(
      view,
    );
    TARGET.set(
      this.orbit.target[0] / 1000,
      this.orbit.target[1] / 1000,
      this.orbit.target[2] / 1000,
    ).applyMatrix4(view);
    UP.set(0, 0, 1).transformDirection(view);
    this.camera.position.copy(POSITION);
    this.camera.up.copy(UP);
    this.camera.lookAt(TARGET);
    // Near and far follow the distance, so a robot a metre away and a map a kilometre
    // across both draw without fighting for depth.
    const distance = this.orbit.distance / 1000;
    this.camera.near = Math.max(0.002, distance / 2000);
    this.camera.far = Math.max(1000, distance * 200);
    this.camera.updateProjectionMatrix();
    this.placeMarks();
    this.renderer.render(this.scene, this.camera);
  }

  /** Where the display frame is in the fixed frame, or null when it has no place. */
  displayPose(): Pose7 | null {
    const name = this.displayName;
    if (name === null) return null;
    const at = this.frames.findIndex((f) => f.name === name);
    // No transform names it: everything is drawn in it, at the origin.
    if (at < 0) return this.frames.length === 0 ? [0, 0, 0, 0, 0, 0, 1] : null;
    const o = at * 7;
    if (o + 7 > this.framePoses.length || Number.isNaN(this.framePoses[o]))
      return null;
    return Array.from(this.framePoses.subarray(o, o + 7)) as Pose7;
  }

  /**
   * Where the pointer at `x`, `y` (shares of the canvas's width and height from its top
   * left) meets the display frame's ground, in that frame; null off the ground.
   */
  pickGround(x: number, y: number): Vec3 | null {
    const display = this.displayPose();
    if (!display) return null;
    NDC.set(x * 2 - 1, 1 - y * 2);
    RAY.setFromCamera(NDC, this.camera);
    const { origin, direction } = RAY.ray;
    return groundPoint(
      [origin.x, origin.y, origin.z],
      [direction.x, direction.y, direction.z],
      display,
    );
  }

  /**
   * Where a point of the display frame is on the canvas, in CSS pixels from its top
   * left; null behind the eye or with no display frame.
   */
  screenOf(point: Vec3): { x: number; y: number } | null {
    const display = this.displayPose();
    if (!display) return null;
    POSITION.set(...point)
      .applyQuaternion(
        QUATERNION.set(display[3], display[4], display[5], display[6]),
      )
      .add(TIP.set(display[0], display[1], display[2]))
      .project(this.camera);
    if (POSITION.z > 1) return null;
    return {
      x: ((POSITION.x + 1) / 2) * this.canvas.clientWidth,
      y: ((1 - POSITION.y) / 2) * this.canvas.clientHeight,
    };
  }

  /** Shows what the click tools have placed, or nothing. */
  setMarks(marks: Marks | null): void {
    this.shownMarks = marks;
    for (const child of [...this.marks.children]) {
      this.marks.remove(child);
      if (child instanceof THREE.ArrowHelper) child.dispose();
    }
    for (const g of this.markGeometries) g.dispose();
    this.markGeometries = [];
    if (!marks || marks.points.length === 0) return;
    const size = Math.max(0.01, this.orbit.distance / 1000 / 150);
    if (marks.kind === "pose") {
      const [from, to] = marks.points;
      const arrow = new THREE.ArrowHelper(
        new THREE.Vector3(1, 0, 0),
        new THREE.Vector3(...from),
        Math.max(size * 12, 0.3),
        MARK,
        size * 4,
        size * 2.5,
      );
      if (to) {
        const dir = new THREE.Vector3(
          to[0] - from[0],
          to[1] - from[1],
          to[2] - from[2],
        );
        if (dir.lengthSq() > 1e-12) arrow.setDirection(dir.normalize());
      }
      arrow.traverse((o) => {
        o.renderOrder = 10;
        const m = (o as THREE.Mesh).material as THREE.Material | undefined;
        if (m) m.depthTest = false;
      });
      this.marks.add(arrow);
      return;
    }
    const sphere = new THREE.SphereGeometry(size, 16, 12);
    this.markGeometries.push(sphere);
    for (const point of marks.points) {
      const dot = new THREE.Mesh(sphere, this.markMaterial);
      dot.position.set(...point);
      dot.renderOrder = 10;
      this.marks.add(dot);
    }
    if (marks.kind === "measure" && marks.points.length >= 2) {
      const line = new THREE.BufferGeometry().setFromPoints(
        marks.points.slice(0, 2).map((p) => new THREE.Vector3(...p)),
      );
      this.markGeometries.push(line);
      const drawn = new THREE.Line(line, this.markLine);
      drawn.renderOrder = 10;
      this.marks.add(drawn);
    }
  }

  /** Whether any click tool's marks are shown. */
  get hasMarks(): boolean {
    return this.shownMarks !== null && this.shownMarks.points.length > 0;
  }

  private placeMarks(): void {
    const display = this.hasMarks ? this.displayPose() : null;
    this.marks.visible = display !== null;
    if (!display) return;
    this.marks.matrix.compose(
      POSITION.set(display[0], display[1], display[2]),
      QUATERNION.set(display[3], display[4], display[5], display[6]),
      ONE,
    );
    this.marks.matrixWorldNeedsUpdate = true;
  }

  dispose(): void {
    for (const topic of [...this.sections.keys()]) this.drop(topic);
    this.meshes.clear();
    for (const material of this.tints.values()) material.dispose();
    for (const geometry of this.cones.values()) geometry.dispose();
    this.cube.dispose();
    this.sphere.dispose();
    this.axes.geometry.dispose();
    (this.axes.material as THREE.Material).dispose();
    this.grid?.geometry.dispose();
    (this.grid?.material as THREE.Material | undefined)?.dispose();
    this.setMarks(null);
    this.markMaterial.dispose();
    this.markLine.dispose();
    this.renderer.dispose();
  }

  // ── Sections ────────────────────────────────────────────────────────────────────

  /** Builds a section's objects from its groups, refilling the points it had. */
  private build(topic: string, version: string, groups: Group[]): void {
    const old = this.sections.get(topic);
    const pool = old?.pool ?? [];
    if (old) {
      for (const object of old.objects) this.content.remove(object);
      // A camera's next picture is the size of its last: its texture is filled again
      // rather than made anew, so the GPU's memory for it is kept.
      this.spare = old.built.pictures.splice(0);
      this.free(old.built);
    }
    this.built = emptyBuilt();
    this.pool = pool;
    this.poolUsed = 0;
    // A compared recording's section is drawn with the first's settings.
    const settings = this.config?.topics?.[settingsName(topic)] ?? {};
    const objects = groups.map((group) => {
      const object = this.group(group, settings);
      this.content.add(object);
      return object;
    });
    for (const left of this.spare.splice(0)) {
      left.texture.dispose();
      left.material.dispose();
    }
    // Points it had and no longer draws.
    for (const points of pool.splice(this.poolUsed)) {
      points.removeFromParent();
      points.geometry.dispose();
      (points.material as THREE.Material).dispose();
    }
    const held: Held = {
      version,
      groups,
      objects,
      built: this.built,
      look: lookOf(this.config?.topics?.[settingsName(topic)]),
      poses: old?.poses ?? new Float32Array(0),
      pool,
    };
    this.sections.set(topic, held);
    this.built = emptyBuilt();
    this.pool = [];
    // A compared recording's drawing is seen through, so the first's reads under it.
    if (isTwin(topic))
      for (const object of objects)
        object.traverse((part) => {
          const material = (part as THREE.Mesh).material;
          for (const m of Array.isArray(material) ? material : [material]) {
            if (!m) continue;
            m.userData.ownOpacity ??= m.opacity;
            m.transparent = true;
            m.opacity = m.userData.ownOpacity * TWIN_OPACITY;
          }
        });
    this.place(held);
  }

  /** Puts a section's objects where its poses say; one with no place is hidden. */
  private place(held: Held): void {
    const { objects, poses } = held;
    const count = Math.min(objects.length, poses.length / 7);
    for (let i = 0; i < count; i++) {
      const o = i * 7;
      const object = objects[i];
      if (Number.isNaN(poses[o])) {
        object.visible = false;
        continue;
      }
      object.visible = true;
      object.matrix.compose(
        POSITION.set(poses[o], poses[o + 1], poses[o + 2]),
        QUATERNION.set(poses[o + 3], poses[o + 4], poses[o + 5], poses[o + 6]),
        ONE,
      );
      object.matrixWorldNeedsUpdate = true;
    }
  }

  private drop(topic: string): void {
    const held = this.sections.get(topic);
    if (!held) return;
    for (const object of held.objects) this.content.remove(object);
    this.free(held.built);
    for (const points of held.pool) {
      points.geometry.dispose();
      (points.material as THREE.Material).dispose();
    }
    this.sections.delete(topic);
  }

  private free(built: Built): void {
    for (const g of built.geometries) g.dispose();
    for (const m of built.materials) m.dispose();
    for (const t of built.textures) t.dispose();
    for (const i of built.instanced) i.dispose();
    for (const p of built.pictures) {
      p.texture.dispose();
      p.material.dispose();
    }
  }

  private placeGrid(config: ThreeDConfig): void {
    const layer = gridLayer(config)?.layer;
    const shown = layer ? layer.visible !== false : true;
    const size = Math.max(1, Number(layer?.size) || 10);
    const divisions = Math.max(1, Math.round(Number(layer?.divisions) || 10));
    const key = `${size}|${divisions}`;
    if (key !== this.gridKey) {
      if (this.grid) {
        this.scene.remove(this.grid);
        this.grid.geometry.dispose();
        (this.grid.material as THREE.Material).dispose();
      }
      this.grid = new THREE.GridHelper(size, divisions, GRID_CENTRE, GRID);
      this.grid.rotation.x = Math.PI / 2;
      (this.grid.material as THREE.Material).depthWrite = false;
      this.grid.renderOrder = -1;
      this.scene.add(this.grid);
      this.gridKey = key;
    }
    if (!this.grid) return;
    this.grid.visible = shown;
    // In the fixed frame, under where the view is, on whole cells so it never slides.
    const cell = size / divisions;
    POSITION.setFromMatrixPosition(this.viewMatrix);
    this.grid.position.set(
      Math.round(POSITION.x / cell) * cell,
      Math.round(POSITION.y / cell) * cell,
      0,
    );
  }

  /** Writes every frame's axes into buffers kept between answers, refilled in place. */
  private placeAxes(config: ThreeDConfig): void {
    const frames = this.frames;
    const poses = this.framePoses;
    const count = Math.min(frames.length, poses.length / 7);
    this.axes.visible = axesVisible(config) && count > 0;
    if (!this.axes.visible) return;
    if (count > this.axesRoom) {
      // More frames than there is room for: buffers anew, with room to grow.
      this.axes.geometry.dispose();
      const room = Math.ceil(count * ROOM);
      const geometry = new THREE.BufferGeometry();
      const colours = new Float32Array(room * 18);
      const axisColours = AXIS_COLOURS.map((hex) => new THREE.Color(hex));
      for (let f = 0; f < room; f++) {
        for (let axis = 0; axis < 3; axis++) {
          const c = axisColours[axis];
          colours.set([c.r, c.g, c.b, c.r, c.g, c.b], (f * 3 + axis) * 6);
        }
      }
      geometry.setAttribute(
        "position",
        new THREE.BufferAttribute(new Float32Array(room * 18), 3).setUsage(
          THREE.DynamicDrawUsage,
        ),
      );
      geometry.setAttribute("color", new THREE.BufferAttribute(colours, 3));
      this.axes.geometry = geometry;
      this.axesRoom = room;
    }
    const attribute = this.axes.geometry.getAttribute(
      "position",
    ) as THREE.BufferAttribute;
    const positions = attribute.array as Float32Array;
    const length =
      AXIS_LENGTH * (Number(config.scene?.transforms?.axisScale) || 1);
    let n = 0;
    for (let f = 0; f < count; f++) {
      const o = f * 7;
      if (Number.isNaN(poses[o])) continue;
      if (!frameVisible(config, frames[f].name)) continue;
      POSITION.set(poses[o], poses[o + 1], poses[o + 2]);
      QUATERNION.set(poses[o + 3], poses[o + 4], poses[o + 5], poses[o + 6]);
      for (let axis = 0; axis < 3; axis++) {
        TIP.set(
          axis === 0 ? length : 0,
          axis === 1 ? length : 0,
          axis === 2 ? length : 0,
        )
          .applyQuaternion(QUATERNION)
          .add(POSITION);
        const at = (n * 3 + axis) * 6;
        positions[at] = POSITION.x;
        positions[at + 1] = POSITION.y;
        positions[at + 2] = POSITION.z;
        positions[at + 3] = TIP.x;
        positions[at + 4] = TIP.y;
        positions[at + 5] = TIP.z;
      }
      n++;
    }
    attribute.needsUpdate = true;
    this.axes.geometry.setDrawRange(0, n * 6);
  }

  private group(group: Group, settings: TopicConfig): THREE.Group {
    const object = new THREE.Group();
    object.matrixAutoUpdate = false;
    const [x, y, z, qx, qy, qz, qw] = group.pose;
    object.matrix.compose(
      POSITION.set(x, y, z),
      QUATERNION.set(qx, qy, qz, qw),
      ONE,
    );
    if (group.cubes) this.instances(object, group.cubes, "cube");
    if (group.spheres) this.instances(object, group.spheres, "sphere");
    if (group.cylinders) this.instances(object, group.cylinders, "cylinder");
    for (const lines of group.lines) object.add(this.lines(lines));
    for (const triangles of group.triangles)
      object.add(this.triangles(triangles));
    for (const points of group.points)
      object.add(this.points(points, settings));
    for (const text of group.texts) object.add(this.text(text));
    for (const model of group.models) {
      const drawn = this.model(model);
      if (drawn) object.add(drawn);
    }
    for (const grid of group.grids) object.add(this.grid2d(grid, settings));
    for (const picture of group.pictures) object.add(this.picture(picture));
    object.updateMatrixWorld(true);
    return object;
  }

  private cone(bottom: number, top: number): THREE.BufferGeometry {
    const key = `${bottom}|${top}`;
    let found = this.cones.get(key);
    if (!found) {
      found = new THREE.CylinderGeometry(top / 2, bottom / 2, 1, 24);
      // three's cylinder stands along y; ROS's along z.
      found.rotateX(Math.PI / 2);
      this.cones.set(key, found);
    }
    return found;
  }

  private instances(
    into: THREE.Object3D,
    instances: Instances,
    kind: "cube" | "sphere" | "cylinder",
  ): void {
    const { floats, bytes, count } = instances;
    const stride = INSTANCE_FLOATS.stride;
    // Cylinders and cones differ in their faces' sizes, each its own geometry.
    const subsets = new Map<string, number[]>();
    for (let i = 0; i < count; i++) {
      const at = i * stride;
      const key =
        kind === "cylinder"
          ? `${floats[at + INSTANCE_FLOATS.bottom]}|${floats[at + INSTANCE_FLOATS.top]}`
          : kind;
      let list = subsets.get(key);
      if (!list) {
        list = [];
        subsets.set(key, list);
      }
      list.push(i);
    }
    for (const [key, list] of subsets) {
      let geometry: THREE.BufferGeometry;
      if (kind === "cube") geometry = this.cube;
      else if (kind === "sphere") geometry = this.sphere;
      else {
        const [bottom, top] = key.split("|").map(Number);
        geometry = this.cone(bottom, top);
      }
      let alpha = 255;
      for (const i of list) {
        alpha = Math.min(
          alpha,
          bytes[(i * stride + INSTANCE_FLOATS.colour) * 4 + 3],
        );
      }
      const material = new THREE.MeshStandardMaterial({
        roughness: 0.85,
        metalness: 0,
        transparent: alpha < 255,
        opacity: alpha / 255,
      });
      this.built.materials.push(material);
      const mesh = new THREE.InstancedMesh(geometry, material, list.length);
      list.forEach((i, k) => {
        const at = i * stride;
        POSITION.set(floats[at], floats[at + 1], floats[at + 2]);
        QUATERNION.set(
          floats[at + 3],
          floats[at + 4],
          floats[at + 5],
          floats[at + 6],
        );
        SCALE.set(
          floats[at + 7] || 1e-6,
          floats[at + 8] || 1e-6,
          floats[at + 9] || 1e-6,
        );
        mesh.setMatrixAt(k, MATRIX.compose(POSITION, QUATERNION, SCALE));
        const c = (at + INSTANCE_FLOATS.colour) * 4;
        COLOUR.setRGB(
          bytes[c] / 255,
          bytes[c + 1] / 255,
          bytes[c + 2] / 255,
          THREE.SRGBColorSpace,
        );
        mesh.setColorAt(k, COLOUR);
      });
      mesh.instanceMatrix.needsUpdate = true;
      if (mesh.instanceColor) mesh.instanceColor.needsUpdate = true;
      mesh.computeBoundingSphere();
      this.built.instanced.push(mesh);
      into.add(mesh);
    }
  }

  private colourAttribute(
    geometry: THREE.BufferGeometry,
    colours: Uint8Array,
    perVertex: boolean,
    material: THREE.Material & { color: THREE.Color; vertexColors: boolean },
  ): void {
    if (perVertex) {
      geometry.setAttribute(
        "color",
        new THREE.BufferAttribute(colours, 4, true),
      );
      material.vertexColors = true;
      material.transparent = true;
    } else {
      material.color.setRGB(
        colours[0] / 255,
        colours[1] / 255,
        colours[2] / 255,
        THREE.SRGBColorSpace,
      );
      if (colours[3] < 255) {
        material.transparent = true;
        material.opacity = colours[3] / 255;
      }
    }
  }

  private lines(lines: Lines): THREE.Object3D {
    const geometry = new THREE.BufferGeometry();
    geometry.setAttribute(
      "position",
      new THREE.BufferAttribute(lines.positions, 3),
    );
    const material = new THREE.LineBasicMaterial();
    this.colourAttribute(
      geometry,
      lines.colours,
      lines.perVertexColours,
      material,
    );
    this.built.geometries.push(geometry);
    this.built.materials.push(material);
    switch (lines.kind) {
      case "loop":
        return new THREE.LineLoop(geometry, material);
      case "list":
        return new THREE.LineSegments(geometry, material);
      default:
        return new THREE.Line(geometry, material);
    }
  }

  private triangles(triangles: Triangles): THREE.Object3D {
    const geometry = new THREE.BufferGeometry();
    geometry.setAttribute(
      "position",
      new THREE.BufferAttribute(triangles.positions, 3),
    );
    geometry.computeVertexNormals();
    const material = new THREE.MeshBasicMaterial({ side: THREE.DoubleSide });
    this.colourAttribute(
      geometry,
      triangles.colours,
      triangles.perVertexColours,
      material,
    );
    this.built.geometries.push(geometry);
    this.built.materials.push(material);
    return new THREE.Mesh(geometry, material);
  }

  /**
   * A cloud's or scan's points, in a `THREE.Points` the section kept from its last
   * geometry when it has one: its buffers are refilled in place, so the GPU is sent the
   * new values without making buffers again, and made larger only when the points
   * outgrow them.
   */
  private points(points: Points, settings: TopicConfig): THREE.Object3D {
    const n = points.count;
    let drawn = this.pool[this.poolUsed];
    if (!drawn) {
      drawn = new THREE.Points(
        new THREE.BufferGeometry(),
        new THREE.PointsMaterial(),
      );
      drawn.frustumCulled = false;
      this.pool.push(drawn);
    }
    this.poolUsed++;
    let geometry = drawn.geometry;
    const room = geometry.getAttribute("position") as
      | THREE.BufferAttribute
      | undefined;
    if (!room || room.array.length < n * 3) {
      // Too small: buffers anew, with room to grow, as a new geometry so the old one's
      // GPU buffers are freed.
      geometry.dispose();
      geometry = new THREE.BufferGeometry();
      const size = Math.max(1, Math.ceil(n * ROOM));
      geometry.setAttribute(
        "position",
        new THREE.BufferAttribute(new Float32Array(size * 3), 3).setUsage(
          THREE.DynamicDrawUsage,
        ),
      );
      geometry.setAttribute(
        "color",
        new THREE.BufferAttribute(new Uint8Array(size * 4), 4, true).setUsage(
          THREE.DynamicDrawUsage,
        ),
      );
      drawn.geometry = geometry;
    }
    const positions = geometry.getAttribute(
      "position",
    ) as THREE.BufferAttribute;
    (positions.array as Float32Array).set(points.positions);
    positions.clearUpdateRanges();
    positions.addUpdateRange(0, n * 3);
    positions.needsUpdate = true;
    geometry.setDrawRange(0, n);

    const material = drawn.material as THREE.PointsMaterial;
    const metres = points.size > 0;
    material.size = metres
      ? points.size
      : Math.max(1, Number(settings.pointSize) || DEFAULT_POINT_SIZE);
    material.sizeAttenuation = metres;
    const colourBytes = geometry.getAttribute("color") as THREE.BufferAttribute;
    const colours = (colourBytes.array as Uint8Array).subarray(0, n * 4);
    let vertexColours = true;
    if (points.rgba) {
      colours.set(points.rgba);
    } else if (points.values && settings.colorMode !== "flat") {
      const min =
        typeof settings.minValue === "number" ? settings.minValue : points.min;
      const max =
        typeof settings.maxValue === "number" ? settings.maxValue : points.max;
      const lut =
        settings.colorMode === "gradient"
          ? table({
              kind: "gradient",
              from: parseHex(settings.gradient?.[0], [0, 0, 255, 255]),
              to: parseHex(settings.gradient?.[1], [255, 0, 0, 255]),
            })
          : table({
              kind: "map",
              map: settings.colorMap === "rainbow" ? "rainbow" : "turbo",
            });
      colourValues(points.values, min, max, lut, colours);
    } else {
      vertexColours = false;
      const [r, g, b, a] = parseHex(settings.flatColor, FLAT_DEFAULT);
      material.color.setRGB(r / 255, g / 255, b / 255, THREE.SRGBColorSpace);
      material.opacity = a / 255;
    }
    if (vertexColours) {
      material.color.setRGB(1, 1, 1);
      material.opacity = 1;
      colourBytes.clearUpdateRanges();
      colourBytes.addUpdateRange(0, n * 4);
      colourBytes.needsUpdate = true;
    }
    const transparent = vertexColours || material.opacity < 1;
    if (
      material.vertexColors !== vertexColours ||
      material.transparent !== transparent
    ) {
      material.vertexColors = vertexColours;
      material.transparent = transparent;
      material.needsUpdate = true;
    }
    return drawn;
  }

  private text(text: Text): THREE.Object3D {
    const canvas = document.createElement("canvas");
    const context = canvas.getContext("2d");
    const font = 48;
    const words = text.text || " ";
    if (context) {
      context.font = `500 ${font}px Inter, sans-serif`;
      canvas.width = Math.ceil(context.measureText(words).width) + 8;
      canvas.height = font + 16;
      context.font = `500 ${font}px Inter, sans-serif`;
      context.textBaseline = "middle";
      const [r, g, b, a] = text.colour;
      context.fillStyle = `rgba(${r},${g},${b},${a / 255})`;
      context.fillText(words, 4, canvas.height / 2);
    }
    const texture = new THREE.CanvasTexture(canvas);
    texture.colorSpace = THREE.SRGBColorSpace;
    const material = new THREE.SpriteMaterial({
      map: texture,
      transparent: true,
      sizeAttenuation: !text.scaleInvariant,
    });
    this.built.textures.push(texture);
    this.built.materials.push(material);
    const sprite = new THREE.Sprite(material);
    sprite.position.set(...text.position);
    // A size in pixels is drawn at that share of the view's height.
    const height = text.scaleInvariant
      ? text.size / Math.max(1, this.canvas.clientHeight)
      : text.size;
    sprite.scale.set((height * canvas.width) / canvas.height, height, 1);
    return sprite;
  }

  private tint(colour: [number, number, number, number]): THREE.Material {
    const key = colour.join(",");
    let found = this.tints.get(key);
    if (!found) {
      const [r, g, b, a] = colour;
      found = new THREE.MeshStandardMaterial({
        color: new THREE.Color().setRGB(
          r / 255,
          g / 255,
          b / 255,
          THREE.SRGBColorSpace,
        ),
        roughness: 0.85,
        metalness: 0,
        transparent: a < 255,
        opacity: a / 255,
      });
      this.tints.set(key, found);
    }
    return found;
  }

  private model(model: Model): THREE.Object3D | null {
    if (model.url === "") return null;
    const loaded = this.meshes.get(model.url);
    if (loaded.state !== "ready") return null;
    const object = loaded.object.clone();
    if (!model.ownColours || !loaded.ownMaterials) {
      const material = model.ownColours
        ? this.tint([
            (MESH_GREY >> 16) & 255,
            (MESH_GREY >> 8) & 255,
            MESH_GREY & 255,
            255,
          ])
        : this.tint(model.colour);
      object.traverse((child) => {
        if ((child as THREE.Mesh).isMesh)
          (child as THREE.Mesh).material = material;
      });
    }
    const holder = new THREE.Group();
    holder.position.set(...model.position);
    holder.quaternion.set(...model.orientation);
    holder.scale.set(...model.scale);
    holder.add(object);
    return holder;
  }

  /** A camera's picture, stretched over the surface its calibration places it on. */
  private picture(picture: Picture): THREE.Object3D {
    const { uvs, index } = pictureMesh(picture.columns, picture.rows);
    const geometry = new THREE.BufferGeometry();
    geometry.setAttribute(
      "position",
      new THREE.BufferAttribute(picture.positions, 3),
    );
    geometry.setAttribute("uv", new THREE.BufferAttribute(uvs, 2));
    geometry.setIndex(new THREE.BufferAttribute(index, 1));
    this.built.geometries.push(geometry);
    const { width, height, pixels } = picture;
    const at = this.spare.findIndex(
      (p) =>
        p.texture.image.width === width && p.texture.image.height === height,
    );
    let look: PictureLook;
    if (at >= 0) {
      [look] = this.spare.splice(at, 1);
      // A view onto the answer: uploaded as it arrived, row 0 at the top.
      look.texture.image = { data: pixels, width, height };
      look.texture.needsUpdate = true;
    } else {
      const texture = new THREE.DataTexture(pixels, width, height);
      texture.colorSpace = THREE.SRGBColorSpace;
      texture.magFilter = THREE.LinearFilter;
      texture.minFilter = THREE.LinearFilter;
      texture.generateMipmaps = false;
      texture.needsUpdate = true;
      const material = new THREE.MeshBasicMaterial({
        map: texture,
        side: THREE.DoubleSide,
      });
      look = { texture, material };
    }
    const [r, g, b, a] = picture.tint;
    look.material.color.setRGB(r / 255, g / 255, b / 255, THREE.SRGBColorSpace);
    if (look.material.transparent !== a < 255) {
      look.material.transparent = a < 255;
      look.material.needsUpdate = true;
    }
    look.material.opacity = a / 255;
    this.built.pictures.push(look);
    return new THREE.Mesh(geometry, look.material);
  }

  private grid2d(grid: Grid, settings: TopicConfig): THREE.Object3D {
    const { width, height, cells } = grid;
    const rgba = new Uint8Array(width * height * 4);
    if (cells.format === "occupancy") {
      for (let i = 0; i < width * height; i++) {
        const v = cells.values[i] * 4;
        rgba[i * 4] = cells.palette[v];
        rgba[i * 4 + 1] = cells.palette[v + 1];
        rgba[i * 4 + 2] = cells.palette[v + 2];
        rgba[i * 4 + 3] = cells.palette[v + 3];
      }
    } else if (cells.format === "values") {
      const lut = table({
        kind: "map",
        map: settings.colorMap === "rainbow" ? "rainbow" : "turbo",
      });
      colourValues(cells.values, cells.min, cells.max, lut, rgba);
    } else if (cells.format === "rgba") {
      rgba.set(cells.rgba.subarray(0, rgba.length));
    } else {
      const flat: Rgba = parseHex(settings.flatColor, FLAT_DEFAULT);
      for (let i = 0; i < width * height; i++) rgba.set(flat, i * 4);
    }
    const texture = new THREE.DataTexture(rgba, width, height);
    texture.colorSpace = THREE.SRGBColorSpace;
    texture.magFilter = THREE.NearestFilter;
    texture.needsUpdate = true;
    const w = width * grid.cellSize[0];
    const h = height * grid.cellSize[1];
    const geometry = new THREE.PlaneGeometry(w, h);
    // Row 0 starts at the grid's origin and runs along +x; the plane is centred.
    geometry.translate(
      w / 2 + grid.x * grid.cellSize[0],
      h / 2 + grid.y * grid.cellSize[1],
      0,
    );
    const material = new THREE.MeshBasicMaterial({
      map: texture,
      transparent: true,
      side: THREE.DoubleSide,
      depthWrite: false,
    });
    this.built.textures.push(texture);
    this.built.geometries.push(geometry);
    this.built.materials.push(material);
    const mesh = new THREE.Mesh(geometry, material);
    mesh.renderOrder = -0.5;
    return mesh;
  }
}
