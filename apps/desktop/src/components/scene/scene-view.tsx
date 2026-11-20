"use client";

import { clsx } from "clsx";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import * as THREE from "three";
import type { DataLink, SignalInfo } from "@/lib/datalink/client";
import {
  type FrameSystem,
  type PlacedScene,
  placeScene,
  WORLD,
} from "@/lib/scene/frame-system";
import { inputIds, inputsAt } from "@/lib/scene/inputs";
import { momentKey, type PlotCursor, sceneMoment } from "@/lib/scene/moment";
import { planPreview, recordedPreview } from "@/lib/scene/plan-preview";
import { distance } from "@/lib/scene/pose";
import { distanceText, POSE_WIDTH, poseRows } from "@/lib/scene/pose-text";
import {
  applyKey,
  boundsOf,
  fitOrbit,
  type Orbit,
  panned,
  turned,
  viewKey,
  zoomed,
} from "@/lib/scene/view";
import { sentence } from "@/lib/workbench/sentence";
import { clockTime } from "../trace-panel/axis";
import { Rolling } from "../trace-panel/stats";
import { FOCUS, NUMBER, PILL_BUTTON } from "../ui/styles";
import type { LayerView, SceneMoment } from "./layer";
import { SCENE_LAYERS } from "./layers";
import { PlanShown, PlanStart } from "./plan-panel";
import { FOV, SceneRenderer } from "./renderer";

interface Props {
  link: DataLink;
  /** The signals of the machine or recording shown, to find the joints' among. */
  signals: readonly SignalInfo[];
  /** Where the plots beside are in time, kept up by their drawing loop. */
  cursorRef: React.RefObject<PlotCursor | null>;
  /** Whether `link` plays back a recording. */
  playback: boolean;
  /** Changes when the machine's frame system does, to ask for it again. */
  revision: number | null;
}

/** The frame system of a machine whose configuration gives no part a frame. */
const NO_FRAMES: FrameSystem = { frames: [] };

/** Degrees the view turns for each pixel the pointer drags. */
const TURN_PER_PIXEL = 0.4;
/** How far the pointer must move before a press becomes a drag rather than a pick. */
const DRAG_THRESHOLD = 4;
const MILLISECOND = 1e6;

const utcOffsetNs = () => -new Date().getTimezoneOffset() * 60e9;

/**
 * The machine in 3D: each part where it is at the moment the plots beside show,
 * moving as they move. A part is picked from the list or on the canvas to read its
 * exact pose; a second, picked with Shift, gives the distance between the two.
 *
 * Like the plots, live data never enters React state. Where things are lives in the
 * renderer and in refs, and the numbers under a picked part are written straight
 * into the page by the drawing loop.
 */
export function SceneView({
  link,
  signals,
  cursorRef,
  playback,
  revision,
}: Props) {
  /** Holds the canvas and takes the pointer and the keys that move the view. */
  const viewRef = useRef<HTMLDivElement>(null);
  const rendererRef = useRef<SceneRenderer | null>(null);
  const orbitRef = useRef<Orbit | null>(null);
  const homeRef = useRef<Orbit | null>(null);
  const placedRef = useRef<PlacedScene | null>(null);
  const dirtyRef = useRef(true);
  const momentRef = useRef<HTMLSpanElement>(null);
  const liveRef = useRef<HTMLSpanElement>(null);
  const poseRef = useRef<HTMLDListElement>(null);
  const distanceRef = useRef<HTMLSpanElement>(null);
  const unknownRef = useRef<HTMLParagraphElement>(null);
  const labelsRef = useRef<HTMLDivElement>(null);
  /** Each layer's line of the panel, by the layer's id. */
  const notesRef = useRef(new Map<string, HTMLElement>());

  const [system, setSystem] = useState<FrameSystem | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  /** Why the scene cannot be drawn in this window, when it cannot. */
  const [drawProblem, setDrawProblem] = useState<string | null>(null);
  /** What each layer says under the list of frames, by layer. */
  const [layerLines, setLayerLines] = useState<Record<string, string | null>>(
    {},
  );
  const [asked, setAsked] = useState(false);
  /** Up to two frames: the one whose pose is shown, and one to measure to. */
  const [selected, setSelected] = useState<string[]>([]);
  const selectedRef = useRef(selected);
  selectedRef.current = selected;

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

  // The list of frames, from the world outwards; where they are does not change it.
  const structure = useMemo(
    () => (system ? placeScene(system, () => 0) : null),
    [system],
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
  const ids = useMemo(
    () => (system ? inputIds(system, signals) : new Map<string, number>()),
    [system, signals],
  );

  // A selected frame that is no longer in the frame system is let go of.
  useEffect(() => {
    if (!structure) return;
    const names = new Set(structure.frames.map((f) => f.name));
    setSelected((current) => {
      const kept = current.filter((name) => name === WORLD || names.has(name));
      return kept.length === current.length ? current : kept;
    });
  }, [structure]);

  // What is selected changed: drawn, and its numbers written, at the next frame.
  useEffect(() => {
    rendererRef.current?.setSelected(selected);
    dirtyRef.current = true;
  }, [selected]);

  // The renderer lives as long as the panel, on a canvas of its own: a canvas whose
  // context was let go of can never draw again, so a renderer made after another
  // (as React makes one twice in development) needs a new one.
  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    const canvas = document.createElement("canvas");
    canvas.className = "block size-full";
    canvas.dataset.testid = "scene-canvas";
    view.append(canvas);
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
    renderer.setSelected(selectedRef.current);
    rendererRef.current = renderer;
    dirtyRef.current = true;
    return () => {
      rendererRef.current = null;
      renderer.dispose();
      canvas.remove();
    };
  }, []);

  // The drawing loop: follows the plots' moment, places the scene there, draws. A live
  // machine with no frames still has a scene: what programs draw in it.
  useEffect(() => {
    const renderer = rendererRef.current;
    const shown = system ?? (asked && !playback ? NO_FRAMES : null);
    if (!renderer || !shown) return;
    let stopped = false;
    let busy = false;
    let shownKey = "";
    let placedOnce = false;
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
          const view = viewRef.current;
          return view ? view.clientWidth * view.clientHeight : 0;
        },
      });
    });
    const signalIds = [...ids.values()];

    const place = (placed: PlacedScene, moment: SceneMoment) => {
      placedRef.current = placed;
      if (!placedOnce) {
        placedOnce = true;
        const bounds = boundsOf(placed);
        renderer.resize();
        renderer.fit(bounds);
        const home = fitOrbit(bounds, renderer.aspect, FOV);
        homeRef.current = home;
        orbitRef.current ??= home;
      }
      renderer.setScene(placed);
      for (const layer of layers) layer.show(moment, placed);
      writeMoment(moment);
      writeSelection();
      dirtyRef.current = true;
    };

    const writeMoment = (moment: SceneMoment) => {
      if (liveRef.current) liveRef.current.hidden = !moment.live;
      if (momentRef.current) {
        // The exact moment, for reading back where the scene is in time.
        momentRef.current.dataset.tNs =
          moment.tNs === null ? "" : String(moment.tNs);
        momentRef.current.dataset.live = String(moment.live);
        momentRef.current.textContent =
          moment.live || moment.tNs === null
            ? ""
            : clockTime(moment.tNs, MILLISECOND, utcOffsetNs());
      }
    };

    /** The numbers under the selected frames, written in place. */
    const writeSelection = () => {
      const placed = placedRef.current;
      if (!placed) return;
      const [first, second] = selectedRef.current;
      const at = (name: string | undefined) =>
        name === WORLD
          ? {
              name: WORLD,
              unknown: false,
              world: { x: 0, y: 0, z: 0, rotation: { w: 1, x: 0, y: 0, z: 0 } },
            }
          : placed.frames.find((f) => f.name === name);
      const a = at(first);
      const pose = poseRef.current;
      if (pose && a) {
        for (const row of poseRows(a.world)) {
          const cell = pose.querySelector<HTMLElement>(
            `[data-value="${row.name}"]`,
          );
          if (cell && cell.textContent !== row.value)
            cell.textContent = row.value;
        }
      }
      if (unknownRef.current) {
        unknownRef.current.hidden = !(a && "unknown" in a && a.unknown);
      }
      const b = at(second);
      if (distanceRef.current) {
        distanceRef.current.textContent =
          a && b ? distanceText(distance(a.world, b.world)) : "";
      }
    };

    const writeLabels = () => {
      const box = labelsRef.current;
      const placed = placedRef.current;
      if (!box || !placed) return;
      for (const label of box.querySelectorAll<HTMLElement>("[data-frame]")) {
        const name = label.dataset.frame ?? "";
        const frame =
          name === WORLD
            ? { world: { x: 0, y: 0, z: 0 } }
            : placed.frames.find((f) => f.name === name);
        const at = frame
          ? renderer.project([frame.world.x, frame.world.y, frame.world.z])
          : null;
        label.hidden = at === null;
        if (at)
          label.style.transform = `translate(${Math.round(at.x)}px, ${Math.round(at.y)}px)`;
      }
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
      const key = momentKey(moment);
      if (!busy && key !== shownKey) {
        shownKey = key;
        if (signalIds.length === 0 || moment.tNs === null) {
          place(
            placeScene(shown, () => null),
            moment,
          );
        } else {
          busy = true;
          const tNs = moment.tNs;
          link
            .read({ signals: signalIds, t0Ns: tNs, t1Ns: tNs })
            .then((readings) => {
              if (!stopped)
                place(placeScene(shown, inputsAt(readings, ids)), moment);
            })
            .catch(() => {
              // Asked again at the next moment; a link that has gone is said elsewhere.
              shownKey = "";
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
        drawMs.add(measuring ? renderer.renderTimed() : renderer.render());
        writeLabels();
        writeSelection();
        // Counted where tests and benchmarks can read it.
        drawn += 1;
        const view = viewRef.current;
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
  }, [system, asked, ids, link, playback, cursorRef]);

  const moveView = useCallback((change: (orbit: Orbit) => Orbit) => {
    const orbit = orbitRef.current;
    if (!orbit) return;
    orbitRef.current = change(orbit);
    dirtyRef.current = true;
  }, []);

  const select = useCallback((name: string, add: boolean) => {
    setSelected((current) => {
      if (add && current.length > 0 && current[0] !== name)
        return [current[0], name];
      return current.length === 1 && current[0] === name ? [] : [name];
    });
  }, []);

  // Pointer: drag to turn, Shift-drag or the other buttons to move, wheel to come closer.
  const press = useRef<{
    x: number;
    y: number;
    moved: boolean;
    pan: boolean;
  } | null>(null);
  const onPointerDown = (event: React.PointerEvent<HTMLDivElement>) => {
    event.currentTarget.setPointerCapture(event.pointerId);
    press.current = {
      x: event.clientX,
      y: event.clientY,
      moved: false,
      pan: event.shiftKey || event.button !== 0,
    };
  };
  const onPointerMove = (event: React.PointerEvent<HTMLDivElement>) => {
    const start = press.current;
    if (!start) return;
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
    if (!start || start.moved) return;
    const box = event.currentTarget.getBoundingClientRect();
    const picked = rendererRef.current?.pick(
      event.clientX - box.left,
      event.clientY - box.top,
    );
    if (picked) select(picked, event.shiftKey);
    else if (!event.shiftKey) setSelected([]);
  };
  const onWheel = (event: React.WheelEvent<HTMLDivElement>) => {
    // A pinch arrives as a wheel with Control held, and moves further per event.
    const factor = Math.exp(-event.deltaY * (event.ctrlKey ? 0.01 : 0.0015));
    moveView((orbit) => zoomed(orbit, factor));
  };
  // The page must not scroll under the wheel; React's own listener is passive.
  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    const stop = (event: WheelEvent) => event.preventDefault();
    view.addEventListener("wheel", stop, { passive: false });
    return () => view.removeEventListener("wheel", stop);
  }, []);

  const onKeyDown = (event: React.KeyboardEvent<HTMLElement>) => {
    if (event.key === "Escape" && selected.length > 0) {
      event.preventDefault();
      setSelected([]);
      return;
    }
    const key = viewKey(event);
    const home = homeRef.current;
    if (!key || !home) return;
    event.preventDefault();
    moveView((orbit) => applyKey(orbit, key, home));
  };

  const resetView = () => {
    const home = homeRef.current;
    if (home) moveView(() => home);
  };

  const [first, second] = selected;
  const parentOf = (name: string | undefined) =>
    structure?.frames.find((f) => f.name === name)?.parent ?? null;

  return (
    <section
      aria-label="Scene"
      data-testid="scene"
      className="flex h-full min-w-0 border-l border-zinc-100 text-[13px]"
    >
      <nav
        aria-label="Frames"
        className="flex w-44 shrink-0 flex-col gap-0.5 overflow-y-auto px-3 py-3"
      >
        <h2 className="px-2 pb-1 text-xs text-zinc-500">Frames</h2>
        <ul data-testid="scene-frames" className="flex flex-col gap-0.5">
          {[{ name: WORLD, depth: 0 }, ...(structure?.frames ?? [])].map(
            (frame) => {
              const on = selected.includes(frame.name);
              return (
                <li key={frame.name}>
                  <button
                    type="button"
                    data-frame={frame.name}
                    aria-pressed={on}
                    onClick={(event) => select(frame.name, event.shiftKey)}
                    onKeyDown={onKeyDown}
                    title={
                      frame.name === first
                        ? "Shift-click another frame to measure to it"
                        : undefined
                    }
                    style={{ paddingLeft: `${0.5 + frame.depth * 0.75}rem` }}
                    className={clsx(
                      "flex h-7 w-full items-center truncate rounded-md pr-2 text-left",
                      on
                        ? "bg-indigo-50 text-indigo-700"
                        : "text-zinc-600 hover:bg-zinc-100 hover:text-zinc-900",
                      FOCUS,
                    )}
                  >
                    {frame.name}
                  </button>
                </li>
              );
            },
          )}
        </ul>
        {notDrawn.length > 0 && (
          <p className="mt-2 px-2 text-xs text-pretty text-zinc-500">
            Meshes are not drawn: {notDrawn.join(", ")}.
          </p>
        )}
        {SCENE_LAYERS.map(
          (layer) =>
            layerLines[layer.id] && (
              <p
                key={layer.id}
                data-testid="scene-layer-line"
                className="mt-2 px-2 text-xs text-pretty text-zinc-500"
              >
                {layerLines[layer.id]}
              </p>
            ),
        )}
      </nav>

      <div className="relative min-w-0 flex-1">
        <div
          ref={viewRef}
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
          }}
          onWheel={onWheel}
          onKeyDown={onKeyDown}
          onContextMenu={(event) => event.preventDefault()}
          className={clsx("absolute inset-0 touch-none rounded-sm", FOCUS)}
        />

        {/* Names of the selected frames, beside them in the scene. */}
        <div
          ref={labelsRef}
          aria-hidden
          className="pointer-events-none absolute inset-0 overflow-hidden"
        >
          {selected.map((name) => (
            <span
              key={name}
              data-frame={name}
              hidden
              className="absolute top-0 left-0 ml-2 -mt-5 rounded bg-white/80 px-1 text-xs font-medium text-indigo-700"
            >
              {name}
            </span>
          ))}
        </div>

        <div className="absolute top-3 left-4 flex items-baseline gap-2">
          <span
            ref={liveRef}
            hidden
            className="flex items-center gap-1.5 text-indigo-600"
          >
            <span aria-hidden className="size-1.5 rounded-full bg-indigo-500" />
            Live
          </span>
          <span
            ref={momentRef}
            data-testid="scene-moment"
            className={`text-zinc-900 ${NUMBER}`}
          />
        </div>

        {system && (
          <PlanStart
            link={link}
            system={system}
            placedRef={placedRef}
            playback={playback}
          />
        )}

        {/* What each layer shows, written by the layer itself. */}
        <div
          data-testid="scene-notes"
          className="pointer-events-none absolute right-4 bottom-3 flex flex-col items-end gap-1 text-zinc-500"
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

        {/* Placed by a wrapper: the pill's own style positions it relative. */}
        <div className="absolute top-2 right-3">
          <button
            type="button"
            onClick={resetView}
            title="Show everything (0)"
            className={`px-2.5 text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900 ${PILL_BUTTON}`}
          >
            Reset view
          </button>
        </div>

        {(drawProblem || problem || (asked && !system && playback)) && (
          <p
            data-testid="scene-problem"
            className="absolute inset-x-4 top-12 text-zinc-500"
          >
            {drawProblem ??
              problem ??
              "This recording keeps no frame system, so it has no scene."}
          </p>
        )}

        {/* The frame picked and the plan shown, kept low so the machine stays in sight. */}
        <div className="pointer-events-none absolute bottom-3 left-4 flex max-w-[calc(100%-2rem)] flex-col items-start gap-2 *:pointer-events-auto">
          {first && (
            <div
              data-testid="scene-selected"
              className="flex flex-col gap-1 rounded-lg bg-white/90 px-3 py-2 shadow-[0_0_0_1px_rgba(0,0,0,0.06),0_1px_2px_rgba(0,0,0,0.04)]"
            >
              <p className="flex items-baseline gap-2">
                <span
                  data-testid="scene-selected-name"
                  className="font-semibold tracking-tighter text-zinc-900"
                >
                  {first}
                </span>
                {parentOf(first) && (
                  <span className="text-zinc-500">on {parentOf(first)}</span>
                )}
              </p>
              <dl
                ref={poseRef}
                data-testid="scene-pose"
                className="grid grid-cols-[auto_auto_auto] gap-x-2"
              >
                {POSE_NAMES.map(({ name, unit }) => (
                  <div key={name} className="contents">
                    <dt className="text-zinc-500">{name}</dt>
                    <dd
                      data-value={name}
                      className={`text-right text-zinc-900 ${NUMBER}`}
                      style={{ minWidth: `${POSE_WIDTH}ch` }}
                    />
                    <dd className="text-zinc-500">{unit}</dd>
                  </div>
                ))}
              </dl>
              <p
                ref={unknownRef}
                hidden
                className="max-w-56 text-xs text-pretty text-zinc-500"
              >
                Where its joints were then is not known, so they are shown at
                zero.
              </p>
              {second && (
                <p
                  data-testid="scene-distance-row"
                  className="flex items-baseline gap-2 pt-1"
                >
                  <span className="text-zinc-500">to {second}</span>
                  <span
                    ref={distanceRef}
                    data-testid="scene-distance"
                    className={`text-zinc-900 ${NUMBER}`}
                  />
                  <span className="text-zinc-500">mm</span>
                </p>
              )}
            </div>
          )}
          <PlanShown
            link={link}
            store={playback ? recordedPreview : planPreview}
          />
        </div>
      </div>
    </section>
  );
}

/** The rows of a pose, by name, with their units. */
const POSE_NAMES = poseRows({
  x: 0,
  y: 0,
  z: 0,
  rotation: { w: 1, x: 0, y: 0, z: 0 },
}).map(({ name, unit }) => ({ name, unit }));
