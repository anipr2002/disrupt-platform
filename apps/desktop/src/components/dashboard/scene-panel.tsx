"use client";

import { useEffect, useMemo, useRef, useState } from "react";
import * as THREE from "three";
import { dashboardCursor } from "@/lib/dashboard/panels";
import type { DataLink, SignalInfo } from "@/lib/datalink/client";
import {
  type FrameSystem,
  type PlacedScene,
  placeScene,
} from "@/lib/scene/frame-system";
import { inputIds, inputsAt } from "@/lib/scene/inputs";
import { momentKey, type PlotCursor, sceneMoment } from "@/lib/scene/moment";
import {
  applyKey,
  type Bounds,
  boundsOf,
  fitOrbit,
  grownToHold,
  type Orbit,
  panned,
  turned,
  viewKey,
  zoomed,
} from "@/lib/scene/view";
import { sentence } from "@/lib/workbench/sentence";
import type { LayerView } from "../scene/layer";
import { SCENE_LAYERS } from "../scene/layers";
import { FOV, SceneRenderer } from "../scene/renderer";
import { Rolling } from "../trace-panel/stats";

/** The frame system of a machine whose configuration gives no part a frame. */
const NO_FRAMES: FrameSystem = { frames: [] };
/** Degrees the view turns for each pixel the pointer drags. */
const TURN_PER_PIXEL = 0.4;
const DRAG_THRESHOLD = 4;

/**
 * Where each Scene panel was looking, by dashboard and panel, so going to another
 * dashboard and back, or to another page, finds it where it was left.
 */
const ORBITS = new Map<string, Orbit>();

interface Props {
  link: DataLink;
  signals: readonly SignalInfo[];
  /** The dashboard's moment, written by its strip of time. */
  cursorRef: React.RefObject<PlotCursor | null>;
  /** The moment under the pointer over a plot, which the Scene shows while it is there. */
  pointerRef: React.RefObject<bigint | null>;
  playback: boolean;
  /** Changes when the machine's frame system does. */
  revision: number | null;
  /** Names where this panel was looking, kept between visits. */
  orbitKey: string;
}

/**
 * The machine in 3D in a dashboard's panel, at the dashboard's moment, seen from a
 * place of its own: drag to turn, Shift-drag or the other buttons to move, the wheel to
 * come closer, and with the keyboard in it the arrows turn, plus and minus zoom and 0
 * goes back to where it started. What it draws is what the Scene page draws (the
 * machine's frames, clouds, plans, what programs drew); selecting, measuring and
 * changing things are the Scene page's.
 *
 * Each Scene panel has its own WebGL context; a dashboard holds at most `MOST_SCENES`.
 */
export function ScenePanel({
  link,
  signals,
  cursorRef,
  pointerRef,
  playback,
  revision,
  orbitKey,
}: Props) {
  const holderRef = useRef<HTMLDivElement>(null);
  const notesRef = useRef<HTMLDivElement>(null);
  const rendererRef = useRef<SceneRenderer | null>(null);
  const orbitRef = useRef<Orbit | null>(ORBITS.get(orbitKey) ?? null);
  const homeRef = useRef<Orbit | null>(null);
  const dirtyRef = useRef(true);
  const [system, setSystem] = useState<FrameSystem | null>(null);
  const [asked, setAsked] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  // biome-ignore lint/correctness/useExhaustiveDependencies: a new revision is what asks again
  useEffect(() => {
    let current = true;
    link
      .frameSystem()
      .then((reply) => {
        if (!current) return;
        setSystem(reply.system);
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

  const ids = useMemo(
    () => (system ? inputIds(system, signals) : new Map<string, number>()),
    [system, signals],
  );

  useEffect(() => {
    const holder = holderRef.current;
    const shown = system ?? (asked && !playback ? NO_FRAMES : null);
    if (!holder || !shown) return;
    const canvas = document.createElement("canvas");
    canvas.className = "block size-full";
    canvas.dataset.testid = "dashboard-scene-canvas";
    holder.prepend(canvas);
    let renderer: SceneRenderer;
    try {
      renderer = new SceneRenderer(canvas);
    } catch (error) {
      canvas.remove();
      setProblem(
        sentence(
          `This window cannot draw in 3D: ${error instanceof Error ? error.message : String(error)}`,
        ),
      );
      return;
    }
    rendererRef.current = renderer;
    renderer.setSelected([]);
    let stopped = false;
    let busy = false;
    let shownKey = "";
    let lastInput: ((signal: string) => number | null) | null = null;
    let placedOnce = false;
    let homeBounds: Bounds | null = null;
    let placed: PlacedScene | null = null;
    let drawn = 0;
    const drawMs = new Rolling(600);
    const layers: LayerView[] = SCENE_LAYERS.map((layer) => {
      const group = new THREE.Group();
      group.name = layer.id;
      renderer.layers.add(group);
      const note = document.createElement("p");
      notesRef.current?.append(note);
      return layer.attach({
        group,
        link,
        playback,
        redraw: () => {
          dirtyRef.current = true;
        },
        say: () => {},
        note,
        pixels: () => holder.clientWidth * holder.clientHeight,
        list: () => {},
      });
    });
    const signalIds = [...ids.values()];

    const place = (
      next: PlacedScene,
      moment: { tNs: bigint | null; live: boolean },
    ) => {
      placed = next;
      if (!placedOnce) {
        placedOnce = true;
        homeBounds = boundsOf(next);
        renderer.resize();
        renderer.fit(homeBounds);
        const home = fitOrbit(homeBounds, renderer.aspect, FOV);
        homeRef.current = home;
        orbitRef.current ??= home;
      } else {
        const grown = grownToHold(homeBounds, next);
        if (grown) {
          homeBounds = grown;
          renderer.fit(grown);
          const unmoved = orbitRef.current === homeRef.current;
          homeRef.current = fitOrbit(grown, renderer.aspect, FOV);
          if (unmoved) orbitRef.current = homeRef.current;
        }
      }
      renderer.setScene(next);
      for (const layer of layers) layer.show(moment, next);
      holder.dataset.tNs = moment.tNs === null ? "" : String(moment.tNs);
      holder.dataset.live = String(moment.live);
      dirtyRef.current = true;
    };

    const tick = () => {
      if (stopped) return;
      frame = requestAnimationFrame(tick);
      // A panel in a hidden tab, or squeezed to nothing, draws nothing.
      if (holder.clientWidth === 0 || holder.clientHeight === 0) return;
      if (renderer.resize()) {
        dirtyRef.current = true;
        if (homeRef.current && placed) {
          const unmoved = orbitRef.current === homeRef.current;
          homeRef.current = fitOrbit(boundsOf(placed), renderer.aspect, FOV);
          if (unmoved) orbitRef.current = homeRef.current;
        }
      }
      const moment = sceneMoment(
        dashboardCursor(cursorRef.current, pointerRef.current),
        playback,
      );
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
              lastInput = inputsAt(readings, ids);
              if (!stopped) place(placeScene(shown, lastInput), moment);
            })
            .catch(() => {
              shownKey = "";
            })
            .finally(() => {
              busy = false;
            });
        }
      }
      const orbit = orbitRef.current;
      if (dirtyRef.current && orbit && placed) {
        dirtyRef.current = false;
        renderer.setOrbit(orbit);
        drawMs.add(renderer.render());
        drawn += 1;
        holder.dataset.drawn = String(drawn);
        if (drawn % 30 === 0) {
          holder.dataset.drawP50 = String(drawMs.percentile(50));
          holder.dataset.drawP95 = String(drawMs.percentile(95));
        }
      }
    };
    let frame = requestAnimationFrame(tick);
    return () => {
      stopped = true;
      cancelAnimationFrame(frame);
      for (const layer of layers) layer.dispose();
      renderer.layers.clear();
      renderer.dispose();
      rendererRef.current = null;
      canvas.remove();
      if (notesRef.current) notesRef.current.replaceChildren();
      if (orbitRef.current) ORBITS.set(orbitKey, orbitRef.current);
    };
  }, [system, asked, ids, link, playback, cursorRef, pointerRef, orbitKey]);

  const moveView = (change: (orbit: Orbit) => Orbit) => {
    const orbit = orbitRef.current;
    if (!orbit) return;
    orbitRef.current = change(orbit);
    ORBITS.set(orbitKey, orbitRef.current);
    dirtyRef.current = true;
  };

  // The page must not scroll under the wheel; React's own listener is passive.
  useEffect(() => {
    const holder = holderRef.current;
    if (!holder) return;
    const stop = (event: WheelEvent) => event.preventDefault();
    holder.addEventListener("wheel", stop, { passive: false });
    return () => holder.removeEventListener("wheel", stop);
  }, []);

  const press = useRef<{
    x: number;
    y: number;
    moved: boolean;
    pan: boolean;
  } | null>(null);

  return (
    <div
      ref={holderRef}
      data-testid="dashboard-scene"
      data-panel-focus
      // biome-ignore lint/a11y/noNoninteractiveTabindex: focusable so the arrow keys can turn the view
      tabIndex={0}
      role="img"
      aria-label="Scene. Drag to turn, Shift-drag to move, the wheel to come closer; arrows turn, plus and minus zoom, 0 goes back."
      onPointerDown={(event) => {
        event.currentTarget.setPointerCapture(event.pointerId);
        press.current = {
          x: event.clientX,
          y: event.clientY,
          moved: false,
          pan: event.shiftKey || event.button !== 0,
        };
      }}
      onPointerMove={(event) => {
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
      }}
      onPointerUp={() => {
        press.current = null;
      }}
      onPointerCancel={() => {
        press.current = null;
      }}
      onWheel={(event) => {
        const factor = Math.exp(
          -event.deltaY * (event.ctrlKey ? 0.01 : 0.0015),
        );
        moveView((orbit) => zoomed(orbit, factor));
      }}
      onKeyDown={(event) => {
        const key = viewKey(event);
        const home = homeRef.current;
        if (!key || !home) return;
        event.preventDefault();
        moveView((orbit) => applyKey(orbit, key, home));
      }}
      className="relative size-full touch-none outline-none focus-visible:shadow-[inset_0_0_0_2px_rgba(165,180,252,1)]"
    >
      <div
        ref={notesRef}
        className="pointer-events-none absolute right-3 bottom-2 flex flex-col items-end gap-0.5 text-[11px] text-zinc-400 tabular-nums empty:hidden"
      />
      {problem && (
        <p className="absolute inset-x-3 top-2 text-[13px] text-zinc-500">
          {problem}
        </p>
      )}
    </div>
  );
}
