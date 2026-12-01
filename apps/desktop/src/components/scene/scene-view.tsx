"use client";

import { clsx } from "clsx";
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import * as THREE from "three";
import type {
  DataLink,
  MachineFrames,
  SignalInfo,
} from "@/lib/datalink/client";
import {
  builtSystem,
  freeName,
  parentsFor,
  partOf,
  placed,
  removable,
  reparented,
  withObstacle,
  withoutObstacle,
} from "@/lib/scene/build";
import {
  type FrameSystem,
  type PlacedScene,
  placeScene,
  WORLD,
} from "@/lib/scene/frame-system";
import { DEFAULT_SNAP, type Proposal } from "@/lib/scene/gizmo";
import { GoalPlanner } from "@/lib/scene/goal-planner";
import { inputIds, inputsAt } from "@/lib/scene/inputs";
import {
  type EntryInfo,
  type Located,
  locate,
  measure,
  measureRows,
  poseIn,
  type Readout,
  relativeTo,
  shapeSize,
} from "@/lib/scene/inspect";
import { momentKey, type PlotCursor, sceneMoment } from "@/lib/scene/moment";
import {
  baseWorld,
  goalFor,
  goalShapes,
  type MoveTarget,
  movedFrame,
  moveTargetOf,
  typedGoalWorld,
} from "@/lib/scene/move-goal";
import { moveLimits } from "@/lib/scene/move-limit";
import { armsOf, type GoalFields } from "@/lib/scene/plan";
import { planPreview, recordedPreview } from "@/lib/scene/plan-preview";
import { planRuns } from "@/lib/scene/plan-run";
import { compose, NO_TURN, ORIGIN, type Placement } from "@/lib/scene/pose";
import { POSE_WIDTH, poseRows } from "@/lib/scene/pose-text";
import {
  loadMeshSet,
  type MeshPart,
  type MeshSet,
  meshLookup,
} from "@/lib/scene/robot-meshes";
import {
  NOTHING_PICKED,
  type Picking,
  picked,
  type SceneTool,
  sceneKey,
} from "@/lib/scene/tools";
import type { ChooseBase } from "@/lib/scene/use-base-choices";
import {
  applyKey,
  type Bounds,
  boundsAround,
  boundsOf,
  fitFrom,
  fitOrbit,
  grownToHold,
  lookFrom,
  type Orbit,
  panned,
  screenAxes,
  turned,
  viewKey,
  zoomed,
} from "@/lib/scene/view";
import {
  entryId,
  frameId,
  isHidden,
  type ListedLayer,
  parseId,
  type TreeNode,
  worldTree,
} from "@/lib/scene/world-tree";
import { isSaveKey } from "@/lib/workbench/config";
import { errorSentence, sentence } from "@/lib/workbench/sentence";
import { Rolling } from "../trace-panel/stats";
import type { View } from "../trace-panel/view";
import { type PanelMotion, SidePanel } from "../ui/side-panel";
import { FLOATING, FOCUS, NUMBER, PILL_BUTTON } from "../ui/styles";
import {
  BuildBar,
  BuildEditor,
  BuildReviewView,
  BuildSaidView,
} from "./build-panel";
import { CalibrationPanel, useCameraNames } from "./calibration-panel";
import { TransformGizmo } from "./gizmo";
import { GoalCard } from "./goal-card";
import { GoalGhost } from "./goal-ghost";
import type { LayerEntry, LayerView, SceneMoment } from "./layer";
import { SCENE_LAYERS } from "./layers";
import { PlacedBy } from "./placed-by";
import { PlanShown, PlanStart } from "./plan-panel";
import { FOV, SceneRenderer } from "./renderer";
import { TimeStrip } from "./time-strip";
import { SceneToolbar } from "./toolbar";
import { useBuildMode } from "./use-build-mode";
import { WORLD_TREE_ID, WorldTree } from "./world-tree";

interface Props {
  link: DataLink;
  /** The signals of the machine or recording shown, to find the joints' among. */
  signals: readonly SignalInfo[];
  /** Where the scene is in time, written by the strip under it. */
  cursorRef: React.RefObject<PlotCursor | null>;
  /** The view in time the timeline's plots share, which the strip moves. */
  viewRef: React.RefObject<View>;
  /** Whether `link` plays back a recording. */
  playback: boolean;
  /** Changes when the machine's frame system does, to ask for it again. */
  revision: number | null;
  /** What places each base that drives, live; null for a recording played back. */
  placing?: MachineFrames | null;
  /** Chooses what places a base. */
  onPlaceBase?: ChooseBase;
  /**
   * The machine connected, by its address, whose speed limit plans run at and whose
   * first run is asked about; null for a recording or with none.
   */
  machine: string | null;
  /**
   * Arms whose drivers refuse every move, such as a humanoid's body: move mode and a
   * typed plan leave them, and what hangs from them, alone.
   */
  readOnly?: readonly string[];
  /** Arms this app sends small steps, since their drivers ignore the speed limit. */
  paced?: readonly string[];
  /**
   * Components whose links are drawn from their maker's meshes, with the set each
   * takes (`meshSetsOf`). The same array while the components are the same.
   */
  meshes?: readonly (readonly [string, string])[];
}

/** No arm that refuses every move. */
const NO_READ_ONLY: readonly string[] = [];

/** No component drawn from its maker's meshes. */
const NO_MESH_SETS: readonly (readonly [string, string])[] = [];

/** No link has a maker's mesh yet. */
const NO_MESH = (): MeshPart | null => null;

/** The frame system of a machine whose configuration gives no part a frame. */
const NO_FRAMES: FrameSystem = { frames: [] };

/** Degrees the view turns for each pixel the pointer drags. */
const TURN_PER_PIXEL = 0.4;
/** How far the pointer must move before a press becomes a drag rather than a pick. */
const DRAG_THRESHOLD = 4;
/** How close, at least, going to something selected brings the eye: 15 cm round it. */
const FIT_REACH = 150;
/** Where the choice to hide the World tree is kept between runs. */
const TREE_KEY = "disrupt.scene-tree.v1";
/** Most signals the strip asks about to learn how far back the engine holds. */
const STRIP_SIGNALS = 64;

/** The rows of a pose, by name, with their units. */
const POSE_NAMES = poseRows(ORIGIN).map(({ name, unit }) => ({ name, unit }));

/**
 * The Scene page: the machine in 3D at the moment the timeline's cursor is on, with the
 * World tree down the left, the tools floating over the top of the view, what is
 * selected in a quiet card at the right, and a strip of time along the bottom.
 *
 * Like the plots, live data never enters React state. Where things are lives in the
 * renderer and in refs, and the numbers in the inspector, the measurement and the
 * gizmo's proposal are written straight into the page by the drawing loop. React holds
 * what changes at a person's pace: the tree, what is selected, the tool.
 */
export function SceneView({
  link,
  signals,
  cursorRef,
  viewRef,
  playback,
  revision,
  placing = null,
  onPlaceBase,
  machine,
  readOnly = NO_READ_ONLY,
  paced = NO_READ_ONLY,
  meshes = NO_MESH_SETS,
}: Props) {
  /** Holds the canvas and takes the pointer and the keys that move the view. */
  const canvasHolder = useRef<HTMLDivElement>(null);
  const rendererRef = useRef<SceneRenderer | null>(null);
  const gizmoRef = useRef<TransformGizmo | null>(null);
  const orbitRef = useRef<Orbit | null>(null);
  const homeRef = useRef<Orbit | null>(null);
  const placedRef = useRef<PlacedScene | null>(null);
  const dirtyRef = useRef(true);
  /** Each link's maker's mesh, once its set has loaded; kept for a renderer made later. */
  const meshForRef =
    useRef<(frame: string, link: string) => MeshPart | null>(NO_MESH);
  const momentRef = useRef<HTMLSpanElement>(null);
  const poseRef = useRef<HTMLDListElement>(null);
  const proposedRef = useRef<HTMLDListElement>(null);
  const unknownRef = useRef<HTMLParagraphElement>(null);
  const measureRef = useRef<HTMLDListElement>(null);
  const labelsRef = useRef<HTMLDivElement>(null);
  const triadRef = useRef<HTMLDivElement>(null);
  /** Move mode's goal: its numbers in the inspector, and what the planner says at it. */
  const goalFieldsRef = useRef<HTMLDivElement>(null);
  const goalLabelRef = useRef<HTMLDivElement>(null);
  const ghostRef = useRef<GoalGhost | null>(null);
  /** Where move mode's arm end and the arm's base are at the moment shown. */
  const goalAtRef = useRef<{ world: Placement; base: Placement } | null>(null);
  /** The plan move mode put in the preview, to take it away again. */
  const movePlanRef = useRef<number | null>(null);
  /** A plan asked for at a release, until the scene has drawn it, for the benchmark. */
  const shownRef = useRef<{ plan: number; since: number } | null>(null);
  /** Each layer's place at the bottom right, by the layer's id. */
  const notesRef = useRef(new Map<string, HTMLElement>());

  const [system, setSystem] = useState<FrameSystem | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  /** Why the scene cannot be drawn in this window, when it cannot. */
  const [drawProblem, setDrawProblem] = useState<string | null>(null);
  /** What each layer says under the tree, by layer. */
  const [layerLines, setLayerLines] = useState<Record<string, string | null>>(
    {},
  );
  /** What each layer lists in the tree, by layer. */
  const [layerEntries, setLayerEntries] = useState<
    Record<string, readonly LayerEntry[]>
  >({});
  const [asked, setAsked] = useState(false);
  const [picking, setPicking] = useState<Picking>(NOTHING_PICKED);
  const [tool, setTool] = useState<SceneTool>("select");
  const [axes, setAxes] = useState(true);
  const [grid, setGrid] = useState(true);
  const [readout, setReadout] = useState<Readout>("world");
  const [snap, setSnap] = useState(false);
  const [hidden, setHidden] = useState<ReadonlySet<string>>(() => new Set());
  const [proposing, setProposing] = useState(false);
  const [treeShown, setTreeShown] = useState(true);
  const [treeMotion, setTreeMotion] = useState<PanelMotion>("instant");
  const [mac, setMac] = useState(true);
  /** Move mode: Move and Turn set a goal for the selected arm's end, to plan and run. */
  const [armMode, setArmMode] = useState(false);
  const planner = useMemo(
    () => new GoalPlanner((arm, goal) => link.plan(arm, goal), errorSentence),
    [link],
  );
  const goal = useSyncExternalStore(
    planner.subscribe,
    planner.current,
    planner.current,
  );

  // Build mode: frames and obstacles changed here and saved to the configuration.
  const build = useBuildMode(link, playback, system);
  /** The obstacle waiting for Delete to be confirmed. */
  const [confirming, setConfirming] = useState<string | null>(null);
  /**
   * The frame system the drawing loop places, with build mode's changes, and a count
   * that moves whenever it changes, to place the scene again at the same moment.
   * While a frame is dragged it holds the drag, ahead of React.
   */
  const liveRef = useRef<{ system: FrameSystem | null; version: number }>({
    system: null,
    version: 0,
  });
  const buildOnRef = useRef(false);
  buildOnRef.current = build.on;
  const buildCountRef = useRef(0);
  buildCountRef.current = build.count;
  const rawSystemRef = useRef(system);
  rawSystemRef.current = system;
  useEffect(() => {
    liveRef.current = {
      system: build.displayed,
      version: liveRef.current.version + 1,
    };
    dirtyRef.current = true;
  }, [build.displayed]);
  /**
   * The camera last calibrated in the panel at the right, and whether the panel is
   * open. Put away (by Close, Escape, build mode or move mode) it stays in the page with
   * its pictures, until another camera is calibrated.
   */
  const [calibrating, setCalibrating] = useState<string | null>(null);
  const [calibrationOpen, setCalibrationOpen] = useState(false);
  const calibrationOpenRef = useRef(false);
  calibrationOpenRef.current = calibrationOpen;
  const cameraNames = useCameraNames(link, playback);

  useEffect(() => {
    setMac(/Mac|iPhone|iPad/.test(navigator.userAgent));
    setTreeShown(localStorage.getItem(TREE_KEY) !== "hidden");
  }, []);

  // What the loop reads, always the latest, without starting it again.
  const pickingRef = useRef(picking);
  pickingRef.current = picking;
  const toolRef = useRef(tool);
  toolRef.current = tool;
  const readoutRef = useRef(readout);
  readoutRef.current = readout;
  const systemRef = useRef(system);
  systemRef.current = build.displayed;
  const entriesRef = useRef(layerEntries);
  entriesRef.current = layerEntries;
  const buildRef = build.buildRef;
  /**
   * Whether move mode can be on: never for a recording, nor in build mode, nor while
   * build mode has changes not saved, since the scene then shows frames the machine
   * does not have, and a plan is made for the machine as it is.
   */
  const moveAllowed = !playback && !build.on && build.count === 0;
  // What move mode moves: only while moving or turning.
  const moveTarget: MoveTarget | null =
    armMode && moveAllowed && (tool === "translate" || tool === "rotate")
      ? moveTargetOf(system, picking.selected, readOnly)
      : null;
  const moveKey = moveTarget
    ? `${moveTarget.arm}|${moveTarget.part ?? ""}`
    : "";
  const targetRef = useRef(moveTarget);
  targetRef.current = moveTarget;
  /** Whether the selection is something move mode could move, for the toolbar. */
  const movable =
    !playback && moveTargetOf(system, picking.selected, readOnly) !== null;
  // Each mesh set the components take, fetched once from the app's own files; a set
  // that will not load leaves its links their shapes.
  useEffect(() => {
    let current = true;
    const sets = [...new Set(meshes.map(([, set]) => set))];
    void Promise.allSettled(
      sets.map(async (set) => [set, await loadMeshSet(set)] as const),
    ).then((results) => {
      if (!current) return;
      const loaded = new Map<string, MeshSet>();
      for (const result of results) {
        if (result.status === "fulfilled") loaded.set(...result.value);
        else console.warn(result.reason);
      }
      meshForRef.current = meshLookup(meshes, loaded);
      rendererRef.current?.setMeshes(meshForRef.current);
      dirtyRef.current = true;
    });
    return () => {
      current = false;
    };
  }, [meshes]);
  const readOnlyRef = useRef(readOnly);
  readOnlyRef.current = readOnly;
  const moveAllowedRef = useRef(moveAllowed);
  moveAllowedRef.current = moveAllowed;

  // The frame system, asked for again whenever the machine's changes.
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new revision is what asks again
  useEffect(() => {
    let current = true;
    link
      .frameSystem()
      .then((reply) => {
        if (!current) return;
        setSystem(reply.system);
        setProblem(null);
        setAsked(true);
      })
      .catch((error: unknown) => {
        if (!current) return;
        setProblem(
          sentence(error instanceof Error ? error.message : String(error)),
        );
        setAsked(true);
      });
    return () => {
      current = false;
    };
  }, [link, revision]);

  // The tree's frames and shapes, from the world outwards; where they are does not
  // change it.
  const structure = useMemo(
    () => (build.displayed ? placeScene(build.displayed, () => 0) : null),
    [build.displayed],
  );
  const notDrawn = useMemo(
    () =>
      structure
        ? [
            ...new Set(
              structure.geometries
                .filter(
                  (g) => g.shape.kind === "mesh" || g.shape.kind === "points",
                )
                .map((g) => g.frame),
            ),
          ]
        : [],
    [structure],
  );
  const listed = useMemo<ListedLayer[]>(
    () =>
      SCENE_LAYERS.map((layer) => ({
        id: layer.id,
        title: layer.title,
        entries: layerEntries[layer.id] ?? [],
      })),
    [layerEntries],
  );
  const nodes = useMemo(
    () => worldTree(structure, listed),
    [structure, listed],
  );
  const nodeMap = useMemo(
    () => new Map<string, TreeNode>(nodes.map((n) => [n.id, n])),
    [nodes],
  );
  const ids = useMemo(
    () => (system ? inputIds(system, signals) : new Map<string, number>()),
    [system, signals],
  );
  // The joints first, so the strip's moment is theirs; then enough others to learn
  // how far back the engine holds.
  const stripIds = useMemo(() => {
    const joints = [...ids.values()];
    const others = signals
      .map((signal) => signal.id)
      .filter((id) => !joints.includes(id));
    return [...joints, ...others].slice(0, STRIP_SIGNALS);
  }, [ids, signals]);

  /** What a layer said of the thing it shows under `id`, for the inspector. */
  const entryInfo = useCallback(
    (layer: string, id: string): EntryInfo | null =>
      entriesRef.current[layer]?.find((entry) => entry.id === id) ?? null,
    [],
  );

  /** Where the thing with the tree's `id` is now. */
  const located = useCallback(
    (id: string | null | undefined): Located | null => {
      const placed = placedRef.current;
      if (!id || !placed) return null;
      return locate(id, systemRef.current, placed, entryInfo);
    },
    [entryInfo],
  );

  // Something selected or measured that has gone from the tree is let go of.
  useEffect(() => {
    setPicking((current) => {
      const selected =
        current.selected && nodeMap.has(current.selected)
          ? current.selected
          : null;
      const measured = current.measured.filter((id) => nodeMap.has(id));
      return selected === current.selected &&
        measured.length === current.measured.length
        ? current
        : { selected, measured };
    });
  }, [nodeMap]);

  // The renderer is told what is selected, hidden and listed at once, and draws it at
  // its next frame.
  useEffect(() => {
    const renderer = rendererRef.current;
    if (!renderer) return;
    renderer.setSelected(
      [picking.selected, ...picking.measured].filter(
        (id): id is string => id !== null,
      ),
    );
    dirtyRef.current = true;
  }, [picking]);
  useEffect(() => {
    rendererRef.current?.setHidden((id) => isHidden(id, nodeMap, hidden));
    dirtyRef.current = true;
  }, [hidden, nodeMap]);
  useEffect(() => {
    rendererRef.current?.setEntries(
      Object.entries(layerEntries).flatMap(([layer, entries]) =>
        entries.map((entry) => ({
          id: entryId(layer, entry.id),
          object: entry.object,
        })),
      ),
    );
    dirtyRef.current = true;
  }, [layerEntries]);
  useEffect(() => {
    rendererRef.current?.setAxes(axes);
    rendererRef.current?.setGrid(grid);
    dirtyRef.current = true;
  }, [axes, grid]);
  // The gizmo moves or turns the selected frame, the world's own axes aside.
  useEffect(() => {
    const gizmo = gizmoRef.current;
    if (!gizmo) return;
    const frame = parseId(picking.selected ?? "");
    const on =
      (tool === "translate" || tool === "rotate") &&
      (moveKey !== "" ||
        (frame?.kind === "frame" &&
          frame.frame !== WORLD &&
          (!build.on ||
            (build.build !== null &&
              partOf(build.build, frame.frame) !== null))));
    gizmo.setMode(on ? tool : null);
    gizmo.setSpace(readout === "world" ? "world" : "local");
    gizmo.setSnap(snap ? DEFAULT_SNAP : null);
    if (!on) gizmo.setTarget(null);
    dirtyRef.current = true;
  }, [tool, readout, snap, picking.selected, moveKey, build.on, build.build]);
  // Move mode is for moving and turning, and never for a recording or in build mode.
  useEffect(() => {
    if ((tool !== "translate" && tool !== "rotate") || playback || build.on)
      setArmMode(false);
  }, [tool, playback, build.on]);
  // Numbers written in the inspector change with the readout too.
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new readout is what asks again
  useEffect(() => {
    dirtyRef.current = true;
  }, [readout]);

  // The renderer lives as long as the page, on a canvas of its own: a canvas whose
  // context was let go of can never draw again, so a renderer made after another
  // (as React makes one twice in development) needs a new one.
  // biome-ignore lint/correctness/useExhaustiveDependencies: build mode's state is read through its ref, which lives as long as the page
  useEffect(() => {
    const holder = canvasHolder.current;
    if (!holder) return;
    const canvas = document.createElement("canvas");
    canvas.className = "block size-full";
    canvas.dataset.testid = "scene-canvas";
    holder.append(canvas);
    let renderer: SceneRenderer;
    try {
      renderer = new SceneRenderer(canvas);
    } catch (error) {
      canvas.remove();
      setDrawProblem(
        sentence(
          `This window cannot draw in 3D: ${error instanceof Error ? error.message : String(error)}`,
        ),
      );
      return;
    }
    let proposingNow = false;
    const gizmo = new TransformGizmo((proposal) => {
      writeProposal(proposedRef.current, proposal, readoutRef.current);
      // Told on every move of a drag; React hears only of a change.
      if (proposingNow !== (proposal !== null)) {
        proposingNow = proposal !== null;
        setProposing(proposingNow);
      }
      // A goal let go of takes its plan with it.
      if (!proposal) dropGoalRef.current();
      dirtyRef.current = true;
      // In build mode the frame itself follows the drag, ahead of React.
      const base = buildRef.current;
      const raw = rawSystemRef.current;
      if (!buildOnRef.current || !base || !raw) return;
      const frame = parseId(proposal?.id ?? "");
      const live =
        proposal && frame?.kind === "frame"
          ? placed(base, frame.frame, proposal.inParent)
          : base;
      liveRef.current = {
        system: builtSystem(raw, live),
        version: liveRef.current.version + 1,
      };
    });
    const ghost = new GoalGhost();
    renderer.overlay.add(gizmo.object, ghost.object);
    renderer.setMeshes(meshForRef.current);
    rendererRef.current = renderer;
    gizmoRef.current = gizmo;
    ghostRef.current = ghost;
    dirtyRef.current = true;
    return () => {
      rendererRef.current = null;
      gizmoRef.current = null;
      ghostRef.current = null;
      ghost.dispose();
      gizmo.dispose();
      renderer.dispose();
      canvas.remove();
    };
  }, []);

  // The drawing loop: follows the cursor's moment, places the scene there, draws. A
  // live machine with no frames still has a scene: what programs draw in it.
  useEffect(() => {
    const renderer = rendererRef.current;
    const gizmo = gizmoRef.current;
    const shown = system ?? (asked && !playback ? NO_FRAMES : null);
    if (!renderer || !gizmo || !shown) return;
    // The page's settings, as React last had them.
    renderer.setSelected(
      [pickingRef.current.selected, ...pickingRef.current.measured].filter(
        (id): id is string => id !== null,
      ),
    );
    let stopped = false;
    let busy = false;
    let shownKey = "";
    /** The moment last placed, and how its joints were then, to place it again at once. */
    let shownMoment = "";
    let lastInput: ((signal: string) => number | null) | null = null;
    const current = () => liveRef.current.system ?? shown;
    let placedOnce = false;
    /** What the home view and the floor were last fitted to. */
    let homeBounds: Bounds | null = null;
    let drawn = 0;
    // How long each draw takes, for the benchmark. Opened with `measure=scene`, each
    // draw waits for the GPU to finish, so the time is the whole cost; otherwise only
    // the CPU's part is timed, which costs nothing.
    const measuring =
      new URLSearchParams(window.location.search).get("measure") === "scene";
    const drawMs = new Rolling(600);
    const layers: LayerView[] = SCENE_LAYERS.map((layer) => {
      const group = new THREE.Group();
      group.name = layer.id;
      renderer.layers.add(group);
      let listedNow: readonly LayerEntry[] = [];
      return layer.attach({
        group,
        link,
        playback,
        redraw: () => {
          dirtyRef.current = true;
        },
        say: (line) =>
          setLayerLines((current) =>
            (current[layer.id] ?? null) === line
              ? current
              : { ...current, [layer.id]: line },
          ),
        note: notesRef.current.get(layer.id) ?? document.createElement("p"),
        pixels: () => {
          const view = canvasHolder.current;
          return view ? view.clientWidth * view.clientHeight : 0;
        },
        list: (entries) => {
          // The same things again change nothing, so a layer may call this freely.
          if (sameEntries(entries, listedNow)) return;
          listedNow = entries;
          setLayerEntries((current) => ({ ...current, [layer.id]: entries }));
        },
      });
    });
    const signalIds = [...ids.values()];

    const place = (placed: PlacedScene, moment: SceneMoment) => {
      placedRef.current = placed;
      if (!placedOnce) {
        placedOnce = true;
        const bounds = boundsOf(placed);
        homeBounds = bounds;
        renderer.resize();
        renderer.fit(bounds);
        const home = fitOrbit(bounds, renderer.aspect, FOV);
        homeRef.current = home;
        orbitRef.current ??= home;
      } else {
        // A rover that drives out of what the scene was fitted to grows the floor, and
        // the home view with it; the view itself follows only while the person has
        // not moved it, so a moving rover never fights their orbiting.
        const grown = grownToHold(homeBounds, placed);
        if (grown) {
          homeBounds = grown;
          renderer.fit(grown);
          const unmoved = orbitRef.current === homeRef.current;
          homeRef.current = fitOrbit(grown, renderer.aspect, FOV);
          if (unmoved) orbitRef.current = homeRef.current;
        }
      }
      renderer.setScene(placed);
      for (const layer of layers) layer.show(moment, placed);
      const moments = momentRef.current;
      if (moments) {
        // The exact moment shown, for reading back where the scene is in time.
        moments.dataset.tNs = moment.tNs === null ? "" : String(moment.tNs);
        moments.dataset.live = String(moment.live);
      }
      dirtyRef.current = true;
    };

    /** The gizmo follows the frame it is on, wherever it is at the moment shown. */
    const aimGizmo = (live: boolean) => {
      const target = targetRef.current;
      const frames = systemRef.current;
      const scene = placedRef.current;
      if (target) {
        // Move mode: on the arm's end, or the part, as the arm's base sees it. A plan
        // is of the machine now, so only while the scene follows it live.
        const at = scene?.frames.find(
          (f) => f.name === movedFrame(target),
        )?.world;
        if (!live || !frames || !scene || !at) {
          goalAtRef.current = null;
          gizmo.setTarget(null);
          return;
        }
        const base = baseWorld(frames, scene, target.arm);
        goalAtRef.current = { world: at, base };
        gizmo.setTarget({
          id: `goal:${movedFrame(target)}`,
          world: at,
          parentWorld: base,
        });
        return;
      }
      goalAtRef.current = null;
      const id = pickingRef.current.selected;
      const frame = parseId(id ?? "");
      if (!id || frame?.kind !== "frame" || frame.frame === WORLD) {
        gizmo.setTarget(null);
        return;
      }
      const at = located(id);
      // Build mode places a frame's origin, which for an arm is before its joints.
      const model = buildOnRef.current
        ? liveRef.current.system?.frames.find((f) => f.name === frame.frame)
        : null;
      const world =
        at && model?.model
          ? compose(at.parentWorld ?? ORIGIN, model.offset)
          : at?.world;
      gizmo.setTarget(
        at && world
          ? { id, world, parentWorld: at.parentWorld ?? ORIGIN }
          : null,
      );
    };

    /** The numbers in the inspector and the measurement, written in place. */
    const writeNumbers = () => {
      const readoutNow = readoutRef.current;
      const selected = located(pickingRef.current.selected);
      const pose = poseRef.current;
      if (pose && selected) {
        writeRows(
          pose,
          poseRows(poseIn(readoutNow, selected.world, selected.parentWorld)),
        );
      }
      const unknown = unknownRef.current;
      if (unknown) {
        unknown.hidden = !selected?.unknown;
        if (selected?.unknown) {
          // A base that drives is lost, not posed at zero.
          const drives = placedRef.current?.frames.some(
            (f) => f.driven && frameId(f.name) === pickingRef.current.selected,
          );
          const said = drives
            ? "Where it was then is not known, so it is shown where it started."
            : "Where its joints were then is not known, so they are shown at zero.";
          if (unknown.textContent !== said) unknown.textContent = said;
        }
      }
      writeProposal(proposedRef.current, gizmo.proposal, readoutNow);
      writeGoal(
        goalFieldsRef.current,
        gizmo.proposal,
        goalAtRef.current,
        readoutNow,
      );
      const [a, b] = pickingRef.current.measured.map(located);
      const box = measureRef.current;
      if (box && a && b)
        writeRows(box, measureRows(measure(a.world, b.world, readoutNow)));
      renderer.setMeasure(
        a ? [a.world.x, a.world.y, a.world.z] : null,
        a && b ? [b.world.x, b.world.y, b.world.z] : null,
      );
    };

    /** Names beside what is selected and measured, in the view. */
    const writeLabels = () => {
      const said = goalLabelRef.current;
      if (said) {
        const at = gizmo.proposal?.world;
        // Placed only when it has something to say: reading its size costs a layout.
        const point =
          at && targetRef.current && said.firstElementChild
            ? renderer.project([at.x, at.y, at.z])
            : null;
        said.hidden = point === null;
        // Kept inside the view, at the edge nearest a goal beyond it.
        const view = canvasHolder.current;
        if (point && view) {
          const x = Math.min(
            Math.max(point.x, 0),
            Math.max(0, view.clientWidth - said.offsetWidth),
          );
          const y = Math.min(
            Math.max(point.y, 0),
            Math.max(0, view.clientHeight - said.offsetHeight),
          );
          said.style.transform = `translate(${Math.round(x)}px, ${Math.round(y)}px)`;
        }
      }
      const box = labelsRef.current;
      if (!box) return;
      for (const label of box.querySelectorAll<HTMLElement>("[data-label]")) {
        const at = located(label.dataset.label);
        const point = at
          ? renderer.project([at.world.x, at.world.y, at.world.z])
          : null;
        label.hidden = point === null;
        if (point)
          label.style.transform = `translate(${Math.round(point.x)}px, ${Math.round(point.y)}px)`;
      }
    };

    /** The small axes in the corner, turned as the view is. */
    const writeTriad = (orbit: Orbit) => {
      const triad = triadRef.current;
      if (!triad) return;
      screenAxes(orbit).forEach(([right, up], axis) => {
        const line = triad.querySelector<SVGLineElement>(
          `line[data-axis="${axis}"]`,
        );
        line?.setAttribute("x2", (28 + right * 18).toFixed(1));
        line?.setAttribute("y2", (28 - up * 18).toFixed(1));
        const letter = triad.querySelector<HTMLElement>(
          `button[data-axis="${axis}"]`,
        );
        if (letter)
          letter.style.transform = `translate(${(28 + right * 25).toFixed(1)}px, ${(28 - up * 25).toFixed(1)}px)`;
      });
    };

    const tick = () => {
      if (stopped) return;
      frame = requestAnimationFrame(tick);
      if (renderer.resize()) {
        dirtyRef.current = true;
        if (homeRef.current && placedRef.current) {
          // A view the person has not moved yet is fitted again to the new size.
          const unmoved = orbitRef.current === homeRef.current;
          homeRef.current = fitOrbit(
            boundsOf(placedRef.current),
            renderer.aspect,
            FOV,
          );
          if (unmoved) orbitRef.current = homeRef.current;
        }
      }
      const moment = sceneMoment(cursorRef.current, playback);
      const momentNow = momentKey(moment);
      // Build mode's changes place the scene again at the same moment.
      const key = `${momentNow}|${liveRef.current.version}`;
      if (!busy && key !== shownKey) {
        shownKey = key;
        const sameMoment = momentNow === shownMoment;
        shownMoment = momentNow;
        if (signalIds.length === 0 || moment.tNs === null) {
          place(
            placeScene(current(), () => null),
            moment,
          );
        } else if (sameMoment && lastInput) {
          place(placeScene(current(), lastInput), moment);
        } else {
          busy = true;
          const tNs = moment.tNs;
          link
            .read({ signals: signalIds, t0Ns: tNs, t1Ns: tNs })
            .then((readings) => {
              lastInput = inputsAt(readings, ids);
              if (!stopped) place(placeScene(current(), lastInput), moment);
            })
            .catch(() => {
              // Asked again at the next moment; a link that has gone is said elsewhere.
              shownKey = "";
              shownMoment = "";
            })
            .finally(() => {
              busy = false;
            });
        }
      }
      const orbit = orbitRef.current;
      if (dirtyRef.current && orbit && placedRef.current) {
        dirtyRef.current = false;
        renderer.setOrbit(orbit);
        aimGizmo(moment.live);
        gizmo.place(renderer.eye, renderer.height);
        const target = targetRef.current;
        const proposal = gizmo.proposal;
        ghostRef.current?.show(
          target && proposal && systemRef.current
            ? goalShapes(
                systemRef.current,
                placedRef.current,
                target,
                proposal.world,
              )
            : null,
        );
        writeNumbers();
        drawMs.add(measuring ? renderer.renderTimed() : renderer.render());
        writeLabels();
        writeTriad(orbit);
        // Counted where tests and benchmarks can read it.
        drawn += 1;
        const view = canvasHolder.current;
        // From letting go of a drag to the plan drawn, for tests and the benchmark.
        const asked = shownRef.current;
        if (
          view &&
          asked &&
          notesRef.current.get("planned-motion")?.dataset.plan ===
            String(asked.plan)
        ) {
          view.dataset.planShownMs = (performance.now() - asked.since).toFixed(
            0,
          );
          shownRef.current = null;
        }
        if (view) {
          view.dataset.drawn = String(drawn);
          // Where the eye is, for tests: turn, tilt and distance, then what it looks at.
          view.dataset.orbit = [
            orbit.azimuth,
            orbit.elevation,
            orbit.distance,
            ...orbit.target,
          ]
            .map((n) => n.toFixed(3))
            .join(" ");
          // Where the gizmo and its handles are on screen, for tests to grab.
          const handles = gizmo.handlePoints((at) => renderer.project(at));
          const round = (p: { x: number; y: number } | null) =>
            p ? [Math.round(p.x), Math.round(p.y)] : null;
          view.dataset.gizmo = handles
            ? JSON.stringify({
                at: round(handles.at),
                handles: handles.handles.map(round),
              })
            : "";
          if (drawn % 30 === 0) {
            view.dataset.drawP50 = String(drawMs.percentile(50));
            view.dataset.drawP95 = String(drawMs.percentile(95));
            view.dataset.drawCalls = String(renderer.drawCalls);
          }
        }
      }
    };
    let frame = requestAnimationFrame(tick);
    return () => {
      stopped = true;
      cancelAnimationFrame(frame);
      for (const layer of layers) layer.dispose();
      renderer.layers.clear();
    };
  }, [system, asked, ids, link, playback, cursorRef, located]);

  /** Lets go of move mode's goal: no plan for it is shown or made any more. */
  const dropGoal = useCallback(() => {
    planner.drop();
    planRuns.cancel();
    shownRef.current = null;
    const mine = movePlanRef.current;
    movePlanRef.current = null;
    if (mine !== null && planPreview.ownPlan()?.plan.plan === mine)
      planPreview.setOwn(null);
  }, [planner]);
  const dropGoalRef = useRef(dropGoal);
  dropGoalRef.current = dropGoal;

  /** Plans move mode's goal as the gizmo proposes it, superseding any plan before. */
  const planGoal = useCallback(() => {
    const target = targetRef.current;
    const proposal = gizmoRef.current?.proposal;
    const at = goalAtRef.current;
    if (!target || !proposal || !at) return;
    planner.plan(target.arm, goalFor(target, proposal.world, at.base));
  }, [planner]);

  // A plan made for the goal is shown, and run, as any plan of the operator's own.
  useEffect(
    () =>
      planner.subscribe(() => {
        const now = planner.current();
        // What is said beside the goal changes, and is placed at the next frame.
        dirtyRef.current = true;
        if (now.kind === "planned") {
          movePlanRef.current = now.plan.plan;
          shownRef.current = { plan: now.plan.plan, since: now.since };
          planPreview.setOwn({ plan: now.plan, agent: null, call: null });
          return;
        }
        const mine = movePlanRef.current;
        movePlanRef.current = null;
        if (mine !== null && planPreview.ownPlan()?.plan.plan === mine)
          planPreview.setOwn(null);
      }),
    [planner],
  );
  // A plan run, discarded or replaced on its card takes the goal with it: once run, the
  // arm stands at the goal and the gizmo follows it again.
  useEffect(
    () =>
      planPreview.subscribe(() => {
        const mine = movePlanRef.current;
        if (mine !== null && planPreview.ownPlan()?.plan.plan !== mine)
          gizmoRef.current?.clear();
      }),
    [],
  );
  // Another machine, or this page closing, forgets the goal.
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new link is what forgets it
  useEffect(() => () => dropGoalRef.current(), [link]);
  // The speed limit runs go at on this machine, shown where a plan is run.
  useEffect(() => {
    if (machine && !playback) void moveLimits.load(link);
  }, [link, machine, playback]);

  /** Enter: runs the plan shown for the goal, or plans the goal. */
  const enter = useCallback((): boolean => {
    if (!targetRef.current) return false;
    const now = planner.current();
    const shown = planPreview.current();
    if (
      now.kind === "planned" &&
      shown?.agent === null &&
      shown.plan.plan === now.plan.plan
    ) {
      const plan = now.plan.plan;
      if (machine === null) return false;
      // Asks first the first time on this machine; Enter again runs it.
      const speed = moveLimits.current().limit?.speedDegS;
      void planRuns.request(plan, machine, () => link.runPlan(plan, speed));
      return true;
    }
    if (now.kind === "planning" || !gizmoRef.current?.proposal) return false;
    planGoal();
    return true;
  }, [planner, link, planGoal, machine]);

  /** A goal typed as numbers in the inspector: proposed there, then planned. */
  const typeGoal = useCallback(
    (fields: GoalFields) => {
      const at = goalAtRef.current;
      if (!at) return;
      const world = typedGoalWorld(
        fields,
        readoutRef.current !== "world",
        at.base,
      );
      if (typeof world === "string") {
        planner.drop();
        return;
      }
      gizmoRef.current?.proposeAt(world);
      dirtyRef.current = true;
      planGoal();
    },
    [planner, planGoal],
  );

  /** E: moves the selected arm, or the only arm when nothing is selected; again leaves. */
  const toggleMove = useCallback(() => {
    if (playback || !systemRef.current) return false;
    if (targetRef.current) {
      setArmMode(false);
      return true;
    }
    // Changes not saved are frames the machine does not have; plans are made for it.
    if (buildCountRef.current > 0) return false;
    // One mode at a time: moving an arm leaves build mode, which has nothing unsaved.
    if (buildOnRef.current) build.leave();
    setCalibrationOpen(false);
    if (
      !moveTargetOf(
        systemRef.current,
        pickingRef.current.selected,
        readOnlyRef.current,
      )
    ) {
      const arms = armsOf(systemRef.current, readOnlyRef.current);
      if (arms.length !== 1 || !arms[0]) return false;
      setPicking({ selected: frameId(arms[0]), measured: [] });
    }
    if (toolRef.current !== "translate" && toolRef.current !== "rotate")
      setTool("translate");
    setArmMode(true);
    return true;
  }, [playback, build.leave]);

  const moveView = useCallback((change: (orbit: Orbit) => Orbit) => {
    const orbit = orbitRef.current;
    if (!orbit) return;
    orbitRef.current = change(orbit);
    dirtyRef.current = true;
  }, []);

  const pick = useCallback(
    (id: string | null, add: boolean) => {
      // In build mode an obstacle is changed as a whole: its shape picks its frame.
      const named = parseId(id ?? "");
      const base = buildRef.current;
      const whole =
        buildOnRef.current &&
        base &&
        named?.kind === "shape" &&
        partOf(base, named.frame)?.obstacle
          ? frameId(named.frame)
          : id;
      setConfirming(null);
      setPicking((current) => picked(current, whole, toolRef.current, add));
    },
    [buildRef],
  );

  const toggleHidden = useCallback((id: string) => {
    setHidden((current) => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }, []);

  /** Brings what is selected into view from where the eye is, or everything. */
  const fit = useCallback(() => {
    const renderer = rendererRef.current;
    const selected = located(pickingRef.current.selected);
    if (selected && pickingRef.current.selected !== frameId(WORLD)) {
      const reach = Math.max(
        FIT_REACH,
        selected.shape ? sizeOf(selected.shape) : 0,
      );
      moveView((orbit) =>
        fitFrom(
          orbit,
          boundsAround(
            [selected.world.x, selected.world.y, selected.world.z],
            reach,
          ),
          renderer?.aspect ?? 1,
          FOV,
        ),
      );
      return;
    }
    const home = homeRef.current;
    if (home) moveView(() => home);
  }, [located, moveView]);

  const toggleTree = useCallback((motion: PanelMotion) => {
    setTreeMotion(motion);
    // Focus inside a tree about to vanish would be lost; the view takes it.
    if (document.activeElement?.closest(`#${WORLD_TREE_ID}`))
      canvasHolder.current?.focus();
    setTreeShown((shown) => {
      localStorage.setItem(TREE_KEY, shown ? "hidden" : "shown");
      return !shown;
    });
  }, []);

  /**
   * Lets go of what is proposed, then what is measured, then what is selected, then
   * leaves build mode: a step back each time.
   */
  const letGo = useCallback((): boolean => {
    if (confirmingRef.current) {
      setConfirming(null);
      return true;
    }
    const gizmo = gizmoRef.current;
    if (gizmo?.proposal) {
      gizmo.clear();
      return true;
    }
    if (targetRef.current) {
      if (planner.current().kind !== "none") {
        dropGoal();
        return true;
      }
      setArmMode(false);
      return true;
    }
    const now = pickingRef.current;
    if (now.measured.length > 0) {
      setPicking({ ...now, measured: [] });
      return true;
    }
    if (now.selected) {
      setPicking(NOTHING_PICKED);
      return true;
    }
    if (buildOnRef.current) {
      leaveBuildRef.current();
      return true;
    }
    if (calibrationOpenRef.current) {
      setCalibrationOpen(false);
      return true;
    }
    return false;
  }, [planner, dropGoal]);
  const confirmingRef = useRef(confirming);
  confirmingRef.current = confirming;
  const leaveBuildRef = useRef(build.leave);
  leaveBuildRef.current = build.leave;

  /**
   * Build mode coming on: the configuration is being read. Keys pressed meanwhile wait
   * for it rather than being lost, as `b` then `o` typed at once would be.
   */
  const enteringRef = useRef<Promise<boolean> | null>(null);

  /** Turns build mode on, with the gizmo ready to move what is selected, or off. */
  const toggleBuild = useCallback(() => {
    const entering = enteringRef.current;
    if (entering) {
      void entering.then((on) => {
        if (on) toggleBuild();
      });
      return;
    }
    if (buildOnRef.current) {
      build.leave();
      setConfirming(null);
      return;
    }
    // One mode at a time: building leaves move mode, and drops its goal.
    setArmMode(false);
    setCalibrationOpen(false);
    const coming = build.enter().then((on) => {
      // Before the page draws again, for what waited on it.
      if (on) buildOnRef.current = true;
      if (enteringRef.current === coming) enteringRef.current = null;
      return on;
    });
    enteringRef.current = coming;
    setTool((now) =>
      now === "select" || now === "measure" ? "translate" : now,
    );
  }, [build.enter, build.leave]);

  /**
   * Calibrates `camera` in the panel at the right. One mode at a time: it leaves move
   * mode and build mode, and waits while build mode has changes not saved, which are
   * frames the machine does not have yet.
   */
  const openCalibration = useCallback(
    (camera: string) => {
      if (buildCountRef.current > 0) return;
      if (buildOnRef.current) build.leave();
      setArmMode(false);
      setCalibrating(camera);
      setCalibrationOpen(true);
    },
    [build.leave],
  );

  /**
   * Adds an obstacle where the view looks, hung from what is selected (or the world),
   * selects it, and readies the gizmo to move it.
   */
  const addObstacle = useCallback(() => {
    const base = buildRef.current;
    const raw = rawSystemRef.current;
    const orbit = orbitRef.current;
    if (!buildOnRef.current || !base || !raw) return;
    const selected = parseId(pickingRef.current.selected ?? "");
    const parent = selected?.kind === "frame" ? selected.frame : WORLD;
    const parentAt =
      parent === WORLD ? ORIGIN : (located(frameId(parent))?.world ?? ORIGIN);
    const target: Placement = orbit
      ? {
          x: orbit.target[0],
          y: orbit.target[1],
          z: orbit.target[2],
          rotation: NO_TURN,
        }
      : ORIGIN;
    const names = (liveRef.current.system ?? raw).frames.map((f) => f.name);
    const name = freeName(base, names);
    build.setBuild(
      withObstacle(base, name, parent, relativeTo(parentAt, target)),
    );
    setPicking({ selected: frameId(name), measured: [] });
    setTool((now) => (now === "rotate" ? now : "translate"));
  }, [buildRef, build.setBuild, located]);

  /** Asks before taking out the obstacle selected. */
  const askRemove = useCallback(() => {
    const base = buildRef.current;
    const selected = parseId(pickingRef.current.selected ?? "");
    if (!buildOnRef.current || !base || selected?.kind !== "frame")
      return false;
    if (!removable(base, selected.frame)) return false;
    setConfirming(selected.frame);
    return true;
  }, [buildRef]);

  const remove = useCallback(
    (name: string) => {
      const base = buildRef.current;
      if (base) build.setBuild(withoutObstacle(base, name));
      setConfirming(null);
      setPicking(NOTHING_PICKED);
      canvasHolder.current?.focus();
    },
    [buildRef, build.setBuild],
  );

  // The page's keys, wherever in it the keyboard is, or with the keyboard nowhere,
  // except where words are typed.
  const sectionRef = useRef<HTMLElement>(null);
  const onPageKey = (event: KeyboardEvent) => {
    if (event.defaultPrevented) return;
    const target = event.target as HTMLElement;
    const here =
      target === document.body || sectionRef.current?.contains(target);
    // Saving what build mode changed works from its fields too.
    if (here && build.count > 0 && isSaveKey(event, mac)) {
      event.preventDefault();
      (target as HTMLInputElement).blur?.();
      void build.save();
      return;
    }
    if (
      !here ||
      target.closest("input, textarea, select, [contenteditable=true]")
    )
      return;
    const action = sceneKey(event, mac);
    if (!action) return;
    // Enter on a button or slider is that control's own.
    if (
      action.kind === "enter" &&
      target.closest("button, a, [role=slider], [role=treeitem]")
    )
      return;
    switch (action.kind) {
      case "tool":
        setTool(action.tool);
        break;
      case "fit":
        fit();
        break;
      case "axes":
        setAxes((on) => !on);
        break;
      case "grid":
        setGrid((on) => !on);
        break;
      case "readout":
        setReadout((now) => (now === "world" ? "parent" : "world"));
        break;
      case "snap":
        setSnap((on) => !on);
        break;
      case "tree":
        toggleTree("instant");
        break;
      case "look":
        moveView((orbit) => lookFrom(orbit, action.along));
        break;
      case "escape":
        if (!letGo()) return;
        break;
      case "build":
        if (playback) return;
        toggleBuild();
        break;
      case "obstacle":
        if (enteringRef.current) {
          void enteringRef.current.then((on) => {
            if (on) addObstacle();
          });
          break;
        }
        if (!build.on) return;
        addObstacle();
        break;
      case "delete":
        if (!askRemove()) return;
        break;
      case "save":
        // Nothing to save leaves the key to the rest of the app.
        return;
      case "move":
        if (!toggleMove()) return;
        break;
      case "enter":
        if (!enter()) return;
        break;
    }
    event.preventDefault();
  };
  const onPageKeyRef = useRef(onPageKey);
  onPageKeyRef.current = onPageKey;
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => onPageKeyRef.current(event);
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  // Pointer: drag to turn, Shift-drag or the other buttons to move, wheel to come
  // closer; a drag on one of the gizmo's handles moves or turns the frame instead.
  const press = useRef<{
    x: number;
    y: number;
    moved: boolean;
    pan: boolean;
    gizmo: boolean;
  } | null>(null);
  const rayFrom = (event: React.PointerEvent<HTMLDivElement>) => {
    const box = event.currentTarget.getBoundingClientRect();
    return rendererRef.current?.rayAt(
      event.clientX - box.left,
      event.clientY - box.top,
    );
  };
  const onPointerDown = (event: React.PointerEvent<HTMLDivElement>) => {
    event.currentTarget.setPointerCapture(event.pointerId);
    const ray = event.button === 0 ? rayFrom(event) : undefined;
    const grabbed = ray ? (gizmoRef.current?.press(ray) ?? false) : false;
    // A new drag of the goal supersedes any plan for the goal before it.
    if (grabbed && targetRef.current) dropGoal();
    press.current = {
      x: event.clientX,
      y: event.clientY,
      moved: false,
      pan: event.shiftKey || event.button !== 0,
      gizmo: grabbed,
    };
    if (grabbed) dirtyRef.current = true;
  };
  const onPointerMove = (event: React.PointerEvent<HTMLDivElement>) => {
    const start = press.current;
    if (!start) {
      const ray = rayFrom(event);
      if (ray && gizmoRef.current?.hover(ray)) dirtyRef.current = true;
      return;
    }
    if (start.gizmo) {
      const ray = rayFrom(event);
      if (ray && gizmoRef.current?.move(ray)) dirtyRef.current = true;
      start.moved = true;
      return;
    }
    const dx = event.clientX - start.x;
    const dy = event.clientY - start.y;
    if (!start.moved && Math.hypot(dx, dy) < DRAG_THRESHOLD) return;
    start.moved = true;
    start.x = event.clientX;
    start.y = event.clientY;
    const height = event.currentTarget.clientHeight || 1;
    moveView((orbit) =>
      start.pan
        ? panned(orbit, -dx / height, dy / height)
        : turned(orbit, -dx * TURN_PER_PIXEL, dy * TURN_PER_PIXEL),
    );
  };
  const onPointerUp = (event: React.PointerEvent<HTMLDivElement>) => {
    const start = press.current;
    press.current = null;
    if (start?.gizmo) {
      const gizmo = gizmoRef.current;
      gizmo?.release();
      // In build mode a drag is a change, kept until saved or discarded.
      const proposal = gizmo?.proposal;
      const frame = parseId(proposal?.id ?? "");
      const base = buildRef.current;
      if (build.on && proposal && base && frame?.kind === "frame") {
        build.setBuild(placed(base, frame.frame, proposal.inParent));
        gizmo?.clear();
      }
      dirtyRef.current = true;
      // Move mode plans when the drag ends, not on every move of the pointer.
      if (start.moved && targetRef.current) planGoal();
      return;
    }
    if (!start || start.moved) return;
    const box = event.currentTarget.getBoundingClientRect();
    const began = performance.now();
    const id =
      rendererRef.current?.pick(
        event.clientX - box.left,
        event.clientY - box.top,
      ) ?? null;
    // How long the pick took, for the benchmark.
    event.currentTarget.dataset.pickMs = (performance.now() - began).toFixed(2);
    pick(id, event.shiftKey);
  };
  const onWheel = (event: React.WheelEvent<HTMLDivElement>) => {
    // A pinch arrives as a wheel with Control held, and moves further per event.
    const factor = Math.exp(-event.deltaY * (event.ctrlKey ? 0.01 : 0.0015));
    moveView((orbit) => zoomed(orbit, factor));
  };
  // The page must not scroll under the wheel; React's own listener is passive.
  useEffect(() => {
    const view = canvasHolder.current;
    if (!view) return;
    const stop = (event: WheelEvent) => event.preventDefault();
    view.addEventListener("wheel", stop, { passive: false });
    return () => view.removeEventListener("wheel", stop);
  }, []);

  const onViewKeyDown = (event: React.KeyboardEvent<HTMLElement>) => {
    const key = viewKey(event);
    const home = homeRef.current;
    if (!key || !home) return;
    event.preventDefault();
    moveView((orbit) => applyKey(orbit, key, home));
  };

  const selectedNode = picking.selected ? nodeMap.get(picking.selected) : null;
  // What it hangs from: a layer's thing names its frame, which the tree may list it
  // apart from, under its store or camera.
  const selectedNamed = parseId(picking.selected ?? "");
  const selectedParent =
    selectedNamed?.kind === "entry"
      ? (layerEntries[selectedNamed.layer]?.find(
          (e) => e.id === selectedNamed.entry,
        )?.parent ?? WORLD)
      : selectedNode?.parent
        ? (nodeMap.get(selectedNode.parent)?.name ?? null)
        : null;
  const selectedShape = picking.selected
    ? shapeOf(picking.selected, structure, layerEntries)
    : null;
  const labelled = [
    ...new Set(
      [
        picking.selected,
        ...picking.measured,
        // What build mode changed is named in the view as not saved.
        ...[...build.unsaved].map(frameId),
      ].filter((id): id is string => id !== null && nodeMap.has(id)),
    ),
  ];
  const showBar =
    (build.on || build.count > 0 || build.said !== null) && !playback;
  const selectedFrame = parseId(picking.selected ?? "");
  // A base that drives says what places it: chosen while live, as recorded otherwise.
  const selectedBase =
    selectedFrame?.kind === "frame"
      ? {
          placing:
            placing?.bases?.find((b) => b.base === selectedFrame.frame) ?? null,
          recorded:
            system?.frames.find((f) => f.name === selectedFrame.frame)
              ?.placed_by ?? null,
          name: selectedFrame.frame,
        }
      : null;
  const editing =
    build.on && build.build && selectedFrame?.kind === "frame"
      ? partOf(build.build, selectedFrame.frame)
      : null;
  const [from, to] = picking.measured;
  const moving =
    !moveTarget &&
    (tool === "translate" || tool === "rotate") &&
    selectedNode?.id.startsWith("f:") &&
    selectedNode.name !== WORLD;

  return (
    <section
      aria-label="Scene"
      data-testid="scene"
      data-tool={tool}
      data-move={moveTarget ? movedFrame(moveTarget) : undefined}
      ref={sectionRef}
      className="flex min-h-0 flex-1 flex-col text-[13px]"
    >
      <div className="flex min-h-0 flex-1">
        <SidePanel
          name="world"
          open={treeShown}
          motion={treeMotion}
          side="left"
          width="w-64"
        >
          <WorldTree
            nodes={nodes}
            selected={picking.selected}
            measured={picking.measured}
            hidden={hidden}
            unsaved={build.unsaved}
            onSelect={pick}
            onHide={toggleHidden}
          >
            <div className="flex flex-col gap-1.5 px-4 pt-1 pb-3">
              {notDrawn.length > 0 && (
                <p className="text-xs text-pretty text-zinc-500">
                  Meshes are not drawn: {notDrawn.join(", ")}.
                </p>
              )}
              {SCENE_LAYERS.map(
                (layer) =>
                  layerLines[layer.id] && (
                    <p
                      key={layer.id}
                      data-testid="scene-layer-line"
                      className="text-xs text-pretty text-zinc-500"
                    >
                      {layerLines[layer.id]}
                    </p>
                  ),
              )}
            </div>
          </WorldTree>
        </SidePanel>

        <div className="relative min-w-0 flex-1">
          <div
            ref={canvasHolder}
            data-testid="scene-view"
            // biome-ignore lint/a11y/noNoninteractiveTabindex: focusable so the keys can turn and move the view
            tabIndex={0}
            role="img"
            aria-label="The machine in 3D. Arrows turn the view, Shift and arrows move it, plus and minus come closer and go further, 0 shows everything."
            onPointerDown={onPointerDown}
            onPointerMove={onPointerMove}
            onPointerUp={onPointerUp}
            onPointerCancel={() => {
              press.current = null;
              gizmoRef.current?.release();
            }}
            onPointerLeave={() => {
              if (!press.current && gizmoRef.current?.hover(null))
                dirtyRef.current = true;
            }}
            onWheel={onWheel}
            onKeyDown={onViewKeyDown}
            onContextMenu={(event) => event.preventDefault()}
            className={clsx(
              "absolute inset-0 touch-none rounded-sm",
              tool === "measure" ? "cursor-crosshair" : "cursor-default",
              FOCUS,
            )}
          />

          {/* Names of what is selected and measured, beside them in the scene. */}
          <div
            ref={labelsRef}
            aria-hidden
            className="pointer-events-none absolute inset-0 overflow-hidden"
          >
            {labelled.map((id) => {
              const named = parseId(id);
              const notSaved =
                named?.kind === "frame" && build.unsaved.has(named.frame);
              const chosen =
                id === picking.selected || picking.measured.includes(id);
              return (
                <span
                  key={id}
                  data-label={id}
                  data-unsaved={notSaved || undefined}
                  hidden
                  className={clsx(
                    "absolute top-0 left-0 ml-2 -mt-5 rounded bg-white/80 px-1 text-xs whitespace-nowrap",
                    chosen ? "font-medium text-indigo-700" : "text-zinc-900",
                  )}
                >
                  {nodeMap.get(id)?.name ?? ""}
                  {notSaved && (
                    <span className="font-normal text-zinc-500">
                      {" "}
                      · not saved
                    </span>
                  )}
                </span>
              );
            })}
          </div>

          {/* What the planner says of the goal, beside it in the scene. */}
          <div
            ref={goalLabelRef}
            data-testid="move-goal-label"
            hidden
            className="pointer-events-none absolute top-0 left-0"
          >
            {moveTarget &&
              (goal.kind === "planning" || goal.kind === "failed") && (
                <p
                  data-state={goal.kind}
                  className={`mt-3 ml-3 w-max max-w-64 rounded-xl bg-white/95 px-2.5 py-1.5 text-xs text-pretty ${FLOATING} ${goal.kind === "failed" ? "text-zinc-700" : "text-zinc-500"}`}
                >
                  {goal.kind === "planning" ? "Planning…" : goal.problem}
                </p>
              )}
          </div>

          <div className="pointer-events-none absolute inset-x-0 top-3 flex justify-center px-3">
            <SceneToolbar
              tool={tool}
              onTool={setTool}
              axes={axes}
              onAxes={() => setAxes((on) => !on)}
              grid={grid}
              onGrid={() => setGrid((on) => !on)}
              readout={readout}
              onReadout={() =>
                setReadout((now) => (now === "world" ? "parent" : "world"))
              }
              snap={snap}
              onSnap={() => setSnap((on) => !on)}
              building={build.on}
              onBuild={playback ? null : toggleBuild}
              moveArm={movable ? moveTarget !== null : null}
              moveArmBlocked={build.count > 0}
              onMoveArm={toggleMove}
              treeShown={treeShown}
              onTree={(keyboard) => toggleTree(keyboard ? "instant" : "slide")}
              onFit={fit}
              mac={mac}
            />
          </div>

          {showBar && (
            <div className="pointer-events-none absolute inset-x-0 top-14 flex justify-center px-3">
              <BuildBar mode={build} mac={mac} onObstacle={addObstacle} />
            </div>
          )}
          {build.review && (
            <div className="pointer-events-none absolute top-28 right-[17.5rem] left-3 flex justify-center">
              <BuildReviewView mode={build} />
            </div>
          )}

          {system && (
            <PlanStart
              link={link}
              system={system}
              readOnly={readOnly}
              placedRef={placedRef}
              playback={playback}
            />
          )}

          {(drawProblem || problem || (asked && !system && playback)) && (
            <p
              data-testid="scene-problem"
              className="absolute inset-x-4 top-16 text-zinc-500"
            >
              {drawProblem ??
                problem ??
                "This recording keeps no frame system, so it has no scene."}
            </p>
          )}

          {/* What is selected and measured, at the right, out of the machine's way. */}
          <div
            className={clsx(
              // Room round the cards for their shadows, which the scrolling would clip.
              "pointer-events-none absolute right-0 bottom-12 flex w-[17.5rem] flex-col items-stretch gap-2 overflow-y-auto px-3 pt-1 pb-6 *:pointer-events-auto",
              // Below build mode's bar while it shows, so neither covers the other.
              showBar ? "top-27" : "top-15",
            )}
          >
            {showBar && <BuildSaidView mode={build} />}
            {selectedNode && (
              <div
                data-testid="scene-selected"
                className={`flex flex-col gap-1.5 rounded-2xl bg-white/95 px-3 py-2.5 ${FLOATING}`}
              >
                <p className="flex items-baseline gap-2">
                  <span
                    data-testid="scene-selected-name"
                    className="truncate font-semibold tracking-tighter text-zinc-900"
                  >
                    {selectedNode.name}
                  </span>
                  <span className="text-zinc-500">{selectedNode.kind}</span>
                </p>
                {selectedParent && (
                  <p
                    data-testid="scene-selected-parent"
                    className="text-zinc-500"
                  >
                    on <span className="text-zinc-900">{selectedParent}</span>
                  </p>
                )}
                {selectedShape && (
                  <p
                    data-testid="scene-selected-shape"
                    className="text-zinc-500"
                  >
                    {selectedShape}
                  </p>
                )}
                {selectedBase &&
                  (selectedBase.placing || selectedBase.recorded) && (
                    <PlacedBy
                      placing={playback ? null : selectedBase.placing}
                      sources={placing?.sources ?? []}
                      recorded={selectedBase.recorded}
                      onChoose={(choice) => {
                        onPlaceBase?.(selectedBase.name, choice).catch(
                          (error: unknown) =>
                            setProblem(
                              sentence(
                                error instanceof Error
                                  ? error.message
                                  : String(error),
                              ),
                            ),
                        );
                      }}
                    />
                  )}
                {cameraNames.includes(selectedNode.name) &&
                  !(calibrationOpen && calibrating === selectedNode.name) && (
                    <button
                      type="button"
                      data-testid="scene-calibrate"
                      disabled={build.count > 0}
                      onClick={() => openCalibration(selectedNode.name)}
                      title={
                        build.count > 0
                          ? "Save or discard build mode's changes first"
                          : undefined
                      }
                      className={`-ml-3 self-start px-3 text-zinc-600 hover:bg-zinc-100 hover:text-zinc-900 disabled:pointer-events-none disabled:opacity-40 ${PILL_BUTTON}`}
                    >
                      Calibrate
                    </button>
                  )}
                {!/^[lg]:/.test(selectedNode.id) && (
                  <>
                    <p className="pt-1 text-xs text-zinc-500">
                      {readout === "world" || !selectedParent
                        ? "In the world"
                        : `In ${selectedParent}`}
                    </p>
                    <PoseList ref={poseRef} testId="scene-pose" />
                    <p
                      ref={unknownRef}
                      hidden
                      className="text-xs text-pretty text-zinc-500"
                    >
                      Where its joints were then is not known, so they are shown
                      at zero.
                    </p>
                  </>
                )}
                {editing && build.build && (
                  <BuildEditor
                    key={editing.component}
                    build={build.build}
                    part={editing}
                    parents={
                      build.displayed
                        ? parentsFor(build.displayed, editing.component)
                        : [WORLD]
                    }
                    changed={build.unsaved.has(editing.component)}
                    onChange={build.setBuild}
                    onParent={(parent) => {
                      const base = build.buildRef.current;
                      const self = located(frameId(editing.component));
                      const frame = build.displayed?.frames.find(
                        (f) => f.name === editing.component,
                      );
                      if (!base || !self) return;
                      const origin = frame?.model
                        ? compose(self.parentWorld ?? ORIGIN, frame.offset)
                        : self.world;
                      const parentWorld =
                        parent === WORLD
                          ? ORIGIN
                          : (located(frameId(parent))?.world ?? ORIGIN);
                      build.setBuild(
                        reparented(
                          base,
                          editing.component,
                          parent,
                          origin,
                          parentWorld,
                        ),
                      );
                    }}
                    removable={removable(build.build, editing.component)}
                    confirming={confirming === editing.component}
                    onRemove={() => setConfirming(editing.component)}
                    onConfirm={() => remove(editing.component)}
                    onKeep={() => setConfirming(null)}
                  />
                )}
                {build.on &&
                  selectedFrame?.kind === "frame" &&
                  !editing &&
                  selectedFrame.frame !== WORLD && (
                    <p
                      data-testid="build-not-here"
                      className="pt-1 text-xs text-pretty text-zinc-500"
                    >
                      Not in this machine's configuration, so build mode cannot
                      change it.
                    </p>
                  )}
                {moveTarget && (
                  <GoalCard
                    target={moveTarget}
                    inBase={readout !== "world"}
                    state={goal}
                    proposing={proposing}
                    fieldsRef={goalFieldsRef}
                    onTyped={typeGoal}
                    onPlan={planGoal}
                    onDrop={() => gizmoRef.current?.clear()}
                    onLimit={(typed) => void moveLimits.change(link, typed)}
                  />
                )}
                {moving && !build.on && (
                  <div
                    data-testid="scene-proposed"
                    data-proposed={proposing}
                    className="flex flex-col gap-1 pt-1"
                  >
                    <p className="flex items-baseline gap-2 text-xs text-zinc-500">
                      {proposing
                        ? readout === "world" || !selectedParent
                          ? "Proposed, in the world"
                          : `Proposed, in ${selectedParent}`
                        : `Drag a handle to propose a pose.`}
                      {proposing && (
                        <button
                          type="button"
                          onClick={() => gizmoRef.current?.clear()}
                          title="Let go of the pose proposed (Escape)"
                          className={`ml-auto px-2 text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900 ${PILL_BUTTON}`}
                        >
                          Clear
                        </button>
                      )}
                    </p>
                    <div hidden={!proposing}>
                      <PoseList
                        ref={proposedRef}
                        testId="scene-proposed-pose"
                      />
                      <p className="pt-1 text-xs text-pretty text-zinc-500">
                        Nothing is saved or moved.
                      </p>
                    </div>
                  </div>
                )}
              </div>
            )}
            {from && (
              <div
                data-testid="scene-distance-row"
                className={`flex flex-col gap-1 rounded-2xl bg-white/95 px-3 py-2.5 ${FLOATING}`}
              >
                <p className="flex items-baseline gap-1.5">
                  <span className="truncate text-zinc-900">
                    {nodeMap.get(from)?.name}
                  </span>{" "}
                  <span className="text-zinc-500">to</span>{" "}
                  <span className="truncate text-zinc-900">
                    {to ? nodeMap.get(to)?.name : "…"}
                  </span>
                </p>
                {to ? (
                  <dl
                    ref={measureRef}
                    data-testid="scene-measure"
                    className="grid grid-cols-[auto_1fr_auto] gap-x-2"
                  >
                    {MEASURE_NAMES.map((name) => (
                      <div key={name} className="contents">
                        <dt className="text-zinc-500">{name}</dt>
                        <dd
                          data-value={name}
                          data-testid={
                            name === "distance" ? "scene-distance" : undefined
                          }
                          className={`text-right text-zinc-900 ${NUMBER}`}
                          style={{ minWidth: `${POSE_WIDTH}ch` }}
                        />
                        <dd className="text-zinc-500">mm</dd>
                      </div>
                    ))}
                  </dl>
                ) : (
                  <p className="text-xs text-zinc-500">
                    Pick a second frame or shape to measure to.
                  </p>
                )}
              </div>
            )}
          </div>

          {/* The world's axes as seen now; each letter looks along its axis. */}
          <div
            ref={triadRef}
            className="absolute bottom-3 left-3 size-14 select-none"
          >
            <svg
              aria-hidden="true"
              viewBox="0 0 56 56"
              className="absolute inset-0"
            >
              {AXIS_HEX.map((colour, axis) => (
                <line
                  key={colour}
                  data-axis={axis}
                  x1="28"
                  y1="28"
                  x2="28"
                  y2="28"
                  strokeWidth="1.5"
                  strokeLinecap="round"
                  stroke={colour}
                />
              ))}
            </svg>
            {LOOKS.map(({ name, along, label }, axis) => (
              <button
                key={name}
                type="button"
                data-axis={axis}
                aria-label={label}
                title={label}
                onClick={() => moveView((orbit) => lookFrom(orbit, along))}
                className="absolute top-0 left-0 -mt-2 -ml-2 grid size-4 place-items-center rounded-full text-[10px] text-zinc-500 after:absolute after:-inset-1.5 after:rounded-full hover:bg-zinc-100 hover:text-zinc-900"
              >
                {name}
              </button>
            ))}
          </div>

          {/* The plan shown, kept low so the machine stays in sight. */}
          <div className="pointer-events-none absolute bottom-3 left-20 flex max-w-[calc(100%-6rem)] flex-col items-start gap-2 *:pointer-events-auto">
            <PlanShown
              link={link}
              store={playback ? recordedPreview : planPreview}
              machine={playback ? null : machine}
              paced={paced}
            />
          </div>

          {/* What each layer shows, written by the layer itself. */}
          <div
            data-testid="scene-notes"
            className="pointer-events-none absolute right-3 bottom-3 flex flex-col items-end gap-1 text-zinc-500"
          >
            {SCENE_LAYERS.map((layer) => (
              <p
                key={layer.id}
                data-layer={layer.id}
                ref={(note) => {
                  if (note) notesRef.current.set(layer.id, note);
                  else notesRef.current.delete(layer.id);
                }}
                className="flex flex-col items-end gap-1 empty:hidden"
              />
            ))}
          </div>
        </div>

        <SidePanel
          name="calibration"
          open={calibrationOpen}
          motion="slide"
          side="right"
          width="w-[26rem]"
        >
          {calibrating !== null && (
            <CalibrationPanel
              key={calibrating}
              link={link}
              camera={calibrating}
              placedRef={placedRef}
              active={calibrationOpen}
              onClose={() => setCalibrationOpen(false)}
            />
          )}
        </SidePanel>
      </div>

      <TimeStrip
        link={link}
        signalIds={stripIds}
        viewRef={viewRef}
        cursorRef={cursorRef}
        momentRef={momentRef}
        playback={playback}
      />
    </section>
  );
}

const MEASURE_NAMES = ["distance", "Δx", "Δy", "Δz"];

/** The small axes' colours, as `AXIS_COLOURS` in the renderer. */
const AXIS_HEX = ["#ef4444", "#16a34a", "#3b82f6"];

/** Each of the small axes' letters, and where it looks from. */
const LOOKS = [
  { name: "x", along: "side", label: "Look from the side, along x (3)" },
  { name: "y", along: "front", label: "Look from the front, along y (1)" },
  { name: "z", along: "top", label: "Look from above, down z (7)" },
] as const;

/** Whether two lists name the same things, drawn by the same objects. */
function sameEntries(
  a: readonly LayerEntry[],
  b: readonly LayerEntry[],
): boolean {
  return (
    a.length === b.length &&
    a.every(
      (entry, i) =>
        entry.id === b[i].id &&
        entry.name === b[i].name &&
        entry.kind === b[i].kind &&
        (entry.group ?? null) === (b[i].group ?? null) &&
        entry.object === b[i].object,
    )
  );
}

/** A pose's seven rows, their numbers written in place by the drawing loop. */
function PoseList({
  ref,
  testId,
}: {
  ref: React.Ref<HTMLDListElement>;
  testId: string;
}) {
  return (
    <dl
      ref={ref}
      data-testid={testId}
      className="grid grid-cols-[auto_1fr_auto] gap-x-2"
    >
      {POSE_NAMES.map(({ name, unit }) => (
        <div key={name} className="contents">
          <dt className="text-zinc-500">{name}</dt>
          <dd
            data-value={name}
            className={`text-right text-zinc-900 ${NUMBER}`}
            style={{ minWidth: `${POSE_WIDTH}ch` }}
          />
          <dd className="w-6 text-zinc-500">{unit}</dd>
        </div>
      ))}
    </dl>
  );
}

/** Writes each row's value into the cell for it, only where it changed. */
function writeRows(
  list: HTMLElement,
  rows: ReadonlyArray<{ name: string; value: string }>,
) {
  for (const row of rows) {
    const cell = list.querySelector<HTMLElement>(`[data-value="${row.name}"]`);
    if (cell && cell.textContent !== row.value) cell.textContent = row.value;
  }
}

/** Writes the pose the gizmo proposes, in the frame the readout asks for. */
function writeProposal(
  list: HTMLElement | null,
  proposal: Proposal | null,
  readout: Readout,
) {
  if (!list || !proposal) return;
  const pose: Placement =
    readout === "world" ? proposal.world : proposal.inParent;
  writeRows(list, poseRows(pose));
}

/**
 * Writes move mode's goal into its numbers, in the frame the readout asks for: the goal
 * proposed, or, before one is, where the arm's end is now, to type a goal from. Numbers
 * being typed over are left alone.
 */
function writeGoal(
  box: HTMLElement | null,
  proposal: Proposal | null,
  at: { world: Placement; base: Placement } | null,
  readout: Readout,
) {
  if (!box || !at || box.dataset.editing) return;
  const world = proposal?.world ?? at.world;
  const pose = readout === "world" ? world : relativeTo(at.base, world);
  for (const row of poseRows(pose)) {
    const input = box.querySelector<HTMLInputElement>(
      `input[data-value="${row.name}"]`,
    );
    if (input && input.value !== row.value && document.activeElement !== input)
      input.value = row.value;
  }
}

/** How far a shape reaches from its centre, to fit the view round it. */
function sizeOf(shape: NonNullable<Located["shape"]>): number {
  switch (shape.kind) {
    case "box":
      return Math.hypot(shape.x, shape.y, shape.z);
    case "sphere":
      return shape.radius * 2;
    case "capsule":
      return Math.max(shape.length, shape.radius * 2);
    default:
      return 0;
  }
}

/** The size of what `id` names, in words, if it has a shape. */
function shapeOf(
  id: string,
  structure: PlacedScene | null,
  entries: Record<string, readonly LayerEntry[]>,
): string | null {
  const named = parseId(id);
  if (!named) return null;
  if (named.kind === "entry") {
    const shape = entries[named.layer]?.find(
      (e) => e.id === named.entry,
    )?.shape;
    return shape ? `${shape.kind}, ${shapeSize(shape)}` : null;
  }
  if (!structure) return null;
  const at = locate(id, null, structure, () => null);
  return at?.shape ? `${at.shape.kind}, ${shapeSize(at.shape)}` : null;
}
