/**
 * Draws a placed scene with three.js on WebGL2: a light grid on the ground, every
 * frame's axes, each shape in grey, what is selected in indigo, the line of a
 * measurement and the transform gizmo. It only draws and picks. Where things are comes
 * from `placeScene`, where the eye is from `view.ts`, and what is selected, hidden or
 * measured from the page, by the ids of the World tree (`lib/scene/world-tree.ts`).
 *
 * Drawing happens only when asked, so a scene that is not changing costs nothing.
 * Every frame's axes are one buffer drawn at once, whatever the number of frames.
 */

import * as THREE from "three";
import type {
  PlacedGeometry,
  PlacedScene,
  Shape,
} from "@/lib/scene/frame-system";
import type { Ray } from "@/lib/scene/gizmo";
import { rotate, type Vector } from "@/lib/scene/pose";
import { type MeshPart, partColour } from "@/lib/scene/robot-meshes";
import { type Bounds, eyeOf, type Orbit } from "@/lib/scene/view";
import { frameId, geometryIds, layerId } from "@/lib/scene/world-tree";
import { placementMatrix } from "./layer";

/** Shapes in light grey; selected ones in indigo. Colour is kept for meaning. */
const SHAPE = 0xd4d4d8; // zinc-300
const SHAPE_EDGE = 0xa1a1aa; // zinc-400
const SELECTED = 0x818cf8; // indigo-400
const SELECTED_EDGE = 0x4f46e5; // indigo-600
const GRID = 0xe4e4e7; // zinc-200
const GRID_AXES = 0xd4d4d8; // zinc-300
/** A measurement is drawn in indigo, as what is selected is. */
const MEASURE = 0x4f46e5; // indigo-600
/** x, y and z, in the colours every robotics tool gives them, a little muted. */
export const AXIS_COLOURS = [0xef4444, 0x16a34a, 0x3b82f6];

/** The field of view, in degrees, top to bottom. */
export const FOV = 40;

/** One grid square, in millimetres. */
const GRID_STEP = 100;

/** Reused every frame rather than made anew, as the drawing loop runs 60 times a second. */
const POINT = new THREE.Vector3();
const POINTER = new THREE.Vector2();
const BOX = new THREE.Box3();
const PART = new THREE.Box3();

interface Drawn {
  /** The id the World tree knows it by: its frame's for a frame's own shape. */
  id: string;
  frame: string;
  mesh: THREE.Mesh;
  edges: THREE.LineSegments | null;
  /** Its material while not selected: grey, or its part's shade for a robot's mesh. */
  base: THREE.Material;
  /** Drawn from its maker's mesh, from where its link starts, rather than its shape. */
  real: boolean;
}

/** No link has a maker's mesh. */
const NO_MESHES = (): MeshPart | null => null;

/** Something a layer drew, by the id the World tree knows it by. */
export interface PickableEntry {
  id: string;
  object: THREE.Object3D;
}

export class SceneRenderer {
  private readonly renderer: THREE.WebGLRenderer;
  private readonly scene = new THREE.Scene();
  private readonly camera = new THREE.PerspectiveCamera(FOV, 1, 1, 500_000);
  private readonly shapes = new THREE.Group();
  /** Invisible balls at each frame's origin, so a frame with no shape can be picked. */
  private readonly handles = new THREE.Group();
  /** The groups layers draw into. */
  readonly layers = new THREE.Group();
  /** What the page adds on top of the scene, such as the gizmo. */
  readonly overlay = new THREE.Group();
  private grid: THREE.GridHelper | null = null;
  private gridShown = true;
  private gridSize = 0;
  private readonly drawn = new Map<string, Drawn>();
  private readonly handleOf = new Map<string, THREE.Mesh>();
  // Faces are pushed a little back in depth, so a box's edges, which lie exactly on
  // its faces, are drawn over them instead of flickering in and out.
  private readonly shapeMaterial = new THREE.MeshStandardMaterial({
    color: SHAPE,
    roughness: 0.9,
    metalness: 0,
    polygonOffset: true,
    polygonOffsetFactor: 1,
    polygonOffsetUnits: 1,
  });
  private readonly selectedMaterial = new THREE.MeshStandardMaterial({
    color: SELECTED,
    roughness: 0.8,
    metalness: 0,
    polygonOffset: true,
    polygonOffsetFactor: 1,
    polygonOffsetUnits: 1,
  });
  private readonly edgeMaterial = new THREE.LineBasicMaterial({
    color: SHAPE_EDGE,
  });
  private readonly selectedEdgeMaterial = new THREE.LineBasicMaterial({
    color: SELECTED_EDGE,
  });
  private readonly handleMaterial = new THREE.MeshBasicMaterial({
    visible: false,
  });
  private readonly handleGeometry = new THREE.SphereGeometry(1, 8, 6);
  /** Every frame's axes, written into one buffer each time the scene is placed. */
  private readonly axes: THREE.LineSegments;
  private axesPositions = new Float32Array(0);
  private readonly axesMaterial = new THREE.LineBasicMaterial({
    vertexColors: true,
  });
  /** The line between two things measured, and a dot at each end. */
  private readonly measureLine: THREE.Line;
  private readonly measureEnds: THREE.Points;
  /** A box drawn round a layer's thing while it is selected. */
  private readonly entryBox = new THREE.Box3Helper(
    new THREE.Box3(),
    new THREE.Color(SELECTED_EDGE),
  );
  private readonly raycaster = new THREE.Raycaster();
  private selected = new Set<string>();
  private hidden: (id: string) => boolean = () => false;
  private entries: PickableEntry[] = [];
  /** A layer's thing selected, to draw a box round. */
  private selectedEntry: THREE.Object3D | null = null;
  private axisLength = 60;
  /** A maker's mesh for a frame's link, where the app has one. */
  private meshFor: (frame: string, link: string) => MeshPart | null = NO_MESHES;
  /** Materials for robots' meshes, one per shade, made as needed. */
  private readonly partMaterials = new Map<number, THREE.Material>();
  /** The scene last placed, to draw again when meshes arrive. */
  private lastPlaced: PlacedScene | null = null;

  constructor(private readonly canvas: HTMLCanvasElement) {
    const ratio = Math.min(window.devicePixelRatio, 2);
    this.renderer = new THREE.WebGLRenderer({
      canvas,
      // Two device pixels to a CSS pixel already smooth an edge; multisampling on top
      // of that costs the GPU a great deal more for a whole page of scene, with
      // millions of points, and is kept for coarser screens.
      antialias: ratio < 2,
      powerPreference: "high-performance",
    });
    this.renderer.setPixelRatio(ratio);
    this.renderer.setClearColor(0xffffff, 1);
    this.camera.up.set(0, 0, 1);

    const axesGeometry = new THREE.BufferGeometry();
    axesGeometry.setAttribute(
      "position",
      new THREE.BufferAttribute(new Float32Array(0), 3),
    );
    this.axes = new THREE.LineSegments(axesGeometry, this.axesMaterial);
    // Rewritten whenever the scene moves; working out its bounds to cull it is not
    // worth it.
    this.axes.frustumCulled = false;

    const measured = new THREE.BufferGeometry();
    measured.setAttribute(
      "position",
      new THREE.BufferAttribute(new Float32Array(6), 3),
    );
    const onTop = { color: MEASURE, depthTest: false, transparent: true };
    this.measureLine = new THREE.Line(
      measured,
      new THREE.LineBasicMaterial(onTop),
    );
    this.measureEnds = new THREE.Points(
      measured,
      new THREE.PointsMaterial({ ...onTop, size: 7, sizeAttenuation: false }),
    );
    for (const part of [this.measureLine, this.measureEnds, this.entryBox]) {
      part.visible = false;
      part.frustumCulled = false;
      part.renderOrder = 10;
    }
    (this.entryBox.material as THREE.Material).depthTest = false;
    (this.entryBox.material as THREE.Material).transparent = true;
    this.overlay.renderOrder = 20;

    this.scene.add(
      this.shapes,
      this.axes,
      this.handles,
      this.layers,
      this.measureLine,
      this.measureEnds,
      this.entryBox,
      this.overlay,
    );
    // Soft light from above and a little from the front, so shapes read as shapes
    // without shadows or shine.
    this.scene.add(new THREE.HemisphereLight(0xffffff, 0xe4e4e7, 2.2));
    const sun = new THREE.DirectionalLight(0xffffff, 1.2);
    sun.position.set(-0.4, -0.6, 1);
    this.scene.add(sun);
  }

  /** Matches the drawing buffer to the canvas's size on the page. Says whether it changed. */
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

  /** Width over height of what is drawn. */
  get aspect(): number {
    return this.camera.aspect;
  }

  /** Where the eye is, in the world. */
  get eye(): Vector {
    const p = this.camera.position;
    return [p.x, p.y, p.z];
  }

  /** The height of the view, in CSS pixels. */
  get height(): number {
    return this.canvas.clientHeight;
  }

  /** Sizes the grid and the frames' axes to the scene within `bounds`. */
  fit(bounds: Bounds | null): void {
    const extent = bounds
      ? Math.max(
          Math.abs(bounds.min[0]),
          Math.abs(bounds.max[0]),
          Math.abs(bounds.min[1]),
          Math.abs(bounds.max[1]),
        )
      : 500;
    // Whole metres each way, at least one, and a little room beyond the furthest part.
    const size = Math.max(2000, Math.ceil((extent * 2.4) / 1000) * 1000);
    if (size !== this.gridSize) {
      if (this.grid) {
        this.scene.remove(this.grid);
        this.grid.geometry.dispose();
        (this.grid.material as THREE.Material).dispose();
      }
      this.grid = new THREE.GridHelper(size, size / GRID_STEP, GRID_AXES, GRID);
      // Three's grid lies in x and z; viam's ground is x and y.
      this.grid.rotation.x = Math.PI / 2;
      // Parts rest on the ground, so their faces lie where the grid does. Drawn first
      // and leaving no depth behind, the grid shows only where nothing covers it,
      // instead of flickering through a table's top.
      const lines = this.grid.material as THREE.Material;
      lines.depthWrite = false;
      this.grid.renderOrder = -1;
      this.grid.visible = this.gridShown;
      this.scene.add(this.grid);
      this.gridSize = size;
    }
    const radius = bounds
      ? Math.hypot(
          bounds.max[0] - bounds.min[0],
          bounds.max[1] - bounds.min[1],
          bounds.max[2] - bounds.min[2],
        ) / 2
      : 500;
    this.axisLength = Math.min(Math.max(radius * 0.08, 30), 250);
  }

  /** Shows or hides the grid on the ground. */
  setGrid(shown: boolean): void {
    this.gridShown = shown;
    if (this.grid) this.grid.visible = shown;
  }

  /** Shows or hides every frame's axes. */
  setAxes(shown: boolean): void {
    this.axes.visible = shown;
  }

  /**
   * Draws each link `meshFor` has a maker's mesh for with that mesh, in place of its
   * shape; every other link as before. The shape is still what is picked as the link.
   */
  setMeshes(
    meshFor: (frame: string, link: string) => MeshPart | null = NO_MESHES,
  ): void {
    this.meshFor = meshFor;
    if (this.lastPlaced) this.setScene(this.lastPlaced);
  }

  /** Puts every frame and shape where `placed` says, adding and removing as needed. */
  setScene(placed: PlacedScene): void {
    this.lastPlaced = placed;
    const seen = new Set<string>();
    const ids = geometryIds(placed.geometries);
    placed.geometries.forEach((geometry, i) => {
      const part =
        geometry.link === null
          ? null
          : this.meshFor(geometry.frame, geometry.link);
      // The id says which shape; its kind makes a reshaped one a new mesh.
      const key = `${ids[i]}|${part ? "real" : shapeKey(geometry.shape)}`;
      seen.add(key);
      let drawn = this.drawn.get(key);
      if (!drawn) {
        // A frame's own shape is listed and picked as the frame itself.
        const id = geometry.link === null ? frameId(geometry.frame) : ids[i];
        const made = this.make(key, id, geometry, part);
        if (!made) return;
        drawn = made;
      }
      placementMatrix(
        drawn.real ? geometry.start : geometry.world,
        drawn.mesh.matrix,
      );
      drawn.mesh.matrixWorldNeedsUpdate = true;
      if (drawn.edges) {
        drawn.edges.matrix.copy(drawn.mesh.matrix);
        drawn.edges.matrixWorldNeedsUpdate = true;
      }
    });
    for (const [key, drawn] of this.drawn) {
      if (seen.has(key)) continue;
      this.shapes.remove(drawn.mesh);
      drawn.mesh.geometry.dispose();
      if (drawn.edges) {
        this.shapes.remove(drawn.edges);
        drawn.edges.geometry.dispose();
      }
      this.drawn.delete(key);
    }

    // Every frame's axes, written into the one buffer: three lines from its origin.
    const needed = placed.frames.length * 18;
    if (this.axesPositions.length !== needed) {
      this.axesPositions = new Float32Array(needed);
      const colours = new Float32Array(needed);
      for (let f = 0; f < placed.frames.length; f++) {
        AXIS_COLOURS.forEach((hex, axis) => {
          const colour = new THREE.Color(hex);
          for (const end of [0, 1]) {
            colours.set(
              [colour.r, colour.g, colour.b],
              f * 18 + (axis * 2 + end) * 3,
            );
          }
        });
      }
      const geometry = this.axes.geometry;
      geometry.setAttribute(
        "position",
        new THREE.BufferAttribute(this.axesPositions, 3).setUsage(
          THREE.DynamicDrawUsage,
        ),
      );
      geometry.setAttribute("color", new THREE.BufferAttribute(colours, 3));
    }
    let written = 0;
    const frames = new Set<string>();
    for (const frame of placed.frames) {
      frames.add(frame.name);
      const w = frame.world;
      if (!this.hidden(frameId(frame.name))) {
        for (let axis = 0; axis < 3; axis++) {
          const unit: Vector = [
            axis === 0 ? 1 : 0,
            axis === 1 ? 1 : 0,
            axis === 2 ? 1 : 0,
          ];
          const [dx, dy, dz] = rotate(w.rotation, unit);
          this.axesPositions.set(
            [
              w.x,
              w.y,
              w.z,
              w.x + dx * this.axisLength,
              w.y + dy * this.axisLength,
              w.z + dz * this.axisLength,
            ],
            written * 18 + axis * 6,
          );
        }
        // Colours were written in frame order, and every frame's are the same.
        written += 1;
      }
      let handle = this.handleOf.get(frame.name);
      if (!handle) {
        handle = new THREE.Mesh(this.handleGeometry, this.handleMaterial);
        handle.matrixAutoUpdate = false;
        handle.userData.id = frameId(frame.name);
        this.handles.add(handle);
        this.handleOf.set(frame.name, handle);
      }
      placementMatrix(w, handle.matrix);
      const size = this.axisLength * 0.35;
      handle.matrix.scale(POINT.set(size, size, size));
      handle.matrixWorldNeedsUpdate = true;
    }
    const position = this.axes.geometry.getAttribute(
      "position",
    ) as THREE.BufferAttribute;
    position.needsUpdate = true;
    this.axes.geometry.setDrawRange(0, written * 6);
    for (const [name, handle] of this.handleOf) {
      if (frames.has(name)) continue;
      this.handles.remove(handle);
      this.handleOf.delete(name);
    }
    this.paint();
  }

  /** Shows what has these ids as selected: a frame with its shapes, or one shape. */
  setSelected(ids: readonly string[]): void {
    this.selected = new Set(ids);
    this.paint();
  }

  /** Hides from the view whatever `hidden` says of its id. */
  setHidden(hidden: (id: string) => boolean): void {
    this.hidden = hidden;
    this.paint();
  }

  /**
   * What layers drew, by id, to pick, hide and show selected. A layer's thing selected
   * gets a box drawn round it.
   */
  setEntries(entries: PickableEntry[]): void {
    this.entries = entries;
    this.selectedEntry =
      entries.find((entry) => this.selected.has(entry.id))?.object ?? null;
  }

  /** Draws the line of a measurement between `a` and `b`, or takes it away. */
  setMeasure(a: Vector | null, b: Vector | null): void {
    const shown = a !== null && b !== null;
    this.measureLine.visible = shown;
    this.measureEnds.visible = a !== null;
    const position = this.measureLine.geometry.getAttribute(
      "position",
    ) as THREE.BufferAttribute;
    const from = a ?? [0, 0, 0];
    const to = b ?? from;
    position.setXYZ(0, from[0], from[1], from[2]);
    position.setXYZ(1, to[0], to[1], to[2]);
    position.needsUpdate = true;
    this.measureEnds.geometry.setDrawRange(0, shown ? 2 : 1);
  }

  /** Puts the eye where `orbit` says. */
  setOrbit(orbit: Orbit): void {
    const [x, y, z] = eyeOf(orbit);
    this.camera.position.set(x, y, z);
    this.camera.lookAt(orbit.target[0], orbit.target[1], orbit.target[2]);
    // Near and far follow the distance, so depth stays precise close up and far away.
    this.camera.near = Math.max(orbit.distance / 1000, 0.5);
    this.camera.far = orbit.distance * 100 + this.gridSize * 4;
    this.camera.updateProjectionMatrix();
    this.camera.updateMatrixWorld();
  }

  /** Draws the scene now, and gives how long the CPU took, in milliseconds. */
  render(): number {
    const started = performance.now();
    this.draw();
    return performance.now() - started;
  }

  /**
   * Draws the scene and waits for the GPU to finish, by reading one pixel back, so
   * the time is the whole cost of a frame. Only for measuring: it stalls the page.
   */
  renderTimed(): number {
    const started = performance.now();
    this.draw();
    const gl = this.renderer.getContext();
    gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array(4));
    return performance.now() - started;
  }

  /**
   * The ray from the eye through the point `x`, `y` in CSS pixels from the canvas's
   * corner, in the world.
   */
  rayAt(x: number, y: number): Ray {
    const width = this.canvas.clientWidth || 1;
    const height = this.canvas.clientHeight || 1;
    this.raycaster.setFromCamera(
      POINTER.set((x / width) * 2 - 1, -(y / height) * 2 + 1),
      this.camera,
    );
    const { origin, direction } = this.raycaster.ray;
    return {
      origin: [origin.x, origin.y, origin.z],
      direction: [direction.x, direction.y, direction.z],
    };
  }

  /**
   * The id of what is under the point `x`, `y` in CSS pixels from the canvas's corner:
   * a shape, a frame's origin, or a solid thing a layer drew. Points and lines are not
   * picked here: a cloud of millions would take longer than a frame to search; they
   * are picked in the World tree.
   */
  pick(x: number, y: number): string | null {
    const width = this.canvas.clientWidth;
    const height = this.canvas.clientHeight;
    if (width === 0 || height === 0) return null;
    this.raycaster.setFromCamera(
      POINTER.set((x / width) * 2 - 1, -(y / height) * 2 + 1),
      this.camera,
    );
    const candidates: THREE.Object3D[] = [];
    const idOf = new Map<THREE.Object3D, string>();
    for (const drawn of this.drawn.values()) {
      if (drawn.mesh.visible) {
        candidates.push(drawn.mesh);
        idOf.set(drawn.mesh, drawn.id);
      }
    }
    for (const handle of this.handles.children) {
      const id = handle.userData.id;
      if (typeof id === "string" && !this.hidden(id)) {
        candidates.push(handle);
        idOf.set(handle, id);
      }
    }
    for (const entry of this.entries) {
      if (this.hidden(entry.id) || !shownInScene(entry.object)) continue;
      entry.object.traverseVisible((part) => {
        if (part instanceof THREE.Mesh) {
          candidates.push(part);
          idOf.set(part, entry.id);
        }
      });
    }
    const hits = this.raycaster.intersectObjects(candidates, false);
    for (const hit of hits) {
      const id = idOf.get(hit.object);
      if (id !== undefined) return id;
    }
    return null;
  }

  /**
   * Where the world point `at` is on the canvas, in CSS pixels from its top left, or
   * null when it is behind the eye.
   */
  project(at: Vector): { x: number; y: number } | null {
    const point = POINT.set(at[0], at[1], at[2]).project(this.camera);
    if (point.z > 1 || point.z < -1) return null;
    return {
      x: ((point.x + 1) / 2) * this.canvas.clientWidth,
      y: ((1 - point.y) / 2) * this.canvas.clientHeight,
    };
  }

  /** How many draw calls the last frame took, for measuring. */
  get drawCalls(): number {
    return this.renderer.info.render.calls;
  }

  dispose(): void {
    for (const drawn of this.drawn.values()) {
      drawn.mesh.geometry.dispose();
      drawn.edges?.geometry.dispose();
    }
    this.axes.geometry.dispose();
    this.handleGeometry.dispose();
    this.measureLine.geometry.dispose();
    this.entryBox.geometry.dispose();
    if (this.grid) {
      this.grid.geometry.dispose();
      (this.grid.material as THREE.Material).dispose();
    }
    for (const material of [
      this.shapeMaterial,
      this.selectedMaterial,
      this.edgeMaterial,
      this.selectedEdgeMaterial,
      this.handleMaterial,
      this.axesMaterial,
      this.measureLine.material as THREE.Material,
      this.measureEnds.material as THREE.Material,
      this.entryBox.material as THREE.Material,
      ...this.partMaterials.values(),
    ]) {
      material.dispose();
    }
    this.renderer.dispose();
    this.renderer.forceContextLoss();
  }

  /**
   * Draws, with every hidden thing of a layer's left out for this frame only: layers
   * set their things' `visible` as they like, and the next frame they are as they
   * left them.
   */
  private draw(): void {
    const putBack: THREE.Object3D[] = [];
    for (const entry of this.entries) {
      if (entry.object.visible && this.hidden(entry.id)) {
        entry.object.visible = false;
        putBack.push(entry.object);
      }
    }
    for (const group of this.layers.children) {
      if (group.visible && this.hidden(layerId(group.name))) {
        group.visible = false;
        putBack.push(group);
      }
    }
    this.boxSelectedEntry();
    this.renderer.render(this.scene, this.camera);
    for (const object of putBack) object.visible = true;
  }

  /** Fits the box round a layer's selected thing to where it is now. */
  private boxSelectedEntry(): void {
    const object = this.selectedEntry;
    let shown = false;
    if (object && shownInScene(object)) {
      object.updateWorldMatrix(true, true);
      BOX.makeEmpty();
      object.traverseVisible((part) => {
        // A cloud's bounds would take a pass over all its points; it is not boxed.
        if (
          !(part instanceof THREE.Mesh || part instanceof THREE.Line) ||
          part instanceof THREE.Points
        )
          return;
        const geometry = part.geometry as THREE.BufferGeometry;
        if (!geometry.boundingBox) geometry.computeBoundingBox();
        if (!geometry.boundingBox) return;
        BOX.union(
          PART.copy(geometry.boundingBox).applyMatrix4(part.matrixWorld),
        );
      });
      shown = !BOX.isEmpty();
      if (shown) this.entryBox.box.copy(BOX).expandByScalar(4);
    }
    this.entryBox.visible = shown;
  }

  private make(
    key: string,
    id: string,
    geometry: PlacedGeometry,
    part: MeshPart | null,
  ): Drawn | null {
    const shape = part ? partGeometry(part) : shapeGeometry(geometry.shape);
    if (!shape) return null;
    const base = part ? this.partMaterial(part.shade) : this.shapeMaterial;
    const mesh = new THREE.Mesh(shape, base);
    mesh.matrixAutoUpdate = false;
    this.shapes.add(mesh);
    // Boxes get their edges drawn, so a flat face reads against white; round shapes
    // and robots' meshes read by their shading alone.
    let edges: THREE.LineSegments | null = null;
    if (!part && geometry.shape.kind === "box") {
      edges = new THREE.LineSegments(
        new THREE.EdgesGeometry(shape),
        this.edgeMaterial,
      );
      edges.matrixAutoUpdate = false;
      this.shapes.add(edges);
    }
    const drawn = {
      id,
      frame: geometry.frame,
      mesh,
      edges,
      base,
      real: part !== null,
    };
    this.drawn.set(key, drawn);
    return drawn;
  }

  /** The material for a robot's part of `shade`, faceted so a simplified mesh reads. */
  private partMaterial(shade: number): THREE.Material {
    const colour = partColour(shade);
    let material = this.partMaterials.get(colour);
    if (!material) {
      material = new THREE.MeshStandardMaterial({
        color: colour,
        roughness: 0.85,
        metalness: 0,
        flatShading: true,
      });
      this.partMaterials.set(colour, material);
    }
    return material;
  }

  /** Colours and hides each shape for what is selected and hidden now. */
  private paint(): void {
    for (const drawn of this.drawn.values()) {
      const on =
        this.selected.has(drawn.id) || this.selected.has(frameId(drawn.frame));
      const shown = !this.hidden(drawn.id);
      drawn.mesh.visible = shown;
      drawn.mesh.material = on ? this.selectedMaterial : drawn.base;
      if (drawn.edges) {
        drawn.edges.visible = shown;
        drawn.edges.material = on
          ? this.selectedEdgeMaterial
          : this.edgeMaterial;
      }
    }
    this.selectedEntry =
      this.entries.find((entry) => this.selected.has(entry.id))?.object ?? null;
  }
}

/** Whether `object` and everything it hangs in are shown. */
function shownInScene(object: THREE.Object3D): boolean {
  let at: THREE.Object3D | null = object;
  while (at) {
    if (!at.visible) return false;
    at = at.parent;
  }
  return true;
}

/** What makes two shapes drawable by the same geometry. */
function shapeKey(shape: Shape): string {
  switch (shape.kind) {
    case "box":
      return `box:${shape.x}:${shape.y}:${shape.z}`;
    case "sphere":
      return `sphere:${shape.radius}`;
    case "capsule":
      return `capsule:${shape.radius}:${shape.length}`;
    default:
      return shape.kind;
  }
}

/**
 * A shape's geometry, centred on its origin, long axis along z, as viam lays shapes
 * out; none for a mesh or points. Layers draw shapes with it too.
 */
export function shapeGeometry(shape: Shape): THREE.BufferGeometry | null {
  switch (shape.kind) {
    case "box":
      return new THREE.BoxGeometry(shape.x, shape.y, shape.z);
    case "sphere":
      return new THREE.SphereGeometry(shape.radius, 32, 16);
    case "capsule": {
      // Viam's length is end to end; three's is the straight part between the ends.
      const capsule = new THREE.CapsuleGeometry(
        shape.radius,
        Math.max(shape.length - 2 * shape.radius, 0),
        8,
        24,
      );
      // Three's capsule runs along y; viam's along z.
      capsule.rotateX(Math.PI / 2);
      return capsule;
    }
    default:
      return null;
  }
}

/** A robot's part as three.js geometry, in its link's frame. */
function partGeometry(part: MeshPart): THREE.BufferGeometry {
  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute(
    "position",
    new THREE.BufferAttribute(part.positions, 3),
  );
  geometry.setIndex(new THREE.BufferAttribute(part.indices, 1));
  geometry.computeVertexNormals();
  return geometry;
}
