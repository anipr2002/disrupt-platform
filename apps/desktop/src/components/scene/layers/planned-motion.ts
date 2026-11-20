/**
 * The plan shown (`planPreview`): a translucent copy of the arm where the plan has it at
 * the point chosen along it, the path its end takes, a dot where the end is at each
 * step, and the edges of anything the arm already touches where the plan starts in
 * red, since the planner does not keep the arm away from those.
 *
 * The plan is of the machine now, so it is drawn only while the scene shows the
 * machine live. Where it is drawn follows the arm's mounting as it stands, so an arm
 * on something that moves is drawn on it.
 *
 * A recording played back draws instead the newest plan it holds by the moment shown
 * (`planAt`), put in `recordedPreview` with what had become of it by then, so the
 * card under the scene can say so; scrubbing moves it with the plots.
 */

import * as THREE from "three";
import type { FrameSystem, PlacedScene } from "@/lib/scene/frame-system";
import { placeScene } from "@/lib/scene/frame-system";
import {
  ghostInput,
  ghostSystem,
  jointsAt,
  namesShape,
  type Plan,
  parentWorld,
  toolPath,
} from "@/lib/scene/plan";
import { planPreview, recordedPreview } from "@/lib/scene/plan-preview";
import type { Placement } from "@/lib/scene/pose";
import {
  planAt,
  type RecordedPlan,
  storyLine,
} from "@/lib/scene/recorded-plans";
import type { SceneLayer } from "../layer";
import { placementMatrix, sceneTime } from "../layer";
import { shapeGeometry } from "../renderer";

/** The plan is what is selected for the person to judge, so it is indigo, seen through. */
const GHOST = 0x818cf8; // indigo-400
const GHOST_EDGE = 0x6366f1; // indigo-500
const PATH = 0x4f46e5; // indigo-600
/** What the planner ignores is danger. */
const TOUCHED = 0xef4444; // red-500

interface Drawn {
  mesh: THREE.Mesh;
  edges: THREE.LineSegments;
}

export const plannedMotion: SceneLayer = {
  id: "planned-motion",
  title: "Planned motion",
  attach({ group, link, playback, redraw, note, list }) {
    const ghostMaterial = new THREE.MeshStandardMaterial({
      color: GHOST,
      transparent: true,
      opacity: 0.3,
      depthWrite: false,
      roughness: 0.9,
    });
    const ghostEdgeMaterial = new THREE.LineBasicMaterial({
      color: GHOST_EDGE,
      transparent: true,
      opacity: 0.6,
    });
    const pathMaterial = new THREE.LineBasicMaterial({ color: PATH });
    const stepMaterial = new THREE.PointsMaterial({
      color: PATH,
      size: 6,
      sizeAttenuation: false,
    });
    const touchedMaterial = new THREE.LineBasicMaterial({ color: TOUCHED });

    // A recording's plans are only ever put in a store of their own.
    const preview = playback ? recordedPreview : planPreview;
    let system: FrameSystem | null = null;
    let placed: PlacedScene | null = null;
    /** Whether the plan is drawn: live, or a recording's at any moment. */
    let live = false;
    let recorded: RecordedPlan[] = [];
    let momentNs: bigint | null = null;
    /** The recorded plan put in the store, and what it said, not to put it twice. */
    let recordedKey = "";
    let closed = false;
    /** What is drawn now: for which plan, and on what mounting. */
    let drawnFor = "";
    /** Where along the plan the ghost was last placed, and whether it was shown. */
    let posedAt = Number.NaN;
    let wasVisible = false;
    let ghost: FrameSystem | null = null;
    let plan: Plan | null = null;
    const shapes: Drawn[] = [];
    let path: THREE.Line | null = null;
    let steps: THREE.Points | null = null;
    const touched: THREE.LineSegments[] = [];
    /** Where the arm's end is at the point shown along the plan, for the inspector. */
    let endAt: Placement | null = null;

    const clear = () => {
      for (const drawn of shapes.splice(0)) {
        group.remove(drawn.mesh, drawn.edges);
        drawn.mesh.geometry.dispose();
        drawn.edges.geometry.dispose();
      }
      for (const line of [path, steps]) {
        if (!line) continue;
        group.remove(line);
        line.geometry.dispose();
      }
      path = null;
      steps = null;
      for (const edges of touched.splice(0)) {
        group.remove(edges);
        edges.geometry.dispose();
      }
      ghost = null;
      plan = null;
      endAt = null;
      if (drawnFor) list([]);
      drawnFor = "";
      posedAt = Number.NaN;
      delete note.dataset.plan;
      delete note.dataset.at;
    };

    /** Makes the ghost's shapes, the path and the dots for the plan shown. */
    const build = (shown: Plan, frames: FrameSystem, now: PlacedScene) => {
      clear();
      const parent = parentWorld(frames, shown.component, now);
      ghost = ghostSystem(frames, shown.component, parent);
      plan = shown;
      const atRest = placeScene(
        ghost,
        ghostInput(ghost, shown.component, jointsAt(shown, 0)),
      );
      for (const geometry of atRest.geometries) {
        const shape = shapeGeometry(geometry.shape);
        if (!shape) continue;
        const mesh = new THREE.Mesh(shape, ghostMaterial);
        mesh.matrixAutoUpdate = false;
        mesh.renderOrder = 1;
        const edges = new THREE.LineSegments(
          new THREE.EdgesGeometry(shape, 30),
          ghostEdgeMaterial,
        );
        edges.matrixAutoUpdate = false;
        group.add(mesh, edges);
        shapes.push({ mesh, edges });
      }
      const traced = toolPath(ghost, shown.component, shown);
      path = new THREE.Line(
        new THREE.BufferGeometry().setFromPoints(
          traced.path.map(([x, y, z]) => new THREE.Vector3(x, y, z)),
        ),
        pathMaterial,
      );
      steps = new THREE.Points(
        new THREE.BufferGeometry().setFromPoints(
          traced.steps.map(([x, y, z]) => new THREE.Vector3(x, y, z)),
        ),
        stepMaterial,
      );
      group.add(path, steps);
      for (const touch of shown.touching) {
        for (const geometry of now.geometries) {
          if (!namesShape(touch.obstacle, geometry.frame, geometry.link))
            continue;
          const shape = shapeGeometry(geometry.shape);
          if (!shape) continue;
          const edges = new THREE.LineSegments(
            new THREE.EdgesGeometry(shape, 30),
            touchedMaterial,
          );
          shape.dispose();
          edges.matrixAutoUpdate = false;
          placementMatrix(geometry.world, edges.matrix);
          group.add(edges);
          touched.push(edges);
        }
      }
      note.dataset.plan = String(shown.plan);
      list([
        {
          id: "plan",
          name: `Plan ${shown.plan}`,
          kind: "plan",
          object: group,
          world: () => endAt,
        },
      ]);
    };

    /** Moves the ghost to where the plan has the arm at the point chosen. */
    const pose = (): boolean => {
      if (!ghost || !plan) return false;
      const at = preview.at();
      if (at === posedAt) return false;
      posedAt = at;
      const placedGhost = placeScene(
        ghost,
        ghostInput(ghost, plan.component, jointsAt(plan, at)),
      );
      placedGhost.geometries
        .filter((geometry) => shapeGeometryKinds.has(geometry.shape.kind))
        .forEach((geometry, i) => {
          const drawn = shapes[i];
          if (!drawn) return;
          placementMatrix(geometry.world, drawn.mesh.matrix);
          drawn.edges.matrix.copy(drawn.mesh.matrix);
          drawn.mesh.matrixWorldNeedsUpdate = true;
          drawn.edges.matrixWorldNeedsUpdate = true;
        });
      endAt =
        placedGhost.frames.find((frame) => frame.name === plan?.component)
          ?.world ?? null;
      note.dataset.at = String(at);
      return true;
    };

    /**
     * Draws what is shown now, building anew only when the plan or mounting changed, and
     * asks the scene to draw again only when something did.
     */
    const update = () => {
      let changed = group.visible !== live || wasVisible !== live;
      group.visible = live;
      wasVisible = live;
      const shown = preview.current()?.plan ?? null;
      const drawable =
        shown !== null &&
        system !== null &&
        placed !== null &&
        live &&
        system.frames.some((f) => f.name === shown.component);
      if (!drawable || !shown || !system || !placed) {
        if (drawnFor) {
          clear();
          changed = true;
        }
        if (changed) redraw();
        return;
      }
      const parent = parentWorld(system, shown.component, placed);
      const key = `${shown.plan}|${parent.x}|${parent.y}|${parent.z}|${parent.rotation.w}|${parent.rotation.x}|${parent.rotation.y}|${parent.rotation.z}`;
      if (key !== drawnFor) {
        build(shown, system, placed);
        drawnFor = key;
        changed = true;
      }
      if (pose()) changed = true;
      if (changed) redraw();
    };

    link
      .frameSystem()
      .then((reply) => {
        if (closed) return;
        system = reply.system;
        update();
      })
      .catch(() => {
        // The scene says when there is no frame system; nothing to draw then.
      });
    const unsubscribe = preview.subscribe(update);

    /** Puts the plan a recording holds at the moment shown in the store, if changed. */
    const chooseRecorded = () => {
      const at = planAt(recorded, momentNs);
      const story = at ? storyLine(at, sceneTime) : "";
      const key = at ? `${at.plan.plan}|${story}` : "";
      if (key === recordedKey) return;
      recordedKey = key;
      recordedPreview.setOwn(
        at ? { plan: at.plan, agent: null, call: null, recorded: story } : null,
      );
    };
    if (playback) {
      link
        .recordedPlans()
        .then((plans) => {
          if (closed) return;
          recorded = plans;
          chooseRecorded();
        })
        .catch(() => {
          // An engine older than recorded plans: there are none to show.
        });
    }

    return {
      show(moment, scene) {
        placed = scene;
        live = playback || moment.live;
        if (playback) {
          momentNs = moment.tNs;
          chooseRecorded();
        }
        update();
      },
      dispose() {
        closed = true;
        unsubscribe();
        if (playback) recordedPreview.setOwn(null);
        clear();
        for (const material of [
          ghostMaterial,
          ghostEdgeMaterial,
          pathMaterial,
          stepMaterial,
          touchedMaterial,
        ])
          material.dispose();
      },
    };
  },
};

/** The kinds of shape `shapeGeometry` can draw, in the order the ghost was built. */
const shapeGeometryKinds = new Set(["box", "sphere", "capsule"]);
