/**
 * Draws the timeline on one canvas: the ruler, every track in view, the playhead and
 * the time under the pointer. Only draws; the rules it follows are in
 * `lib/timeline/`, which is tested.
 */

import type { LogLevel } from "@/lib/datalink/client";
import type { Frame } from "@/lib/datalink/frame";
import type { Density } from "@/lib/timeline/density";
import { envelopeOf, extentOfEnvelope } from "@/lib/timeline/envelope";
import type { Tick } from "@/lib/timeline/ruler";
import {
  type Asked,
  clipsOf,
  drawAs,
  type GapMs,
  heightOf,
  levelsPerPixel,
  msOf,
  onlyInside,
  perPixel,
  rates,
  rateWindow,
  runningTotals,
  usualRate,
} from "@/lib/timeline/tracks";
import { type Range, type View, xAt } from "@/lib/timeline/view";
import { levelLook } from "@/panels/ros-out/rows";
import { LEVEL_TICK } from "../trace-panel/log-look";

const SANS = '"Inter Variable", ui-sans-serif, system-ui, sans-serif';
const MONO = '"Geist Mono Variable", ui-monospace, monospace';

/** zinc-100: the ground a clip is drawn on, so a gap shows as white. */
const CLIP = "#f4f4f5";
const ZINC_200 = "#e4e4e7";
const ZINC_300 = "#d4d4d8";
const ZINC_400 = "#a1a1aa";
const ZINC_500 = "#71717a";
/** indigo-500: the playhead, as on the playback bar. */
const INDIGO = "#6366f1";

/** Room above and below what a track draws inside its row. */
export const ROW_PAD = 3;
const RADIUS = 3;

/** A track as the canvas needs it. */
export interface DrawnTrack {
  /** Whether it is the recording compared's, which slides with `Scene.slideMs`. */
  slid?: boolean;
  topic: string;
  /** Its top, in pixels from the top of the tracks (below the ruler), unscrolled. */
  top: number;
  height: number;
  count: number;
  firstMs: number;
  lastMs: number;
  /** Whether its messages are taken from the source; a live topic no panel shows is not. */
  taken: boolean;
  /** Whether it is the track selected, outlined in indigo. */
  selected: boolean;
  /** The colour of the value it shows as an envelope, or null when it shows none. */
  valueColor: string | null;
}

/** What one answer of counts covered, kept to draw from while the view moves. */
export interface Held {
  asked: Asked;
  origin: bigint;
  topics: string[];
  density: Density;
  /** Each track's running totals, worked out once per answer. */
  sums: Float64Array[];
  gaps: GapMs[][];
  /** The engine's frame of the values shown, over the same stretch, if any. */
  frame: Frame | null;
  /** The engine signal of each track's value, by topic. */
  signals: ReadonlyMap<string, number>;
  /** Says which signals were asked for, so a change asks again. */
  signalsKey: string;
  /** Whether some value was still being read from a recording. */
  loadingValues: boolean;
}

/** A track's filmstrip as last answered: its slots and the pictures held. */
export interface FilmRow {
  /** The slots asked about, as `slotsFor` placed them. */
  key: string;
  /** Each slot's time, in ms from `origin`. */
  ms: number[];
  origin: bigint;
  /** The picture each slot shows, by its log time; 0 for none. */
  logs: bigint[];
  /** Pictures held, by log time, oldest first. */
  pictures: Map<bigint, HTMLCanvasElement>;
  /** Pictures being decoded. */
  pending: Set<bigint>;
  /** Width over height of its pictures; 16:9 until one is seen. */
  aspect: number;
  /** Asked again with nothing new: what is missing cannot be made. */
  settled: boolean;
  /** When to ask again while a video's keyframes are being found, or 0. */
  againAt: number;
}

/** An event as the canvas draws it, on its row above the tracks. */
export interface DrawnEvent {
  startMs: number;
  endMs: number;
  label: string;
  color: string;
  /** Whether its card is open, outlined in indigo. */
  selected: boolean;
}

/** Everything one frame draws. */
export interface Scene {
  width: number;
  height: number;
  dpr: number;
  rulerHeight: number;
  /** The row of events under the ruler; 0 for none, as for a live source. */
  eventsHeight: number;
  events: readonly DrawnEvent[];
  scrollTop: number;
  view: View;
  ticks: { major: Tick[]; minor: number[] };
  tracks: DrawnTrack[];
  held: Held | null;
  origin: bigint;
  /** Where the playhead is, or null when there is none (a live source following). */
  playheadMs: number | null;
  /** The time under the pointer, and its words, or null when it is elsewhere. */
  hover: { ms: number; text: string } | null;
  /** Each camera's filmstrip, by topic. */
  film: ReadonlyMap<string, FilmRow>;
  /** A slice Shift-dragged across the tracks, or null. */
  slice: Range | null;
  /** The range chosen, in ms from the origin, or null. */
  range: Range | null;
  /** How far the recording compared's tracks are being slid, in ms. */
  slideMs?: number;
}

/** Keeps what an answer said, ready to draw. */
export function hold(
  asked: Asked,
  origin: bigint,
  topics: string[],
  density: Density,
  values: {
    frame: Frame | null;
    signals: ReadonlyMap<string, number>;
    key: string;
    loading: boolean;
  } = { frame: null, signals: new Map(), key: "", loading: false },
): Held {
  return {
    asked,
    origin,
    topics,
    density,
    frame: values.frame,
    signals: values.signals,
    signalsKey: values.key,
    loadingValues: values.loading,
    sums: density.tracks.map((t) => runningTotals(t.counts)),
    gaps: density.tracks.map((t) =>
      t.gaps.map((g) => ({
        startMs: msOf(g.fromNs, origin),
        endMs: msOf(g.toNs, origin),
      })),
    ),
  };
}

/** Draws one frame. */
export function draw(ctx: CanvasRenderingContext2D, s: Scene): void {
  const { width, height, dpr, rulerHeight } = s;
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.clearRect(0, 0, width, height);

  // The ruler: small ticks between labels, and a hairline under it.
  ctx.fillStyle = ZINC_200;
  for (const x of s.ticks.minor) ctx.fillRect(x, rulerHeight - 4, 1, 4);
  ctx.fillStyle = ZINC_300;
  for (const tick of s.ticks.major) ctx.fillRect(tick.x, rulerHeight - 8, 1, 8);
  ctx.fillStyle = ZINC_400;
  ctx.font = `11px ${SANS}`;
  ctx.textBaseline = "middle";
  for (const tick of s.ticks.major) {
    // A label the right edge would cut is left out; its tick still says where it is.
    if (tick.x + 4 + ctx.measureText(tick.label).width > width) continue;
    ctx.fillText(tick.label, tick.x + 4, rulerHeight / 2 - 2);
  }
  ctx.fillStyle = "rgba(0,0,0,0.06)";
  ctx.fillRect(0, rulerHeight - 1, width, 1);
  const top = rulerHeight + s.eventsHeight;
  if (s.eventsHeight > 0) {
    drawEvents(ctx, s, rulerHeight, s.eventsHeight);
    ctx.fillStyle = "rgba(0,0,0,0.06)";
    ctx.fillRect(0, top - 1, width, 1);
  }

  ctx.save();
  ctx.beginPath();
  ctx.rect(0, top, width, height - top);
  ctx.clip();
  const index = new Map(s.held?.topics.map((t, i) => [t, i]) ?? []);
  for (const track of s.tracks) {
    const y = top + track.top - s.scrollTop;
    if (y + track.height < top || y > height) continue;
    const slide = track.slid ? (s.slideMs ?? 0) : 0;
    drawTrack(
      ctx,
      slide === 0
        ? s
        : {
            ...s,
            view: { startMs: s.view.startMs - slide, spanMs: s.view.spanMs },
          },
      track,
      y,
      index.get(track.topic),
    );
    if (track.selected) {
      ctx.strokeStyle = INDIGO;
      ctx.lineWidth = 1;
      ctx.strokeRect(0.5, y + 0.5, width - 1, track.height - 1);
    }
  }
  ctx.restore();

  const last = s.tracks[s.tracks.length - 1];
  const bottom = Math.min(
    height,
    Math.max(top, top + (last ? last.top + last.height : 0) - s.scrollTop),
  );
  if (s.slice) {
    // A wash over every track with hairline ends, so the data under it stays readable.
    const from = Math.max(0, xAt(s.view, width, s.slice.startMs));
    const to = Math.min(width, xAt(s.view, width, s.slice.endMs));
    if (to > 0 && from < width) {
      ctx.fillStyle = "rgba(99,102,241,0.08)";
      ctx.fillRect(from, 0, Math.max(1, to - from), bottom);
      ctx.fillStyle = INDIGO;
      for (const end of [s.slice.startMs, s.slice.endMs]) {
        const x = Math.round(xAt(s.view, width, end) * dpr) / dpr;
        if (x >= 0 && x <= width) ctx.fillRect(x, 0, 1, bottom);
      }
    }
  }
  if (s.range) drawRange(ctx, s, s.range, bottom);
  const hoverX = s.hover ? xAt(s.view, width, s.hover.ms) : -1;
  if (s.hover && hoverX >= 0 && hoverX <= width) {
    const x = Math.round(hoverX * dpr) / dpr;
    ctx.fillStyle = ZINC_300;
    ctx.fillRect(x, 0, 1, bottom);
    ctx.font = `11px ${MONO}`;
    const w = ctx.measureText(s.hover.text).width + 10;
    const left = Math.min(width - w, Math.max(0, x - w / 2));
    ctx.fillStyle = "#ffffff";
    ctx.fillRect(left, 0, w, rulerHeight - 2);
    ctx.fillStyle = "#18181b";
    ctx.fillText(s.hover.text, left + 5, rulerHeight / 2 - 2);
  }
  if (s.playheadMs !== null) {
    const x = Math.round(xAt(s.view, width, s.playheadMs) * dpr) / dpr;
    if (x >= -1 && x <= width + 1) {
      ctx.fillStyle = INDIGO;
      ctx.fillRect(x, rulerHeight - 10, 1, bottom - rulerHeight + 10);
      ctx.beginPath();
      ctx.moveTo(x - 4, rulerHeight - 10);
      ctx.lineTo(x + 5, rulerHeight - 10);
      ctx.lineTo(x + 0.5, rulerHeight - 4);
      ctx.closePath();
      ctx.fill();
    }
  }
}

/**
 * The range: a band on the ruler and a faint one through the tracks, so what lies inside
 * still reads, between its two ends in indigo.
 */
function drawRange(
  ctx: CanvasRenderingContext2D,
  s: Scene,
  range: Range,
  bottom: number,
) {
  const { width, rulerHeight, dpr } = s;
  const x0 = xAt(s.view, width, range.startMs);
  const x1 = xAt(s.view, width, range.endMs);
  if (x1 < -1 || x0 > width + 1) return;
  const left = Math.max(-1, x0);
  const right = Math.min(width + 1, x1);
  ctx.fillStyle = "rgba(99,102,241,0.14)";
  ctx.fillRect(left, 0, right - left, rulerHeight - 1);
  ctx.fillStyle = "rgba(99,102,241,0.05)";
  ctx.fillRect(left, rulerHeight, right - left, bottom - rulerHeight);
  ctx.fillStyle = INDIGO;
  for (const x of [x0, x1 - 1])
    if (x >= -1 && x <= width)
      ctx.fillRect(Math.round(x * dpr) / dpr, 0, 1, bottom);
}

/**
 * The events, on their row: a stretch as a pale band in its type's colour with a stronger
 * left edge and its name inside where it fits; a moment as a line with a mark on top.
 */
function drawEvents(
  ctx: CanvasRenderingContext2D,
  s: Scene,
  top: number,
  height: number,
) {
  const y = top + 4;
  const h = height - 8;
  ctx.font = `11px ${SANS}`;
  ctx.textBaseline = "middle";
  for (const event of s.events) {
    const x0 = xAt(s.view, s.width, event.startMs);
    const x1 = xAt(s.view, s.width, event.endMs);
    if (x1 < -8 || x0 > s.width + 8) continue;
    ctx.fillStyle = event.color;
    if (x1 - x0 < 3) {
      const x = Math.round(x0 * s.dpr) / s.dpr;
      ctx.fillRect(x - 0.5, y, 1.5, h);
      ctx.beginPath();
      ctx.moveTo(x - 3.5, y);
      ctx.lineTo(x + 4, y);
      ctx.lineTo(x + 0.25, y + 4);
      ctx.closePath();
      ctx.fill();
    } else {
      const left = Math.max(-4, x0);
      const right = Math.min(s.width + 4, x1);
      ctx.globalAlpha = 0.18;
      ctx.beginPath();
      ctx.roundRect(left, y, right - left, h, 3);
      ctx.fill();
      ctx.globalAlpha = 1;
      if (x0 >= -2) ctx.fillRect(Math.round(x0), y, 2, h);
      const room = right - Math.max(left, 0) - 10;
      if (room > 16) {
        ctx.save();
        ctx.beginPath();
        ctx.rect(Math.max(left, 0) + 6, y, room, h);
        ctx.clip();
        ctx.fillStyle = "#3f3f46";
        ctx.fillText(event.label, Math.max(left, 0) + 6, y + h / 2);
        ctx.restore();
      }
    }
    if (event.selected) {
      ctx.strokeStyle = INDIGO;
      ctx.lineWidth = 1;
      const left = Math.max(-1, x0 - 3);
      const right = Math.min(s.width + 1, Math.max(x1, x0 + 1) + 3);
      ctx.strokeRect(left + 0.5, y - 1.5, right - left - 1, h + 3);
    }
  }
}

function drawTrack(
  ctx: CanvasRenderingContext2D,
  s: Scene,
  track: DrawnTrack,
  y: number,
  answered: number | undefined,
) {
  const top = y + ROW_PAD;
  const inner = track.height - 2 * ROW_PAD;
  if (!track.taken) {
    ctx.font = `11px ${SANS}`;
    ctx.fillStyle = ZINC_400;
    ctx.textBaseline = "middle";
    ctx.fillText("Not taken: no panel shows it", 8, top + inner / 2);
    return;
  }
  if (track.count === 0) return;
  const held = s.held;
  const gaps = held && answered !== undefined ? held.gaps[answered] : [];
  const clips = clipsOf(track.firstMs, track.lastMs, gaps);
  const startMs = s.view.startMs;
  const endMs = startMs + s.view.spanMs;
  for (const clip of clips) {
    if (clip.endMs < startMs || clip.startMs > endMs) continue;
    const x0 = Math.max(-RADIUS * 2, xAt(s.view, s.width, clip.startMs));
    const x1 = Math.min(s.width + RADIUS * 2, xAt(s.view, s.width, clip.endMs));
    const w = Math.max(2, x1 - x0);
    ctx.beginPath();
    ctx.roundRect(x0, top, w, inner, Math.min(RADIUS, w / 2));
    ctx.fillStyle = CLIP;
    ctx.fill();
  }
  const levels =
    held && answered !== undefined
      ? held.density.tracks[answered]?.levels
      : null;
  const signal = held?.signals.get(track.topic);
  const series =
    held && track.valueColor && signal !== undefined
      ? held.frame?.series.find((f) => f.signalId === signal)
      : undefined;
  const film = s.film.get(track.topic);
  if (film && film.pictures.size > 0) drawFilm(ctx, s, film, clips, top, inner);
  else if (held && series && track.valueColor)
    drawEnvelope(ctx, s, held, series, track.valueColor, clips, top, inner);
  else if (held && levels) drawLevels(ctx, s, held, levels, top, inner);
  else if (held && answered !== undefined)
    drawCounts(ctx, s, track, held, answered, gaps, clips, top, inner);
  drawGapLengths(ctx, s, gaps, top, inner);
}

/** What an answer asked for, in the view's times: the view's origin may have moved on. */
function askedNow(s: Scene, held: Held): Asked {
  const shift = msOf(held.origin, s.origin);
  return {
    startMs: held.asked.startMs + shift,
    endMs: held.asked.endMs + shift,
    columns: held.asked.columns,
  };
}

/**
 * A value's envelope: in each pixel, a bar from the least to the greatest it was there,
 * scaled to what is in view, so the signal's shape reads across any zoom. Drawn only
 * where the topic has messages, so a gap stays white.
 */
function drawEnvelope(
  ctx: CanvasRenderingContext2D,
  s: Scene,
  held: Held,
  series: Frame["series"][number],
  color: string,
  clips: Range[],
  top: number,
  inner: number,
) {
  const envelope = envelopeOf(series, askedNow(s, held), s.view, s.width);
  const extent = extentOfEnvelope(envelope);
  if (!extent) return;
  const room = inner - 6;
  const flat = extent.hi === extent.lo;
  const yOf = (v: number) =>
    flat
      ? top + inner / 2
      : top + 3 + room * (1 - (v - extent.lo) / (extent.hi - extent.lo));
  const inside = new Uint8Array(envelope.min.length);
  for (const clip of clips) {
    const from = Math.max(0, Math.floor(xAt(s.view, s.width, clip.startMs)));
    const to = Math.min(
      inside.length,
      Math.ceil(xAt(s.view, s.width, clip.endMs)) + 1,
    );
    inside.fill(1, from, to);
  }
  ctx.fillStyle = color;
  for (let x = 0; x < envelope.min.length; x++) {
    const lo = envelope.min[x];
    if (Number.isNaN(lo) || !inside[x]) continue;
    const y0 = yOf(envelope.max[x]);
    const y1 = yOf(lo);
    ctx.fillRect(x, y0 - 0.5, 1, Math.max(1, y1 - y0 + 1));
  }
}

/**
 * A filmstrip: in each slot, the picture it shows, a pixel apart, only where the topic
 * has messages, so a camera's dropout stays a gap rather than its last picture repeated.
 */
function drawFilm(
  ctx: CanvasRenderingContext2D,
  s: Scene,
  film: FilmRow,
  clips: Range[],
  top: number,
  inner: number,
) {
  const shift = msOf(film.origin, s.origin);
  const slotPx = inner * film.aspect;
  const inside = (ms: number) =>
    clips.some((c) => ms >= c.startMs && ms <= c.endMs);
  ctx.save();
  ctx.beginPath();
  ctx.rect(0, top, s.width, inner);
  ctx.clip();
  for (let i = 0; i < film.ms.length; i++) {
    const picture = film.pictures.get(film.logs[i]);
    const ms = film.ms[i] + shift;
    if (!picture || !inside(ms)) continue;
    const x = xAt(s.view, s.width, ms);
    if (x > s.width || x + slotPx < 0) continue;
    ctx.drawImage(picture, Math.round(x), top, Math.round(slotPx), inner);
  }
  ctx.restore();
}

/** The order levels are drawn in, so the most severe is drawn last, over the rest. */
const LOOKS: LogLevel[] = ["debug", "info", "warn", "error"];

/**
 * A log: a tick at every pixel where it said something, in the colour of the most
 * severe level said there; warnings and errors the track's full height, info and debug
 * shorter, so what asks to be read stands out at any zoom.
 */
function drawLevels(
  ctx: CanvasRenderingContext2D,
  s: Scene,
  held: Held,
  levels: Uint8Array,
  top: number,
  inner: number,
) {
  const pixels = levelsPerPixel(levels, askedNow(s, held), s.view, s.width);
  const full = inner - 4;
  for (const look of LOOKS) {
    ctx.fillStyle = LEVEL_TICK[look];
    const h = look === "warn" || look === "error" ? full : full * 0.5;
    const y = top + (inner - h) / 2;
    for (let x = 0; x < pixels.length; x++)
      if (pixels[x] > 0 && levelLook(pixels[x]) === look)
        ctx.fillRect(x, y, 1, h);
  }
}

/** Where the track's messages are: each as a tick, or its rate over time. */
function drawCounts(
  ctx: CanvasRenderingContext2D,
  s: Scene,
  track: DrawnTrack,
  held: Held,
  answered: number,
  gaps: GapMs[],
  clips: Range[],
  top: number,
  inner: number,
) {
  const width = Math.ceil(s.width);
  const asked = askedNow(s, held);
  const pixels = onlyInside(
    perPixel(held.sums[answered], asked, s.view, width),
    clips,
    s.view,
    s.width,
  );
  const msPerPx = s.view.spanMs / s.width;
  const usual = usualRate(track.count, track.firstMs, track.lastMs, gaps);
  const bottom = top + inner - 1;
  const room = inner - 3;
  if (drawAs(usual, msPerPx) === "ticks") {
    ctx.fillStyle = ZINC_500;
    for (let x = 0; x < pixels.length; x++)
      if (pixels[x] > 0) ctx.fillRect(x, top + 3, 1, inner - 6);
    return;
  }
  const shown = rates(pixels, msPerPx, rateWindow(usual, msPerPx));
  ctx.fillStyle = ZINC_300;
  ctx.beginPath();
  let open = false;
  let lastX = 0;
  for (let x = 0; x < shown.length; x++) {
    const r = shown[x];
    if (Number.isNaN(r) || !(pixels[x] > 0 || r > 0)) {
      if (open) {
        ctx.lineTo(lastX + 1, bottom);
        ctx.closePath();
        open = false;
      }
      continue;
    }
    const h = Math.max(1, heightOf(r, usual ?? r) * room);
    if (!open) {
      ctx.moveTo(x, bottom);
      open = true;
    }
    ctx.lineTo(x, bottom - h);
    ctx.lineTo(x + 1, bottom - h);
    lastX = x;
  }
  if (open) {
    ctx.lineTo(lastX + 1, bottom);
    ctx.closePath();
  }
  ctx.fill();
}

/** How long each gap lasted, written in it when it is wide enough to hold the words. */
function drawGapLengths(
  ctx: CanvasRenderingContext2D,
  s: Scene,
  gaps: GapMs[],
  top: number,
  inner: number,
) {
  ctx.font = `10px ${MONO}`;
  ctx.textBaseline = "middle";
  ctx.fillStyle = ZINC_400;
  for (const gap of gaps) {
    const x0 = xAt(s.view, s.width, gap.startMs);
    const x1 = xAt(s.view, s.width, gap.endMs);
    if (x1 < 0 || x0 > s.width) continue;
    const text = `${((gap.endMs - gap.startMs) / 1000).toFixed(3)} s`;
    const needed = ctx.measureText(text).width;
    if (x1 - x0 < needed + 16) continue;
    ctx.fillText(text, (x0 + x1) / 2 - needed / 2, top + inner / 2);
  }
}
