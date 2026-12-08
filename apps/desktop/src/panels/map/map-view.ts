/**
 * The map as it runs, outside React: the view and how a person moves it, what the
 * processor last answered, and the loop that asks it again. React hands it settings as
 * they change and gets back only what a person did that the settings keep (a move, a
 * follow turned off); readings go straight into the page.
 *
 * **Asking.** The panel asks for the region of the world it shows and half as much
 * again on every side, at the whole zoom at or above the view's. While the view stays in
 * that region at that zoom and the moment shown is the same, it asks again only for
 * something newer (`after`), which the processor holds until there is; once the view
 * leaves the region, zooms past a whole level, or the moment moves, it asks at once and
 * the waiting question's answer is let go. The processor sends a topic's geometry only
 * when it changed since the version the panel holds (`known`).
 */

import { setBusy } from "@/lib/live/opening";
import type { PanelData, PanelMoment } from "../context";
import { type LatestFix, type MapAnswer, readAnswer } from "./answer";
import {
  clampView,
  fitView,
  fromScreen,
  panBy,
  project,
  regionFor,
  regionHolds,
  unproject,
  type View,
  worldPixels,
  zoomAbout,
} from "./mercator";
import {
  type DrawnTopic,
  type Frame,
  type Geometry,
  geometrySteps,
  historyPaths,
  type LayerStep,
  paintOverlay,
  paintTiles,
  shapePath,
} from "./painter";
import { type Layer, TileStore } from "./tiles";

/** How long a new tile zoom must hold before its tiles are asked for. */
const TILE_SETTLE_MS = 120;
/** How long after the last move the view is kept in the settings. */
const KEEP_VIEW_MS = 600;
/** How often the moment shown is looked at while a recording plays. */
const MOMENT_LOOK_MS = 40;
/** How long to wait before asking again after the engine could not answer. */
const RETRY_MS = 1000;
/** How often a panel not on screen looks whether it is shown again. */
const HIDDEN_LOOK_MS = 250;
/** The deepest a fit zooms in, so one fix does not fill the panel. */
const FIT_DEEPEST = 18;
/** Pixels kept around what a fit shows. */
const FIT_MARGIN = 48;
/** How far past each edge of the panel the geometry layer reaches, as a share of its larger side. */
const LAYER_MARGIN = 0.5;
/** The most device pixels the geometry layer takes; past this it is drawn coarser. */
const MOST_LAYER_PIXELS = 8_000_000;
/** How long a zoom must hold before the geometry layer is drawn again at it. */
const LAYER_SETTLE_MS = 150;
/**
 * Roughly how many points of history are stroked into the layer each frame while it is
 * drawn again: about ten milliseconds of WebKit's rasterising, measured.
 */
const LAYER_POINTS_PER_FRAME = 10_000;

/** What the settings say, as the view needs it. */
export interface ViewSettings {
  /** The topics drawn, in order. */
  topics: string[];
  colours: Map<string, string>;
  historyHidden: Record<string, boolean>;
  follow: string;
  layer: Layer;
  /** The deepest level the layer has tiles for; none when tiles cannot be had. */
  deepest: number | null;
}

/** What the view tells the panel. */
export interface ViewCallbacks {
  /** A topic's latest fix changed, or what is known of it. */
  reading(topic: string, answer: TopicState): void;
  /** Words over the middle of the map, or none. */
  note(words: string): void;
  /** The place under the pointer, or none. */
  pointer(words: string): void;
  /** Why tiles cannot be had, or none. */
  tiles(words: string): void;
  /** A person moved the map; keep it in the settings. */
  moved(view: View): void;
  /** A person moved the map while it followed a topic. */
  stopFollowing(): void;
  /** A person pressed F. */
  toggleFollow(): void;
}

/** What is known of one topic. */
export interface TopicState {
  latest: LatestFix | null;
  total: number;
  dropped: number;
  loading: boolean;
  problem: string | null;
  kind: "fix" | "geojson" | null;
  shapes: number;
}

interface Held extends TopicState {
  geometry: Geometry | null;
  bounds: [number, number, number, number] | null;
}

/** Where a geometry layer lies: its top-left corner in world pixels at `zoom`, and its size. */
interface LayerPlace {
  zoom: number;
  left: number;
  top: number;
  width: number;
  height: number;
  ratio: number;
  version: number;
}

type Restartable = PanelData & {
  onRestart?: (listener: () => void) => () => void;
};

/** Whether `element` is on screen: not in a tab that is not shown. */
function onScreen(element: HTMLElement): boolean {
  return typeof element.checkVisibility === "function"
    ? element.checkVisibility({ visibilityProperty: true })
    : element.getClientRects().length > 0;
}

/** Numbers each map, to name it to the ledger of panels reading a recording. */
let maps = 0;

export class MapView {
  /** How this map is named to the ledger of panels reading a recording just opened. */
  private readonly busyKey = `map:${++maps}`;
  private static layerCanvas(): {
    canvas: HTMLCanvasElement;
    context: CanvasRenderingContext2D | null;
  } {
    const canvas = document.createElement("canvas");
    return { canvas, context: canvas.getContext("2d") };
  }

  private view: View | null = null;
  private settings: ViewSettings;
  private held = new Map<string, Held>();
  private known: Record<string, string> = {};
  private seq: string | null = null;
  private region: {
    zoom: number;
    region: [number, number, number, number];
  } | null = null;
  private lastKey: string | null = null;
  private askingNow = false;
  private polling = false;
  private pollToken = 0;
  private stopped = false;
  private frame = 0;
  private timers = new Set<ReturnType<typeof setTimeout>>();
  private hiddenTimer: ReturnType<typeof setTimeout> | null = null;
  private keepTimer: ReturnType<typeof setTimeout> | null = null;
  private momentTimer: ReturnType<typeof setInterval> | null = null;
  private drag: { id: number; x: number; y: number } | null = null;
  private tileZoom = -1;
  /**
   * Histories and shapes, drawn once and moved as the map pans: the layer shown, and the
   * one being drawn behind it a few steps a frame, which takes its place when done.
   */
  private front = MapView.layerCanvas();
  private back = MapView.layerCanvas();
  private frontAt: LayerPlace | null = null;
  private job: {
    steps: LayerStep[];
    next: number;
    at: LayerPlace;
  } | null = null;
  /** The view this map last kept in the settings, so its echo is not applied again. */
  private kept: { lat: number; lon: number; zoom: number } | null = null;
  /** Counts every change to what the layer shows. */
  private geometryVersion = 0;
  /** When a person last zoomed. */
  private zoomedAt = 0;
  private tileZoomSince = 0;
  private readonly tiles: TileStore;
  private readonly context2d: CanvasRenderingContext2D | null;
  private readonly cleanups: (() => void)[] = [];
  private font = "11px sans-serif";
  /** Milliseconds the last frame took to draw, for measuring. */
  lastDrawMs = 0;

  constructor(
    private readonly area: HTMLElement,
    private readonly canvas: HTMLCanvasElement,
    private readonly data: Restartable,
    private readonly moment: PanelMoment,
    private readonly callbacks: ViewCallbacks,
    settings: ViewSettings,
    saved: { center?: { lat: number; lon: number }; zoomLevel?: number },
  ) {
    this.settings = settings;
    this.context2d = canvas.getContext("2d");
    this.font = `11px ${getComputedStyle(area).fontFamily || "sans-serif"}`;
    this.tiles = new TileStore(
      (layer, tile) =>
        data.ask("map", {
          tile: { ...tile, layer: layer.layer, url: layer.url },
        }),
      () => {
        this.callbacks.tiles(
          this.tiles.problem
            ? `Tiles cannot be had: ${this.tiles.problem}`
            : "",
        );
        this.requestDraw();
      },
    );
    this.applySaved(saved);
    this.listen();
    const resized = new ResizeObserver(() => {
      this.requestDraw();
      this.check();
    });
    resized.observe(area);
    this.cleanups.push(() => resized.disconnect());
    const restarted = data.onRestart?.call(data, () => this.restarted());
    if (restarted) this.cleanups.push(restarted);
    this.cleanups.push(this.moment.subscribe(() => this.watchMoment()));
    this.watchMoment();
    this.check();
  }

  /** New settings from the panel. */
  setSettings(settings: ViewSettings): void {
    const before = this.settings;
    this.settings = settings;
    for (const topic of this.held.keys())
      if (!settings.topics.includes(topic)) this.held.delete(topic);
    if (settings.follow && settings.follow !== before.follow) this.follow();
    this.geometryVersion++;
    this.requestDraw();
    this.check();
  }

  /** The view the settings keep, when it is not the one shown: a layout opened, an undo. */
  applySaved(saved: {
    center?: { lat: number; lon: number };
    zoomLevel?: number;
  }): void {
    const { center, zoomLevel } = saved;
    // The view this map kept a moment ago, come back through the settings: it may have
    // moved on since.
    const kept = this.kept;
    if (
      kept &&
      center &&
      Math.abs(center.lat - kept.lat) < 1e-9 &&
      Math.abs(center.lon - kept.lon) < 1e-9 &&
      zoomLevel === kept.zoom
    )
      return;
    const zoom =
      typeof zoomLevel === "number" && Number.isFinite(zoomLevel)
        ? zoomLevel
        : this.view?.zoom;
    if (
      center &&
      Number.isFinite(center.lat) &&
      Number.isFinite(center.lon) &&
      zoom !== undefined
    ) {
      const [x, y] = project(center.lat, center.lon);
      const next = clampView({ x, y, zoom });
      const now = this.view;
      if (
        now &&
        Math.abs(now.x - next.x) < 1e-12 &&
        Math.abs(now.y - next.y) < 1e-12 &&
        Math.abs(now.zoom - next.zoom) < 1e-6
      )
        return;
      this.view = next;
    } else if (zoom !== undefined && this.view) {
      this.view = clampView({ ...this.view, zoom });
    } else {
      return;
    }
    this.requestDraw();
    this.check();
  }

  /** Keeps `view` in the settings, remembering it so the settings' echo is passed over. */
  private keep(view: View): void {
    const { lat, lon } = unproject(view.x, view.y);
    const zoom = Math.round(view.zoom * 100) / 100;
    this.kept = { lat, lon, zoom };
    this.callbacks.moved({ ...view, zoom });
  }

  /** Shows everything the topics hold. */
  showAll(): void {
    const bounds = this.allBounds();
    if (!bounds) return;
    const { width, height } = this.size();
    this.view = fitView(bounds, width, height, FIT_MARGIN, FIT_DEEPEST);
    this.keep(this.view);
    this.requestDraw();
    this.check();
  }

  /** Lets go of everything. */
  dispose(): void {
    this.stopped = true;
    cancelAnimationFrame(this.frame);
    for (const timer of this.timers) clearTimeout(timer);
    if (this.hiddenTimer) clearTimeout(this.hiddenTimer);
    if (this.keepTimer) clearTimeout(this.keepTimer);
    if (this.momentTimer) clearInterval(this.momentTimer);
    for (const cleanup of this.cleanups) cleanup();
    this.tiles.dispose();
    setBusy(this.busyKey, false);
  }

  // ── Moving the map ─────────────────────────────────────────────────────────────────

  private size(): { width: number; height: number } {
    return { width: this.area.clientWidth, height: this.area.clientHeight };
  }

  private listen(): void {
    const area = this.area;
    const on = <K extends keyof HTMLElementEventMap>(
      type: K,
      handler: (event: HTMLElementEventMap[K]) => void,
      options?: AddEventListenerOptions,
    ) => {
      area.addEventListener(type, handler, options);
      this.cleanups.push(() =>
        area.removeEventListener(type, handler, options),
      );
    };
    on("pointerdown", (event) => {
      if (event.button !== 0 || this.drag || !this.view) return;
      if ((event.target as HTMLElement).closest("button, a, input")) return;
      this.drag = { id: event.pointerId, x: event.clientX, y: event.clientY };
      try {
        area.setPointerCapture(event.pointerId);
      } catch {
        // A pointer the browser no longer knows: the drag goes on without capture.
      }
      area.dataset.dragging = "";
    });
    on("pointermove", (event) => {
      const drag = this.drag;
      if (drag && drag.id === event.pointerId && this.view) {
        const dx = event.clientX - drag.x;
        const dy = event.clientY - drag.y;
        drag.x = event.clientX;
        drag.y = event.clientY;
        this.moveBy((view) => panBy(view, dx, dy));
        this.callbacks.pointer("");
        return;
      }
      this.showPointer(event);
    });
    const release = (event: PointerEvent) => {
      if (this.drag?.id !== event.pointerId) return;
      this.drag = null;
      delete area.dataset.dragging;
    };
    on("pointerup", release);
    on("pointercancel", release);
    on("pointerleave", () => {
      if (!this.drag) this.callbacks.pointer("");
    });
    on(
      "wheel",
      (event) => {
        if (!this.view) return;
        event.preventDefault();
        const lines = event.deltaMode === 1 ? 16 : 1;
        // A pinch on a trackpad comes as a wheel with Control held, in small steps.
        const per = event.ctrlKey ? 100 : 240;
        const dz = Math.max(-1, Math.min(1, (-event.deltaY * lines) / per));
        const { x, y } = this.local(event);
        const { width, height } = this.size();
        this.moveBy((view) => zoomAbout(view, dz, x, y, width, height), true);
      },
      { passive: false },
    );
    on("dblclick", (event) => {
      if (!this.view) return;
      if ((event.target as HTMLElement).closest("button, a, input")) return;
      const { x, y } = this.local(event);
      const { width, height } = this.size();
      this.moveBy(
        (view) => zoomAbout(view, event.shiftKey ? -1 : 1, x, y, width, height),
        true,
      );
    });
    on("keydown", (event) => {
      if (
        event.target !== area ||
        event.metaKey ||
        event.ctrlKey ||
        event.altKey
      )
        return;
      const step = event.shiftKey ? 300 : 100;
      const { width, height } = this.size();
      const handled = (() => {
        switch (event.key) {
          case "ArrowLeft":
            return this.moveBy((view) => panBy(view, step, 0));
          case "ArrowRight":
            return this.moveBy((view) => panBy(view, -step, 0));
          case "ArrowUp":
            return this.moveBy((view) => panBy(view, 0, step));
          case "ArrowDown":
            return this.moveBy((view) => panBy(view, 0, -step));
          case "+":
          case "=":
            return this.moveBy(
              (view) =>
                zoomAbout(view, 1, width / 2, height / 2, width, height),
              true,
            );
          case "-":
          case "_":
            return this.moveBy(
              (view) =>
                zoomAbout(view, -1, width / 2, height / 2, width, height),
              true,
            );
          case "f":
          case "F":
            this.callbacks.toggleFollow();
            return true;
          case "0":
            this.showAll();
            return true;
          default:
            return false;
        }
      })();
      if (handled) event.preventDefault();
    });
  }

  private local(event: MouseEvent): { x: number; y: number } {
    const rect = this.area.getBoundingClientRect();
    return { x: event.clientX - rect.left, y: event.clientY - rect.top };
  }

  /**
   * Moves the view as a person asked; a zoom keeps following, any other move stops it.
   * Gives true, for key handling.
   */
  private moveBy(change: (view: View) => View, zoomOnly = false): boolean {
    if (!this.view) return false;
    this.view = change(this.view);
    if (zoomOnly) this.zoomedAt = performance.now();
    if (this.settings.follow && !zoomOnly) {
      // Once is enough: the settings come back without it.
      this.settings = { ...this.settings, follow: "" };
      this.callbacks.stopFollowing();
    }
    if (this.settings.follow && zoomOnly) this.follow();
    if (this.keepTimer) clearTimeout(this.keepTimer);
    this.keepTimer = setTimeout(() => {
      if (this.view) this.keep(this.view);
    }, KEEP_VIEW_MS);
    this.requestDraw();
    this.check();
    return true;
  }

  private showPointer(event: PointerEvent): void {
    if (!this.view) return;
    const { x, y } = this.local(event);
    const { width, height } = this.size();
    const [wx, wy] = fromScreen(this.view, width, height, x, y);
    const { lat, lon } = unproject(wx, wy);
    this.callbacks.pointer(`${lat.toFixed(7)}, ${lon.toFixed(7)}`);
  }

  /** Centres the view on the followed topic's latest fix. */
  private follow(): boolean {
    const latest = this.held.get(this.settings.follow)?.latest;
    if (!latest) return false;
    const [x, y] = project(latest.lat, latest.lon);
    const zoom = this.view?.zoom ?? FIT_DEEPEST;
    this.view = clampView({ x, y, zoom });
    return true;
  }

  private allBounds(): [number, number, number, number] | null {
    let all: [number, number, number, number] | null = null;
    for (const topic of this.settings.topics) {
      const b = this.held.get(topic)?.bounds;
      if (!b) continue;
      all = all
        ? [
            Math.min(all[0], b[0]),
            Math.min(all[1], b[1]),
            Math.max(all[2], b[2]),
            Math.max(all[3], b[3]),
          ]
        : [...b];
    }
    return all;
  }

  // ── Asking ─────────────────────────────────────────────────────────────────────────

  private later(run: () => void, ms: number): void {
    const timer = setTimeout(() => {
      this.timers.delete(timer);
      run();
    }, ms);
    this.timers.add(timer);
  }

  /** While a recording is shown, the moment is looked at often, as it moves on its own. */
  private watchMoment(): void {
    const live = this.moment.live();
    if (!live && !this.momentTimer)
      this.momentTimer = setInterval(() => this.check(), MOMENT_LOOK_MS);
    if (live && this.momentTimer) {
      clearInterval(this.momentTimer);
      this.momentTimer = null;
    }
    this.check();
  }

  private at(): string | null {
    if (this.moment.live()) return null;
    const now = this.moment.now();
    return now === null ? null : now.toString();
  }

  private restarted(): void {
    this.held.clear();
    this.known = {};
    this.seq = null;
    this.lastKey = null;
    this.pollToken++;
    this.geometryVersion++;
    this.requestDraw();
    this.check();
  }

  /** The question for what is shown now, and a key that says when it changed. */
  private question(): {
    key: string;
    body: Record<string, unknown>;
    region: { zoom: number; region: [number, number, number, number] } | null;
  } {
    const topics = this.settings.topics;
    const { width, height } = this.size();
    let region: {
      zoom: number;
      region: [number, number, number, number];
    } | null = null;
    if (this.view && width > 0 && height > 0) {
      const zoom = Math.max(0, Math.min(30, Math.ceil(this.view.zoom - 1e-9)));
      region =
        this.region &&
        this.region.zoom === zoom &&
        regionHolds(this.region.region, this.view, width, height, zoom)
          ? this.region
          : { zoom, region: regionFor(this.view, width, height, zoom) };
    }
    const at = this.at();
    const known: Record<string, string> = {};
    for (const topic of topics)
      if (this.known[topic] !== undefined) known[topic] = this.known[topic];
    return {
      key: JSON.stringify([topics, region, at]),
      body: {
        topics,
        ...(region ? { zoom: region.zoom, region: region.region } : {}),
        ...(at === null ? {} : { at }),
        known,
      },
      region,
    };
  }

  /** Asks now if what is shown changed; otherwise waits for something newer. */
  check(): void {
    if (this.stopped || this.settings.topics.length === 0) return;
    if (!onScreen(this.area) || this.area.clientWidth < 1) {
      if (!this.hiddenTimer)
        this.hiddenTimer = setTimeout(() => {
          this.hiddenTimer = null;
          this.check();
        }, HIDDEN_LOOK_MS);
      return;
    }
    const { key, body, region } = this.question();
    if (key === this.lastKey) {
      if (!this.polling && !this.askingNow) this.poll(body, region);
      return;
    }
    if (this.askingNow) return;
    this.askingNow = true;
    this.pollToken++;
    const asked = performance.now();
    this.data
      .ask("map", body)
      .then((answer) => {
        this.askingNow = false;
        // How long the processor took to answer a new region, for measuring.
        this.canvas.dataset.askMs = (performance.now() - asked).toFixed(1);
        if (this.stopped) return;
        this.lastKey = key;
        this.region = region;
        this.take(answer);
        this.later(() => this.check(), 0);
      })
      .catch((error: unknown) => {
        this.askingNow = false;
        if (this.stopped) return;
        this.callbacks.note(
          error instanceof Error ? error.message : String(error),
        );
        this.later(() => this.check(), RETRY_MS);
      });
  }

  private poll(
    body: Record<string, unknown>,
    region: { zoom: number; region: [number, number, number, number] } | null,
  ): void {
    if (this.seq === null) return;
    const token = ++this.pollToken;
    this.polling = true;
    this.data
      .ask("map", { ...body, after: this.seq })
      .then((answer) => {
        this.polling = false;
        if (this.stopped) return;
        if (token === this.pollToken) {
          this.region = region;
          this.take(answer);
        }
        this.later(() => this.check(), 0);
      })
      .catch(() => {
        this.polling = false;
        if (!this.stopped) this.later(() => this.check(), RETRY_MS);
      });
  }

  /** Takes in an answer. */
  private take(answer: unknown): void {
    if (!(answer instanceof ArrayBuffer)) {
      const json = answer as { seq?: string; unchanged?: boolean };
      if (json?.seq) this.seq = json.seq;
      return;
    }
    const read: MapAnswer | null = readAnswer(answer);
    if (!read) return;
    this.seq = read.seq;
    for (const topic of read.topics) {
      const was = this.held.get(topic.topic);
      let geometry = was?.geometry ?? null;
      if (topic.sent && read.zoom !== null && read.origin) {
        const { history, dots } = historyPaths(topic.points, topic.total);
        geometry = {
          zoom: read.zoom,
          origin: read.origin,
          count: topic.points.length / 2,
          history,
          dots,
          shapes: topic.shapes.map((shape) => ({
            shape,
            path: shapePath(shape),
            points: shape.kind === "points" ? (shape.rings[0] ?? null) : null,
          })),
        };
        if (topic.version) this.known[topic.topic] = topic.version;
        this.geometryVersion++;
      }
      const held: Held = {
        latest: topic.latest,
        total: topic.total,
        dropped: topic.dropped,
        loading: topic.loading,
        problem: topic.problem,
        kind: topic.kind,
        shapes: topic.shapes.length || (was?.shapes ?? 0),
        geometry,
        bounds: topic.bounds,
      };
      this.held.set(topic.topic, held);
      this.callbacks.reading(topic.topic, held);
    }
    // How many points of history the panel holds, for measuring.
    let points = 0;
    for (const held of this.held.values()) points += held.geometry?.count ?? 0;
    this.canvas.dataset.points = String(points);
    if (!this.view) {
      const bounds = this.allBounds();
      if (bounds) {
        const { width, height } = this.size();
        this.view = fitView(bounds, width, height, FIT_MARGIN, FIT_DEEPEST);
      }
    }
    if (this.settings.follow) this.follow();
    // A recording's fixes are read whole in the background; the loading screen waits.
    setBusy(
      this.busyKey,
      this.settings.topics.some((t) => this.held.get(t)?.loading === true),
    );
    this.callbacks.note(this.noteNow());
    this.requestDraw();
  }

  private noteNow(): string {
    const states = this.settings.topics.map((topic) => this.held.get(topic));
    if (states.some((s) => s && (s.latest || s.shapes > 0))) return "";
    const loading = this.settings.topics.filter(
      (t) => this.held.get(t)?.loading,
    );
    if (loading.length > 0) return `Reading ${loading.join(", ")}`;
    const problem = states.find((s) => s?.problem)?.problem;
    if (problem) return problem;
    return `Waiting for a fix on ${this.settings.topics.join(", ")}`;
  }

  // ── Drawing ────────────────────────────────────────────────────────────────────────

  requestDraw(): void {
    if (this.frame || this.stopped) return;
    this.frame = requestAnimationFrame(() => {
      this.frame = 0;
      this.draw();
    });
  }

  private draw(): void {
    const context = this.context2d;
    if (!context || !this.view) return;
    const started = performance.now();
    const { width, height } = this.size();
    const ratio = window.devicePixelRatio || 1;
    const w = Math.max(1, Math.round(width * ratio));
    const h = Math.max(1, Math.round(height * ratio));
    if (this.canvas.width !== w) this.canvas.width = w;
    if (this.canvas.height !== h) this.canvas.height = h;
    const topics: DrawnTopic[] = [];
    for (const topic of this.settings.topics) {
      const held = this.held.get(topic);
      if (!held) continue;
      topics.push({
        colour: this.settings.colours.get(topic) ?? "#6d74f2",
        geometry: held.geometry,
        latest: held.latest,
        history: this.settings.historyHidden[topic] !== true,
      });
    }
    const { deepest, layer } = this.settings;
    const frame: Frame = {
      width,
      height,
      ratio,
      view: this.view,
      tiles: deepest === null ? null : { store: this.tiles, layer, deepest },
      topics,
      font: this.font,
    };
    const { tiles, tileZoom } = paintTiles(context, frame);
    this.drawLayer(context, frame);
    paintOverlay(context, frame);
    if (deepest !== null) {
      const now = performance.now();
      if (tileZoom !== this.tileZoom) {
        this.tileZoom = tileZoom;
        this.tileZoomSince = now;
      }
      // Tiles of a zoom passed through on the way to another are not asked for.
      const settled = now - this.tileZoomSince;
      if (settled >= TILE_SETTLE_MS) this.tiles.want(layer, tiles);
      else this.later(() => this.requestDraw(), TILE_SETTLE_MS - settled);
    }
    this.lastDrawMs = performance.now() - started;
    this.canvas.dataset.drawMs = this.lastDrawMs.toFixed(2);
  }

  /**
   * Puts the geometry layer on the map. It is drawn again behind the one shown when what
   * it shows changed, the view left it, or a zoom has held for a moment, a few steps a
   * frame so no frame waits for a long stroke; the first is drawn at once. While a zoom
   * goes on, the layer shown is scaled.
   */
  private drawLayer(context: CanvasRenderingContext2D, frame: Frame): void {
    const { width, height, ratio, view } = frame;
    const world = worldPixels(view.zoom);
    const placed = (where: LayerPlace) => {
      const scale = 2 ** (view.zoom - where.zoom);
      return {
        x: where.left * scale - (view.x * world - width / 2),
        y: where.top * scale - (view.y * world - height / 2),
        w: where.width * scale,
        h: where.height * scale,
      };
    };
    const now = performance.now();
    const zoomSettled = now - this.zoomedAt >= LAYER_SETTLE_MS;
    // What the newest layer, finished or being drawn, was made for.
    const newest = this.job?.at ?? this.frontAt;
    let start = !newest || newest.version !== this.geometryVersion;
    if (newest && !start) {
      const p = placed(newest);
      const covers =
        p.x <= 0.5 &&
        p.y <= 0.5 &&
        p.x + p.w >= width - 0.5 &&
        p.y + p.h >= height - 0.5;
      const zoomed = Math.abs(newest.zoom - view.zoom) > 1e-9;
      // Leaving the layer means leaving the region asked for, whose answer redraws it:
      // drawing it now with the old geometry would cost a second time for nothing.
      start = (!covers && !this.askingNow) || (zoomed && zoomSettled);
      if (zoomed && !zoomSettled)
        this.later(
          () => this.requestDraw(),
          LAYER_SETTLE_MS - (now - this.zoomedAt),
        );
    }
    if (start) {
      const margin = Math.round(Math.max(width, height) * LAYER_MARGIN);
      const lw = width + 2 * margin;
      const lh = height + 2 * margin;
      const layerRatio = Math.min(
        ratio,
        Math.sqrt(MOST_LAYER_PIXELS / (lw * lh)),
      );
      const pw = Math.max(1, Math.round(lw * layerRatio));
      const ph = Math.max(1, Math.round(lh * layerRatio));
      if (this.back.canvas.width !== pw) this.back.canvas.width = pw;
      if (this.back.canvas.height !== ph) this.back.canvas.height = ph;
      this.job = {
        steps: geometrySteps({
          width: lw,
          height: lh,
          ratio: layerRatio,
          view,
          topics: frame.topics,
        }),
        next: 0,
        at: {
          zoom: view.zoom,
          left: view.x * world - lw / 2,
          top: view.y * world - lh / 2,
          width: lw,
          height: lh,
          ratio: layerRatio,
          version: this.geometryVersion,
        },
      };
    }
    const job = this.job;
    const backContext = this.back.context;
    if (job && backContext) {
      // With nothing shown yet, the whole layer at once.
      const budget = this.frontAt
        ? LAYER_POINTS_PER_FRAME
        : Number.POSITIVE_INFINITY;
      let spent = 0;
      while (job.next < job.steps.length && spent < budget) {
        const step = job.steps[job.next++];
        step.run(backContext);
        spent += step.cost;
      }
      if (job.next >= job.steps.length) {
        [this.front, this.back] = [this.back, this.front];
        this.frontAt = job.at;
        this.job = null;
      } else {
        this.requestDraw();
      }
    }
    const where = this.frontAt;
    if (!where) return;
    const p = placed(where);
    context.setTransform(ratio, 0, 0, ratio, 0, 0);
    context.drawImage(this.front.canvas, p.x, p.y, p.w, p.h);
  }
}
