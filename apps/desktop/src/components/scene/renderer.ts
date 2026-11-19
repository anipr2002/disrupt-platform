/**
 * Draws a placed scene with three.js on WebGL2: a light grid on the ground, each frame
 * as small axes, each shape in grey, what is selected in indigo. It only draws. Where
 * things are comes from `placeScene`, where the eye is from `view.ts`, and what is
 * selected from the page.
 *
 * Drawing happens only when asked, so a scene that is not changing costs nothing.
 */

import * as THREE from "three";
import type {
  PlacedGeometry,
  PlacedScene,
  Shape,
} from "@/lib/scene/frame-system";
import type { Vector } from "@/lib/scene/pose";
import { type Bounds, eyeOf, type Orbit } from "@/lib/scene/view";
import { placementMatrix } from "./layer";

/** Shapes in light grey; selected ones in indigo. Colour is kept for meaning. */
const SHAPE = 0xd4d4d8; // zinc-300
const SHAPE_EDGE = 0xa1a1aa; // zinc-400
const SELECTED = 0x818cf8; // indigo-400
const SELECTED_EDGE = 0x4f46e5; // indigo-600
const GRID = 0xe4e4e7; // zinc-200
const GRID_AXES = 0xd4d4d8; // zinc-300
/** x, y and z, in the colours every robotics tool gives them, a little muted. */
export const AXIS_COLOURS = [0xef4444, 0x16a34a, 0x3b82f6];

/** The field of view, in degrees, top to bottom. */
export const FOV = 40;

/** One grid square, in millimetres. */
const GRID_STEP = 100;

/** Reused every frame rather than made anew, as the drawing loop runs 60 times a second. */
const SCALE = new THREE.Vector3();
const HANDLE_SCALE = new THREE.Vector3(0.35, 0.35, 0.35);
const POINT = new THREE.Vector3();
const POINTER = new THREE.Vector2();

interface Drawn {
  key: string;
  mesh: THREE.Mesh;
  edges: THREE.LineSegments | null;
  frame: string;
}

export class SceneRenderer {
  private readonly renderer: THREE.WebGLRenderer;
  private readonly scene = new THREE.Scene();
  private readonly camera = new THREE.PerspectiveCamera(FOV, 1, 1, 500_000);
  private readonly shapes = new THREE.Group();
  private readonly axes = new THREE.Group();
  /** Invisible balls at each frame's origin, so a frame with no shape can be picked. */
  private readonly handles = new THREE.Group();
  /** The groups layers draw into. */
  readonly layers = new THREE.Group();
  private grid: THREE.GridHelper | null = null;
  private gridSize = 0;
  private readonly drawn = new Map<string, Drawn>();
  private readonly frameAxes = new Map<string, THREE.LineSegments>();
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
  /** Every frame's axes are the same lines, placed and sized by their matrix. */
  private readonly axesGeometry = makeAxes();
  private readonly axesMaterial = new THREE.LineBasicMaterial({
    vertexColors: true,
  });
  private readonly raycaster = new THREE.Raycaster();
  private selected = new Set<string>();
  private axisLength = 60;

  constructor(private readonly canvas: HTMLCanvasElement) {
    this.renderer = new THREE.WebGLRenderer({
      canvas,
      antialias: true,
      powerPreference: "high-performance",
    });
    this.renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2));
    this.renderer.setClearColor(0xffffff, 1);
    this.camera.up.set(0, 0, 1);
    this.scene.add(this.shapes, this.axes, this.handles, this.layers);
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

  /** Puts every frame and shape where `placed` says, adding and removing as needed. */
  setScene(placed: PlacedScene): void {
    const seen = new Set<string>();
    const counts = new Map<string, number>();
    for (const geometry of placed.geometries) {
      const base = `${geometry.frame}|${geometry.link ?? ""}`;
      const index = counts.get(base) ?? 0;
      counts.set(base, index + 1);
      const key = `${base}|${index}|${shapeKey(geometry.shape)}`;
      seen.add(key);
      let drawn = this.drawn.get(key);
      if (!drawn) {
        const made = this.make(key, geometry);
        if (!made) continue;
        drawn = made;
      }
      placementMatrix(geometry.world, drawn.mesh.matrix);
      drawn.mesh.matrixWorldNeedsUpdate = true;
      if (drawn.edges) {
        drawn.edges.matrix.copy(drawn.mesh.matrix);
        drawn.edges.matrixWorldNeedsUpdate = true;
      }
    }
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

    const frames = new Set(placed.frames.map((f) => f.name));
    for (const frame of placed.frames) {
      let axes = this.frameAxes.get(frame.name);
      if (!axes) {
        axes = new THREE.LineSegments(this.axesGeometry, this.axesMaterial);
        axes.matrixAutoUpdate = false;
        this.axes.add(axes);
        this.frameAxes.set(frame.name, axes);
        const handle = new THREE.Mesh(this.handleGeometry, this.handleMaterial);
        handle.matrixAutoUpdate = false;
        handle.userData.frame = frame.name;
        this.handles.add(handle);
        this.handleOf.set(frame.name, handle);
      }
      placementMatrix(frame.world, axes.matrix);
      axes.matrix.scale(
        SCALE.set(this.axisLength, this.axisLength, this.axisLength),
      );
      axes.matrixWorldNeedsUpdate = true;
      const handle = this.handleOf.get(frame.name);
      if (handle) {
        handle.matrix.copy(axes.matrix).scale(HANDLE_SCALE);
        handle.matrixWorldNeedsUpdate = true;
      }
    }
    for (const [name, axes] of this.frameAxes) {
      if (frames.has(name)) continue;
      this.axes.remove(axes);
      this.frameAxes.delete(name);
      const handle = this.handleOf.get(name);
      if (handle) {
        this.handles.remove(handle);
        this.handleOf.delete(name);
      }
    }
    this.paintSelection();
  }

  /** Shows the frames called `names` as selected. */
  setSelected(names: readonly string[]): void {
    this.selected = new Set(names);
    this.paintSelection();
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
  }

  /** Draws the scene now, and gives how long the CPU took, in milliseconds. */
  render(): number {
    const started = performance.now();
    this.renderer.render(this.scene, this.camera);
    return performance.now() - started;
  }

  /**
   * Draws the scene and waits for the GPU to finish, by reading one pixel back, so
   * the time is the whole cost of a frame. Only for measuring: it stalls the page.
   */
  renderTimed(): number {
    const started = performance.now();
    this.renderer.render(this.scene, this.camera);
    const gl = this.renderer.getContext();
    gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array(4));
    return performance.now() - started;
  }

  /** The frame under the point `x`, `y` in CSS pixels from the canvas's corner, if any. */
  pick(x: number, y: number): string | null {
    const width = this.canvas.clientWidth;
    const height = this.canvas.clientHeight;
    if (width === 0 || height === 0) return null;
    this.raycaster.setFromCamera(
      POINTER.set((x / width) * 2 - 1, -(y / height) * 2 + 1),
      this.camera,
    );
    const hits = this.raycaster.intersectObjects(
      [...this.shapes.children, ...this.handles.children],
      false,
    );
    for (const hit of hits) {
      const frame = hit.object.userData.frame;
      if (typeof frame === "string") return frame;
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
    this.axesGeometry.dispose();
    this.handleGeometry.dispose();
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
    ]) {
      material.dispose();
    }
    this.renderer.dispose();
    this.renderer.forceContextLoss();
  }

  private make(key: string, geometry: PlacedGeometry): Drawn | null {
    const shape = shapeGeometry(geometry.shape);
    if (!shape) return null;
    const mesh = new THREE.Mesh(shape, this.shapeMaterial);
    mesh.matrixAutoUpdate = false;
    mesh.userData.frame = geometry.frame;
    this.shapes.add(mesh);
    // Boxes get their edges drawn, so a flat face reads against white; round shapes
    // read by their shading alone.
    let edges: THREE.LineSegments | null = null;
    if (geometry.shape.kind === "box") {
      edges = new THREE.LineSegments(
        new THREE.EdgesGeometry(shape),
        this.edgeMaterial,
      );
      edges.matrixAutoUpdate = false;
      this.shapes.add(edges);
    }
    const drawn = { key, mesh, edges, frame: geometry.frame };
    this.drawn.set(key, drawn);
    return drawn;
  }

  private paintSelection(): void {
    for (const drawn of this.drawn.values()) {
      const on = this.selected.has(drawn.frame);
      drawn.mesh.material = on ? this.selectedMaterial : this.shapeMaterial;
      if (drawn.edges) {
        drawn.edges.material = on
          ? this.selectedEdgeMaterial
          : this.edgeMaterial;
      }
    }
  }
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

/** Three short lines from the origin along x, y and z, one unit long, to be scaled. */
function makeAxes(): THREE.BufferGeometry {
  const positions = new Float32Array([
    0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 1,
  ]);
  const colours = new Float32Array(18);
  AXIS_COLOURS.forEach((hex, axis) => {
    const colour = new THREE.Color(hex);
    for (const end of [0, 1]) {
      colours.set([colour.r, colour.g, colour.b], (axis * 2 + end) * 3);
    }
  });
  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute("position", new THREE.BufferAttribute(positions, 3));
  geometry.setAttribute("color", new THREE.BufferAttribute(colours, 3));
  return geometry;
}
