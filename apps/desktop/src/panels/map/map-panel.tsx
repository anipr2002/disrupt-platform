"use client";

import { clsx } from "clsx";
import { useCallback, useEffect, useMemo, useRef } from "react";
import { FOCUS, NUMBER, PILL_BUTTON } from "@/components/ui/styles";
import { type ComparedRecording, slotOfTopic } from "@/lib/live/compare";
import { clockText } from "@/lib/live/topics";
import type { PanelProps } from "../context";
import {
  attributionOf,
  deepestTiles,
  type MapConfig,
  mapKind,
  mapTopics,
  tileUrlProblem,
  topicColours,
} from "./config";
import { MapView, type TopicState, type ViewSettings } from "./map-view";
import { unproject } from "./mercator";

const utcOffsetMinutes = () => -new Date().getTimezoneOffset();

/** A latitude or longitude to seven places (about a centimetre), padded to one width. */
const degrees = (value: number, width: number) =>
  value.toFixed(7).padStart(width, " ");

/** Writes what is known of a topic into its row of the list, outside React. */
function writeReading(row: HTMLElement, state: TopicState): void {
  const part = (name: string) =>
    row.querySelector<HTMLElement>(`[data-part="${name}"]`);
  const lat = part("lat");
  const lon = part("lon");
  const accuracy = part("accuracy");
  const unit = part("unit");
  const words = part("words");
  if (!lat || !lon || !accuracy || !unit || !words) return;
  const fix = state.latest;
  const say = (text: string) => {
    if (words.textContent !== text) words.textContent = text;
  };
  if (fix) {
    lat.textContent = degrees(fix.lat, 11);
    lon.textContent = degrees(fix.lon, 12);
    const sigma = fix.ellipse?.major;
    accuracy.textContent =
      sigma !== undefined ? `±${sigma.toFixed(2)}`.padStart(7, " ") : "";
    unit.textContent = sigma !== undefined ? " m" : "";
    say(fix.noFix ? "no fix" : "");
  } else {
    lat.textContent = "";
    lon.textContent = "";
    accuracy.textContent = "";
    unit.textContent = "";
    if (state.kind === "geojson")
      say(
        state.shapes > 0
          ? `${state.shapes.toLocaleString("en-US")} ${state.shapes === 1 ? "shape" : "shapes"}`
          : "no shapes yet",
      );
    else if (state.loading) say("reading");
    else if (state.problem) say("cannot be read");
    else say("waiting");
  }
  const details = [
    fix ? `Logged ${clockText(BigInt(fix.logTimeNs), utcOffsetMinutes())}` : "",
    fix?.alt !== null && fix?.alt !== undefined
      ? `altitude ${fix.alt.toFixed(2)} m`
      : "",
    state.kind === "fix"
      ? `${state.total.toLocaleString("en-US")} fixes kept${state.loading ? ", still reading" : ""}`
      : "",
    state.dropped > 0
      ? `${state.dropped.toLocaleString("en-US")} older fixes not kept`
      : "",
    fix?.ellipse ? "Accuracy is the covariance's one-sigma ellipse" : "",
    state.problem ?? "",
  ].filter(Boolean);
  row.title = details.join(" · ");
}

/** No recordings compared. */
const NONE_COMPARED: readonly ComparedRecording[] = [];

/**
 * Map: GNSS fixes and GeoJSON over map tiles. The Map processor keeps every fix and
 * answers with each topic's history thinned to the region shown; tiles come through it
 * too, since the window reaches only the data link. The map is drawn on a canvas by
 * `MapView`, outside React; this component draws the list of topics, the buttons and
 * the attribution, and keeps in the settings what a person changed.
 */
export default function MapPanel({ context }: PanelProps<MapConfig>) {
  const { config, data, setConfig, topics, moment } = context;
  const areaRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const noteRef = useRef<HTMLParagraphElement>(null);
  const pointerRef = useRef<HTMLParagraphElement>(null);
  const tileNoteRef = useRef<HTMLParagraphElement>(null);
  const rowsRef = useRef(new Map<string, HTMLElement>());
  const statesRef = useRef(new Map<string, TopicState>());
  const viewRef = useRef<MapView | null>(null);
  const lastFollowRef = useRef<string>(config.followTopic ?? "");

  const compared = context.source.compared ?? NONE_COMPARED;
  const listed = useMemo(() => mapTopics(topics, compared), [topics, compared]);
  // The map is drawn only once the source offers something to put on it, which may be
  // after the panel first shows: the topics of a source just opened come later.
  const drawn = listed.length > 0;
  const disabled = useMemo(
    () => new Set(config.disabledTopics ?? []),
    [config.disabledTopics],
  );
  const shown = useMemo(
    () => listed.filter((t) => !disabled.has(t.name)).map((t) => t.name),
    [listed, disabled],
  );
  const shownKey = shown.join("\n");
  const fixTopics = useMemo(
    () =>
      listed
        .filter((t) => mapKind(t.schemaName) === "fix" && !disabled.has(t.name))
        .map((t) => t.name),
    [listed, disabled],
  );
  const colours = useMemo(
    () => topicColours(config, topics, compared),
    [config, topics, compared],
  );
  const follow =
    config.followTopic && fixTopics.includes(config.followTopic)
      ? config.followTopic
      : "";
  if (follow) lastFollowRef.current = follow;
  const layer = config.layer || "map";
  const url = layer === "custom" ? (config.customTileUrl ?? "") : "";
  const urlProblem = layer === "custom" ? tileUrlProblem(url) : null;

  const settings: ViewSettings = useMemo(
    () => ({
      topics: shownKey === "" ? [] : shownKey.split("\n"),
      colours,
      historyHidden: config.historyHidden ?? {},
      follow,
      layer: { layer, url },
      deepest: urlProblem ? null : deepestTiles(config),
    }),
    [shownKey, colours, config, follow, layer, url, urlProblem],
  );
  const settingsRef = useRef(settings);
  settingsRef.current = settings;
  const followRef = useRef({ follow, fixTopics });
  followRef.current = { follow, fixTopics };

  const toggleFollow = useCallback(() => {
    const { follow: now, fixTopics: choices } = followRef.current;
    if (now) {
      setConfig((c) => ({ ...c, followTopic: "" }));
      return;
    }
    const next = choices.includes(lastFollowRef.current)
      ? lastFollowRef.current
      : choices[0];
    if (next) setConfig((c) => ({ ...c, followTopic: next }));
  }, [setConfig]);

  // The map itself, made once per panel and source, once there is a map to draw.
  // biome-ignore lint/correctness/useExhaustiveDependencies: settings and the saved view reach it through refs and the effects below
  useEffect(() => {
    const area = areaRef.current;
    const canvas = canvasRef.current;
    if (!area || !canvas) return;
    const say = (element: HTMLElement | null, words: string) => {
      if (!element || element.textContent === words) return;
      element.textContent = words;
      element.hidden = words === "";
    };
    const view = new MapView(
      area,
      canvas,
      data,
      moment,
      {
        reading: (topic, state) => {
          statesRef.current.set(topic, state);
          const row = rowsRef.current.get(topic);
          if (row) writeReading(row, state);
        },
        note: (words) => say(noteRef.current, words),
        pointer: (words) => say(pointerRef.current, words),
        tiles: (words) => say(tileNoteRef.current, words),
        moved: (moved) => {
          const { lat, lon } = unproject(moved.x, moved.y);
          setConfig((c) => ({
            ...c,
            center: { lat, lon },
            zoomLevel: Math.round(moved.zoom * 100) / 100,
          }));
        },
        stopFollowing: () => {
          setConfig((c) => (c.followTopic ? { ...c, followTopic: "" } : c));
        },
        toggleFollow,
      },
      settingsRef.current,
      { center: config.center, zoomLevel: config.zoomLevel },
    );
    viewRef.current = view;
    return () => {
      view.dispose();
      viewRef.current = null;
    };
  }, [data, moment, drawn]);

  useEffect(() => {
    viewRef.current?.setSettings(settings);
  }, [settings]);

  // The view the settings keep, when they change: typed in Settings, a layout, an undo.
  const savedKey = JSON.stringify([
    config.center ?? null,
    config.zoomLevel ?? null,
  ]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: keyed by the saved view's value
  useEffect(() => {
    viewRef.current?.applySaved({
      center: config.center,
      zoomLevel: config.zoomLevel,
    });
  }, [savedKey]);

  useEffect(() => {
    data.want(shownKey === "" ? [] : shownKey.split("\n"));
  }, [data, shownKey]);
  useEffect(() => () => data.want([]), [data]);

  const toggleTopic = (topic: string) =>
    setConfig((c) => {
      const hidden = new Set(c.disabledTopics ?? []);
      if (hidden.has(topic)) hidden.delete(topic);
      else hidden.add(topic);
      return {
        ...c,
        disabledTopics: [...hidden],
        followTopic: c.followTopic === topic ? "" : c.followTopic,
      };
    });

  const attribution = attributionOf(layer);

  if (!drawn) {
    return (
      <div className="flex size-full items-center justify-center px-6 text-center">
        <p className="text-[13px] text-pretty text-zinc-500">
          The source has no GNSS fixes or GeoJSON to put on a map.
        </p>
      </div>
    );
  }

  return (
    <div
      ref={areaRef}
      data-testid="map-panel"
      role="application"
      // biome-ignore lint/a11y/noNoninteractiveTabindex: the map takes arrow keys, + and −, F and 0
      tabIndex={0}
      aria-label="Map. Arrow keys move it, + and − zoom, F follows, 0 shows everything."
      className={`relative size-full touch-none overflow-hidden bg-zinc-100 select-none cursor-grab data-[dragging]:cursor-grabbing ${FOCUS}`}
    >
      <canvas
        ref={canvasRef}
        data-testid="map-canvas"
        className="absolute inset-0 size-full"
      />

      <div className="absolute top-2 left-2 flex max-w-[calc(100%-1rem)] flex-col rounded-xl bg-white/90 py-1 shadow-[0_0_0_1px_rgba(0,0,0,0.06),0_1px_3px_rgba(0,0,0,0.06)] backdrop-blur-sm">
        {listed.map((topic) => {
          const hidden = disabled.has(topic.name);
          const colour = colours.get(topic.name) ?? "#6d74f2";
          return (
            <button
              key={topic.name}
              type="button"
              data-testid="map-topic"
              data-topic={topic.name}
              aria-pressed={!hidden}
              ref={(row) => {
                if (row) {
                  rowsRef.current.set(topic.name, row);
                  const state = statesRef.current.get(topic.name);
                  if (state && !hidden) writeReading(row, state);
                } else rowsRef.current.delete(topic.name);
              }}
              onClick={() => toggleTopic(topic.name)}
              className={clsx(
                "flex h-6 min-w-0 cursor-pointer items-center gap-2 px-2.5 text-left text-[12px] whitespace-pre hover:bg-zinc-100/80",
                FOCUS,
                hidden ? "text-zinc-400" : "text-zinc-700",
              )}
            >
              <span
                aria-hidden
                className="size-2 shrink-0 rounded-full"
                style={
                  hidden
                    ? { boxShadow: `inset 0 0 0 1.5px ${colour}` }
                    : { background: colour }
                }
              />
              {compared.length > 0 && (
                <span
                  data-testid="map-slot"
                  className="shrink-0 rounded bg-zinc-100 px-1 text-[10px] font-medium text-zinc-600"
                >
                  {slotOfTopic(topic.name, compared).slot}
                </span>
              )}
              <span className="truncate">
                {slotOfTopic(topic.name, compared).topic}
              </span>
              {!hidden && (
                <span className="ml-auto flex shrink-0 items-baseline pl-2 text-zinc-900">
                  <span data-part="lat" className={`${NUMBER} text-[11px]`} />
                  <span
                    data-part="lon"
                    className={`${NUMBER} pl-1.5 text-[11px]`}
                  />
                  <span
                    data-part="accuracy"
                    className={`${NUMBER} pl-1.5 text-[11px] text-zinc-500`}
                  />
                  <span
                    data-part="unit"
                    className="text-[11px] text-zinc-500"
                  />
                  <span
                    data-part="words"
                    className="text-[11px] text-zinc-400"
                  />
                </span>
              )}
            </button>
          );
        })}
      </div>

      <div className="absolute top-2 right-2 flex gap-1.5">
        <button
          type="button"
          data-testid="map-show-all"
          title="Show everything drawn (0)"
          onClick={() => viewRef.current?.showAll()}
          className={`${PILL_BUTTON} bg-white/90 px-3 text-zinc-700 shadow-[0_0_0_1px_rgba(0,0,0,0.06),0_1px_3px_rgba(0,0,0,0.06)] hover:bg-white`}
        >
          Show all
        </button>
        {fixTopics.length > 0 && (
          <button
            type="button"
            data-testid="map-follow"
            aria-pressed={follow !== ""}
            title={
              follow
                ? `Following ${follow}'s latest fix (F)`
                : "Keep the latest fix in view (F)"
            }
            onClick={toggleFollow}
            className={clsx(
              PILL_BUTTON,
              "px-3 shadow-[0_0_0_1px_rgba(0,0,0,0.06),0_1px_3px_rgba(0,0,0,0.06)]",
              follow
                ? "bg-indigo-600 text-white hover:bg-indigo-500"
                : "bg-white/90 text-zinc-700 hover:bg-white",
            )}
          >
            Follow
          </button>
        )}
      </div>

      <p
        ref={noteRef}
        hidden
        data-testid="map-note"
        className="pointer-events-none absolute inset-x-0 top-1/2 -translate-y-1/2 px-6 text-center text-[13px] text-pretty text-zinc-500"
      />
      {urlProblem && (
        <p className="pointer-events-none absolute inset-x-0 bottom-10 px-6 text-center text-[12px] text-pretty text-zinc-500">
          No tiles: {urlProblem}
        </p>
      )}
      <p
        ref={pointerRef}
        hidden
        data-testid="map-pointer"
        className={`pointer-events-none absolute bottom-8 left-3 rounded bg-white/80 px-1 text-[11px] text-zinc-700 ${NUMBER}`}
      />
      <div className="pointer-events-none absolute right-0 bottom-0 flex max-w-[70%] flex-col items-end gap-1 p-1">
        <p
          ref={tileNoteRef}
          hidden
          data-testid="map-tile-note"
          className="rounded bg-white/85 px-1.5 text-right text-[11px] text-pretty text-zinc-500"
        />
        {attribution && (
          <p
            data-testid="map-attribution"
            className="pointer-events-auto rounded bg-white/85 px-1.5 text-right text-[10px] text-pretty text-zinc-600"
          >
            {attribution}
          </p>
        )}
      </div>
    </div>
  );
}
