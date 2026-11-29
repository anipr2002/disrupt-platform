/**
 * Draws the 3D processor's answer with three.js: a light grid, every frame's axes, and
 * each group of the drawing where the processor placed it in the fixed frame (points,
 * instanced cubes, spheres, cylinders and cones, lines, triangles, text, meshes and
 * grids). The camera orbits a target in the view frame, which the follow mode moves.
 *
 * It only draws. Where things are comes from Rust; how they look from the panel's
 * settings; where the eye is from `lib/scene/view.ts`'s orbit, in millimetres. It draws
 * only when asked, so a view that is not changing costs nothing. The look is the
 * Scene's (`components/scene/renderer.ts`): white, a zinc grid, muted red, green and
 * blue axes, soft light from above.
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
  Points,
  Text,
  Triangles,
} from "@/lib/scene-data/drawing";
import { INSTANCE_FLOATS } from "@/lib/scene-data/drawing";
import { SERIES_COLORS } from "@/lib/workbench/palette";
import type { ThreeDAnswer } from "./answer";
import { colourValues, parseHex, type Rgba, table } from "./colours";
import {
  axesVisible,
  DEFAULT_POINT_SIZE,
  frameVisible,
  gridLayer,
  type ThreeDConfig,
  type TopicConfig,
} from "./config";
import { MESH_GREY, MeshCache } from "./meshes";

const GRID = 0xe4e4e7; // zinc-200
const GRID_CENTRE = 0xd4d4d8; // zinc-300
/** A frame's axes at Foxglove's scale of one. */
const AXIS_LENGTH = 0.154;
/** Points with no colour of their own, and no flat colour set: the first signal colour. */
const FLAT_DEFAULT = parseHex(SERIES_COLORS[0], [109, 116, 242, 255]);

const ONE = new THREE.Vector3(1, 1, 1);
const POSITION = new THREE.Vector3();
const QUATERNION = new THREE.Quaternion();
const SCALE = new THREE.Vector3();
const MATRIX = new THREE.Matrix4();
const COLOUR = new THREE.Color();
const UP = new THREE.Vector3();

/** What one answer built, to free when the next replaces it. */
interface Built {
  geometries: THREE.BufferGeometry[];
  materials: THREE.Material[];
  textures: THREE.Texture[];
  instanced: THREE.InstancedMesh[];
}

const emptyBuilt = (): Built => ({
  geometries: [],
  materials: [],
  textures: [],
  instanced: [],
});

export class ThreeDRenderer {
  private readonly renderer: THREE.WebGLRenderer;
  private readonly scene = new THREE.Scene();
  private readonly camera = new THREE.PerspectiveCamera(45, 1, 0.01, 5000);
  /** Everything in the fixed frame. */
  private readonly content = new THREE.Group();
  private readonly axes: THREE.LineSegments;
  private grid: THREE.GridHelper | null = null;
  private gridKey = "";
  private built: Built = emptyBuilt();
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
  private last: ThreeDAnswer | null = null;
  private config: ThreeDConfig | null = null;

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

    const axesGeometry = new THREE.BufferGeometry();
    axesGeometry.setAttribute(
      "position",
      new THREE.BufferAttribute(new Float32Array(0), 3),
    );
    this.axes = new THREE.LineSegments(
      axesGeometry,
      new THREE.LineBasicMaterial({ vertexColors: true }),
    );
    this.axes.frustumCulled = false;

    this.scene.add(this.content, this.axes);
    this.scene.add(new THREE.HemisphereLight(0xffffff, 0xe4e4e7, 2.2));
    const sun = new THREE.DirectionalLight(0xffffff, 1.2);
    sun.position.set(-0.4, -0.6, 1);
    this.scene.add(sun);

    this.meshes = new MeshCache(fetchAsset, () => {
      this.rebuild();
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

  /** Takes a new answer, or new settings for the last one, and builds what they draw. */
  set(answer: ThreeDAnswer | null, config: ThreeDConfig): void {
    if (answer) this.last = answer;
    this.config = config;
    this.rebuild();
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
    const target = new THREE.Vector3(
      this.orbit.target[0] / 1000,
      this.orbit.target[1] / 1000,
      this.orbit.target[2] / 1000,
    ).applyMatrix4(view);
    UP.set(0, 0, 1).transformDirection(view);
    this.camera.position.copy(POSITION);
    this.camera.up.copy(UP);
    this.camera.lookAt(target);
    // Near and far follow the distance, so a robot a metre away and a map a kilometre
    // across both draw without fighting for depth.
    const distance = this.orbit.distance / 1000;
    this.camera.near = Math.max(0.002, distance / 2000);
    this.camera.far = Math.max(1000, distance * 200);
    this.camera.updateProjectionMatrix();
    this.renderer.render(this.scene, this.camera);
  }

  dispose(): void {
    this.free(this.built);
    this.meshes.clear();
    for (const material of this.tints.values()) material.dispose();
    for (const geometry of this.cones.values()) geometry.dispose();
    this.cube.dispose();
    this.sphere.dispose();
    this.axes.geometry.dispose();
    (this.axes.material as THREE.Material).dispose();
    this.grid?.geometry.dispose();
    (this.grid?.material as THREE.Material | undefined)?.dispose();
    this.renderer.dispose();
  }

  // ── Building ────────────────────────────────────────────────────────────────────

  private rebuild(): void {
    const answer = this.last;
    const config = this.config;
    if (!config) return;
    const old = this.built;
    this.built = emptyBuilt();
    for (const child of [...this.content.children]) {
      this.content.remove(child);
    }
    this.free(old);

    const view = answer?.head.view;
    if (view) {
      this.viewMatrix.compose(
        POSITION.set(view[0], view[1], view[2]),
        QUATERNION.set(view[3], view[4], view[5], view[6]),
        ONE,
      );
    }
    this.placeGrid(config);
    this.placeAxes(answer, config);
    if (!answer) return;
    const { drawing, head } = answer;
    drawing.groups.forEach((group, i) => {
      const topic = head.groups[i] ?? "";
      const settings = config.topics?.[topic] ?? {};
      this.content.add(this.group(group, settings));
    });
  }

  private free(built: Built): void {
    for (const g of built.geometries) g.dispose();
    for (const m of built.materials) m.dispose();
    for (const t of built.textures) t.dispose();
    for (const i of built.instanced) i.dispose();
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
    const at = new THREE.Vector3().setFromMatrixPosition(this.viewMatrix);
    this.grid.position.set(
      Math.round(at.x / cell) * cell,
      Math.round(at.y / cell) * cell,
      0,
    );
  }

  private placeAxes(answer: ThreeDAnswer | null, config: ThreeDConfig): void {
    // Made anew each time: replacing a geometry's attributes would leave their GPU
    // buffers behind until the geometry is disposed.
    this.axes.geometry.dispose();
    const geometry = new THREE.BufferGeometry();
    this.axes.geometry = geometry;
    this.axes.visible = axesVisible(config) && answer !== null;
    if (!answer || !this.axes.visible) return;
    const scale = Number(config.scene?.transforms?.axisScale) || 1;
    const length = AXIS_LENGTH * scale;
    const { frames } = answer.head;
    const { poses } = answer;
    const positions = new Float32Array(frames.length * 18);
    const colours = new Float32Array(frames.length * 18);
    const axisColours = AXIS_COLOURS.map((hex) => new THREE.Color(hex));
    let n = 0;
    for (let f = 0; f < frames.length; f++) {
      const o = f * 7;
      if (Number.isNaN(poses[o])) continue;
      if (!frameVisible(config, frames[f].name)) continue;
      POSITION.set(poses[o], poses[o + 1], poses[o + 2]);
      QUATERNION.set(poses[o + 3], poses[o + 4], poses[o + 5], poses[o + 6]);
      for (let axis = 0; axis < 3; axis++) {
        const tip = new THREE.Vector3(
          axis === 0 ? length : 0,
          axis === 1 ? length : 0,
          axis === 2 ? length : 0,
        )
          .applyQuaternion(QUATERNION)
          .add(POSITION);
        positions.set([POSITION.x, POSITION.y, POSITION.z], n * 6);
        positions.set([tip.x, tip.y, tip.z], n * 6 + 3);
        const c = axisColours[axis];
        colours.set([c.r, c.g, c.b, c.r, c.g, c.b], n * 6);
        n++;
      }
    }
    geometry.setAttribute(
      "position",
      new THREE.BufferAttribute(positions.subarray(0, n * 6), 3),
    );
    geometry.setAttribute(
      "color",
      new THREE.BufferAttribute(colours.subarray(0, n * 6), 3),
    );
  }

  private group(group: Group, settings: TopicConfig): THREE.Object3D {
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

  private points(points: Points, settings: TopicConfig): THREE.Object3D {
    const geometry = new THREE.BufferGeometry();
    geometry.setAttribute(
      "position",
      new THREE.BufferAttribute(points.positions, 3),
    );
    const metres = points.size > 0;
    const size = metres
      ? points.size
      : Math.max(1, Number(settings.pointSize) || DEFAULT_POINT_SIZE);
    const material = new THREE.PointsMaterial({
      size,
      sizeAttenuation: metres,
    });
    if (points.rgba) {
      geometry.setAttribute(
        "color",
        new THREE.BufferAttribute(points.rgba, 4, true),
      );
      material.vertexColors = true;
      material.transparent = true;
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
      const colours = colourValues(points.values, min, max, lut);
      geometry.setAttribute(
        "color",
        new THREE.BufferAttribute(colours, 4, true),
      );
      material.vertexColors = true;
      material.transparent = true;
    } else {
      const [r, g, b, a] = parseHex(settings.flatColor, FLAT_DEFAULT);
      material.color.setRGB(r / 255, g / 255, b / 255, THREE.SRGBColorSpace);
      material.transparent = a < 255;
      material.opacity = a / 255;
    }
    this.built.geometries.push(geometry);
    this.built.materials.push(material);
    const drawn = new THREE.Points(geometry, material);
    drawn.frustumCulled = false;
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
