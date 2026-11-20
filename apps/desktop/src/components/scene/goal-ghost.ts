/**
 * Move mode's goal in the scene: the shapes carried to the goal with the arm's end,
 * such as its gripper, seen through in indigo where the drag puts them. The gizmo draws
 * the end's own axes there; the rules of what is carried and where it lands are in
 * `lib/scene/move-goal.ts`. Meshes are made only when the shapes change, and otherwise
 * only moved, so a drag costs a few matrix writes a frame.
 */

import * as THREE from "three";
import type { GoalShape } from "@/lib/scene/move-goal";
import { placementMatrix } from "./layer";
import { shapeGeometry } from "./renderer";

/** The goal is what is selected for the person to judge, so it is indigo, seen through. */
const GHOST = 0x818cf8; // indigo-400
const EDGE = 0x4f46e5; // indigo-600

const DRAWN = new Set(["box", "sphere", "capsule"]);

interface Drawn {
  key: string;
  mesh: THREE.Mesh;
  edges: THREE.LineSegments;
}

export class GoalGhost {
  /** Add this to the scene; it places its own shapes. */
  readonly object = new THREE.Group();
  private readonly material = new THREE.MeshStandardMaterial({
    color: GHOST,
    transparent: true,
    opacity: 0.25,
    depthWrite: false,
    roughness: 0.9,
  });
  private readonly edgeMaterial = new THREE.LineBasicMaterial({
    color: EDGE,
    transparent: true,
    opacity: 0.7,
  });
  private drawn: Drawn[] = [];

  constructor() {
    this.object.renderOrder = 15;
    this.object.visible = false;
  }

  /** Shows `shapes` where they would stand at the goal, or nothing with null. */
  show(all: readonly GoalShape[] | null): void {
    // Meshes and points are not drawn anywhere in the scene, so not here either.
    const shapes = all?.filter((s) => DRAWN.has(s.shape.kind)) ?? null;
    this.object.visible = shapes !== null && shapes.length > 0;
    if (!shapes) return;
    const keys = shapes.map((s) => JSON.stringify(s.shape));
    if (
      keys.length !== this.drawn.length ||
      keys.some((key, i) => key !== this.drawn[i]?.key)
    ) {
      this.clear();
      for (const [i, goal] of shapes.entries()) {
        const geometry = shapeGeometry(goal.shape);
        if (!geometry) continue;
        const mesh = new THREE.Mesh(geometry, this.material);
        const edges = new THREE.LineSegments(
          new THREE.EdgesGeometry(geometry, 30),
          this.edgeMaterial,
        );
        for (const part of [mesh, edges]) {
          part.matrixAutoUpdate = false;
          part.renderOrder = 15;
        }
        this.object.add(mesh, edges);
        this.drawn.push({ key: keys[i] ?? "", mesh, edges });
      }
    }
    for (const [i, drawn] of this.drawn.entries()) {
      const at = shapes[i];
      if (!at) continue;
      placementMatrix(at.world, drawn.mesh.matrix);
      drawn.edges.matrix.copy(drawn.mesh.matrix);
      drawn.mesh.matrixWorldNeedsUpdate = true;
      drawn.edges.matrixWorldNeedsUpdate = true;
    }
  }

  dispose(): void {
    this.clear();
    this.material.dispose();
    this.edgeMaterial.dispose();
  }

  private clear(): void {
    for (const drawn of this.drawn) {
      this.object.remove(drawn.mesh, drawn.edges);
      drawn.mesh.geometry.dispose();
      drawn.edges.geometry.dispose();
    }
    this.drawn = [];
  }
}
