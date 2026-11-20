/**
 * The transform gizmo: arrows to move a frame along an axis and rings to turn it about
 * one, drawn over the scene at a constant size on screen. It proposes a pose and
 * saves nothing; the rules of a drag and of snapping are in `lib/scene/gizmo.ts`, and
 * this only draws the handles and finds the one under the pointer.
 *
 * How to use it, for the later move and build modes:
 *
 * ```ts
 * const gizmo = new TransformGizmo((proposal) => { ... });
 * renderer.overlay.add(gizmo.object);
 * gizmo.setMode("translate");                 // or "rotate", or null to put it away
 * gizmo.setTarget({ id, world, parentWorld }); // each moment, as the frame moves
 * // pointer events, as rays from `renderer.rayAt`:
 * if (gizmo.press(ray)) { ...the gizmo has the pointer; do not turn the view }
 * gizmo.move(ray); gizmo.release();
 * gizmo.proposal;                              // { id, world, inParent } or null
 * gizmo.proposeAt(world);                      // a pose typed as numbers
 * gizmo.clear();                               // forget the proposal
 * ```
 *
 * Move mode (`scene-view.tsx`, `lib/scene/move-goal.ts`) puts it on an arm's end, or a
 * part mounted on the arm, with the arm's base as `parentWorld`, under an id of its own
 * (`goal:<frame>`), so `inParent` is the goal in the arm's base and switching between
 * moving a frame and moving the arm forgets the other's proposal.
 *
 * While nothing is proposed the gizmo follows its target; once dragged it stays at
 * the pose proposed, with a ghost of the frame's axes there, until cleared or put on
 * something else.
 */

import * as THREE from "three";
import {
  type Axis,
  beginDrag,
  type Drag,
  dragTo,
  type GizmoMode,
  type GizmoSpace,
  type Proposal,
  propose,
  type Ray,
  type Snap,
} from "@/lib/scene/gizmo";
import { NO_TURN, type Placement, type Vector } from "@/lib/scene/pose";
import { placementMatrix } from "./layer";
import { AXIS_COLOURS, FOV } from "./renderer";

/** What the gizmo is put on: a frame, by its id, and where it and its parent are. */
export interface GizmoTarget {
  id: string;
  world: Placement;
  parentWorld: Placement;
}

/** How tall the gizmo stands on screen, in CSS pixels, wherever the eye is. */
const SIZE_PX = 110;
/** The handle under the pointer or being dragged, in indigo like all that is selected. */
const ACTIVE = 0x6366f1; // indigo-500
const AXES: readonly Axis[] = [0, 1, 2];

/** Turns three's y-up shapes to lie along each axis. */
const ALONG: readonly THREE.Euler[] = [
  new THREE.Euler(0, 0, -Math.PI / 2),
  new THREE.Euler(0, 0, 0),
  new THREE.Euler(Math.PI / 2, 0, 0),
];
/** Turns three's rings, which lie square to z, to lie square to each axis. */
const ACROSS: readonly THREE.Euler[] = [
  new THREE.Euler(0, Math.PI / 2, 0),
  new THREE.Euler(Math.PI / 2, 0, 0),
  new THREE.Euler(0, 0, 0),
];

interface Handle {
  axis: Axis;
  mode: GizmoMode;
  /** What is seen. */
  shown: THREE.Object3D;
  /** A fatter, unseen shape the pointer is tested against, so thin handles are easy to grab. */
  pick: THREE.Mesh;
  material: THREE.MeshBasicMaterial;
}

export class TransformGizmo {
  /** Add this to the scene; it places and sizes itself. */
  readonly object = new THREE.Group();
  private readonly arrows = new THREE.Group();
  private readonly rings = new THREE.Group();
  /** The frame's axes where it is proposed to go. */
  private readonly ghost: THREE.LineSegments;
  private readonly handles: Handle[] = [];
  private readonly pickMaterial = new THREE.MeshBasicMaterial({
    visible: false,
  });
  private readonly raycaster = new THREE.Raycaster();
  private readonly owned: Array<THREE.BufferGeometry | THREE.Material> = [];
  private mode: GizmoMode | null = null;
  private space: GizmoSpace = "world";
  private snap: Snap | null = null;
  private target: GizmoTarget | null = null;
  private drag: Drag | null = null;
  private hovered: Handle | null = null;
  private proposed: Proposal | null = null;

  constructor(private readonly onPropose: (p: Proposal | null) => void) {
    this.object.renderOrder = 20;
    this.object.visible = false;
    this.object.add(this.arrows, this.rings);
    const shaft = this.keep(new THREE.CylinderGeometry(0.012, 0.012, 0.8, 8));
    shaft.translate(0, 0.4, 0);
    const head = this.keep(new THREE.ConeGeometry(0.05, 0.2, 16));
    head.translate(0, 0.9, 0);
    const shaftPick = this.keep(new THREE.CylinderGeometry(0.08, 0.08, 1, 8));
    shaftPick.translate(0, 0.5, 0);
    const ring = this.keep(new THREE.TorusGeometry(0.75, 0.01, 6, 64));
    const ringPick = this.keep(new THREE.TorusGeometry(0.75, 0.07, 6, 32));
    for (const axis of AXES) {
      for (const mode of ["translate", "rotate"] as const) {
        const material = this.keep(
          new THREE.MeshBasicMaterial({
            color: AXIS_COLOURS[axis],
            depthTest: false,
            transparent: true,
          }),
        );
        const shown = new THREE.Group();
        if (mode === "translate") {
          shown.add(
            new THREE.Mesh(shaft, material),
            new THREE.Mesh(head, material),
          );
        } else {
          shown.add(new THREE.Mesh(ring, material));
        }
        const pick = new THREE.Mesh(
          mode === "translate" ? shaftPick : ringPick,
          this.pickMaterial,
        );
        const holder = new THREE.Group();
        holder.rotation.copy(mode === "translate" ? ALONG[axis] : ACROSS[axis]);
        holder.add(shown, pick);
        for (const part of [holder, shown, pick, ...shown.children]) {
          part.renderOrder = 20;
        }
        (mode === "translate" ? this.arrows : this.rings).add(holder);
        this.handles.push({ axis, mode, shown, pick, material });
      }
    }
    this.ghost = new THREE.LineSegments(
      this.keep(axesGeometry()),
      this.keep(
        new THREE.LineBasicMaterial({
          vertexColors: true,
          depthTest: false,
          transparent: true,
          opacity: 0.9,
        }),
      ),
    );
    this.ghost.matrixAutoUpdate = false;
    this.ghost.renderOrder = 20;
    this.ghost.visible = false;
    this.object.add(this.ghost);
  }

  /** Moves or turns, or with null puts the gizmo away and lets go of any drag. */
  setMode(mode: GizmoMode | null): void {
    this.mode = mode;
    if (!mode) this.drag = null;
    this.arrows.visible = mode === "translate";
    this.rings.visible = mode === "rotate";
  }

  /** Lines the handles up with the world's axes or the frame's own. */
  setSpace(space: GizmoSpace): void {
    this.space = space;
  }

  /** Snaps a drag to whole steps, or not at all with null. */
  setSnap(snap: Snap | null): void {
    this.snap = snap;
  }

  /**
   * Puts the gizmo on a frame, or takes it off with null. Called each moment with
   * where the frame is then; a different frame forgets the pose proposed.
   */
  setTarget(target: GizmoTarget | null): void {
    if (target?.id !== this.target?.id) {
      this.drag = null;
      if (this.proposed) {
        this.proposed = null;
        this.onPropose(null);
      }
    }
    this.target = target;
  }

  /** The pose proposed by the last drag, or null when none is. */
  get proposal(): Proposal | null {
    return this.proposed;
  }

  /** Forgets the pose proposed; the gizmo goes back to following its frame. */
  clear(): void {
    this.drag = null;
    if (!this.proposed) return;
    this.proposed = null;
    this.onPropose(null);
  }

  /**
   * Proposes `world` for the frame the gizmo is on, as a drag ending there would: for a
   * pose typed as numbers. Does nothing while it is on nothing.
   */
  proposeAt(world: Placement): void {
    if (!this.target) return;
    this.drag = null;
    this.proposed = propose(this.target.id, world, this.target.parentWorld);
    this.onPropose(this.proposed);
  }

  /** Whether a drag is going on, so the view is not turned meanwhile. */
  get dragging(): boolean {
    return this.drag !== null;
  }

  /** Where the gizmo stands: the pose proposed, or its frame. */
  private get at(): Placement | null {
    return this.proposed?.world ?? this.target?.world ?? null;
  }

  /**
   * Places the gizmo for the eye at `eye` with a view `heightPx` tall, so it keeps its
   * size on screen. Call before each draw.
   */
  place(eye: Vector, heightPx: number): void {
    const at = this.at;
    const shown = this.mode !== null && at !== null && heightPx > 0;
    this.object.visible = shown;
    if (!shown || !at) return;
    const distance = Math.hypot(eye[0] - at.x, eye[1] - at.y, eye[2] - at.z);
    const scale =
      (2 * distance * Math.tan((FOV * Math.PI) / 360) * SIZE_PX) / heightPx;
    const turn = this.space === "local" ? at.rotation : NO_TURN;
    this.object.position.set(at.x, at.y, at.z);
    this.object.quaternion.set(turn.x, turn.y, turn.z, turn.w);
    this.object.scale.setScalar(scale);
    // The ghost sits in the gizmo's group, which is already placed and sized; it only
    // needs turning to the proposed pose when the handles are lined up with the world.
    this.ghost.visible = this.proposed !== null;
    if (this.proposed) {
      placementMatrix(
        {
          x: 0,
          y: 0,
          z: 0,
          rotation:
            this.space === "local" ? NO_TURN : this.proposed.world.rotation,
        },
        this.ghost.matrix,
      );
      this.ghost.matrixWorldNeedsUpdate = true;
    }
    this.object.updateMatrixWorld(true);
    for (const handle of this.handles) {
      handle.material.color.setHex(
        handle === this.hovered ||
          (this.drag?.axis === handle.axis && this.drag.mode === handle.mode)
          ? ACTIVE
          : AXIS_COLOURS[handle.axis],
      );
    }
  }

  /** The handle under `ray`, if any. */
  private handleAt(ray: Ray): Handle | null {
    if (!this.mode || !this.object.visible) return null;
    this.raycaster.ray.origin.set(...ray.origin);
    this.raycaster.ray.direction.set(...ray.direction);
    const picks = this.handles
      .filter((handle) => handle.mode === this.mode)
      .map((handle) => handle.pick);
    const hit = this.raycaster.intersectObjects(picks, false)[0];
    return this.handles.find((handle) => handle.pick === hit?.object) ?? null;
  }

  /** Lights the handle under `ray`. Says whether that changed what is drawn. */
  hover(ray: Ray | null): boolean {
    if (this.drag) return false;
    const handle = ray ? this.handleAt(ray) : null;
    if (handle === this.hovered) return false;
    this.hovered = handle;
    return true;
  }

  /** Begins a drag if `ray` is on a handle. Says whether it did. */
  press(ray: Ray): boolean {
    const handle = this.handleAt(ray);
    const at = this.at;
    if (!handle || !at || !this.mode || !this.target) return false;
    this.drag = beginDrag(at, this.mode, handle.axis, this.space, ray);
    return this.drag !== null;
  }

  /** Follows a drag to the pointer's `ray`. Says whether the pose proposed changed. */
  move(ray: Ray): boolean {
    if (!this.drag || !this.target) return false;
    const world = dragTo(this.drag, ray, this.snap);
    this.proposed = propose(this.target.id, world, this.target.parentWorld);
    this.onPropose(this.proposed);
    return true;
  }

  /** Ends a drag; the pose proposed stays. */
  release(): void {
    this.drag = null;
  }

  /**
   * Where the gizmo's centre and each handle of the mode shown are on screen, by
   * `project`, for tests to grab: the tip of each arrow, or the point of each ring
   * furthest along the next axis round. Null while the gizmo is put away.
   */
  handlePoints(project: (at: Vector) => { x: number; y: number } | null): {
    at: { x: number; y: number } | null;
    handles: Array<{ x: number; y: number } | null>;
  } | null {
    const at = this.at;
    if (!this.mode || !at || !this.object.visible) return null;
    this.object.updateMatrixWorld(true);
    return {
      at: project([at.x, at.y, at.z]),
      handles: AXES.map((axis) => {
        const local = new THREE.Vector3();
        if (this.mode === "translate") local.setComponent(axis, 0.85);
        else local.setComponent((axis + 1) % 3, 0.75);
        local.applyMatrix4(this.object.matrixWorld);
        return project([local.x, local.y, local.z]);
      }),
    };
  }

  dispose(): void {
    for (const thing of this.owned) thing.dispose();
    this.pickMaterial.dispose();
  }

  private keep<T extends THREE.BufferGeometry | THREE.Material>(thing: T): T {
    this.owned.push(thing);
    return thing;
  }
}

/** Three lines from the origin along x, y and z, in their colours, a unit long. */
function axesGeometry(): THREE.BufferGeometry {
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
